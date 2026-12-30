//! What the title tells a process that watches it for a crash. There is none on Windows yet: the
//! run's own log has the report, so nothing is told here.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Starting,
    Running,
    Suspending,
    Exiting,
    SavePending,
    RelaunchFailed,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Signal,
    Exception,
    Panic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Operation {
    #[default]
    None,
    Read,
    Write,
    Execute,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Watchdog {
    #[default]
    None,
    Frames,
    GpuWait,
}

pub struct Thrown<'a> {
    pub code: u32,
    pub operation: Operation,
    pub address: u64,
    pub watchdog: Watchdog,
    pub gpr: &'a [u64; 16],
    pub rip: u64,
    pub flags: u64,
}

pub fn presented() {}

pub fn stage(_: Stage) {}

pub fn image(_base: u64, _path: &[u8]) {}

pub fn mod_fault() {}

pub fn exception(_: &Thrown<'_>) {}

pub fn panicked(_place: &str) {}
