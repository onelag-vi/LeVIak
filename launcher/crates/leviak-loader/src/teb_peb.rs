use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use anyhow::Result;
use leviak_pe::ImageInfo;

#[cfg_attr(windows, path = "teb_peb/host_windows.rs")]
mod host;
pub use host::TebPeb;
pub(crate) use host::{stack_range, teb_stack};
#[cfg(not(windows))]
pub(crate) use host::swap_teb_stack;
use host::{last_error, set_last_error};

pub const DLL_PROCESS_DETACH: u32 = 0;
pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const DLL_THREAD_ATTACH: u32 = 2;
pub const DLL_THREAD_DETACH: u32 = 3;

type TlsCallback = unsafe extern "win64" fn(module: *mut c_void, reason: u32, reserved: *mut c_void);

type DllMain = unsafe extern "win64" fn(module: usize, reason: u32, reserved: usize) -> i32;

#[derive(Debug, Clone, Copy)]
struct TlsTemplate {
    #[cfg_attr(windows, expect(dead_code, reason = "an index there is never given twice"))]
    base: usize,
    start: usize,
    len: usize,
    zero_fill: usize,
    #[cfg_attr(not(windows), expect(dead_code, reason = "blocks are whole pages"))]
    align: usize,
}

#[derive(Debug)]
struct Module {
    base: usize,
    callbacks: Vec<usize>,
    entry: usize,
    has_tls: bool,
    quiet: AtomicBool,
    attached: AtomicBool,
}

#[derive(Debug)]
struct Process {
    peb: usize,
    modules: RwLock<Vec<Arc<Module>>>,
}

static PROCESS: OnceLock<Process> = OnceLock::new();

