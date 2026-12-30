//! Intel's XeSS in the place of the engine's upscaler: the engine's calls ([`super::dlss`]) read as FidelityFX describes them and recorded by
//! Intel's `libxess.dll` (`xess.h`, `xess_d3d12.h`), which runs on any card with shader model 6.4.
//!
//! The library is loaded from a folder and called through its exports; nothing of it is in this program. It is looked for where AMD's files are
//! ([`super::fsr`]) and in `xess` beside them. It records no barriers for what it is given: everything it reads is at [`super::passes::Is::Read`],
//! and where it writes at [`super::passes::Is::Written`]. From VIctory Bogdy 3.2's `xess.rs` (GPL-3.0-or-later).
use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

pub(super) const LIBRARY: &str = "libxess.dll";

type Handle = *mut c_void;

/// `xess_d3d12_init_params_t`.
#[repr(C)]
struct Begin {
    output: [u32; 2],
    quality: i32,
    flags: u32,
    nodes: [u32; 2],
    buffers: *mut c_void,
    buffers_at: u64,
    textures: *mut c_void,
    textures_at: u64,
    pipelines: *mut c_void,
}

/// `xess_d3d12_execute_params_t`.
#[repr(C)]
struct Picture {
    color: *mut c_void,
    vectors: *mut c_void,
    depth: *mut c_void,
    exposure: *mut c_void,
    mask: *mut c_void,
    output: *mut c_void,
    jitter: [f32; 2],
    exposure_scale: f32,
    reset: u32,
    render: [u32; 2],
    /// Where in each texture its part begins: all of them at its corner.
    corners: [[u32; 2]; 6],
    heap: *mut c_void,
    heap_at: u32,
}

const _: () = {
    assert!(size_of::<Begin>() == 64 && std::mem::offset_of!(Begin, buffers) == 24);
    assert!(size_of::<Picture>() == 136 && std::mem::offset_of!(Picture, jitter) == 48);
    assert!(std::mem::offset_of!(Picture, render) == 64 && std::mem::offset_of!(Picture, heap) == 120);
};

// `xess_init_flags_t`.
const VECTORS_AT_OUTPUT: u32 = 1 << 0;
const DEPTH_INVERTED: u32 = 1 << 1;
const EXPOSURE_TEXTURE: u32 = 1 << 2;
const LDR: u32 = 1 << 6;
const VECTORS_JITTERED: u32 = 1 << 7;
const AUTO_EXPOSURE: u32 = 1 << 8;

type Log = unsafe extern "C" fn(*const c_char, i32);

struct Library {
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    build: unsafe extern "C" fn(Handle, *mut c_void, bool, u32) -> i32,
    begin: unsafe extern "C" fn(Handle, *const Begin) -> i32,
    execute: unsafe extern "C" fn(Handle, *mut c_void, *const Picture) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    vectors_scale: unsafe extern "C" fn(Handle, f32, f32) -> i32,
    exposure_scale: unsafe extern "C" fn(Handle, f32) -> i32,
    log: unsafe extern "C" fn(Handle, i32, Option<Log>) -> i32,
}

static XESS: OnceLock<Library> = OnceLock::new();

/// It failed too often in this run: the engine's own upscaler takes over, for without one no picture is written.
static BROKEN: AtomicBool = AtomicBool::new(false);
/// Pictures in a row it did not make.
static FAILS: AtomicU32 = AtomicU32::new(0);

/// Whether XeSS is to be had.
pub(super) fn there() -> bool {
    XESS.get().is_some() && !BROKEN.load(Relaxed)
}

/// How a picture went.
pub(super) fn went(well: bool) {
    if well {
        FAILS.store(0, Relaxed);
    } else if FAILS.fetch_add(1, Relaxed) + 1 == 10 {
        give_up("ten pictures in a row were not made");
    }
}

pub(super) fn give_up(why: &str) {
    if !BROKEN.swap(true, Relaxed) {
        tracing::warn!("XeSS: left alone until the next start: {why}");
    }
}

