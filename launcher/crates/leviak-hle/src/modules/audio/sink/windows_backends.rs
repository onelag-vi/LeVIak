//! Playing through the Windows audio engine (WASAPI, shared).

use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use leviak_linux::com::{self, EVERY_CONTEXT, Guid, Object};

use super::{AudioBackend, AudioSpec, SinkBackend, SinkError};

const ENUMERATOR: Guid = Guid(0xbcde_0395, 0xe52f, 0x467c, [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e]);
const IID_ENUMERATOR: Guid = Guid(0xa956_64d2, 0x9614, 0x4f35, [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6]);
const IID_CLIENT: Guid = Guid(0x1cb9_ad4c, 0xdbfa, 0x4c32, [0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x03, 0xb2]);
const IID_RENDER: Guid = Guid(0xf294_acfc, 0x3146, 0x4483, [0xa7, 0xbf, 0xad, 0xdc, 0xa7, 0xc2, 0x60, 0xe2]);
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const FLOAT: Guid = Guid(3, 0, 0x10, [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);

/// How long the engine may go without asking for more before the device counts as gone.
const ASK_LIMIT_MS: u32 = 500;

/// `WAVEFORMATEXTENSIBLE`.
#[repr(C, packed)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    frame_bytes: u16,
    bits: u16,
    extra: u16,
    valid_bits: u16,
    mask: u32,
    sub: Guid,
}

const EXTENSIBLE: u16 = 0xfffe;

impl Format {
    fn of(spec: AudioSpec) -> Self {
        let frame = spec.frame_bytes_f32() as u32;
        Self {
            tag: EXTENSIBLE,
            channels: spec.channels,
            rate: spec.sample_rate,
            bytes_per_second: spec.sample_rate * frame,
            frame_bytes: frame as u16,
            bits: 32,
            extra: 22,
            valid_bits: 32,
            mask: spec.channel_mask,
            sub: FLOAT,
        }
    }
}

type Ask = unsafe extern "system" fn(*mut c_void) -> i32;
type AskNumber = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
type AskPlace = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoTaskMemFree(at: *mut c_void);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "avrt", kind = "raw-dylib")]
unsafe extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> *mut c_void;
    fn AvRevertMmThreadCharacteristics(task: *mut c_void) -> i32;
}

/// The thread runs ahead of every ordinary one, as the system's audio threads do, until this is
/// dropped there.
pub(super) struct Urgent(*mut c_void);

impl Urgent {
    pub(super) fn here() -> Self {
        let name: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
        let mut index = 0;
        // SAFETY: a NUL-terminated name and a valid in-out pointer.
        Self(unsafe { AvSetMmThreadCharacteristicsW(name.as_ptr(), &mut index) })
    }
}

impl Drop for Urgent {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the task this thread joined.
            unsafe { AvRevertMmThreadCharacteristics(self.0) };
        }
    }
}

fn failed(what: &str) -> impl Fn(i32) -> String {
    move |why| format!("{what} failed ({why:#x})")
}

fn ok(result: i32, what: &str) -> Result<(), String> {
    if result < 0 { Err(failed(what)(result)) } else { Ok(()) }
}

fn enumerator() -> Result<Object, String> {
    com::create(&ENUMERATOR, &IID_ENUMERATOR).map_err(failed("the list of audio devices"))
}

/// The output the user chose for the system, and its id.
fn default_device(enumerator: &Object) -> Result<(Object, Vec<u16>), String> {
    type GetDefault = unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32;
    const RENDER: i32 = 0;
    const CONSOLE: i32 = 0;
    let (mut device, mut id) = (null_mut(), null_mut());
    // SAFETY: IMMDeviceEnumerator::GetDefaultAudioEndpoint and IMMDevice::GetId, with valid
    // out-pointers; the id is a NUL-terminated string to free.
    unsafe {
        let result = enumerator.method::<GetDefault>(4)(enumerator.this(), RENDER, CONSOLE, &mut device);
        let device = Object::given(result, device).map_err(failed("the default audio output"))?;
        ok(device.method::<AskPlace>(5)(device.this(), &mut id), "the output's id")?;
        let start = id.cast::<u16>();
        let len = (0..).take_while(|&i| *start.add(i) != 0).count();
        let text = std::slice::from_raw_parts(start, len).to_vec();
        CoTaskMemFree(id);
        Ok((device, text))
    }
}

fn client_of(device: &Object) -> Result<Object, String> {
    type Activate =
        unsafe extern "system" fn(*mut c_void, *const Guid, u32, *const c_void, *mut *mut c_void) -> i32;
    let mut client = null_mut();
    // SAFETY: IMMDevice::Activate, an interface's id, no parameters and a valid out-pointer.
    unsafe {
        let result =
            device.method::<Activate>(3)(device.this(), &IID_CLIENT, EVERY_CONTEXT, std::ptr::null(), &mut client);
        Object::given(result, client).map_err(failed("the output's audio client"))
    }
}