impl Process {
    fn modules(&self) -> Vec<Arc<Module>> {
        self.modules.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

thread_local! {
    /// Set while the thread is the title's.
    static TEB: Cell<usize> = const { Cell::new(0) };
    static LAST_ERROR: Cell<u32> = const { Cell::new(0) };
    static N04_TEB: Cell<Option<TebPeb>> = const { Cell::new(None) };
}

/// # Safety
/// `base` is the mapped, relocated image `info` describes, still writable.
unsafe fn give_tls(base: usize, info: &ImageInfo, executable: bool) -> Result<Vec<usize>> {
    let Some(tls) = &info.tls else {
        return Ok(Vec::new());
    };
    let dir = (base + tls.directory_rva as usize) as *const u64;
    // SAFETY: the caller's contract; the directory is 40 bytes inside the image.
    unsafe {
        let start = dir.read_unaligned() as usize;
        let end = dir.add(1).read_unaligned() as usize;
        let index = dir.add(2).read_unaligned() as usize;
        let callbacks = dir.add(3).read_unaligned() as usize;
        let zero_fill = (dir.add(4) as *const u32).read_unaligned() as usize;
        let characteristics = (dir.add(4) as *const u32).add(1).read_unaligned();
        let template = TlsTemplate {
            base,
            start,
            len: end.saturating_sub(start),
            zero_fill,
            align: 1 << ((characteristics >> 20) & 0xf).saturating_sub(1),
        };
        host::add_tls(&template, executable, |value| {
            if index != 0 {
                (index as *mut u32).write_unaligned(value);
            }
        })?;
        let mut list = Vec::new();
        if callbacks != 0 {
            let mut at = callbacks as *const u64;
            while *at != 0 {
                list.push(*at as usize);
                at = at.add(1);
            }
        }
        Ok(list)
    }
}

/// # Safety
/// Sets up a minimal process PEB with no title executable (for standalone tools hosting Windows
/// PE DLLs such as `leviak fg-replay`).
pub unsafe fn set_up_standalone() -> Result<()> {
    let peb = host::set_up(None)?;
    let process = Process {
        peb,
        modules: RwLock::new(Vec::new()),
    };
    if PROCESS.set(process).is_err() {
        anyhow::bail!("native process already set up");
    }
    leviak_win32::thread::register_last_error_hooks(Some(leviak_win32::thread::LastErrorHooks {
        get: last_error,
        set: set_last_error,
    }));
    leviak_win32::thread::register_thread_hooks(Some(leviak_win32::thread::ThreadHooks {
        on_thread_start,
        on_thread_exit,
    }));
    Ok(())
}

/// Each `(base, info)` is a mapped, relocated image, its imports bound and still writable;
/// called once, before any title code runs.
pub unsafe fn set_up_process(images: &[(usize, &ImageInfo)]) -> Result<()> {
    let Some(&(main_base, _)) = images.first() else {
        anyhow::bail!("no executable to set the process up for");
    };
    let peb = host::set_up(Some(main_base))?;
    let mut modules = Vec::new();
    for (i, &(base, info)) in images.iter().enumerate() {
        // SAFETY: the caller's contract.
        let callbacks = unsafe { give_tls(base, info, i == 0) }?;
        let entry = match (i, info.entry_rva) {
            (0, _) | (_, 0) => 0,
            (_, rva) => base + rva as usize,
        };
        modules.push(Arc::new(Module {
            base,
            callbacks,
            entry,
            has_tls: info.tls.is_some(),
            quiet: AtomicBool::new(false),
            attached: AtomicBool::new(false),
        }));
    }
    let process = Process {
        peb,
        modules: RwLock::new(modules),
    };
    if PROCESS.set(process).is_err() {
        anyhow::bail!("the native process is set up once");
    }
    leviak_win32::thread::register_last_error_hooks(Some(leviak_win32::thread::LastErrorHooks {
        get: last_error,
        set: set_last_error,
    }));
    leviak_win32::thread::register_thread_hooks(Some(leviak_win32::thread::ThreadHooks {
        on_thread_start,
        on_thread_exit,
    }));
    Ok(())
}

/// # Safety
/// `base` is the mapped, relocated image `info` describes, its imports bound and still writable;
/// none of its code has run.
pub unsafe fn add_image(base: usize, info: &ImageInfo) -> Result<()> {
    let Some(p) = PROCESS.get() else {
        anyhow::bail!("no native process: set_up_process first");
    };
    // SAFETY: the caller's contract.
    let callbacks = unsafe { give_tls(base, info, false) }?;
    p.modules.write().unwrap_or_else(|e| e.into_inner()).push(Arc::new(Module {
        base,
        callbacks,
        entry: match info.entry_rva {
            0 => 0,
            rva => base + rva as usize,
        },
        has_tls: info.tls.is_some(),
        quiet: AtomicBool::new(false),
        attached: AtomicBool::new(false),
    }));
    Ok(())
}

pub fn forget_image(base: usize) {
    forget_image_with(base, || {});
}

fn forget_image_with(base: usize, after_lock: impl FnMut()) {
    if let Some(p) = PROCESS.get() {
        host::forget_tls(base, after_lock, || {
            p.modules.write().unwrap_or_else(|e| e.into_inner()).retain(|m| m.base != base);
        });
    }
}

pub fn tls_summary() -> (usize, usize) {
    PROCESS.get().map_or((0, 0), |p| {
        (host::tls_count(), p.modules().iter().map(|m| m.callbacks.len()).sum())
    })
}

pub fn run_module_tls_callbacks(base: usize, reason: u32) {
    let Some(p) = PROCESS.get() else {
        return;
    };
    for m in p.modules().iter().filter(|m| m.base == base) {
        for &cb in &m.callbacks {
            // SAFETY: a callback the image lists, its imports bound; this thread has a TEB.
            let cb: TlsCallback = unsafe { std::mem::transmute(cb) };
            // SAFETY: as above: `cb` is a TLS callback of a registered image (mapped, imports bound, by
            // `set_up_process`'s or `add_image`'s contract), called with its base as Windows does.
            unsafe { cb(m.base as *mut c_void, reason, ptr::null_mut()) };
        }
    }
}

pub fn notify_thread(reason: u32) {
    let Some(p) = PROCESS.get() else {
        return;
    };
    let modules = p.modules();
    let dlls: Vec<&Arc<Module>> = match reason {
        DLL_THREAD_DETACH => modules.iter().skip(1).rev().collect(),
        _ => modules.iter().skip(1).collect(),
    };
    for m in dlls.into_iter().filter(|m| m.attached.load(Ordering::Acquire)) {
        run_module_tls_callbacks(m.base, reason);
        if m.entry != 0 && !m.quiet.load(Ordering::Acquire) {
            // SAFETY: `m.entry` is the nonzero entry point of a registered image (mapped, imports bound, by
            // the registering contract), a win64 DllMain; a usize and a fn pointer share a layout.
            let dll_main: DllMain = unsafe { std::mem::transmute(m.entry) };
            // SAFETY: as above, the image's DllMain, called with its base and `reason` as Windows does.
            unsafe { dll_main(m.base, reason, 0) };
        }
    }
    if let Some(exe) = modules.first().filter(|m| m.attached.load(Ordering::Acquire)) {
        run_module_tls_callbacks(exe.base, reason);
    }
}

pub fn module_attached(base: usize) {
    if let Some(m) = PROCESS.get().and_then(|p| p.modules().into_iter().find(|m| m.base == base)) {
        m.attached.store(true, Ordering::Release);
    }
}

pub fn quiet_thread_calls(base: usize) -> Option<bool> {
    let m = PROCESS.get()?.modules().into_iter().find(|m| m.base == base)?;
    if m.has_tls {
        return Some(false);
    }
    m.quiet.store(true, Ordering::Release);
    Some(true)
}

extern "win64" fn get_last_error_export() -> u32 {
    last_error()
}

extern "win64" fn set_last_error_export(code: u32) {
    set_last_error(code);
}

pub(crate) fn last_error_export(function: &str) -> Option<*const c_void> {
    match function {
        "GetLastError" => Some(get_last_error_export as *const c_void),
        "SetLastError" => Some(set_last_error_export as *const c_void),
        _ => None,
    }
}

fn on_thread_start(tid: u32, stack_low: usize, stack_high: usize) {
    match TebPeb::enter_with_tid(tid, stack_low, stack_high) {
        Ok(teb) => {
            N04_TEB.with(|t| t.set(Some(teb)));
            notify_thread(DLL_THREAD_ATTACH);
        }
        Err(e) => {
            tracing::error!(tid, "no TEB for this thread: {e:#}");
            leviak_win32::thread::clear_gs();
        }
    }
}

fn on_thread_exit(_tid: u32, _exit_code: u32) {
    if TEB.with(Cell::get) != 0 {
        notify_thread(DLL_THREAD_DETACH);
    }
    N04_TEB.with(|t| drop(t.take()));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use leviak_probe::Mutex;
    use std::sync::mpsc::channel;

    const CHILD: &str = "own-process";

    pub(crate) fn in_own_process(test: &str, body: fn()) {
        if std::env::args().any(|a| a == CHILD) {
            body();
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--exact", "--nocapture", "--test-threads=1", CHILD])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }

    static EVENTS: Mutex<Vec<(&str, u32, i32)>> = Mutex::new(Vec::new());

    fn tid() -> i32 {
        leviak_linux::thread::tid() as i32
    }

    fn note(who: &'static str, reason: u32) {
        let tid = tid();
        EVENTS.lock().unwrap().push((who, reason, tid));
    }

    extern "win64" fn dll_main(_: usize, reason: u32, _: usize) -> i32 {
        note("dll", reason);
        1
    }

    extern "win64" fn exe_tls(_: *mut c_void, reason: u32, _: *mut c_void) {
        note("exe", reason);
    }

    pub(crate) fn bare_info(exports: Vec<leviak_pe::ExportInfo>) -> ImageInfo {
        ImageInfo {
            exports,
            ..info(0, None)
        }
    }

    pub(super) fn info(entry_rva: u32, tls: Option<TlsInfo>) -> ImageInfo {
        ImageInfo {
            machine: 0x8664,
            entry_rva,
            tls,
            ..Default::default()
        }
    }

    use leviak_pe::TlsInfo;

    #[cfg(windows)]
    pub(super) fn gs_base() -> usize {
        teb_self()
    }

    #[cfg(not(windows))]
    pub(super) fn gs_base() -> usize {
        use libc::{SYS_arch_prctl, c_long, syscall};
        let mut base = 0usize;
        // SAFETY: `ARCH_GET_GS` (0x1004) writes the gs base to `base`, a writable usize.
        unsafe { syscall(SYS_arch_prctl, 0x1004 as c_long, &mut base as *mut usize) };
        base
    }

    fn teb_self() -> usize {
        let at: usize;
        // SAFETY: called only on title threads, whose gs base is their TEB (self pointer at +0x30).
        unsafe { std::arch::asm!("mov {}, gs:[0x30]", out(reg) at) };
        at
    }

    fn tls_bytes() -> [u8; 8] {
        let array: usize;
        // SAFETY: as above, on a title thread gs is its TEB, whose +0x58 is its TLS array pointer.
        unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array) };
        // SAFETY: the title thread's TLS array; its slot at the exe's index is the exe's block.
        let block = unsafe { *(array as *const usize).add(INDEX.load(Ordering::SeqCst)) };
        // SAFETY: the exe's block, a copy of the 8-byte `TEMPLATE`.
        unsafe { *(block as *const [u8; 8]) }
    }

    static TEMPLATE: [u8; 8] = *b"tls-data";
    static INDEX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

    fn set_up() -> (usize, usize) {
        let index = Box::leak(Box::new(0xffff_u32)) as *mut u32 as u64;
        let callbacks = Box::leak(Box::new([exe_tls as *const () as u64, 0])).as_ptr() as u64;
        let start = TEMPLATE.as_ptr() as u64;
        let directory = Box::leak(Box::new([start, start + 8, index, callbacks, 0, 0]));
        let exe_base = directory.as_ptr() as usize;
        let exe = info(
            0x10,
            Some(TlsInfo {
                directory_rva: 0,
                callbacks_va: 0,
                callback_rvas: Vec::new(),
            }),
        );
        let dll_base = (dll_main as *const () as usize) - 0x1000;
        let dll = info(0x1000, None);
        // SAFETY: the images are made to hold all `set_up_process` reads: the exe's TLS directory at its
        // base (leaked, naming the leaked template, index and callbacks) and the DLL's entry,
        // `dll_main`; this test, run alone in its own process, calls it once.
        unsafe { set_up_process(&[(exe_base, &exe), (dll_base, &dll)]).unwrap() };
        // SAFETY: the leaked index, which `set_up_process` wrote.
        INDEX.store(unsafe { *(index as *const u32) } as usize, Ordering::SeqCst);
        (exe_base, dll_base)
    }

    fn events_of(tid: i32) -> Vec<(&'static str, u32)> {
        EVENTS
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.2 == tid)
            .map(|e| (e.0, e.1))
            .collect()
    }

    fn host_threads_that_call_the_title_run_on_their_own_teb() {
        let (exe_base, dll_base) = set_up();
        let early = leviak_win32::thread::spawn_title_thread("title thread", 0, tid);
        let early_tid = early.unwrap().join().unwrap().unwrap();
        assert_eq!(events_of(early_tid), vec![], "no image is attached yet");
        module_attached(dll_base);
        let dll_only = leviak_win32::thread::spawn_title_thread("title thread", 0, tid);
        let dll_only_tid = dll_only.unwrap().join().unwrap().unwrap();
        assert_eq!(
            events_of(dll_only_tid),
            vec![("dll", DLL_THREAD_ATTACH), ("dll", DLL_THREAD_DETACH)],
            "the exe's callbacks wait for its own attach"
        );
        module_attached(exe_base);
        let (go, wait) = channel::<()>();
        let parent = leviak_win32::thread::spawn_title_thread("title thread", 0, move || {
            let mine = gs_base();
            assert_ne!(mine, 0);
            assert_eq!(teb_self(), mine);
            assert_eq!(&tls_bytes(), b"tls-data");
            let inherited = std::thread::spawn(gs_base).join().unwrap();
            let (entered, started) = channel();
            let child = leviak_win32::thread::spawn_title_thread("title thread", 0, move || {
                entered.send(gs_base()).unwrap();
                wait.recv().unwrap();
                (tid(), gs_base(), teb_self(), tls_bytes())
            })
            .unwrap();
            assert_ne!(started.recv().unwrap(), mine, "the child has a TEB of its own while its parent runs");
            (tid(), mine, inherited, child)
        })
        .unwrap();
        let (parent_tid, parent_gs, inherited, child) = parent.join().unwrap().unwrap();
        if cfg!(windows) {
            assert_ne!(inherited, parent_gs, "every thread has a TEB of its own");
        } else {
            assert_eq!(inherited, parent_gs, "a plain std thread keeps its parent's GS base");
        }
        go.send(()).unwrap();
        let (child_tid, child_gs, child_self, child_tls) = child.join().unwrap().unwrap();
        assert_eq!(child_self, child_gs, "the child reads its own TEB after its parent's is gone");
        assert_eq!(&child_tls, b"tls-data");
        let attach_then_detach = vec![
            ("dll", DLL_THREAD_ATTACH),
            ("exe", DLL_THREAD_ATTACH),
            ("dll", DLL_THREAD_DETACH),
            ("exe", DLL_THREAD_DETACH),
        ];
        assert_eq!(events_of(parent_tid), attach_then_detach);
        assert_eq!(events_of(child_tid), attach_then_detach);

        assert_eq!(quiet_thread_calls(exe_base), Some(false), "an image with static TLS");
        assert_eq!(quiet_thread_calls(dll_base), Some(true));
        assert_eq!(quiet_thread_calls(1), None);
        let quiet = leviak_win32::thread::spawn_title_thread("title thread", 0, tid);
        let quiet_tid = quiet.unwrap().join().unwrap().unwrap();
        assert_eq!(
            events_of(quiet_tid),
            vec![("exe", DLL_THREAD_ATTACH), ("exe", DLL_THREAD_DETACH)]
        );
    }

    #[test]
    fn host_threads_get_their_own_teb_and_thread_notices() {
        in_own_process(
            "teb_peb::tests::host_threads_get_their_own_teb_and_thread_notices",
            host_threads_that_call_the_title_run_on_their_own_teb,
        );
    }
}

/// Of the TLS table only Linux keeps here.
#[cfg(all(test, not(windows)))]
mod tls_tests {
    use super::host::{TLS, map, tls_block, unmap};
    use super::tests::{gs_base, in_own_process, info};
    use super::*;

