//! `SPA_PARAM_EnumFormat` = 3: a fixed `SPA_PARAM_Format` pod stalls the stream in PAUSED.

use std::cell::UnsafeCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use leviak_probe::Mutex;

use super::{
    AudioSpec, SCRATCH_FRAMES, STREAMING_TIMEOUT, SharedState, mix_sinks, note_state, tick_quantum, try_lock_rt,
    wait_streaming,
};

const PW_DIRECTION_OUTPUT: c_int = 1;
const PW_ID_ANY: u32 = 0xffff_ffff;
const PW_STREAM_FLAGS: c_uint = (1 << 0) | (1 << 2) | (1 << 4);
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_OBJECT_FORMAT: u32 = 0x40003;
const SPA_PARAM_ENUM_FORMAT: u32 = 3;

type PwInit = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
type PwThreadLoopNew = unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void;
type PtrToPtr = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type PtrToInt = unsafe extern "C" fn(*mut c_void) -> c_int;
type PtrToVoid = unsafe extern "C" fn(*mut c_void);
type PropsNewString = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type GetVersion = unsafe extern "C" fn() -> *const c_char;
type StreamNewSimple = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *mut c_void,
    *const StreamEvents,
    *mut c_void,
) -> *mut c_void;
type StreamConnect =
    unsafe extern "C" fn(*mut c_void, c_int, u32, c_uint, *mut *const c_void, u32) -> c_int;
type StreamDequeue = unsafe extern "C" fn(*mut c_void) -> *mut PwBuffer;
type StreamQueue = unsafe extern "C" fn(*mut c_void, *mut PwBuffer) -> c_int;
type StreamSetActive = unsafe extern "C" fn(*mut c_void, bool) -> c_int;

#[repr(C)]
struct StreamEvents {
    version: u32,
    destroy: *const c_void,
    state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: *const c_void,
    io_changed: *const c_void,
    param_changed: *const c_void,
    add_buffer: *const c_void,
    remove_buffer: *const c_void,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    drained: *const c_void,
    command: *const c_void,
    trigger_done: *const c_void,
}

struct EventsTable(StreamEvents);
// SAFETY: the table holds only function pointers and null pointers, never mutated.
unsafe impl Sync for EventsTable {}

static EVENTS: EventsTable = EventsTable(StreamEvents {
    version: 2,
    destroy: std::ptr::null(),
    state_changed: Some(on_state),
    control_info: std::ptr::null(),
    io_changed: std::ptr::null(),
    param_changed: std::ptr::null(),
    add_buffer: std::ptr::null(),
    remove_buffer: std::ptr::null(),
    process: Some(on_process),
    drained: std::ptr::null(),
    command: std::ptr::null(),
    trigger_done: std::ptr::null(),
});

