//! Holds the title's addresses whatever Windows did with them first.
//!
//! Windows puts a process's first stack and heaps at random in the lowest TiB, so one start in
//! eight has some of them among the title's 128 GiB, and nothing can move them. The process then
//! starts itself again, suspended, and takes the addresses there before a heap or a library can:
//! only the first stack is already placed, and where that is in the way another start follows.

use std::ffi::c_void;
use std::io;
use std::mem::{size_of, zeroed};
use std::ops::Range;
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use crate::mem::{self, os};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn GetStartupInfoW(out: *mut Startup);
    fn CreateProcessW(
        program: *const u16,
        command: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        folder: *const u16,
        startup: *const Startup,
        out: *mut Started,
    ) -> i32;
    fn ResumeThread(thread: *mut c_void) -> u32;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(
        job: *mut c_void,
        class: u32,
        information: *const c_void,
        len: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
}

const CREATE_SUSPENDED: u32 = 4;
const INFINITE: u32 = u32::MAX;
const WAIT_FAILED: u32 = u32::MAX;
const EXTENDED_LIMITS: u32 = 9;
const SILENT_BREAKAWAY_OK: u32 = 0x1000;
const KILL_ON_JOB_CLOSE: u32 = 0x2000;

/// Starts before giving up. Chance alone would need this many only once in 8^32.
const STARTS: usize = 32;

/// `STARTUPINFOW`, passed on as it came.
#[repr(C)]
struct Startup {
    words: [u64; 13],
}

#[repr(C)]
struct Started {
    process: *mut c_void,
    thread: *mut c_void,
    process_id: u32,
    thread_id: u32,
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags are used.
#[repr(C)]
struct Limits {
    times: [u64; 2],
    flags: u32,
    rest: [u64; 15],
}

const _: () = assert!(size_of::<Startup>() == 104 && size_of::<Limits>() == 144);

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this value's own handle.
        unsafe { CloseHandle(self.0) };
    }
}

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Holds `space` as [`mem::hold`] does, in this process or in a copy of it started in its place:
/// same command line, folder, environment and standard streams. Where a copy is needed this call
/// does not return: the process waits for the copy and exits with its code.
///
/// Everything before this call may run twice, so it belongs first in `main`.
pub fn hold(space: Range<usize>) -> Result<(), String> {
    if mem::adopt(&space) {
        return mem::hold(space);
    }
    let Err(why) = mem::hold(space.clone()) else { return Ok(()) };
    if !mem::obstructed(&space) {
        return Err(why);
    }
    let code = again(&space).map_err(|error| format!("{why}; starting again: {error}"))?;
    std::process::exit(code as i32)
}

/// Runs the copy that has `space` free to its end.
fn again(space: &Range<usize>) -> io::Result<u32> {
    let job = job()?;
    let copy = copy_with(space, &job)?;
    unsafe extern "system" fn leave_to_the_copy(_event: u32) -> i32 {
        1
    }
    // The copy has the same console and decides there what Ctrl+C does.
    // SAFETY: the handler has the signature asked for and touches nothing.
    unsafe { SetConsoleCtrlHandler(leave_to_the_copy, 1) };
    // SAFETY: the copy's main thread, suspended since its start.
    if unsafe { ResumeThread(copy.thread.0) } == u32::MAX {
        return Err(copy.ended());
    }
    let mut code = 0;
    // SAFETY: a live process handle; `code` is a valid out-pointer.
    unsafe {
        if WaitForSingleObject(copy.process.0, INFINITE) == WAIT_FAILED {
            return Err(io::Error::last_os_error());
        }
        done(GetExitCodeProcess(copy.process.0, &mut code))?;
    }
    Ok(code)
}

/// A job whose process ends with this one, however this one ends; what that process itself starts
/// is not in it.
fn job() -> io::Result<Handle> {
    // SAFETY: no security and no name.
    let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    let job = Handle(job);
    let limits =
        Limits { times: [0; 2], flags: KILL_ON_JOB_CLOSE | SILENT_BREAKAWAY_OK, rest: [0; 15] };
    // SAFETY: `limits` is the structure the class names, of the size given.
    done(unsafe {
        SetInformationJobObject(
            job.0,
            EXTENDED_LIMITS,
            (&raw const limits).cast(),
            size_of::<Limits>() as u32,
        )
    })?;
    Ok(job)
}

struct Copy {
    process: Handle,
    thread: Handle,
}

impl Copy {
    /// Ends the copy and returns the error that was the reason.
    fn ended(&self) -> io::Error {
        let error = io::Error::last_os_error();
        // SAFETY: a process of ours that never ran.
        unsafe { TerminateProcess(self.process.0, 1) };
        error
    }
}

fn copy_with(space: &Range<usize>, job: &Handle) -> io::Result<Copy> {
    let mut last = None;
    for _ in 0..STARTS {
        let copy = suspended()?;
        // SAFETY: both handles are live.
        if unsafe { AssignProcessToJobObject(job.0, copy.process.0) } == 0 {
            return Err(copy.ended());
        }
        let taken = mem::holdable(space).into_iter().try_for_each(|part| {
            // SAFETY: a live handle to a process that has not run yet.
            unsafe { os::reserve_in(copy.process.0, Some(part.start), part.len()) }.map(|_| ())
        });
        let Err(error) = taken else { return Ok(copy) };
        // SAFETY: as in `ended`.
        unsafe { TerminateProcess(copy.process.0, 1) };
        last = Some(error);
    }
    let why = last.map_or_else(String::new, |error| error.to_string());
    Err(io::Error::other(format!("{STARTS} copies all had something there ({why})")))
}

/// This program again with its own command line, not yet running.
fn suspended() -> io::Result<Copy> {
    let program: Vec<u16> =
        std::env::current_exe()?.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: Windows keeps the command line, which ends in a zero, for the process's life.
    let mut command: Vec<u16> = unsafe {
        let line = GetCommandLineW();
        let len = (0..).take_while(|&i| *line.add(i) != 0).count();
        std::slice::from_raw_parts(line, len + 1).to_vec()
    };
    let mut startup = Startup { words: [0; 13] };
    // SAFETY: all zeroes is a valid value of plain handles and numbers.
    let mut started: Started = unsafe { zeroed() };
    // SAFETY: every pointer is null or to a live value of the type asked for, both strings end in
    // a zero, and `command` may be written.
    done(unsafe {
        GetStartupInfoW(&mut startup);
        CreateProcessW(
            program.as_ptr(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            CREATE_SUSPENDED,
            ptr::null(),
            ptr::null(),
            &startup,
            &mut started,
        )
    })?;
    Ok(Copy { process: Handle(started.process), thread: Handle(started.thread) })
}
