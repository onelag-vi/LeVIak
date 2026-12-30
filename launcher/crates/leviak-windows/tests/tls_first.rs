//! Gives index 0 of static thread-local storage away. No harness: its threads would be in the way,
//! and a program can do this once.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::cell::{Cell, RefCell};
    use std::sync::{Arc, Barrier};

    use leviak_windows::thread::tls::{self, Template};

    const LEN: usize = 0x1480;
    const ZERO: usize = 0x40;

    thread_local! {
        static NUMBER: Cell<u64> = const { Cell::new(5) };
        static TEXT: RefCell<String> = RefCell::new("made".into());
    }

    /// As code built for index 0 finds its variables.
    fn first() -> &'static mut [u8] {
        let array: *const *mut u8;
        // SAFETY: this thread's own copy, which lasts as long as the thread.
        unsafe {
            std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
            std::slice::from_raw_parts_mut(array.read(), LEN + ZERO)
        }
    }

    fn ours_are_new() {
        assert_eq!(NUMBER.get(), 5);
        TEXT.with_borrow(|text| assert_eq!(text, "made"));
    }

    let data: Vec<u8> = (0..LEN).map(|at| (at % 251) as u8 + 1).collect();
    let template = Template { data: &data, zero_fill: ZERO, align: 16 };
    let whole: Arc<Vec<u8>> = Arc::new(data.iter().copied().chain([0; ZERO]).collect());

    // SAFETY: refused, as nothing has left index 0.
    assert!(unsafe { tls::add_first(template) }.is_err());
    NUMBER.set(7);
    TEXT.with_borrow_mut(|text| text.push_str(" here"));
    // SAFETY: no other thread has started.
    unsafe { tls::leave_first() }.unwrap();
    assert!(tls::first_is_free());
    assert_eq!(NUMBER.get(), 7);
    TEXT.with_borrow(|text| assert_eq!(text, "made here"));

    // Threads that live through the giving, some of them busy.
    let given = Arc::new(Barrier::new(9));
    let live: Vec<_> = (0..8_u64)
        .map(|n| {
            let (given, whole) = (given.clone(), whole.clone());
            std::thread::spawn(move || {
                ours_are_new();
                NUMBER.set(n);
                given.wait();
                given.wait();
                assert_eq!(first(), &whole[..]);
                first().fill(n as u8);
                given.wait();
                assert!(first().iter().all(|&byte| byte == n as u8), "another thread wrote here");
                assert_eq!(NUMBER.get(), n, "the image's variables are ours");
            })
        })
        .collect();
    given.wait();
    let huge = Template { zero_fill: 1 << 24, ..template };
    // SAFETY: refused, as it does not fit.
    assert!(unsafe { tls::add_first(huge) }.is_err());
    // SAFETY: nothing uses index 0, and this is the one time it is given.
    assert_eq!(unsafe { tls::add_first(template) }.unwrap(), 0);
    given.wait();
    given.wait();
    for thread in live {
        thread.join().unwrap();
    }
    assert_eq!(first(), &whole[..]);

    // Windows makes every thread's array anew as libraries come.
    let others: Vec<u32> =
        (0..40).map(|n| tls::add(Template { data: &[n; 24], zero_fill: 0, align: 1 }).unwrap()).collect();
    assert!(!others.contains(&0));
    for _ in 0..500 {
        let whole = whole.clone();
        std::thread::spawn(move || {
            ours_are_new();
            assert_eq!(first(), &whole[..]);
            first().fill(0xff);
            ours_are_new();
        })
        .join()
        .unwrap();
    }
    assert_eq!(first(), &whole[..]);
    assert_eq!(NUMBER.get(), 7);
    println!("tls_first: ok");
}