    fn unload_static_tls_and_spawn_thread() {
        // SAFETY: fresh standalone process in its own child test binary.
        unsafe { set_up_standalone().unwrap() };

        // Map a temporary page holding a fake DLL's TLS directory and initialized TLS bytes.
        let page = map(4096, "fake static-TLS image").unwrap();
        let base = page as usize;
        let data_start = base + 0x100;
        let index_addr = base + 0x200;
        let dir = page as *mut u64;
        // SAFETY: `page` is a fresh 4 KiB RW mapping.
        unsafe {
            ptr::copy_nonoverlapping(b"mod-tls!".as_ptr(), data_start as *mut u8, 8);
            dir.write_unaligned(data_start as u64);
            dir.add(1).write_unaligned((data_start + 8) as u64);
            dir.add(2).write_unaligned(index_addr as u64);
            dir.add(3).write_unaligned(0); // no callbacks
            (dir.add(4) as *mut u32).write_unaligned(16); // zero_fill
        }
        let mod_info = info(
            0,
            Some(TlsInfo {
                directory_rva: 0,
                callbacks_va: 0,
                callback_rvas: Vec::new(),
            }),
        );
        // SAFETY: `page` holds the valid TLS directory at RVA 0.
        unsafe { add_image(base, &mod_info).unwrap() };
        assert_eq!(tls_summary(), (1, 0));

        // A separate reader must see TLS locked first, then both locks held at removal.
        let p = PROCESS.get().unwrap();
        let mut observed = Vec::new();
        forget_image_with(base, || {
            let reader = std::thread::spawn(move || {
                use std::sync::TryLockError::WouldBlock;
                let tls_locked = matches!(TLS.try_read(), Err(WouldBlock));
                let modules_locked = matches!(p.modules.try_read(), Err(WouldBlock));
                (tls_locked, modules_locked)
            });
            observed.push(reader.join().unwrap());
        });
        assert_eq!(observed, [(true, false), (true, true)]);
        assert!(p.modules().iter().all(|m| m.base != base));
        unmap(page, 4096);
        assert_eq!(tls_summary(), (0, 0));

        // Spawning a new title thread must skip the tombstoned TLS slot without faulting.
        let spawned = leviak_win32::thread::spawn_title_thread("after-tls-unload", 0, || {
            let teb = gs_base();
            assert_ne!(teb, 0);
            // Slot 0 was tombstoned so its pointer in the new thread's TLS array stays null.
            let tls_array = unsafe { *((teb + 0x58) as *const usize) };
            unsafe { *(tls_array as *const usize) }
        })
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
        assert_eq!(spawned, 0);
    }

    #[test]
    fn forgetting_static_tls_image_tombstones_template_before_unmap() {
        in_own_process(
            "teb_peb::tls_tests::forgetting_static_tls_image_tombstones_template_before_unmap",
            unload_static_tls_and_spawn_thread,
        );
    }

    #[test]
    fn tls_block_handles_zero_len_null_start_and_checked_overflow() {
        // Zero-length template with null start must not invoke UB in copy_nonoverlapping.
        let (block, len) = tls_block(&TlsTemplate {
            base: 0x1000,
            start: 0,
            len: 0,
            zero_fill: 64,
            align: 16,
        })
        .expect("zero-len TLS template succeeds");
        assert_eq!(len, 4096);
        unmap(block, len);

        // Overflowing len + zero_fill must return an error instead of wrapping or panicking.
        assert!(tls_block(&TlsTemplate {
            base: 0x1000,
            start: 0x2000,
            len: usize::MAX,
            zero_fill: 1,
            align: 16,
        })
        .is_err());

        // Non-zero len with null start must bail cleanly.
        assert!(tls_block(&TlsTemplate {
            base: 0x1000,
            start: 0,
            len: 16,
            zero_fill: 0,
            align: 16,
        })
        .is_err());
    }
}