/// The name Windows shows for the device.
fn name_of(device: &Object) -> Option<String> {
    #[repr(C)]
    struct Key(Guid, u32);
    /// `PROPVARIANT`, of which only a string is read.
    #[repr(C)]
    struct Value {
        kind: u16,
        reserved: [u16; 3],
        text: *mut u16,
        rest: usize,
    }
    type Open = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type Get = unsafe extern "system" fn(*mut c_void, *const Key, *mut Value) -> i32;
    const READ: u32 = 0;
    const WIDE_STRING: u16 = 31;
    const FRIENDLY_NAME: Key =
        Key(Guid(0xa45c_254e, 0xdf1c, 0x4efd, [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0]), 14);
    let mut store = null_mut();
    let mut value = Value { kind: 0, reserved: [0; 3], text: null_mut(), rest: 0 };
    // SAFETY: IMMDevice::OpenPropertyStore and IPropertyStore::GetValue, with valid out-pointers;
    // a string's text is NUL-terminated and ours to free.
    unsafe {
        let result = device.method::<Open>(4)(device.this(), READ, &mut store);
        let store = Object::given(result, store).ok()?;
        if store.method::<Get>(5)(store.this(), &FRIENDLY_NAME, &mut value) < 0 || value.kind != WIDE_STRING {
            return None;
        }
        let len = (0..).take_while(|&i| *value.text.add(i) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(value.text, len));
        CoTaskMemFree(value.text.cast());
        Some(name)
    }
}

/// The default output's speakers (the Windows mask) and name.
pub(in crate::modules::audio) fn default_output() -> Result<(u32, String), String> {
    let (device, _) = default_device(&enumerator()?)?;
    let client = client_of(&device)?;
    let mut format = null_mut();
    // SAFETY: IAudioClient::GetMixFormat, a valid out-pointer; a format with this tag is at least a
    // `Format`, any other holds its first five fields; ours to free.
    let mask = unsafe {
        ok(client.method::<AskPlace>(8)(client.this(), &mut format), "the output's format")?;
        let at = format.cast::<Format>();
        let mask = if (*at).tag == EXTENSIBLE { (*at).mask } else { super::super::speakers::STEREO };
        CoTaskMemFree(format);
        mask
    };
    Ok((mask, name_of(&device).unwrap_or_else(|| "with no name".into())))
}

/// A stream on the default output of when it was opened.
pub(super) struct Output {
    client: Object,
    render: Object,
    enumerator: Object,
    device: Vec<u16>,
    event: *mut c_void,
    channels: usize,
    buffer: u32,
    started: bool,
}

// SAFETY: the event is a handle of the process's, used by whoever has the `Output`.
unsafe impl Send for Output {}

impl Output {
    pub(super) fn open(spec: AudioSpec) -> Result<Self, String> {
        type Initialize =
            unsafe extern "system" fn(*mut c_void, i32, u32, i64, i64, *const Format, *const Guid) -> i32;
        type SetEvent = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
        type GetService = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
        const SHARED: i32 = 0;
        const EVENT: u32 = 0x4_0000;
        /// The engine's own conversion, so any rate and speakers play on any device.
        const CONVERT: u32 = 0x8000_0000 | 0x0800_0000;
        let enumerator = enumerator()?;
        let (device, id) = default_device(&enumerator)?;
        let client = client_of(&device)?;
        let (mut buffer, mut render) = (0, null_mut());
        // SAFETY: IAudioClient's calls in their documented order, with a format that outlives its
        // call and valid out-pointers. The event is closed with the `Output`, after the client.
        unsafe {
            let format = Format::of(spec);
            ok(
                client.method::<Initialize>(3)(
                    client.this(),
                    SHARED,
                    EVENT | CONVERT,
                    0,
                    0,
                    &format,
                    std::ptr::null(),
                ),
                "opening the output",
            )?;
            ok(client.method::<AskNumber>(4)(client.this(), &mut buffer), "the output's buffer size")?;
            let result = client.method::<GetService>(14)(client.this(), &IID_RENDER, &mut render);
            let render = Object::given(result, render).map_err(failed("the output's buffer"))?;
            let event = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
            if event.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let channels = usize::from(spec.channels);
            let output = Self { client, render, enumerator, device: id, event, channels, buffer, started: false };
            let client = &output.client;
            ok(client.method::<SetEvent>(13)(client.this(), event), "the output's event")?;
            Ok(output)
        }
    }

    /// Whether the user has chosen another output since. No answer is no change.
    pub(super) fn is_default(&self) -> bool {
        default_device(&self.enumerator).map_or(true, |(_, id)| id == self.device)
    }