/// `struct pw_buffer` (stream.h); `requested` exists from PipeWire 0.3.49 and is read only on newer libraries.
#[repr(C)]
struct PwBuffer {
    buffer: *mut SpaBuffer,
    user_data: *mut c_void,
    size: u64,
    requested: u64,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut c_void,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaData {
    type_: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[derive(Clone, Copy)]
struct Funcs {
    dequeue: StreamDequeue,
    queue: StreamQueue,
}

static FUNCS: OnceLock<Funcs> = OnceLock::new();

/// Realtime state the process callback mutates. Owned by `CallbackData`, freed after the stream is destroyed.
struct RtState {
    sinks: Arc<Mutex<Vec<Arc<SharedState>>>>,
    stream: *mut c_void,
    channels: usize,
    quantum: usize,
    use_requested: bool,
    scratch: Vec<f32>,
    mix: Vec<f32>,
    callbacks: u64,
    latency_asked: bool,
}

/// Callback userdata shared across PipeWire's thread-loop (`on_state`) and realtime (`on_process`)
/// threads. Keeping `generation` immutable outside `UnsafeCell<RtState>` ensures `on_process`
/// creates `&mut RtState` without aliasing `on_state`'s shared read of `generation`.
struct CallbackData {
    generation: u64,
    failed: Arc<AtomicBool>,
    rt: UnsafeCell<RtState>,
}

pub(super) struct Stream {
    loop_: *mut c_void,
    stream: *mut c_void,
    state: *mut CallbackData,
    disconnect: PtrToInt,
    destroy_stream: PtrToVoid,
    stop_loop: PtrToVoid,
    destroy_loop: PtrToVoid,
    lock: PtrToVoid,
    unlock: PtrToVoid,
}

// SAFETY: `Stream` is only mutated on its `Drop`, and PipeWire's own calls are serialised by the
// thread loop lock taken there.
unsafe impl Send for Stream {}
// SAFETY: `Stream` offers no shared `&self` mutation; only `Drop` cleans up.
unsafe impl Sync for Stream {}

unsafe extern "C" fn on_state(data: *mut c_void, old: c_int, state: c_int, error: *const c_char) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` is the `CallbackData` boxed in `open_stream`, alive until `destroy_stream`
    // + `stop_loop`. `generation` and `failed` are immutable and outside `rt`'s `UnsafeCell`.
    let cb = unsafe { &*(data as *const CallbackData) };
    let Some(failed) = note_state(cb.generation, &cb.failed, state) else {
        return;
    };
    let msg = if error.is_null() {
        String::new()
    } else {
        // SAFETY: PipeWire passes a NUL-terminated string or null.
        unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned()
    };
    tracing::debug!(old, state, error = %msg, "audio pw-native: stream state");
    if failed {
        tracing::warn!(state, error = %msg, "audio pw-native: lost stream; the worker backend takes over");
    }
}

unsafe extern "C" fn on_process(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` is the `CallbackData` boxed in `open_stream`, alive until the stream is
    // destroyed. PipeWire serialises `on_process`, so `&mut RtState` covers only `rt`.
    let cb = unsafe { &*(data as *const CallbackData) };
    if cb.failed.load(Ordering::Acquire) {
        return;
    }
    let st = unsafe { &mut *cb.rt.get() };
    if !st.latency_asked {
        st.latency_asked = true;
        leviak_linux::thread::prefer_latency();
    }
    let Some(f) = FUNCS.get().copied() else {
        return;
    };
    // SAFETY: the stream pointer is valid while the stream exists.
    let buf = unsafe { (f.dequeue)(st.stream) };
    if buf.is_null() {
        return;
    }
    // SAFETY: PipeWire hands a valid buffer between dequeue and queue.
    let filled = unsafe { fill(st, buf) };
    // SAFETY: the buffer is still ours; queue it back to PipeWire.
    if unsafe { (f.queue)(st.stream, buf) } >= 0 && filled {
        tick_quantum();
    }
}

/// # Safety
/// `sb` must be a valid spa buffer for the current callback.
unsafe fn empty_chunks(sb: *mut SpaBuffer) {
    // SAFETY: caller contract; `datas` holds `n_datas` entries.
    let (n, datas) = unsafe { ((*sb).n_datas as usize, (*sb).datas) };
    if datas.is_null() {
        return;
    }
    for i in 0..n {
        // SAFETY: `i < n_datas`, so the entry exists.
        let d = unsafe { &*datas.add(i) };
        if !d.chunk.is_null() {
            // SAFETY: the chunk belongs to the buffer for this callback.
            unsafe { (*d.chunk).size = 0 };
        }
    }
}

/// Fills one dequeued buffer by mixing all active sinks. Never blocks and never calls out:
/// contended locks give silence for this quantum.
/// # Safety
/// `buf` must be a buffer dequeued from `st.stream` and not yet queued.
unsafe fn fill(st: &mut RtState, buf: *mut PwBuffer) -> bool {
    // SAFETY: caller contract; the spa buffer is valid for the quantum.
    let sb = unsafe { (*buf).buffer };
    if sb.is_null() {
        return false;
    }
    // SAFETY: caller contract; `n_datas` and `datas` describe the buffer.
    let n_datas = unsafe { (*sb).n_datas } as usize;
    if n_datas != st.channels || unsafe { (*sb).datas.is_null() } {
        // SAFETY: as above.
        unsafe { empty_chunks(sb) };
        return false;
    }
    let ch = st.channels;
    // SAFETY: `n_datas == ch` entries were checked above.
    let datas = unsafe { std::slice::from_raw_parts_mut((*sb).datas, ch) };

    // SAFETY: `requested` is only read when the library is new enough to define it.
    let want = if st.use_requested && unsafe { (*buf).requested } > 0 {
        unsafe { (*buf).requested as usize }
    } else {
        st.quantum
    };
    let max_frames = datas
        .iter()
        .map(|d| d.maxsize as usize / 4)
        .min()
        .unwrap_or(0);
    let frames = max_frames.min(want).min(SCRATCH_FRAMES);
    if frames == 0 || datas.iter().any(|d| d.data.is_null() || d.chunk.is_null()) {
        unsafe { empty_chunks(sb) };
        return false;
    }
    let samples = frames * ch;
    st.callbacks += 1;

    if let Some(sinks) = try_lock_rt(&st.sinks) {
        mix_sinks(&sinks, frames, ch, &mut st.scratch, &mut st.mix);
    } else {
        st.mix[..samples].fill(0.0);
    }

    for (c, d) in datas.iter_mut().enumerate() {
        let out = unsafe { std::slice::from_raw_parts_mut(d.data as *mut f32, frames) };
        for (i, sample) in out.iter_mut().enumerate() {
            *sample = st.mix[i * ch + c];
        }
        let chunk = unsafe { &mut *d.chunk };
        chunk.offset = 0;
        chunk.stride = 4;
        chunk.size = (frames * 4) as u32;
    }
    true
}

/// Built as little-endian words: pod header, object header, then five properties of 6 words each,
/// and for more than two channels the speaker of each (`SPA_FORMAT_AUDIO_position`, an array of
/// ids), in the Windows order the title mixes in ([`super::super::speakers::spa_positions`]).
fn format_pod(rate: u32, channel_mask: u32) -> Vec<u32> {
    let mut body: Vec<u32> = vec![
        SPA_TYPE_OBJECT_FORMAT,
        SPA_PARAM_ENUM_FORMAT,
        1, 0, 4, 3, 1, 0,
        2, 0, 4, 3, 1, 0,
        0x10001, 0, 4, 3, 0x206, 0,
        0x10003, 0, 4, 4, rate, 0,
        0x10004, 0, 4, 4, channel_mask.count_ones(), 0,
    ];
    if let Some(positions) = super::super::speakers::spa_positions(channel_mask) {
        // Key, flags, then an Array pod (type 13) of Id children (size 4, type 3), padded to 8 bytes.
        body.extend([0x10005, 0, (8 + 4 * positions.len()) as u32, 13, 4, 3]);
        body.extend(&positions);
        if positions.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut pod = vec![(body.len() * 4) as u32, SPA_TYPE_OBJECT];
    pod.extend(body);
    pod
}

fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split('.').map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .ok()
    });
    Some((parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?))
}

