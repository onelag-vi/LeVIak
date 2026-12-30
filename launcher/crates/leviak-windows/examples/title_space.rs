//! What Windows already has where the title's memory goes (4 MiB to 128 GiB), and whether the
//! rest can be held.

#[cfg(windows)]
fn main() {
    use leviak_windows::mem::os;
    let (mut at, end) = (4usize << 20, 1usize << 37);
    let (mut taken, mut held, mut refused) = (0usize, 0usize, 0usize);
    while at < end {
        let Some(region) = os::region(at) else { break };
        let to = region.range.end.min(end);
        if region.free {
            let from = at.next_multiple_of(os::GRANULARITY);
            let until = to & !(os::GRANULARITY - 1);
            if from < until {
                match os::reserve(Some(from), until - from) {
                    Ok(_) => held += until - from,
                    Err(error) => {
                        println!("refused {from:#x}..{until:#x}: {error}");
                        refused += until - from;
                    }
                }
            }
        } else {
            println!("taken   {at:#x}..{to:#x} protect {:#x}", region.protect);
            taken += to - at;
        }
        at = to;
    }
    println!("held {} MiB, taken {} KiB, refused {} KiB", held >> 20, taken >> 10, refused >> 10);
}

#[cfg(not(windows))]
fn main() {}