    fn room(&self) -> Result<usize, String> {
        let mut queued = 0;
        // SAFETY: IAudioClient::GetCurrentPadding and a valid out-pointer.
        let result = unsafe { self.client.method::<AskNumber>(6)(self.client.this(), &mut queued) };
        ok(result, "asking the output for its queue")?;
        Ok(self.buffer.saturating_sub(queued) as usize)
    }

    /// Waits until the engine takes more, and returns how many frames. Starts the output.
    pub(super) fn wait(&mut self) -> Result<usize, String> {
        if !self.started {
            // SAFETY: IAudioClient::Start, the event being set.
            ok(unsafe { self.client.method::<Ask>(10)(self.client.this()) }, "starting the output")?;
            self.started = true;
        }
        let until = Instant::now() + Duration::from_millis(ASK_LIMIT_MS.into());
        loop {
            let room = self.room()?;
            if room > 0 {
                return Ok(room);
            }
            if Instant::now() >= until {
                return Err("the output asks for nothing more".into());
            }
            // SAFETY: the event lives as long as `self`.
            unsafe { WaitForSingleObject(self.event, ASK_LIMIT_MS) };
        }
    }

    /// Queues whole frames, no more than [`wait`](Self::wait) returned.
    pub(super) fn play(&mut self, samples: &[f32]) -> Result<(), String> {
        type GetBuffer = unsafe extern "system" fn(*mut c_void, u32, *mut *mut f32) -> i32;
        type ReleaseBuffer = unsafe extern "system" fn(*mut c_void, u32, u32) -> i32;
        let frames = (samples.len() / self.channels) as u32;
        let mut at = null_mut();
        // SAFETY: IAudioRenderClient::GetBuffer gives room for `frames` frames, all written before
        // ReleaseBuffer takes it back.
        unsafe {
            ok(self.render.method::<GetBuffer>(3)(self.render.this(), frames, &mut at), "the output's buffer")?;
            at.copy_from_nonoverlapping(samples.as_ptr(), frames as usize * self.channels);
            ok(self.render.method::<ReleaseBuffer>(4)(self.render.this(), frames, 0), "queueing")
        }
    }

    /// Stops, and forgets what is queued.
    fn stop(&mut self) {
        if std::mem::take(&mut self.started) {
            // SAFETY: IAudioClient::Stop, then Reset.
            unsafe {
                self.client.method::<Ask>(11)(self.client.this());
                self.client.method::<Ask>(12)(self.client.this());
            }
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: made in `open`; a stopped client sets it no more.
        unsafe { CloseHandle(self.event) };
    }
}

/// One sink's own stream, for a format the shared one ([`super::pw_native`]) does not have.
pub(super) struct WasapiBackend(Output);

impl WasapiBackend {
    pub(super) fn open(spec: AudioSpec) -> Result<Self, SinkError> {
        Output::open(spec).map(Self).map_err(SinkError::OpenFailed)
    }
}

impl AudioBackend for WasapiBackend {
    fn kind(&self) -> SinkBackend {
        SinkBackend::Wasapi
    }

    fn write_period(&mut self, samples: &[f32], frames: usize) -> Result<(), String> {
        let mut left = &samples[..frames * self.0.channels];
        while !left.is_empty() {
            let room = self.0.wait()? * self.0.channels;
            let (now, later) = left.split_at(room.min(left.len()));
            self.0.play(now)?;
            left = later;
        }
        Ok(())
    }

    fn flush(&mut self) {
        self.0.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_is_windows_own() {
        assert_eq!(size_of::<Format>(), 40);
        let format = Format::of(AudioSpec { channels: 6, channel_mask: 0x3f, ..AudioSpec::default() });
        assert_eq!(({ format.frame_bytes }, { format.bytes_per_second }, { format.mask }), (24, 1_152_000, 0x3f));
    }

    /// Plays silence. A machine with no output says so, and that is all there is to see there.
    #[test]
    fn an_output_takes_sound_at_its_own_pace_and_again_after_a_stop() {
        let Ok((mask, _)) = default_output() else {
            return;
        };
        assert_ne!(mask, 0);
        // Neither the rate nor the speakers of a usual device.
        let spec = AudioSpec { sample_rate: 22_050, channels: 1, channel_mask: 4, ..AudioSpec::default() };
        let mut backend = WasapiBackend::open(spec).unwrap();
        assert!(backend.0.is_default());
        for _ in 0..2 {
            let began = Instant::now();
            backend.write_period(&vec![0.0; 22_050 / 4], 22_050 / 4).unwrap();
            let took = began.elapsed();
            assert!((100..2000).contains(&took.as_millis()), "{took:?} for 250 ms");
            backend.flush();
        }
    }
}
