//! Where the player is, as the engine tells it while the title runs, and what the Map page asks of the engine. Both programs open one
//! named block of memory; its layout is written down in the engine's `native/crates/leviak-pc/src/map_link.rs`, whose other half this is.

use std::sync::atomic::{AtomicU32, Ordering, fence};

const SIZE: usize = 0x100;
const MAGIC: u32 = 0x504D_564C;
const VERSION: u32 = 1;
const NONE: u32 = u32::MAX;

const SEQ_AT: usize = 0x08;
const PID_AT: usize = 0x0C;
const COUNT_AT: usize = 0x34;
const ANSWERED_AT: usize = 0x40;
const ANSWER_AT: usize = 0x44;
const ASKED_AT: usize = 0x80;
const KIND_AT: usize = 0x84;
const WHERE_AT: usize = 0x88;

const IN_VEHICLE: u32 = 1;
const PAUSED: u32 = 2;
const MARKED: u32 = 4;

/// The block's name, which the engine is given in `LEVIAK_MAP_LINK`. It is this user's session's alone.
pub fn name() -> String {
    format!("Local\\{}-map", leviak_gui::brand::NAME)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Told {
    /// Metres to the east and to the north of the world's middle.
    pub at: [f32; 2],
    /// Degrees from north, clockwise.
    pub heading: f32,
    /// Minutes since the title's midnight.
    pub clock: Option<u16>,
    /// By the title's own number.
    pub weather: u32,
    pub in_vehicle: bool,
    pub paused: bool,
    /// The mark on the title's own map.
    pub mark: Option<[f32; 2]>,
    /// Counts up each time the engine tells.
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Go = 1,
    Mark = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Done,
    /// The player locked what changes the play, in the engine's own menu.
    Refused,
    Cannot,
}

pub struct Link {
    block: os::Block,
}

impl Link {
    /// The block, made where there is none yet.
    pub fn open() -> std::io::Result<Self> {
        Self::named(&name())
    }

    fn named(name: &str) -> std::io::Result<Self> {
        os::Block::open(name, SIZE).map(|block| Self { block })
    }

    fn word(&self, at: usize) -> &AtomicU32 {
        assert!(at.is_multiple_of(4) && at + 4 <= SIZE);
        // SAFETY: inside the block, aligned, and any bits are a u32; the other program writes it as an atomic too.
        unsafe { AtomicU32::from_ptr(self.block.base().add(at).cast()) }
    }

    /// Forgets what an engine before told, for the next one.
    pub fn clear(&self) {
        for at in (0..SIZE).step_by(4) {
            self.word(at).store(0, Ordering::Relaxed);
        }
    }

    /// What the engine told last; none where no engine has, or the one that did is gone.
    pub fn told(&self) -> Option<Told> {
        let read = |at| self.word(at).load(Ordering::Relaxed);
        if self.word(0).load(Ordering::Acquire) != MAGIC || read(4) != VERSION || read(COUNT_AT) == 0 || !os::runs(read(PID_AT)) {
            return None;
        }
        // The engine writes for less than a microsecond.
        (0..64).find_map(|_| {
            let before = self.word(SEQ_AT).load(Ordering::Acquire);
            let words: [u32; 10] = std::array::from_fn(|i| read(0x10 + 4 * i));
            fence(Ordering::Acquire);
            if before & 1 == 1 || read(SEQ_AT) != before {
                std::hint::spin_loop();
                return None;
            }
            let float = |i: usize| f32::from_bits(words[i]);
            let bits = words[6];
            let (at, mark) = ([float(0), float(1)], [float(7), float(8)]);
            let real = |at: &[f32; 2]| at.iter().all(|v| v.is_finite());
            // While a save loads the player stands at the very middle of the world.
            (real(&at) && at != [0.0, 0.0]).then(|| Told {
                at,
                heading: if float(3).is_finite() { float(3) } else { 0.0 },
                clock: (words[4] != NONE).then_some(words[4]).and_then(|minutes| u16::try_from(minutes).ok()),
                weather: words[5],
                in_vehicle: bits & IN_VEHICLE != 0,
                paused: bits & PAUSED != 0,
                mark: Some(mark).filter(|mark| bits & MARKED != 0 && real(mark)),
                count: words[9],
            })
        })
    }

    /// Asks the engine for something and gives the number its answer will have.
    pub fn ask(&self, what: Ask, at: [f32; 2]) -> u32 {
        let number = self.word(ASKED_AT).load(Ordering::Relaxed).wrapping_add(1);
        self.word(KIND_AT).store(what as u32, Ordering::Relaxed);
        self.word(WHERE_AT).store(at[0].to_bits(), Ordering::Relaxed);
        self.word(WHERE_AT + 4).store(at[1].to_bits(), Ordering::Relaxed);
        self.word(ASKED_AT).store(number, Ordering::Release);
        number
    }

    pub fn answer(&self, number: u32) -> Option<Answer> {
        (self.word(ANSWERED_AT).load(Ordering::Acquire) == number).then(|| match self.word(ANSWER_AT).load(Ordering::Relaxed) {
            1 => Answer::Done,
            2 => Answer::Refused,
            _ => Answer::Cannot,
        })
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreateFileMappingW(file: *mut c_void, security: *const c_void, protect: u32, high: u32, low: u32, name: *const u16) -> *mut c_void;
        fn MapViewOfFile(section: *mut c_void, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        fn UnmapViewOfFile(view: *const c_void) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const PAGE_READWRITE: u32 = 4;
    const FILE_MAP_WRITE: u32 = 2;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_TIMEOUT: u32 = 258;

    /// A named block of memory shared with another program. Its name lasts as long as one of its handles does.
    pub struct Block {
        section: *mut c_void,
        view: *mut c_void,
    }

    // SAFETY: the view is the process's, and is reached by atomics alone.
    unsafe impl Send for Block {}

    impl Block {
        pub fn open(name: &str, size: usize) -> std::io::Result<Self> {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a name that ends in NUL, and a section on the page file: the invalid handle asks for one.
            unsafe {
                let section = CreateFileMappingW(std::ptr::without_provenance_mut(usize::MAX), std::ptr::null(), PAGE_READWRITE, 0, size as u32, name.as_ptr());
                if section.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, size);
                if view.is_null() {
                    let why = std::io::Error::last_os_error();
                    CloseHandle(section);
                    return Err(why);
                }
                Ok(Self { section, view })
            }
        }

        pub fn base(&self) -> *mut u8 {
            self.view.cast()
        }
    }

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: our own view and handle, used no more.
            unsafe {
                UnmapViewOfFile(self.view);
                CloseHandle(self.section);
            }
        }
    }

    /// Whether the process `pid` still runs.
    pub fn runs(pid: u32) -> bool {
        // SAFETY: a handle of our own, closed at once.
        unsafe {
            let process = OpenProcess(SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return false;
            }
            let waited = WaitForSingleObject(process, 0);
            CloseHandle(process);
            waited == WAIT_TIMEOUT
        }
    }
}

