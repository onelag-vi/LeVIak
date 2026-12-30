//! The rows the title's processor reads ("What the processor reads" in docs/PC_RENDER.md), carried over the bus beside the graphics queue.
//!
//! A frame writes some 9 MiB of them. Copied by the graphics queue they hold it up for as long as the bus takes: 0.7 ms of each frame on a PC with
//! PCI Express 3.0, in which the card draws nothing. Here that queue copies them within the card's own memory, which takes a fiftieth of that, and goes
//! on with the next frame; a queue that only copies takes them over the bus meanwhile.
//!
//! Nothing comes sooner or later than it did for anybody who looks: the batch such a list is in counts as done only when its rows are there too
//! ([`super::submit::Submission::land`]), and the next list with rows waits on the card until those before have gone, since there is one room for them.
//!
//! `LEVIAK_ROWS_BESIDE=0`: the graphics queue does it all, as before.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, MutexGuard};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::mapper::Mapper;
use super::rays::own_buffer;
use crate::d3d::err;

/// The room grows by so much, and a frame that wants more than the most goes the old way (a menu that opens writes many at once).
const STEP: u64 = 4 << 20;
const MOST: u64 = 24 << 20;

/// Rows on their way: where they are in the room, and where they go.
struct Run {
    from: u64,
    to: ID3D12Resource,
    at: u64,
    bytes: u64,
}

/// What one list of the graphics queue puts into the room.
pub(crate) struct Load {
    room: ID3D12Resource,
    size: u64,
    used: u64,
    runs: Vec<Run>,
    pair: Pair,
}

impl Load {
    /// Room for so many bytes that go to `at` in `to`: the buffer to copy them into, and where. `None`: there is none left.
    pub(super) fn put(&mut self, to: &ID3D12Resource, at: u64, bytes: u64) -> Option<(ID3D12Resource, u64)> {
        let from = self.used.next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT));
        if from + bytes > self.size {
            return None;
        }
        self.used = from + bytes;
        self.runs.push(Run { from, to: to.clone(), at, bytes });
        Some((self.room.clone(), from))
    }
}

/// A list of copies and its memory; free again when the queue has come to `value`.
struct Pair {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    value: u64,
    /// What its copies read, for as long as the card may.
    room: Option<ID3D12Resource>,
}

#[derive(Default)]
struct State {
    room: Option<(ID3D12Resource, u64)>,
    free: Vec<Pair>,
    /// Closed, by the number of the graphics queue's list they come behind.
    ready: HashMap<u64, Pair>,
    /// The last that was sent.
    last: u64,
}

/// See the module.
pub(crate) struct Beside {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// The graphics queue has filled the room; the rows are where they go.
    filled: ID3D12Fence,
    pub(super) there: ID3D12Fence,
    state: Mutex<State>,
    any: AtomicBool,
    lists: AtomicU64,
    bytes: AtomicU64,
}

// SAFETY: D3D12 devices, queues and fences are free-threaded; the lists are used under the lock.
unsafe impl Send for Beside {}
// SAFETY: as above.
unsafe impl Sync for Beside {}

/// `LEVIAK_ROWS_BESIDE`.
pub(super) fn wanted() -> bool {
    std::env::var_os("LEVIAK_ROWS_BESIDE").is_none_or(|v| v != "0")
}