/// What an answer of the library means (below nought: it did not do it).
fn name(said: i32) -> String {
    let word = match said {
        2 => "an old driver",
        1 => "a folder that is not there",
        0 => "done",
        -1 => "unsupported device",
        -2 => "unsupported driver",
        -3 => "uninitialized",
        -4 => "invalid argument",
        -5 => "device out of memory",
        -6 => "device error",
        -7 => "not implemented",
        -8 => "invalid context",
        -9 => "operation in progress",
        -10 => "unsupported",
        -11 => "cannot load library",
        -12 => "wrong call order",
        _ => "unknown",
    };
    format!("{said}, {word}")
}

fn load(file: &Path) -> Result<(Library, String), String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let path: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(file.as_os_str()).chain([0]).collect();
    // SAFETY: a text with an end.
    let library = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if library.is_null() {
        return Err(format!("{} cannot be loaded: {}", file.display(), std::io::Error::last_os_error()));
    }
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a text with an end.
        unsafe { GetProcAddress(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("{LIBRARY} has no {}", name.to_string_lossy()))
    };
    // SAFETY: the exports by their headers.
    unsafe {
        let version: unsafe extern "C" fn(*mut [u16; 4]) -> i32 = std::mem::transmute(export(c"xessGetVersion")?);
        let mut number = [0u16; 4];
        version(&mut number);
        let library = Library {
            create: std::mem::transmute::<usize, unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32>(export(c"xessD3D12CreateContext")?),
            build: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, *mut c_void, bool, u32) -> i32>(export(c"xessD3D12BuildPipelines")?),
            begin: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, *const Begin) -> i32>(export(c"xessD3D12Init")?),
            execute: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, *mut c_void, *const Picture) -> i32>(export(c"xessD3D12Execute")?),
            destroy: std::mem::transmute::<usize, unsafe extern "C" fn(Handle) -> i32>(export(c"xessDestroyContext")?),
            vectors_scale: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, f32, f32) -> i32>(export(c"xessSetVelocityScale")?),
            exposure_scale: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, f32) -> i32>(export(c"xessSetExposureMultiplier")?),
            log: std::mem::transmute::<usize, unsafe extern "C" fn(Handle, i32, Option<Log>) -> i32>(export(c"xessSetLoggingCallback")?),
        };
        Ok((library, format!("{}.{}.{}", number[0], number[1], number[2])))
    }
}

/// The first of these folders, or its `xess`, that has the library.
fn first(folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().flat_map(|f| [f.join(LIBRARY), f.join("xess").join(LIBRARY)]).find(|file| file.is_file()).and_then(|file| std::path::absolute(file).ok())
}

fn folders() -> Vec<PathBuf> {
    let of = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from));
    let above = program.as_deref().and_then(Path::parent).map(PathBuf::from);
    let beside = [program, above].into_iter().flatten().flat_map(|p| [p.join("fsr"), p]);
    [of("LEVIAK_XESS_PATH"), of("LEVIAK_FSR_PATH")].into_iter().flatten().chain(beside).collect()
}

/// Gets XeSS ready if there is a folder with it and the card takes it.
pub(super) fn install(device: &ID3D12Device) {
    let Some(file) = first(&folders()) else {
        tracing::info!("XeSS: not to be had: there is no {LIBRARY} beside AMD's files");
        return;
    };
    let ready = load(&file).and_then(|(library, version)| {
        // (An unsupported card or driver is refused here.)
        let mut probe = std::ptr::null_mut();
        // SAFETY: our device, and a place for the answer; what was made is destroyed.
        let said = unsafe { (library.create)(device.as_raw(), &mut probe) };
        if said < 0 || probe.is_null() {
            return Err(format!("{version} takes no context on this card ({})", name(said)));
        }
        // SAFETY: made just now.
        unsafe { (library.destroy)(probe) };
        let _ = XESS.set(library);
        Ok(version)
    });
    match ready {
        Ok(version) => tracing::info!("XeSS: ready ({version}, {})", file.display()),
        Err(why) => tracing::warn!("XeSS: not to be had: {why}"),
    }
}

