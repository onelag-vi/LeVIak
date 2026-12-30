//! Holds the whole title space in processes of its own: this program is both the test and, with
//! the argument `held`, the process tested. No harness: its threads would be in the way.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("held") {
        windows::held();
    }
    windows::a_process_holds_the_title_space_wherever_windows_put_its_stack();
    windows::a_copy_ends_with_the_process_that_started_it();
    windows::a_program_always_in_the_way_is_told_so();
    println!("launch: ok");
}

#[cfg(windows)]
mod windows {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use leviak_windows::launch;
    use leviak_windows::mem::{self, Access, Owner, PAGE, Place, SPACE, os};

    const CODE: i32 = 0xc0de;
    const ODD: &str = "a \"quoted\\\" one, with spaces\\ and ação";

    /// The process tested: `held <free|blocked> <odd> [wait]`.
    pub fn held() -> ! {
        let args: Vec<String> = std::env::args().collect();
        // Refused in the copy, where the space is already taken.
        let blocked = args[2] == "blocked" && os::reserve(Some(SPACE.end / 2), 1 << 20).is_ok();
        // Only the process that could not hold the space itself prints this.
        if blocked {
            println!("blocked");
        }
        launch::hold(SPACE).unwrap();
        launch::hold(SPACE).unwrap();
        assert_eq!(args[3], ODD);
        let held: usize = mem::holds().iter().map(|part| part.len()).sum();
        assert_eq!(held, SPACE.len() - os::GRANULARITY);
        for at in [SPACE.start, SPACE.end / 2, SPACE.end - (1 << 20)] {
            let base = mem::reserve(Place::At(at), 1 << 20, 1 << 16, Owner::Title).unwrap();
            mem::commit(base + PAGE, PAGE, Access::ReadWrite).unwrap();
            // SAFETY: the page just committed.
            unsafe { ((base + PAGE) as *mut u8).write_volatile(7) };
            mem::release(base).unwrap();
        }
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        println!("held {}", line.trim());
        if args.len() > 4 {
            std::thread::sleep(Duration::from_secs(60));
        }
        std::process::exit(CODE)
    }

    fn start(how: &str, more: &[&str]) -> Child {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["held", how, ODD])
            .args(more)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"a line\n").unwrap();
        child
    }

    pub fn a_process_holds_the_title_space_wherever_windows_put_its_stack() {
        for n in 0..60 {
            let (how, said) =
                if n % 2 == 0 { ("free", "held a line\n") } else { ("blocked", "blocked\nheld a line\n") };
            let out = start(how, &[]).wait_with_output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).replace('\r', ""), said, "{how} {n}");
            assert_eq!(out.status.code(), Some(CODE), "{how} {n}");
        }
    }

    pub fn a_copy_ends_with_the_process_that_started_it() {
        let mut first = start("blocked", &["wait"]);
        let mut out = BufReader::new(first.stdout.take().unwrap());
        for said in ["blocked", "held a line"] {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), said);
        }
        first.kill().unwrap();
        first.wait().unwrap();
        let since = Instant::now();
        // The stream ends once the copy, which has it too, is gone.
        out.read_to_end(&mut Vec::new()).unwrap();
        assert!(since.elapsed() < Duration::from_secs(10), "the copy outlived the first process");
    }

    /// This program's own code, which Windows puts at one address until it restarts, is in the way
    /// of every copy.
    pub fn a_program_always_in_the_way_is_told_so() {
        let here = a_program_always_in_the_way_is_told_so as fn() as usize & !0xffff;
        let why = launch::hold(here..here + (1 << 16)).unwrap_err();
        assert!(why.contains("mapped already") && why.contains("copies all had"), "{why}");
    }
}
