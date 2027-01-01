//! The page's pictures, one an achievement, and what lies behind them: built into the program (`build.rs`, from a folder outside the
//! repository) or read from Darner's folder (`Achievements\icons\<number>.png`, `background.png` beside it). Windows
//! decodes them. (Darner's `achievements/icons.rs`, GPL-3.0-or-later.)

use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/achievement_icons.rs"));

/// Pixels a side, as decoded.
pub(super) const SIZE: u32 = crate::panels::awards::ICON_SIDE;

/// The pictures, by index (id - 1): built in first, then the folder.
pub(super) fn load() -> Vec<Option<Vec<u8>>> {
    let mut found = 0;
    let icons: Vec<Option<Vec<u8>>> = (0..super::WORTH.len())
        .map(|i| {
            let picture = EMBEDDED.get(i).copied().flatten().and_then(|bytes| decode(Source::Bytes(bytes)).ok()).or_else(|| {
                let path = super::beside(std::path::Path::new("icons").join(format!("{}.png", i + 1)))?;
                decode(Source::File(&path)).ok()
            });
            found += usize::from(picture.is_some());
            picture
        })
        .collect();
    tracing::info!("achievements: {found} pictures, {} of them built in", EMBEDDED.iter().flatten().count());
    icons
}

/// Puts the built-in pictures where the launcher looks for them (`icons\<id>.png` beside the progress), each once: what lies there stays.
pub(super) fn keep_for_launcher(progress_file: &Path) {
    let folder = progress_file.with_file_name("icons");
    for (i, bytes) in EMBEDDED.iter().enumerate() {
        let (Some(bytes), file) = (bytes, folder.join(format!("{}.png", i + 1))) else { continue };
        if file.exists() {
            continue;
        }
        let Ok(bgra) = decode(Source::Bytes(bytes)) else { continue };
        let new = file.with_extension("tmp");
        let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&new, png(&bgra, SIZE))).and_then(|()| std::fs::rename(&new, &file));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&new);
            return tracing::warn!("achievements: no pictures for the launcher: {e}");
        }
    }
}

/// A square of straight-alpha BGRA pixels as a PNG, its data not squeezed (64 KiB for 128 a side).
fn png(bgra: &[u8], side: u32) -> Vec<u8> {
    // Each row: no filter, then red, green, blue, alpha.
    let rows: Vec<u8> = bgra
        .chunks_exact(side as usize * 4)
        .flat_map(|row| std::iter::once(0).chain(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]])))
        .collect();
    // A zlib stream of stored blocks, and the sum it ends with.
    let mut data = vec![0x78, 0x01];
    let blocks = rows.chunks(0xFFFF);
    let last = blocks.len().saturating_sub(1);
    for (i, block) in blocks.enumerate() {
        let long = block.len() as u16;
        data.push(u8::from(i == last));
        data.extend_from_slice(&long.to_le_bytes());
        data.extend_from_slice(&(!long).to_le_bytes());
        data.extend_from_slice(block);
    }
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    data.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = !out[from..].iter().fold(!0u32, |crc, &byte| (0..8).fold(crc ^ u32::from(byte), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())));
        out.extend_from_slice(&crc.to_be_bytes());
    };
    let side = side.to_be_bytes();
    // Eight bits a channel, colour with alpha.
    chunk(b"IHDR", &[&side[..], &side, &[8, 6, 0, 0, 0]].concat());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    out
}

/// The page's background, as width, height and BGR pixels: built in first, then the file.
pub(super) fn background() -> Option<(u32, u32, Vec<u8>)> {
    let picture = EMBEDDED_BACKGROUND.and_then(|bytes| decode_sized(Source::Bytes(bytes), None).ok()).or_else(|| {
        let path = super::beside("background.png")?;
        decode_sized(Source::File(&path), None).ok()
    });
    let Some((w, h, bgra)) = picture else {
        tracing::info!("achievements: no background picture (a gradient instead)");
        return None;
    };
    tracing::info!("achievements: a background of {w}x{h}");
    Some((w, h, bgra.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()))
}

enum Source<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

fn decode(source: Source<'_>) -> Result<Vec<u8>, windows::core::Error> {
    decode_sized(source, Some(SIZE)).map(|(_, _, px)| px)
}

/// Straight-alpha BGRA, scaled to `side` square when given, else at its own size
/// (at most 4096 a side).
fn decode_sized(source: Source<'_>, side: Option<u32>) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
        IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::core::{Interface, PCWSTR};
    // SAFETY: COM calls on this thread; the bytes and the path outlive the decoder,
    // which is dropped before they are.
    unsafe {
        // Already initialised another way is fine too.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = match source {
            Source::Bytes(bytes) => {
                let stream = factory.CreateStream()?;
                stream.InitializeFromMemory(bytes)?;
                factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
            }
            Source::File(path) => {
                use std::os::windows::ffi::OsStrExt;
                let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                factory.CreateDecoderFromFilename(PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
            }
        };
        let frame = decoder.GetFrame(0)?;
        // Scaled premultiplied, so edges do not pick up the colour behind clear pixels.
        let to_pre = factory.CreateFormatConverter()?;
        to_pre.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let (w, h) = side.map_or((w, h), |s| (s, s));
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG));
        }
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&to_pre, w, h, WICBitmapInterpolationModeFant)?;
        let to_straight = factory.CreateFormatConverter()?;
        to_straight.Initialize(&scaler, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
        let source: IWICBitmapSource = to_straight.cast()?;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        source.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        Ok((w, h, pixels))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_manifest_has_a_slot_for_every_achievement() {
        assert_eq!(super::EMBEDDED.len(), super::super::WORTH.len());
    }

    #[test]
    fn what_is_built_in_can_be_read() {
        let read: Vec<bool> = super::load().iter().map(Option::is_some).collect();
        for (i, bytes) in super::EMBEDDED.iter().enumerate() {
            assert!(bytes.is_none() || read[i], "picture {}", i + 1);
        }
    }

    #[test]
    fn a_picture_is_decoded_to_the_size_asked_for() {
        // Two texels, red and half clear blue.
        const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0, 0, 0, 244, 34, 127, 138, 0, 0, 0, 14, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 66, 13, 0, 15, 122, 3, 126, 119, 233, 127, 151, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
        let (w, h, px) = super::decode_sized(super::Source::Bytes(PNG), None).expect("decodes");
        assert_eq!((w, h, px), (2, 1, vec![0, 0, 255, 255, 255, 0, 0, 128]));
        assert_eq!(super::decode(super::Source::Bytes(PNG)).expect("decodes").len(), (super::SIZE * super::SIZE * 4) as usize);
        assert!(super::decode(super::Source::Bytes(b"no picture")).is_err());
    }

    #[test]
    fn the_launchers_picture_reads_back() {
        let side = super::SIZE;
        let bgra: Vec<u8> = (0..side * side).flat_map(|i| [i as u8, (i >> 8) as u8, 7, 255]).collect();
        let png = super::png(&bgra, side);
        assert!(png.len() <= 256 * 1024 && png.len() * 54 <= 6 * 1024 * 1024, "{}", png.len());
        assert_eq!(super::decode_sized(super::Source::Bytes(&png), None).expect("decodes"), (side, side, bgra));
    }

    #[test]
    fn a_built_in_picture_decodes_to_the_page_size() {
        for bytes in super::EMBEDDED.iter().flatten() {
            let px = super::decode(super::Source::Bytes(bytes)).expect("decodes");
            assert_eq!(px.len(), (super::SIZE * super::SIZE * 4) as usize);
        }
    }
}
