//! Text of the panels, in the launcher's type.

/// A line of text as coverage, `width` x `height` pixels.
#[derive(Clone)]
pub(crate) struct Mask {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) alpha: std::sync::Arc<[u8]>,
}

/// `text` in the launcher's type, `px` pixels high, `spacing` pixels more
/// between characters. `None` without a font.
pub(crate) fn rasterize_line(text: &str, px: f32, weight: super::scene::Weight, spacing: f32) -> Option<Mask> {
    #[cfg(windows)]
    {
        windows_gdi::line(text, px, weight, spacing)
    }
    #[cfg(not(windows))]
    {
        let _ = (text, px, weight, spacing);
        None
    }
}

/// The width of [`rasterize_line`]'s mask, without drawing it.
pub(super) fn line_width(text: &str, px: f32, weight: super::scene::Weight, spacing: f32) -> Option<u32> {
    #[cfg(windows)]
    {
        windows_gdi::width(text, px, weight, spacing)
    }
    #[cfg(not(windows))]
    {
        let _ = (text, px, weight, spacing);
        None
    }
}

#[cfg(windows)]
mod windows_gdi {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    #[repr(C)]
    struct GdiSize {
        cx: i32,
        cy: i32,
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut c_void,
            section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
        #[allow(clippy::too_many_arguments)]
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strikeout: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_and_family: u32,
            face: *const u16,
        ) -> *mut c_void;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
        fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
        fn GetTextFaceW(hdc: *mut c_void, count: i32, face: *mut u16) -> i32;
        fn GdiFlush() -> i32;
        fn SetTextCharacterExtra(hdc: *mut c_void, extra: i32) -> i32;
        fn AddFontMemResourceEx(file: *const c_void, size: u32, reserved: *mut c_void, fonts: *mut u32) -> *mut c_void;
    }

    const TRANSPARENT: i32 = 1;
    const ANTIALIASED_QUALITY: u32 = 4;
    const FW_NORMAL: i32 = 400;

    fn installed(families: &[&str]) -> Vec<u16> {
        let wide = |name: &str| name.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: self-owned DC and font objects, deleted before returning.
        let found = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return wide(families[0]);
            }
            let found = families.iter().copied().find(|family| {
                let asked = wide(family);
                let font = CreateFontW(-16, 0, 0, 0, FW_NORMAL, 0, 0, 0, 1, 0, 0, 0, 0, asked.as_ptr());
                if font.is_null() {
                    return false;
                }
                let old = SelectObject(dc, font);
                if old.is_null() {
                    DeleteObject(font);
                    return false;
                }
                let mut got = [0u16; 64];
                let len = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
                SelectObject(dc, old);
                DeleteObject(font);
                let len = usize::try_from(len).unwrap_or(0).min(got.len());
                let got = String::from_utf16_lossy(&got[..len]);
                got.trim_end_matches('\0').eq_ignore_ascii_case(family)
            });
            DeleteDC(dc);
            found
        };
        wide(found.unwrap_or(families[0]))
    }

    type LineKey = (String, u32, super::super::scene::Weight, i32);

    /// Lines are drawn this many times larger and averaged down: the type
    /// keeps its own shapes and widths at small sizes, as in the launcher.
    const FINE: u32 = 4;

    /// Inter (SIL Open Font License, `assets/inter/OFL.txt`), the launcher's
    /// type, for this process only.
    fn add_inter() {
        static FILES: [&[u8]; 4] = [
            include_bytes!("../../../assets/inter/Inter-Regular.ttf"),
            include_bytes!("../../../assets/inter/Inter-Medium.ttf"),
            include_bytes!("../../../assets/inter/Inter-SemiBold.ttf"),
            include_bytes!("../../../assets/inter/Inter-Bold.ttf"),
        ];
        for file in FILES {
            let mut fonts = 0;
            // SAFETY: the system copies the bytes; the font lives until the
            // process ends.
            let added = unsafe { AddFontMemResourceEx(file.as_ptr().cast(), file.len() as u32, std::ptr::null_mut(), &mut fonts) };
            if added.is_null() {
                tracing::warn!("overlay: a font could not be added; the system's is used");
            }
        }
    }

    /// Runs `draw` with a device context that has the type of `key`'s line
    /// selected, the line's units and its extent, all [`FINE`] times larger.
    fn with_type<T>((text, tall, weight, spacing): &LineKey, draw: impl FnOnce(*mut c_void, &[u16], GdiSize) -> Option<T>) -> Option<T> {
        use super::super::scene::Weight;
        static FACES: OnceLock<[Vec<u16>; 3]> = OnceLock::new();
        let [plain, medium, semibold] = FACES.get_or_init(|| {
            add_inter();
            let or_system = |face| installed(&[face, "Segoe UI Variable Text", "Segoe UI", "Tahoma"]);
            ["Inter", "Inter Medium", "Inter SemiBold"].map(or_system)
        });
        let (face, heavy) = match weight {
            Weight::Regular => (plain, FW_NORMAL),
            Weight::Medium => (medium, 500),
            Weight::Semibold | Weight::Display => (semibold, 600),
            Weight::Bold => (plain, 700),
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        let count = i32::try_from(units.len()).ok()?;
        // SAFETY: the DC and the font are owned by this call and released
        // before it returns.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let font = CreateFontW(-(*tall as i32), 0, 0, 0, heavy, 0, 0, 0, 1, 0, 0, ANTIALIASED_QUALITY, 0, face.as_ptr());
            if font.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old_font = SelectObject(dc, font);
            SetTextCharacterExtra(dc, *spacing);
            let mut extent = GdiSize { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, units.as_ptr(), count, &mut extent);
            let drawn = draw(dc, &units, extent);
            SelectObject(dc, old_font);
            DeleteObject(font);
            DeleteDC(dc);
            drawn
        }
    }

    fn key(text: &str, px: f32, weight: super::super::scene::Weight, spacing: f32) -> LineKey {
        let fine = |v: f32| (v * FINE as f32).round();
        (text.to_owned(), fine(px) as u32, weight, fine(spacing) as i32)
    }

    /// The pixels a line's extent takes, with one of room on each side.
    fn wide(extent: &GdiSize) -> u32 {
        ((extent.cx.max(0) as u32).div_ceil(FINE) + 2).min(8192)
    }

    /// `cache`'s entry for `key`, made if it has none. Emptied when the
    /// changing numbers have filled it.
    fn cached<T: Clone>(cache: &Mutex<HashMap<LineKey, T>>, key: LineKey, make: impl FnOnce(&LineKey) -> Option<T>) -> Option<T> {
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(hit.clone());
        }
        let made = make(&key)?;
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 1500 {
            cache.clear();
        }
        cache.insert(key, made.clone());
        Some(made)
    }

    /// [`super::line_width`], cached.
    pub(super) fn width(text: &str, px: f32, weight: super::super::scene::Weight, spacing: f32) -> Option<u32> {
        static CACHE: OnceLock<Mutex<HashMap<LineKey, u32>>> = OnceLock::new();
        cached(CACHE.get_or_init(Default::default), key(text, px, weight, spacing), |key| {
            with_type(key, |_, _, extent| Some(wide(&extent)))
        })
    }

    /// [`super::rasterize_line`], cached (the panels repeat their words).
    pub(super) fn line(text: &str, px: f32, weight: super::super::scene::Weight, spacing: f32) -> Option<super::Mask> {
        static CACHE: OnceLock<Mutex<HashMap<LineKey, super::Mask>>> = OnceLock::new();
        cached(CACHE.get_or_init(Default::default), key(text, px, weight, spacing), |key| with_type(key, draw))
    }

    fn draw(dc: *mut c_void, units: &[u16], extent: GdiSize) -> Option<super::Mask> {
        let tall = extent.cy.max(1) as u32;
        let (width, height) = (wide(&extent), tall.div_ceil(FINE));
        let (fine_width, fine_height) = (width * FINE, height * FINE);
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: fine_width as i32,
                height: -(fine_height as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: the DIB section is owned by this call and released before
        // it returns; it holds fine_width x fine_height words.
        unsafe {
            let bmp = CreateDIBSection(dc, &info, 0, &mut bits, std::ptr::null_mut(), 0);
            let mask = (!bmp.is_null() && !bits.is_null()).then(|| {
                let old_bmp = SelectObject(dc, bmp);
                let total = (fine_width * fine_height) as usize;
                std::ptr::write_bytes(bits.cast::<u32>(), 0, total);
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, 0x00FF_FFFF);
                TextOutW(dc, FINE as i32, ((fine_height - tall) / 2) as i32, units.as_ptr(), units.len() as i32);
                GdiFlush();
                let raw = std::slice::from_raw_parts(bits.cast::<u32>(), total);
                let mut sums = vec![0u32; (width * height) as usize];
                for (y, row) in raw.chunks_exact(fine_width as usize).enumerate() {
                    let out = &mut sums[y / FINE as usize * width as usize..][..width as usize];
                    for (sum, four) in out.iter_mut().zip(row.chunks_exact(FINE as usize)) {
                        // White on black, so any channel is the coverage.
                        *sum += four.iter().map(|p| p >> 8 & 0xFF).sum::<u32>();
                    }
                }
                let alpha = sums.iter().map(|&s| (s / (FINE * FINE)) as u8).collect();
                SelectObject(dc, old_bmp);
                super::Mask { width, height, alpha }
            });
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            mask
        }
    }
}
