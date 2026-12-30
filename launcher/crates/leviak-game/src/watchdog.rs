//! Credit: leviak-linux-nvidia's branch Kowalski (9220ec9, ee05f0e, 6898c7a); the 300 s check was found by Sqaarf.

use crate::resolution::Site;
use std::time::Duration;

use leviak_core::heartbeat::{now_ms, seen};

use leviak_linux::crash::external::Watchdog;

const GPU_WAIT_STORE: usize = 0x23cf683;

pub(crate) struct Held {
    pub site: Site,
    pub code: &'static [u8],
}

/// The thread at +0x2215a60 counts down 30 s without a frame; at 0 each of its two loops jumps to a store to address 0 (+0x2215c35), and a heartbeat older than 300 s ends the title too.
/// The handler at +0x23cf620 (reached only from those end paths, via its pointer at +0x71b6348) is a second layer once the jumps are out.
pub(crate) const HELD: [Held; 4] = [
    Held {
        site: Site {
            at: 0x2215c6e,
            what: "the frame watchdog's end of its 30 s",
            bytes: &[0xff, 0xcd, 0x74, 0x04, 0x89, 0xeb], // dec ebp; je +4; mov ebx, ebp
        },
        code: &[0xff, 0xcd, 0x66, 0x90, 0x89, 0xeb],
    },
    Held {
        site: Site {
            at: 0x2215d82,
            what: "the frame watchdog's end of its 30 s, in its other loop",
            bytes: &[0xff, 0xcd, 0x74, 0x04, 0x89, 0xe8], // dec ebp; je +4; mov eax, ebp
        },
        code: &[0xff, 0xcd, 0x66, 0x90, 0x89, 0xe8],
    },
    Held {
        site: Site {
            at: 0x2215bd8,
            what: "the frame watchdog's 300 s heartbeat check",
            bytes: &[0xc5, 0x78, 0x2e, 0xc7, 0x73, 0x2e], // vucomiss xmm8, xmm7; jae +0x2e
        },
        code: &[0xc5, 0x78, 0x2e, 0xc7, 0x66, 0x90],
    },
    Held {
        site: Site {
            at: GPU_WAIT_STORE,
            what: "the hang handler's store to address 0",
            // mov dword ptr [0], 0x4d8bd421
            bytes: &[
                0xc7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xd4, 0x8b, 0x4d,
            ],
        },
        code: &[
            0x66, 0x0f, 0x1f, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00, 0x66, 0x90,
        ],
    },
];

/// How long the title may go without a frame before it ends itself, and so before ours ends it.
const STALL: Duration = Duration::from_secs(30);
/// The longest ours waits on the driver: a frame within this, building or not.
const BUILDING_AT_MOST: Duration = Duration::from_secs(600);

/// What ours makes of a moment: all as [`now_ms`].
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Fine,
    /// No frame for [`STALL`], but the driver builds or just did.
    Waiting,
    End(&'static str),
}

fn verdict(now: u64, frame: u64, building: bool, built: u64) -> Verdict {
    if frame == 0 {
        return Verdict::Fine;
    }
    let stall = STALL.as_millis() as u64;
    let since_frame = now.saturating_sub(frame);
    if since_frame < stall {
        return Verdict::Fine;
    }
    if since_frame >= BUILDING_AT_MOST.as_millis() as u64 {
        return Verdict::End("no frame for 10 minutes, though the driver was building shaders");
    }
    if building || now.saturating_sub(built) < stall {
        return Verdict::Waiting;
    }
    Verdict::End("no frame for 30 s, and the driver built no shader in that time")
}

/// Ours, in place of the title's: ends the run as the title would, but not while the driver builds shaders.
fn watch() {
    let mut said = false;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let (frame, building, built) = seen();
        let now = now_ms();
        match verdict(now, frame, building, built) {
            Verdict::Fine => said = false,
            Verdict::Waiting => {
                if !said {
                    said = true;
                    tracing::warn!(
                        since_frame_s = now.saturating_sub(frame) / 1000,
                        "title watchdog: no frame for 30 s while the driver builds shaders; the run goes on"
                    );
                    println!("title watchdog: no frame for 30 s while the driver builds shaders; waiting for it");
                }
            }
            Verdict::End(why) => {
                tracing::error!(why, "title watchdog: the run ends");
                eprintln!("[watchdog] {why}: the run ends");
                eprint!("{}", leviak_linux::thread::collect::report(Some("LeVIak's title watchdog")));
                leviak_linux::sys::abort_now();
            }
        }
    }
}