impl Beside {
    pub(super) fn new(device: &ID3D12Device) -> Result<Beside, String> {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
        // SAFETY: plain creations.
        let (queue, filled, there) = unsafe {
            (
                device.CreateCommandQueue(&desc).map_err(err("a queue for rows"))?,
                device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence for rows"))?,
                device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence for rows"))?,
            )
        };
        Ok(Beside {
            device: device.clone(),
            queue,
            filled,
            there,
            state: Mutex::default(),
            any: AtomicBool::new(false),
            lists: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Room for textures with rows of so many bytes. `None`: they go the old way.
    pub(super) fn load(&self, sizes: impl Iterator<Item = u64>) -> Option<Load> {
        let bytes: u64 = sizes.map(|n| n.next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT))).sum();
        if bytes == 0 || bytes > MOST {
            return None;
        }
        let mut s = self.state();
        if s.room.as_ref().is_none_or(|r| r.1 < bytes) {
            let size = bytes.next_multiple_of(STEP);
            // (A list that has the one before holds on to it: [`Pair::room`].)
            s.room = Some((own_buffer(&self.device, size).ok()?, size));
        }
        let (room, size) = s.room.clone()?;
        let pair = self.pair(&mut s).ok()?;
        Some(Load { room, size, used: 0, runs: Vec::new(), pair })
    }

    /// A list that is begun.
    fn pair(&self, s: &mut State) -> Result<Pair, String> {
        // SAFETY: a plain query.
        let done = unsafe { self.there.GetCompletedValue() };
        s.free.iter_mut().filter(|p| p.value <= done).for_each(|p| p.room = None);
        Ok(match s.free.iter().position(|p| p.value <= done) {
            Some(i) => {
                let p = s.free.swap_remove(i);
                // SAFETY: the card is through with them.
                unsafe {
                    p.allocator.Reset().map_err(err("the rows' memory again"))?;
                    p.list.Reset(&p.allocator, None).map_err(err("the rows' list again"))?;
                }
                p
            }
            // SAFETY: plain creations.
            None => unsafe {
                let kind = D3D12_COMMAND_LIST_TYPE_COPY;
                let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).map_err(err("memory for the rows' list"))?;
                let list = self.device.CreateCommandList(0, kind, &allocator, None).map_err(err("the rows' list"))?;
                Pair { allocator, list, value: 0, room: None }
            },
        })
    }

    /// The list of this number has the rows of `load` copied into the room: they go on from there behind it. An error: the device is gone.
    pub(super) fn behind(&self, list: u64, load: Load) -> Result<(), String> {
        let mut pair = load.pair;
        for r in &load.runs {
            // SAFETY: runs inside live buffers ([`Load::put`], and whoever asked it); the title's memory outlives the batch.
            unsafe { pair.list.CopyBufferRegion(&r.to, r.at, &load.room, r.from, r.bytes) };
        }
        // SAFETY: a list of ours.
        unsafe { pair.list.Close() }.map_err(err("the rows' list"))?;
        pair.room = Some(load.room);
        self.lists.fetch_add(1, Relaxed);
        self.bytes.fetch_add(load.runs.iter().map(|r| r.bytes).sum(), Relaxed);
        self.state().ready.insert(list, pair);
        self.any.store(true, Release);
        Ok(())
    }

    /// Whether rows wait for the list of this number.
    #[inline]
    pub(super) fn waits(&self, list: u64) -> bool {
        self.any.load(Acquire) && self.state().ready.contains_key(&list)
    }

    /// In front of that list: the room is empty.
    pub(super) fn before(&self, graphics: &ID3D12CommandQueue) {
        let last = self.state().last;
        // SAFETY: a fence that lives as long as `self`. (If it fails the device is gone, and the next call says it.)
        let _ = unsafe { graphics.Wait(&self.there, last) };
    }

    /// Behind it: its rows go. The value [`Self::there`] has when they are where they belong.
    pub(super) fn after(&self, graphics: &ID3D12CommandQueue, list: u64, mapper: &Mapper) -> u64 {
        let mut s = self.state();
        let Some(mut pair) = s.ready.remove(&list) else { return s.last };
        self.any.store(!s.ready.is_empty(), Release);
        s.last += 1;
        let n = s.last;
        let _ = mapper.before(&self.queue);
        // SAFETY: queues and fences that live as long as `self`, and a closed list. (Whatever fails, the device is gone then.)
        unsafe {
            let _ = graphics.Signal(&self.filled, n);
            let _ = self.queue.Wait(&self.filled, n);
            if let Ok(l) = pair.list.cast::<ID3D12CommandList>() {
                self.queue.ExecuteCommandLists(&[Some(l)]);
            }
            let _ = self.queue.Signal(&self.there, n);
        }
        pair.value = n;
        s.free.push(pair);
        n
    }

    /// That list never runs.
    pub(super) fn lost(&self, list: u64) {
        if self.any.load(Acquire) {
            let mut s = self.state();
            if let Some(pair) = s.ready.remove(&list) {
                s.free.push(pair);
            }
            self.any.store(!s.ready.is_empty(), Release);
        }
    }

    pub(super) fn line(&self) -> String {
        let room = self.state().room.as_ref().map_or(0, |r| r.1);
        format!(
            "{} lists' rows with {} MiB went to the PC's memory beside the graphics queue, by way of {} MiB of the card's",
            self.lists.load(Relaxed),
            self.bytes.load(Relaxed) >> 20,
            room >> 20
        )
    }
}
