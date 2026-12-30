//! Each title thread runs on the TEB Windows gave it: the images' static TLS is in it, and the
//! title's last error is kept apart from ours, which every call of ours into Windows may change.
//!
//! The PEB is the process's too, so its `ImageBaseAddress` is this program's, not the title's.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context as _, Result};
use leviak_linux::thread::tls;

use super::{LAST_ERROR, PROCESS, TEB, TlsTemplate};

static TEMPLATES: AtomicUsize = AtomicUsize::new(0);

fn own_teb() -> usize {
    let teb: usize;
    // SAFETY: the TEB's pointer to itself.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags))
    };
    teb
}

pub(super) fn set_up(_image_base: Option<usize>) -> Result<usize> {
    let peb: usize;
    // SAFETY: the TEB's pointer to the PEB.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly, preserves_flags))
    };
    Ok(peb)
}

/// Gives a template its index, through `name`, and every thread, live or yet to start, its block.
/// The executable's is 0 where `leave_first` made room: its code is built to look nowhere else.
pub(super) fn add_tls(t: &TlsTemplate, executable: bool, name: impl FnOnce(u32)) -> Result<()> {
    // SAFETY: the template lies in its image, which stays mapped.
    let data = unsafe { std::slice::from_raw_parts(t.start as *const u8, t.len) };
    let template = tls::Template { data, zero_fill: t.zero_fill, align: t.align };
    let index = if executable && tls::first_is_free() {
        // SAFETY: the executable is the one image given it, before any of its code runs.
        unsafe { tls::add_first(template) }
    } else {
        tls::add(template)
    }
    .context("static TLS for an image")?;
    name(index);
    TEMPLATES.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// The slot of an image that goes stays: `thread::tls` gives no index twice.
pub(super) fn forget_tls(_base: usize, mut after_lock: impl FnMut(), forget: impl FnOnce()) {
    after_lock();
    forget();
}

pub(super) fn tls_count() -> usize {
    TEMPLATES.load(Ordering::Relaxed)
}

pub(super) fn last_error() -> u32 {
    LAST_ERROR.get()
}

pub(super) fn set_last_error(code: u32) {
    LAST_ERROR.set(code);
}

/// This thread's stack, low end and high end, if it is the title's. No lock and no allocation,
/// so a fault's consumer may ask. All of it: the TEB's own low end moves down as it is used.
pub(crate) fn teb_stack() -> Option<(usize, usize)> {
    TEB.try_with(Cell::get).ok().filter(|&t| t != 0)?;
    Some(leviak_linux::thread::stack_bounds())
}

pub(crate) fn stack_range() -> Option<(usize, usize)> {
    Some(leviak_linux::thread::stack_bounds())
}

#[derive(Debug)]
pub struct TebPeb {
    teb_base: *mut u8,
}

impl TebPeb {
    pub fn enter(stack_low: usize, stack_high: usize) -> Result<Self> {
        Self::enter_with_tid(leviak_linux::thread::tid(), stack_low, stack_high)
    }

    pub(super) fn enter_with_tid(_tid: u32, _stack_low: usize, _stack_high: usize) -> Result<Self> {
        if PROCESS.get().is_none() {
            anyhow::bail!("no native process: set_up_process first");
        }
        let teb = own_teb();
        TEB.set(teb);
        LAST_ERROR.set(0);
        if let Some(s) = crate::SERVICES.get() {
            (s.thread_attached)(teb);
        }
        Ok(Self { teb_base: teb as *mut u8 })
    }

    pub fn teb_base(&self) -> *mut u8 {
        self.teb_base
    }

    pub fn peb_base(&self) -> *mut u8 {
        PROCESS.get().map_or(std::ptr::null_mut(), |p| p.peb as *mut u8)
    }
}

impl Drop for TebPeb {
    fn drop(&mut self) {
        TEB.set(0);
        if let Some(s) = crate::SERVICES.get() {
            (s.thread_detached)(self.teb_base as usize);
        }
    }
}