/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
pub unsafe fn apply_asked(base: usize, size: usize) {
    use crate::frame_rate::Patched;
    use crate::resolution::{matches, write};
    let settings = crate::settings::settings();
    let ours = !settings.hold_watchdog && settings.watchdog_waits_for_driver;
    if !settings.hold_watchdog && !ours {
        return;
    }
    let differs = HELD
        .iter()
        // SAFETY: the caller's promise.
        .map(|h| (&h.site, unsafe { matches(base, size, &h.site) }))
        .find(|(_, found)| *found != Patched::Done);
    if let Some((site, found)) = differs {
        tracing::warn!(
            site = format_args!("{:#x}", site.at),
            what = site.what,
            ?found,
            "title watchdog: NOT held, the title's bytes there are not the ones expected (another build?)"
        );
        println!(
            "title watchdog: NOT held ({} at title+{:#x}: {found:?})",
            site.what, site.at
        );
        return;
    }
    for h in &HELD {
        // SAFETY: the caller's promise; the bytes were compared above.
        let done = unsafe { write(base, size, &h.site, h.code) };
        if ours {
            tracing::info!(
                site = format_args!("{:#x}", h.site.at),
                what = h.site.what,
                ?done,
                "title watchdog: LeVIak's stands in, waiting while the driver builds shaders"
            );
        } else {
            tracing::warn!(
                site = format_args!("{:#x}", h.site.at),
                what = h.site.what,
                ?done,
                "title watchdog: held (dev.hold_watchdog), the title does not end itself over a stall"
            );
            println!("title watchdog: held, {} at title+{:#x}: {done:?}", h.site.what, h.site.at);
        }
    }
    if ours {
        let _ = std::thread::Builder::new().name("title watchdog".into()).spawn(watch);
    }
}

pub fn reason(
    module: &str,
    offset: usize,
    bytes: &[u8],
    rbx: u64,
    rbp: u64,
) -> Option<(Watchdog, String)> {
    const STORE_TO_ZERO: [u8; 7] = [0xc7, 0x04, 0x25, 0, 0, 0, 0];
    let value = match offset {
        GPU_WAIT_STORE => 0x4d8b_d421u32,
        0x258b000 => 0x2ef1_e94b,
        0x29e0880 => 0x4d79_5ee1,
        0x390e0c0 => 0xb90e_e778,
        0x402ac70 => 0x1828_3088,
        0x2215c35 | 0x2215da9 => 0,
        _ => return None,
    };
    let site_bytes = [&STORE_TO_ZERO[..], &value.to_le_bytes()[..]].concat();
    if !module.eq_ignore_ascii_case("game_scarlett_master.exe") || !bytes.starts_with(&site_bytes) {
        return None;
    }
    let why = if rbx == 0 && rbp == 0 {
        "no frame heartbeat for 30 s".to_owned()
    } else {
        format!("a watched entry 300 s old (countdown {rbp})")
    };
    let (kind, during) = if offset == GPU_WAIT_STORE {
        (Watchdog::GpuWait, ", a thread in the title's GPU wait (+0x23cf6a0)")
    } else {
        (Watchdog::Frames, "")
    };
    Some((kind, format!("the title's hang watchdog: {why}{during}; the cause is the thread that stopped, not this one")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_waits_while_the_driver_builds_and_ends_a_real_stall() {
        let s = 1000;
        assert_eq!(verdict(500 * s, 0, false, 0), Verdict::Fine, "before the first frame");
        assert_eq!(verdict(40 * s, 20 * s, false, 0), Verdict::Fine);
        assert_eq!(verdict(60 * s, 20 * s, true, 0), Verdict::Waiting);
        assert_eq!(verdict(60 * s, 20 * s, false, 45 * s), Verdict::Waiting, "built 15 s ago");
        assert!(matches!(verdict(60 * s, 20 * s, false, 25 * s), Verdict::End(_)), "built 35 s ago");
        assert!(matches!(verdict(700 * s, 20 * s, true, 0), Verdict::End(_)), "ten minutes");
    }

    #[test]
    fn the_jumps_are_taken_out_and_nothing_else() {
        for (h, jump, to) in [
            (&HELD[0], 2, 0x2215c76),
            (&HELD[1], 2, 0x2215d8a),
            (&HELD[2], 4, 0x2215c0c),
        ] {
            let (was, now) = (h.site.bytes, h.code);
            assert!(
                matches!(was[jump], 0x74 | 0x73),
                "{}: a je or jae",
                h.site.what
            );
            assert_eq!(
                h.site.at + jump + 2 + was[jump + 1] as usize,
                to,
                "{}",
                h.site.what
            );
            assert_eq!(now[jump..jump + 2], [0x66, 0x90]);
            assert_eq!(
                (&now[..jump], &now[jump + 2..]),
                (&was[..jump], &was[jump + 2..])
            );
        }
        for h in &HELD {
            assert_eq!(h.code.len(), h.site.bytes.len(), "{}", h.site.what);
        }
    }
}
