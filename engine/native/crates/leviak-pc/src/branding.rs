//! The visible identity: the name, icon and colours of the project this engine
//! is built for, generated into `brand_values.rs` and `assets/brand*` by its
//! launcher. Upstream notices (NOTICE.md, the licences) stay unchanged.

include!("brand_values.rs");

/// The theme asked for in `LEVIAK_MENU_THEME` (the launcher's own), else the first.
pub fn palette() -> &'static Palette {
    static CHOSEN: std::sync::OnceLock<&'static Palette> = std::sync::OnceLock::new();
    CHOSEN.get_or_init(|| named(std::env::var("LEVIAK_MENU_THEME").ok().as_deref()))
}

fn named(theme: Option<&str>) -> &'static Palette {
    PALETTES.iter().find(|palette| Some(palette.name) == theme).unwrap_or(&PALETTES[FIRST_THEME])
}

pub fn window_title_wide() -> &'static [u16] {
    static WORDS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| WINDOW_TITLE.encode_utf16().chain([0]).collect())
}

/// The project's icon (multi-size ICO: 16 to 256 px, PNG frames), used as the
/// program's icon resource.
pub fn icon_file() -> Vec<u8> {
    include_bytes!("../assets/brand.ico").to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_a_multi_size_ico() {
        let ico = icon_file();
        assert_eq!(&ico[..4], &[0, 0, 1, 0], "ICO header");
        let images = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        assert!(images >= 4, "{images} images");
        for i in 0..images {
            let entry = &ico[6 + 16 * i..22 + 16 * i];
            let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let at = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            assert!(size > 0 && at + size <= ico.len(), "image {i} inside the file");
        }
    }

    #[test]
    fn a_theme_is_found_by_its_name_and_an_unknown_one_is_the_first() {
        for palette in PALETTES {
            assert_eq!(named(Some(palette.name)).name, palette.name);
            assert_eq!(palette.logo.len(), 128 * 128 * 4, "{}", palette.name);
        }
        for unknown in [None, Some(""), Some("christmas")] {
            assert_eq!(named(unknown).name, PALETTES[FIRST_THEME].name);
        }
    }

    #[test]
    fn the_names_are_there() {
        assert!(!WINDOW_TITLE.is_empty() && !PRODUCT_NAME.is_empty());
        // One line of the narrowest header.
        assert!(PRODUCT_NAME.chars().count() <= 24, "{PRODUCT_NAME}");
    }
}