fn version_has_requested(v: (u32, u32, u32)) -> bool {
    v >= (0, 3, 49)
}

fn dl_sym<F: Copy>(lib: *mut c_void, name: &str) -> Option<F> {
    let cname = CString::new(name).ok()?;
    // SAFETY: live dlopen handle and NUL-terminated name; caller names the exact C type.
    let ptr = unsafe { libc::dlsym(lib, cname.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: the pointer is a function of type F per the PipeWire ABI listed above.
    Some(unsafe { std::mem::transmute_copy(&ptr) })
}

fn sym<F: Copy>(lib: *mut c_void, name: &str) -> Result<F, String> {
    dl_sym(lib, name).ok_or_else(|| format!("symbol {name} missing from libpipewire"))
}

/// Opens the stream of `generation` and waits until it plays; `failed` is set if it stops later.
pub(super) fn open(
    spec: AudioSpec,
    sinks: Arc<Mutex<Vec<Arc<SharedState>>>>,
    generation: u64,
    failed: Arc<AtomicBool>,
) -> Result<Stream, String> {
    static LIB: OnceLock<usize> = OnceLock::new();
    let lib = *LIB.get_or_init(|| unsafe {
        libc::dlopen(c"libpipewire-0.3.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) as usize
    }) as *mut c_void;
    if lib.is_null() {
        return Err("libpipewire-0.3.so.0 not found".into());
    }
    let init: PwInit = sym(lib, "pw_init")?;
    let loop_new: PwThreadLoopNew = sym(lib, "pw_thread_loop_new")?;
    let loop_get: PtrToPtr = sym(lib, "pw_thread_loop_get_loop")?;
    let loop_start: PtrToInt = sym(lib, "pw_thread_loop_start")?;
    let loop_stop: PtrToVoid = sym(lib, "pw_thread_loop_stop")?;
    let loop_destroy: PtrToVoid = sym(lib, "pw_thread_loop_destroy")?;
    let lock_loop: PtrToVoid = sym(lib, "pw_thread_loop_lock")?;
    let unlock_loop: PtrToVoid = sym(lib, "pw_thread_loop_unlock")?;
    let props_new: PropsNewString = sym(lib, "pw_properties_new_string")?;
    let stream_new: StreamNewSimple = sym(lib, "pw_stream_new_simple")?;
    let connect: StreamConnect = sym(lib, "pw_stream_connect")?;
    let disconnect: PtrToInt = sym(lib, "pw_stream_disconnect")?;
    let destroy_stream: PtrToVoid = sym(lib, "pw_stream_destroy")?;
    let dequeue: StreamDequeue = sym(lib, "pw_stream_dequeue_buffer")?;
    let queue: StreamQueue = sym(lib, "pw_stream_queue_buffer")?;
    let set_active: StreamSetActive = sym(lib, "pw_stream_set_active")?;
    let use_requested = dl_sym::<GetVersion>(lib, "pw_get_library_version")
        .and_then(|version| {
            // SAFETY: the library returns a static NUL-terminated version string.
            let text = unsafe { CStr::from_ptr(version()) }.to_str().ok()?;
            parse_version(text)
        })
        .is_some_and(version_has_requested);
    FUNCS.get_or_init(|| Funcs { dequeue, queue });

    static INIT: std::sync::Once = std::sync::Once::new();
    // SAFETY: pw_init accepts null argc/argv.
    INIT.call_once(|| unsafe { init(std::ptr::null_mut(), std::ptr::null_mut()) });

    let channels = spec.channels as usize;
    let cycle_frames = spec.period_frames.next_power_of_two();
    let loop_name = CString::new("leviak-audio").map_err(|e| e.to_string())?;
    let props_str = CString::new(format!(
        "media.type=Audio media.category=Playback media.role=Game node.name=leviak-audio node.latency={}/{}",
        cycle_frames, spec.sample_rate
    ))
    .map_err(|e| e.to_string())?;
    let stream_name = CString::new("leviak audio").map_err(|e| e.to_string())?;

    // SAFETY: valid NUL-terminated name and null props.
    let thread_loop = unsafe { loop_new(loop_name.as_ptr(), std::ptr::null()) };
    if thread_loop.is_null() {
        return Err("pw_thread_loop_new returned null".into());
    }
    let state = Box::into_raw(Box::new(CallbackData {
        generation,
        failed,
        rt: UnsafeCell::new(RtState {
            sinks,
            stream: std::ptr::null_mut(),
            channels,
            quantum: cycle_frames as usize,
            use_requested,
            scratch: vec![0.0; SCRATCH_FRAMES * channels],
            mix: vec![0.0; SCRATCH_FRAMES * channels],
            callbacks: 0,
            latency_asked: false,
        }),
    }));

    // SAFETY: the thread loop was created above and is not running yet; on any failure below what
    // was made is destroyed and the state reclaimed.
    let ready = unsafe {
        let inner = loop_get(thread_loop);
        let props = props_new(props_str.as_ptr());
        let stream = stream_new(inner, stream_name.as_ptr(), props, &EVENTS.0, state.cast());
        (*(*state).rt.get()).stream = stream;
        if stream.is_null() {
            Err("pw_stream_new_simple returned null".to_string())
        } else {
            let pod = format_pod(spec.sample_rate, spec.channel_mask);
            let mut params: [*const c_void; 1] = [pod.as_ptr().cast()];
            let rc = connect(stream, PW_DIRECTION_OUTPUT, PW_ID_ANY, PW_STREAM_FLAGS, params.as_mut_ptr(), 1);
            if rc < 0 {
                destroy_stream(stream);
                Err(format!("pw_stream_connect returned {rc}"))
            } else {
                set_active(stream, true);
                let started = loop_start(thread_loop);
                if started < 0 {
                    disconnect(stream);
                    destroy_stream(stream);
                    Err(format!("pw_thread_loop_start returned {started}"))
                } else {
                    Ok(stream)
                }
            }
        }
    };
    let stream = match ready {
        Ok(stream) => stream,
        Err(reason) => {
            // SAFETY: the loop is not running and nothing references the state any more.
            unsafe {
                loop_destroy(thread_loop);
                drop(Box::from_raw(state));
            }
            return Err(reason);
        }
    };

    let playing = Stream {
        loop_: thread_loop,
        stream,
        state,
        disconnect,
        destroy_stream,
        stop_loop: loop_stop,
        destroy_loop: loop_destroy,
        lock: lock_loop,
        unlock: unlock_loop,
    };
    if !wait_streaming(generation, STREAMING_TIMEOUT) {
        return Err(format!(
            "stream did not reach STREAMING within {} ms",
            STREAMING_TIMEOUT.as_millis()
        ));
    }
    Ok(playing)
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the loop and stream are live until this drop; PipeWire requires the lock for
        // disconnect/destroy and the stop to run without it.
        unsafe {
            (self.lock)(self.loop_);
            (self.disconnect)(self.stream);
            (self.destroy_stream)(self.stream);
            (self.unlock)(self.loop_);
            (self.stop_loop)(self.loop_);
            (self.destroy_loop)(self.loop_);
            let state = Box::from_raw(self.state);
            let callbacks = state.rt.into_inner().callbacks;
            tracing::info!(callbacks, "audio pw-native: stream closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_pod_declares_planar_f32_with_rate_and_channels() {
        let pod = format_pod(48_000, 0x3);
        // Header size is the object body in bytes: object type and param id, then the properties.
        assert_eq!(pod[0] as usize, (pod.len() - 2) * 4);
        assert_eq!(pod[1], SPA_TYPE_OBJECT);
        assert_eq!(pod[2], SPA_TYPE_OBJECT_FORMAT);
        assert_eq!(pod[3], SPA_PARAM_ENUM_FORMAT);
        // Property key, value type word and value for: F32P format, rate, channels.
        assert_eq!(pod[16], 0x10001);
        assert_eq!(pod[20], 0x206);
        assert_eq!(pod[22], 0x10003);
        assert_eq!(pod[26], 48_000);
        assert_eq!(pod[28], 0x10004);
        assert_eq!(pod[32], 2);
    }

    /// `SPA_FORMAT_AUDIO_position`: an Array pod of Id children naming each channel's speaker in the Windows
    /// order (FL FR FC LFE, then the back pair, then the side pair), with no position for stereo.
    #[test]
    fn format_pod_names_each_surround_channel() {
        // SPA ids: FL 3, FR 4, FC 5, LFE 6, SL 7, SR 8, RL 12, RR 13.
        let cases: [(u32, &[u32]); 3] = [
            (0x3, &[]),
            (0x3f, &[3, 4, 5, 6, 12, 13]),
            (0x63f, &[3, 4, 5, 6, 12, 13, 7, 8]),
        ];
        for (mask, want) in cases {
            let channels = mask.count_ones();
            let pod = format_pod(48_000, mask);
            assert_eq!(pod[0] as usize, (pod.len() - 2) * 4, "{channels} channels: object size");
            let position = &pod[34..];
            if want.is_empty() {
                assert!(position.is_empty(), "{channels} channels: no position");
                continue;
            }
            let n = want.len();
            assert_eq!(&position[..6], [0x10005, 0, 8 + 4 * n as u32, 13, 4, 3], "{channels} channels: array header");
            assert_eq!(&position[6..6 + n], want, "{channels} channels: positions");
            assert_eq!(pod.len() % 2, 0, "{channels} channels: 8-byte aligned");
        }
    }
}
