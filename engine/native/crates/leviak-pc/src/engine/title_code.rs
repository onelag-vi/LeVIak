//! What the changes brought from recompdev/tequila share: the comparison of the game's code before any of it changes, their switches, and an image for
//! their tests. From Suspect Native 3.1.1 (`engine/title_code.rs`, github.com/DKSus17/Suspect, GPL-3.0-or-later) by way of Tequila 1.0.0.
//!
//! One that does not fit is left out and said, and the game starts: each of them stands alone, and the game goes without as it did before.

/// Code of the game: its offset in the program, and its bytes.
pub struct Site {
    pub at: usize,
    pub bytes: &'static [u8],
}

fn wanted(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim).map(str::to_ascii_lowercase).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// Whether the change behind the variable `switch` is wanted: on unless it says no.
pub fn enabled(switch: &str) -> bool {
    wanted(std::env::var(switch).ok().as_deref())
}

/// Whether the bytes at `at` of the image are `bytes`.
///
/// # Safety
/// `base` is a mapped image that reaches past them.
pub unsafe fn matches(base: usize, at: usize, bytes: &[u8]) -> bool {
    // SAFETY: inside the image, by the contract.
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) == bytes }
}

/// Compares all of `sites` with the image, before a guard writes to any of them.
///
/// # Safety
/// `base` is a mapped image that reaches past every site.
pub unsafe fn compare(base: usize, sites: &[&Site]) -> Result<(), String> {
    for site in sites {
        // SAFETY: inside the image, by the contract.
        if unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, site.bytes.len()) } != site.bytes {
            return Err(format!("+{:#x} is not the code this was written for", site.at));
        }
    }
    Ok(())
}

/// Memory laid out as the title's image, for the guards' tests: only the pages that are written exist.
#[cfg(test)]
pub mod image {
    use super::Site;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc, VirtualFree,
    };

    /// Past every offset the guards name.
    const SIZE: usize = 0xB00_0000;

    pub struct Image {
        pub base: usize,
    }

    impl Image {
        pub fn new(sites: &[&Site]) -> Self {
            // SAFETY: addresses kept for this test alone.
            let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS) } as usize;
            assert_ne!(base, 0);
            let image = Self { base };
            for site in sites {
                image.write(site.at, site.bytes);
            }
            image
        }

        pub fn write(&self, at: usize, bytes: &[u8]) {
            assert!(at + bytes.len() <= SIZE);
            // SAFETY: inside the addresses kept above; the pages of these bytes are made first (again changes nothing).
            unsafe {
                let made = VirtualAlloc((self.base + at) as *const _, bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE);
                assert!(!made.is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.base + at) as *mut u8, bytes.len());
            }
        }

        /// Bytes that were written before.
        pub fn read(&self, at: usize, len: usize) -> Vec<u8> {
            // SAFETY: made in `write`.
            unsafe { std::slice::from_raw_parts((self.base + at) as *const u8, len) }.to_vec()
        }

        /// With any one byte of `sites` changed, `place` refuses and changes nothing at any of them. What `place` writes
        /// must lie in `sites`.
        pub fn refuses_other_code(&self, sites: &[&Site], place: unsafe fn(usize) -> Result<(), String>) {
            let all = || sites.iter().map(|s| self.read(s.at, s.bytes.len())).collect::<Vec<_>>();
            for site in sites {
                for n in 0..site.bytes.len() {
                    let at = site.at + n;
                    let was = self.read(at, 1)[0];
                    self.write(at, &[was ^ 1]);
                    let before = all();
                    // SAFETY: the code of the test's own image, which nothing runs now.
                    let why = unsafe { place(self.base) }.expect_err("another build's code");
                    assert!(why.contains("not the code"), "+{at:#x}: {why}");
                    assert_eq!(all(), before, "+{at:#x}");
                    self.write(at, &[was]);
                }
            }
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            // SAFETY: made in `new`, and nothing runs in it any more.
            unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
        }
    }
}

/// The player's own copy of the title, for the tests that compare its code with the tables (`LEVIAK_TEST_TITLE` names it; it is only read).
#[cfg(test)]
pub mod copy {
    pub fn players() -> Option<Vec<u8>> {
        std::fs::read(std::env::var_os("LEVIAK_TEST_TITLE")?).ok()
    }

    /// `len` bytes of that file as they lie at `at` in the image.
    pub fn bytes(file: &[u8], at: usize, len: usize) -> Option<&[u8]> {
        let word = |o: usize| Some(u32::from_le_bytes(file.get(o..o + 4)?.try_into().ok()?) as usize);
        let short = |o: usize| Some(usize::from(u16::from_le_bytes(file.get(o..o + 2)?.try_into().ok()?)));
        let pe = word(0x3c)?;
        let sections = pe + 24 + short(pe + 20)?;
        (0..short(pe + 6)?).find_map(|i| {
            let section = sections + 40 * i;
            let into = at.checked_sub(word(section + 12)?)?;
            let raw = word(section + 20)? + into;
            (into + len <= word(section + 16)?).then(|| file.get(raw..raw + len)).flatten()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_no_leaves_a_change_out() {
        for on in [None, Some(""), Some("1"), Some("on")] {
            assert!(wanted(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert!(!wanted(Some(off)), "{off}");
        }
    }
}
