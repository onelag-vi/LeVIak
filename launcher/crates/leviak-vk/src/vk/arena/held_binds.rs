//! Binds for a driver that does not wait for them.
//!
//! A sparse bind's page tables may change only once its wait semaphores are reached. AMD's Windows
//! driver signals the bind's semaphore then, but changes the tables as soon as it is called: work
//! submitted before, still running, reads the new pieces. So a bind is kept back here, and the
//! driver is called when what it waits for has been reached. Who waits for the bind waits for its
//! value on the clock all the same.
//!
//! What waits for a bind not sent yet stops the queue it is on, so this takes a queue on which
//! nothing else is. A card without one to spare has the caller wait instead.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use super::super::context::{VkQueueHandle, wait_gpu};
use super::super::ffi::*;

/// What sends a bind to the driver.
#[derive(Clone)]
pub(super) struct Sender {
    pub device: VkDevice,
    pub queue: VkQueueHandle,
    pub buffer: VkBuffer,
    pub clock: VkSemaphore,
    pub queue_bind_sparse: PFN_vkQueueBindSparse,
    pub get_semaphore_counter_value: PFN_vkGetSemaphoreCounterValue,
    pub wait_semaphores: PFN_vkWaitSemaphores,
    pub signal_semaphore: PFN_vkSignalSemaphore,
}

impl Sender {
    pub fn send(
        &self,
        pages: &[(VkBuffer, Vec<VkSparseMemoryBind>)],
        waits: &[(VkSemaphore, u64)],
        signal: u64,
    ) -> Result<(), VkResult> {
        let mut buffers: Vec<VkSparseBufferMemoryBindInfo> = pages
            .iter()
            .filter(|(_, on)| !on.is_empty())
            .map(|(buffer, on)| VkSparseBufferMemoryBindInfo {
                buffer: *buffer,
                bindCount: on.len() as u32,
                pBinds: on.as_ptr(),
            })
            .collect();
        if buffers.is_empty() {
            buffers.push(VkSparseBufferMemoryBindInfo { buffer: self.buffer, bindCount: 0, pBinds: std::ptr::null() });
        }
        let (wait_semaphores, wait_values): (Vec<_>, Vec<_>) = waits.iter().copied().unzip();
        let values = VkTimelineSemaphoreSubmitInfo {
            sType: VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO,
            pNext: std::ptr::null(),
            waitSemaphoreValueCount: wait_values.len() as u32,
            pWaitSemaphoreValues: wait_values.as_ptr(),
            signalSemaphoreValueCount: 1,
            pSignalSemaphoreValues: &signal,
        };
        let info = VkBindSparseInfo {
            sType: VK_STRUCTURE_TYPE_BIND_SPARSE_INFO,
            pNext: (&raw const values).cast(),
            waitSemaphoreCount: wait_semaphores.len() as u32,
            pWaitSemaphores: wait_semaphores.as_ptr(),
            bufferBindCount: buffers.len() as u32,
            pBufferBinds: buffers.as_ptr(),
            imageOpaqueBindCount: 0,
            pImageOpaqueBinds: std::ptr::null(),
            imageBindCount: 0,
            pImageBinds: std::ptr::null(),
            signalSemaphoreCount: 1,
            pSignalSemaphores: &self.clock,
        };
        let queue = self.queue.lock();
        let sent = unsafe { (self.queue_bind_sparse)(*queue, 1, &info, VK_NULL_HANDLE) };
        drop(queue);
        if sent == VK_SUCCESS { Ok(()) } else { Err(sent) }
    }

    fn reached(&self, waits: &[(VkSemaphore, u64)]) -> bool {
        waits.iter().all(|&(semaphore, wanted)| {
            let mut value = 0;
            let read =
                unsafe { (self.get_semaphore_counter_value)(self.device, semaphore, &mut value) };
            read == VK_SUCCESS && value >= wanted
        })
    }