/// The engine runs on Windows alone.
#[cfg(not(windows))]
mod os {
    pub struct Block;

    impl Block {
        pub fn open(_: &str, _: usize) -> std::io::Result<Self> {
            Err(std::io::ErrorKind::Unsupported.into())
        }

        pub fn base(&self) -> *mut u8 {
            unreachable!("no block is ever opened")
        }
    }

    pub fn runs(_: u32) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
pub mod tests {
    use super::*;

    /// A block no other test has.
    pub fn link(name: &str) -> Link {
        Link::named(&format!("Local\\leviak-map-test-{name}-{}", std::process::id())).unwrap()
    }

    /// Tells as the engine does.
    pub fn tell(link: &Link, at: [f32; 2], clock: u32, bits: u32, mark: [f32; 2]) {
        let put = |at: usize, value: u32| link.word(at).store(value, Ordering::Relaxed);
        put(0, MAGIC);
        put(4, VERSION);
        put(PID_AT, std::process::id());
        let seq = link.word(SEQ_AT).load(Ordering::Relaxed);
        put(SEQ_AT, seq | 1);
        for (i, v) in [at[0], at[1], 7.0, 90.0].into_iter().enumerate() {
            put(0x10 + 4 * i, v.to_bits());
        }
        for (i, v) in [clock, 0x614a_1f91, bits, mark[0].to_bits(), mark[1].to_bits()].into_iter().enumerate() {
            put(0x20 + 4 * i, v);
        }
        put(COUNT_AT, link.word(COUNT_AT).load(Ordering::Relaxed) + 1);
        put(SEQ_AT, (seq | 1).wrapping_add(1));
    }

    #[test]
    fn what_the_engine_tells_is_read_whole() {
        let link = link("told");
        assert_eq!(link.told(), None);
        tell(&link, [-1204.5, 388.25], 1307, IN_VEHICLE | MARKED, [10.0, -20.0]);
        let told = link.told().unwrap();
        assert_eq!((told.at, told.heading, told.clock, told.weather), ([-1204.5, 388.25], 90.0, Some(1307), 0x614a_1f91));
        assert_eq!((told.in_vehicle, told.paused, told.mark, told.count), (true, false, Some([10.0, -20.0]), 1));
        tell(&link, [1.0, 2.0], NONE, PAUSED, [10.0, -20.0]);
        let told = link.told().unwrap();
        assert_eq!((told.clock, told.paused, told.mark, told.count), (None, true, None, 2));
        // Half written, and of an engine that is gone.
        link.word(SEQ_AT).store(7, Ordering::Relaxed);
        assert_eq!(link.told(), None);
        link.word(SEQ_AT).store(8, Ordering::Relaxed);
        assert!(link.told().is_some());
        link.word(PID_AT).store(u32::MAX - 3, Ordering::Relaxed);
        assert_eq!(link.told(), None);
        link.clear();
        assert_eq!(link.told(), None);
    }

    #[test]
    fn an_answer_is_told_from_the_one_before() {
        let (link, engine) = (link("ask"), link("ask"));
        let first = link.ask(Ask::Mark, [5.0, -6.0]);
        assert_eq!(link.answer(first), None);
        assert_eq!(engine.word(KIND_AT).load(Ordering::Relaxed), 2);
        assert_eq!(f32::from_bits(engine.word(WHERE_AT + 4).load(Ordering::Relaxed)), -6.0);
        engine.word(ANSWER_AT).store(2, Ordering::Relaxed);
        engine.word(ANSWERED_AT).store(first, Ordering::Release);
        assert_eq!(link.answer(first), Some(Answer::Refused));
        assert_eq!(link.answer(link.ask(Ask::Go, [0.0, 0.0])), None);
    }
}