/// What the library has to say.
unsafe extern "C" fn message(text: *const c_char, level: i32) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    // SAFETY: a text with an end, there for the call.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    tracing::warn!("XeSS: the library says ({}): {}", if level >= 3 { "an error" } else { "a warning" }, text.trim_end());
}

/// The library's number for how much larger the picture gets: the one whose range of sizes has it.
fn quality(times: f32) -> i32 {
    match times {
        t if t <= 1.01 => 106,
        t if t <= 1.51 => 104,
        t if t <= 1.71 => 103,
        t if t <= 2.01 => 102,
        t if t <= 2.31 => 101,
        _ => 100,
    }
}

/// The library's marks for the engine's (`FFX_UPSCALE_ENABLE_*`).
fn marks(engine: u32, exposure: bool) -> u32 {
    let of = |bit: u32, there: u32, else_: u32| if engine & bit != 0 { there } else { else_ };
    let light = if exposure && engine & 1 << 5 == 0 { EXPOSURE_TEXTURE } else { AUTO_EXPOSURE };
    of(1 << 0, 0, LDR) | of(1 << 1, VECTORS_AT_OUTPUT, 0) | of(1 << 2, VECTORS_JITTERED, 0) | of(1 << 3, DEPTH_INVERTED, 0) | light
}

/// What a picture is made from.
pub(super) struct Inputs<'a> {
    pub(super) color: &'a ID3D12Resource,
    pub(super) depth: &'a ID3D12Resource,
    pub(super) vectors: &'a ID3D12Resource,
    pub(super) exposure: Option<&'a ID3D12Resource>,
    pub(super) output: &'a ID3D12Resource,
    pub(super) jitter: [f32; 2],
    pub(super) vectors_scale: [f32; 2],
    pub(super) render: [u32; 2],
    pub(super) size: [u32; 2],
    pub(super) pre_exposure: f32,
    pub(super) reset: bool,
}

/// A context of the library's.
pub(super) struct Context {
    library: &'static Library,
    made: usize,
    engine: u32,
    most: [u32; 2],
    output: [u32; 2],
    /// Its marks, once it has begun.
    begun: Option<u32>,
    /// Nothing was made with it yet.
    fresh: bool,
}

impl Drop for Context {
    /// (Only when the card is through with all it recorded.)
    fn drop(&mut self) {
        // SAFETY: made by the library, and nobody uses it any more.
        unsafe { (self.library.destroy)(self.made as Handle) };
    }
}

impl Context {
    /// For pictures of at most `most` to `output`; `engine`: its marks for them.
    pub(super) fn new(device: &ID3D12Device, engine: u32, most: [u32; 2], output: [u32; 2]) -> Result<Context, String> {
        let library = XESS.get().ok_or("it is not there")?;
        let mut made = std::ptr::null_mut();
        // SAFETY: our device, and a place for the answer.
        let said = unsafe { (library.create)(device.as_raw(), &mut made) };
        if said < 0 || made.is_null() {
            return Err(format!("{most:?} to {output:?} is refused ({})", name(said)));
        }
        let context = Context { library, made: made as usize, engine, most, output, begun: None, fresh: true };
        // SAFETY: made just now; the callback is there for as long as the program. The pipelines are made here, before a picture waits for them.
        let built = unsafe {
            (library.log)(made, 2, Some(message));
            (library.build)(made, std::ptr::null_mut(), true, marks(engine, true))
        };
        tracing::info!("XeSS: made for at most {most:?} to {output:?}, marks {engine:#x}, quality {}; its pipelines: {}", quality(times(most, output)), name(built));
        Ok(context)
    }