    fn wait(&self, waits: &[(VkSemaphore, u64)]) -> Result<(), VkResult> {
        let (semaphores, values): (Vec<_>, Vec<_>) = waits.iter().copied().unzip();
        let info = VkSemaphoreWaitInfo {
            sType: VK_STRUCTURE_TYPE_SEMAPHORE_WAIT_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            semaphoreCount: semaphores.len() as u32,
            pSemaphores: semaphores.as_ptr(),
            pValues: values.as_ptr(),
        };
        let waited = wait_gpu(u64::MAX, "VK_ERROR_DEVICE_LOST waiting to bind memory", |ns| unsafe {
            (self.wait_semaphores)(self.device, &info, ns)
        });
        if waited == VK_SUCCESS { Ok(()) } else { Err(waited) }
    }

    /// Lets those that wait for a bind the driver refused go on.
    fn give_up(&self, signal: u64) {
        let info = VkSemaphoreSignalInfo {
            sType: VK_STRUCTURE_TYPE_SEMAPHORE_SIGNAL_INFO,
            pNext: std::ptr::null(),
            semaphore: self.clock,
            value: signal,
        };
        unsafe { (self.signal_semaphore)(self.device, &info) };
    }
}

struct Held {
    pages: Vec<(VkBuffer, Vec<VkSparseMemoryBind>)>,
    waits: Vec<(VkSemaphore, u64)>,
    signal: u64,
}

// SAFETY: handles and numbers, none of them a thread's own.
unsafe impl Send for Held {}

pub(super) struct HeldBinds {
    sender: Sender,
    given: Option<mpsc::Sender<Held>>,
    /// The first refusal the thread met, else `VK_SUCCESS`: the next bind answers with it.
    refused: Arc<AtomicI32>,
    thread: Option<JoinHandle<()>>,
}

impl HeldBinds {
    pub fn new(sender: Sender, queue_idle: bool) -> Result<Self, String> {
        if !queue_idle {
            tracing::warn!("unified memory: no queue for binds alone; each waits for the card");
            return Ok(Self { sender, given: None, refused: Arc::default(), thread: None });
        }
        let (given, binds) = mpsc::channel::<Held>();
        let refused = Arc::new(AtomicI32::new(VK_SUCCESS));
        let (on, answer) = (sender.clone(), refused.clone());
        let thread = leviak_linux::thread::spawn(
            leviak_linux::thread::Class::Present,
            "leviak-binds",
            0,
            move || {
                leviak_linux::thread::prefer_latency();
                for bind in binds {
                    let sent =
                        on.wait(&bind.waits).and_then(|()| on.send(&bind.pages, &[], bind.signal));
                    if let Err(why) = sent {
                        tracing::error!(result = why, "unified memory: a bind kept back was refused");
                        let _ = answer.compare_exchange(
                            VK_SUCCESS,
                            why,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        );
                        on.give_up(bind.signal);
                    }
                }
            },
        )
        .map_err(|why| why.to_string())?;
        Ok(Self { sender, given: Some(given), refused, thread: Some(thread) })
    }

    /// As [`Sender::send`]. `waits` must name the bind before this one, so that the two are sent
    /// in order.
    pub fn send(
        &self,
        pages: Vec<(VkBuffer, Vec<VkSparseMemoryBind>)>,
        waits: &[(VkSemaphore, u64)],
        signal: u64,
    ) -> Result<(), VkResult> {
        match self.refused.load(Ordering::Acquire) {
            VK_SUCCESS => {}
            why => return Err(why),
        }
        if self.sender.reached(waits) {
            return self.sender.send(&pages, &[], signal);
        }
        let Some(given) = &self.given else {
            self.sender.wait(waits)?;
            return self.sender.send(&pages, &[], signal);
        };
        let held = Held { pages, waits: waits.to_vec(), signal };
        given.send(held).map_err(|_| VK_ERROR_DEVICE_LOST)
    }
}

impl Drop for HeldBinds {
    fn drop(&mut self) {
        self.given = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
