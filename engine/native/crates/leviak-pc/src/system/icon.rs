//! The icon of the game's window, and so of its button on the taskbar: the brand's, the one `leviak-engine.exe` has.

use windows_sys::Win32::Foundation::{HWND, WPARAM};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

const FILE: &[u8] = include_bytes!("../../assets/brand.ico");

/// The file's picture for `want` pixels: the smallest that is not smaller, else the largest there is.
fn picture(file: &[u8], want: u32) -> Option<&[u8]> {
    let word = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize);
    let mut all = Vec::new();
    for at in (0..usize::from(word(4)?)).map(|i| 6 + 16 * i) {
        // (0 stands for 256.)
        let wide = match *file.get(at)? {
            0 => 256,
            n => u32::from(n),
        };
        let (size, from) = (long(at + 8)?, long(at + 12)?);
        all.push((wide, file.get(from..from.checked_add(size)?)?));
    }
    let enough = all.iter().filter(|(wide, _)| *wide >= want).min_by_key(|(wide, _)| *wide);
    enough.or_else(|| all.iter().max_by_key(|(wide, _)| *wide)).map(|(_, picture)| *picture)
}

fn icon(size: u32) -> Option<isize> {
    let picture = picture(FILE, size)?;
    // SAFETY: the picture is whole and outlives the call, which copies it.
    let icon = unsafe { wm::CreateIconFromResourceEx(picture.as_ptr(), picture.len() as u32, 1, 0x0003_0000, size as i32, size as i32, wm::LR_DEFAULTCOLOR) };
    (!icon.is_null()).then_some(icon as isize)
}

/// The game's window gets it.
pub(crate) fn dress(window: HWND) {
    // SAFETY: plain questions; Windows takes any number for a window.
    let [big, small] = unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        [wm::SM_CXICON, wm::SM_CXSMICON].map(|which| GetSystemMetricsForDpi(which, dpi).max(16) as u32)
    };
    let (Some(large), Some(little)) = (icon(big), icon(small)) else {
        tracing::warn!("window: it has no icon");
        return;
    };
    // SAFETY: icons that are never destroyed. Posted, not sent: the engine's thread has the window and may be at work.
    unsafe {
        wm::PostMessageW(window, wm::WM_SETICON, wm::ICON_BIG as WPARAM, large);
        wm::PostMessageW(window, wm::WM_SETICON, wm::ICON_SMALL as WPARAM, little);
    }
    tracing::info!("window: it has the brand's icon, {big} and {small} pixels wide");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_windows_asks_for_has_a_picture() {
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256, 512] {
            assert!(picture(FILE, size).is_some(), "{size}");
            assert!(icon(size).is_some(), "{size}");
        }
        assert!(picture(&FILE[..40], 32).is_none());
        assert!(picture(&[], 32).is_none());
    }
}
