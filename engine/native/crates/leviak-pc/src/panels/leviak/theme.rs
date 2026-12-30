//! The colours of the F10 menu, the F9 panel, the cards and the opening: the launcher's (its `palettes.slint`), one set a theme (`crate::branding`).
//!
//! The names are the engine's own, kept so that its changes still apply; they are the first theme's values, and [`shown`] gives the chosen theme's as a
//! scene is drawn.
pub type Rgb = [u8; 3];

pub mod neon {
    use super::Rgb;

    const FIRST: &crate::branding::Palette = &crate::branding::PALETTES[crate::branding::FIRST_THEME];

    /// The page, everywhere behind the cards.
    pub const GROUND: Rgb = FIRST.ground;
    pub const GROUND_TOP: Rgb = GROUND;
    pub const SIDE: Rgb = GROUND;
    pub const SHEEN: Rgb = GROUND;
    /// A card on it.
    pub const CARD: Rgb = FIRST.card;
    pub const CARD_TOP: Rgb = CARD;
    /// The chosen row or category.
    pub const CARD_LIFT: Rgb = FIRST.card_lift;
    pub const CARBON_DARK: Rgb = CARD_LIFT;
    pub const CARBON_LIGHT: Rgb = CARD_LIFT;
    /// A value's box, a key's cap; and the same while in use.
    pub const CONTROL: Rgb = FIRST.control;
    pub const CONTROL_LIFT: Rgb = FIRST.control_lift;
    /// What is not filled of a bar.
    pub const TRACK: Rgb = CONTROL_LIFT;
    pub const LINE: Rgb = FIRST.line;
    pub const LINE_SOFT: Rgb = FIRST.line_soft;
    pub const EDGE: Rgb = LINE;
    /// Icons, outlines and what a bar shows that nobody set.
    pub const STEEL_DARK: Rgb = FIRST.graph;
    pub const STEEL: Rgb = FIRST.dim;
    pub const STEEL_LIGHT: Rgb = FIRST.title;
    pub const IVORY: Rgb = FIRST.title;
    pub const TEXT: Rgb = FIRST.title;
    pub const DIM: Rgb = FIRST.dim;
    pub const GOLD: Rgb = [0xFF, 0xC7, 0x66];
    /// Fills and lines only: as text it is too dark, see [`LINK`].
    pub const ACCENT: Rgb = FIRST.accent;
    pub const ACCENT_DEEP: Rgb = ACCENT;
    pub const PINK: Rgb = ACCENT;
    /// Where a bar's gradient ends.
    pub const ACCENT_END: Rgb = FIRST.accent_end;
    /// The accent as text.
    pub const LINK: Rgb = FIRST.accent_text;
    pub const CYAN: Rgb = DIM;
    pub const VIOLET: Rgb = [0x7F, 0xA2, 0xF0];
    pub const MINT: Rgb = [0x4C, 0xC3, 0x8A];
    pub const AMBER: Rgb = [0xFF, 0xC7, 0x66];
    pub const RED: Rgb = [0xFF, 0x7A, 0x7A];

    // The F9 panel.
    pub const HUD_LABEL: Rgb = DIM;
    pub const HUD_NOTE: Rgb = DIM;
    pub const HUD_STILL: Rgb = DIM;
    pub const HUD_STEEL: Rgb = FIRST.graph;
    pub const HUD_METAL: Rgb = FIRST.graph;
    pub const HUD_FULL: Rgb = AMBER;

    // Its memory bar: hues apart from one another, the same in every theme.
    pub const POOL_STREAMED: Rgb = [0xE0, 0x44, 0x5A];
    pub const POOL_TEXTURES: Rgb = [0xF2, 0x9E, 0x5C];
    pub const POOL_GEOMETRY: Rgb = VIOLET;
    pub const POOL_BIND: Rgb = [45, 212, 191];
    pub const POOL_FRAME_GEN: Rgb = [176, 124, 222];
    pub const POOL_SHARPEN: Rgb = [134, 239, 172];
    pub const POOL_RAY_RECONSTRUCTION: Rgb = [129, 140, 248];
    pub const POOL_UPLOAD: Rgb = [163, 230, 53];
    pub const POOL_READ_BACK: Rgb = [214, 178, 138];
    pub const POOL_DIAGNOSTICS: Rgb = [168, 159, 150];
    pub const POOL_ALIAS: Rgb = [245, 210, 122];
    pub const POOL_FREE: Rgb = [0x4A, 0x41, 0x45];
    pub const POOL_OTHER: Rgb = [0x72, 0x68, 0x6C];
}

/// `colour` in the chosen theme: its counterpart for one of [`neon`]'s that a theme sets, any other as it is.
pub fn shown(colour: Rgb) -> Rgb {
    in_theme(colour, crate::branding::palette())
}

pub(super) fn in_theme(colour: Rgb, theme: &crate::branding::Palette) -> Rgb {
    let of = |p: &crate::branding::Palette| {
        [p.accent, p.accent_end, p.accent_text, p.title, p.ground, p.card, p.card_lift, p.control, p.control_lift, p.line, p.line_soft, p.dim, p.graph]
    };
    let first = of(&crate::branding::PALETTES[crate::branding::FIRST_THEME]);
    first.iter().position(|&c| c == colour).map_or(colour, |at| of(theme)[at])
}

/// The WCAG contrast ratio of `a` on `b`.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let luminance = |c: Rgb| {
        let lin = |v: u8| {
            let c = f32::from(v) / 255.0;
            if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_has_its_own_colours_and_keeps_the_others() {
        use neon::*;
        for theme in crate::branding::PALETTES {
            assert_eq!(in_theme(ACCENT, theme), theme.accent);
            assert_eq!(in_theme(ACCENT_END, theme), theme.accent_end);
            assert_eq!(in_theme(LINK, theme), theme.accent_text);
            assert_eq!(in_theme(TRACK, theme), theme.control_lift);
            assert_eq!(in_theme(LINE_SOFT, theme), theme.line_soft);
            for fixed in [AMBER, MINT, RED, POOL_STREAMED, [255, 255, 255]] {
                assert_eq!(in_theme(fixed, theme), fixed);
            }
        }
    }

    #[test]
    fn text_keeps_aa_contrast_on_its_grounds() {
        use neon::*;
        let grounds = [GROUND, CARD, CARD_LIFT, CONTROL, CONTROL_LIFT];
        for (theme, ground) in crate::branding::PALETTES.iter().flat_map(|theme| grounds.map(|ground| (theme, ground))) {
            for (name, text) in [("ivory", IVORY), ("dim", DIM), ("gold", GOLD), ("link", LINK), ("mint", MINT), ("amber", AMBER), ("red", RED)] {
                let ratio = contrast(in_theme(text, theme), in_theme(ground, theme));
                assert!(ratio >= 4.5, "{}: {name} on {ground:?}: {ratio:.2}", theme.name);
            }
        }
    }
}