    /// Records a picture. What it reads is at [`super::passes::Is::Read`] and where it goes at [`super::passes::Is::Written`]; they are left so.
    ///
    /// # Safety
    /// `list` is open and ours, and what is named stays until the card is through with it.
    pub(super) unsafe fn record(&mut self, list: &ID3D12GraphicsCommandList7, of: &Inputs) -> Result<(), String> {
        if of.size != self.output || of.render[0] > self.most[0] || of.render[1] > self.most[1] {
            return Err(format!("XeSS: {:?} to {:?} is not what it was made for", of.render, of.size));
        }
        let handle = self.made as Handle;
        let well = |what: &str, said: i32| if said < 0 { Err(format!("XeSS: {what} is refused ({})", name(said))) } else { Ok(()) };
        let flags = match self.begun {
            Some(flags) => flags,
            None => {
                let flags = marks(self.engine, of.exposure.is_some());
                let none = std::ptr::null_mut();
                let begin = Begin {
                    output: self.output,
                    quality: quality(times(self.most, self.output)),
                    flags,
                    nodes: [1, 1],
                    buffers: none,
                    buffers_at: 0,
                    textures: none,
                    textures_at: 0,
                    pipelines: none,
                };
                // SAFETY: a context of the library's, a description there for the call.
                well("its beginning", unsafe { (self.library.begin)(handle, &begin) })?;
                self.begun = Some(flags);
                flags
            }
        };
        let exposure = match (flags & EXPOSURE_TEXTURE != 0, of.exposure) {
            (false, _) => std::ptr::null_mut(),
            (true, Some(texture)) => texture.as_raw(),
            (true, None) => return Err("XeSS: a picture without the exposure it began with".into()),
        };
        let or_one = |v: f32| if v == 0.0 { 1.0 } else { v };
        let picture = Picture {
            color: of.color.as_raw(),
            vectors: of.vectors.as_raw(),
            depth: of.depth.as_raw(),
            exposure,
            mask: std::ptr::null_mut(),
            output: of.output.as_raw(),
            jitter: of.jitter,
            exposure_scale: 1.0,
            reset: u32::from(of.reset || self.fresh),
            render: of.render,
            corners: [[0; 2]; 6],
            heap: std::ptr::null_mut(),
            heap_at: 0,
        };
        // SAFETY: a context that has begun, by contract an open list and textures that stay.
        let said = unsafe {
            (self.library.vectors_scale)(handle, or_one(of.vectors_scale[0]), or_one(of.vectors_scale[1]));
            (self.library.exposure_scale)(handle, if of.pre_exposure.is_finite() && of.pre_exposure > 0.0 { 1.0 / of.pre_exposure } else { 1.0 });
            (self.library.execute)(handle, list.as_raw(), &picture)
        };
        well("a picture", said)?;
        self.fresh = false;
        Ok(())
    }
}

/// How much larger the picture gets.
fn times(most: [u32; 2], output: [u32; 2]) -> f32 {
    let of = |i: usize| output[i] as f32 / most[i].max(1) as f32;
    of(0).max(of(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_s_words_become_the_library_s() {
        // (0x29, as the engine says it: bright colours, inverted depth, its own exposure.)
        assert_eq!(marks(0x29, true), DEPTH_INVERTED | AUTO_EXPOSURE);
        assert_eq!(marks(0x09, true), DEPTH_INVERTED | EXPOSURE_TEXTURE);
        assert_eq!(marks(0x08, false), LDR | DEPTH_INVERTED | AUTO_EXPOSURE);
        assert_eq!([1.0, 1.3, 1.5, 1.0 / 0.58, 2.0, 3.0].map(quality), [106, 104, 104, 102, 102, 100]);
        assert_eq!(times([1968, 1112], [2560, 1440]), 2560.0 / 1968.0);
    }

    #[test]
    fn the_first_folder_with_the_library_is_it() {
        let at = std::env::temp_dir().join(format!("leviak-xess-{}", std::process::id()));
        let [one, two] = ["one", "two"].map(|n| at.join(n));
        std::fs::create_dir_all(two.join("xess")).unwrap();
        std::fs::create_dir_all(&one).unwrap();
        assert_eq!(first(&[one.clone(), two.clone()]), None);
        std::fs::write(two.join("xess").join(LIBRARY), "").unwrap();
        assert_eq!(first(&[one, two.clone()]), Some(two.join("xess").join(LIBRARY)));
        std::fs::remove_dir_all(at).unwrap();
    }
}
