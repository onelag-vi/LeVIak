//! Let the engine fade in near geometry and props streamed into view.
//! From recompdev/tequila 6c821b9a64, which adapted it from LarpSandwich Native by MochaMishu (GPL-3.0-or-later).
//!
//! +0x2628250 starts newly loaded objects at zero opacity if their level's bit is
//! set. The title clears that mask every frame. Keep intermediate levels 1–4 out
//! of it or the coarse roads and walls can remain over their replacements.

use super::title_code::{self, Site};

const NEAR: u8 = 1 << 0;
const PROPS: u8 = 1 << 5;

// mov dword ptr [rip + 0x5fa01b1], 0  (title+0x9df7330)
const MASK: (usize, &[u8], &[u8]) = (
    0x3E5_7175,
    &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, 0, 0, 0, 0],
    &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, NEAR | PROPS, 0, 0, 0],
);
// add ecx, 51 -> add ecx, 17. The engine still owns the far model and camera cuts.
const STEP: (usize, &[u8], &[u8]) = (0x262_865B, &[0x83, 0xC1, 0x33], &[0x83, 0xC1, 0x11]);

fn wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no" | "engine" | "game" | "stock" | ""
        )
    })
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
unsafe fn put_in(base: usize) -> Result<(), String> {
    let sites = [STEP, MASK];
    // SAFETY: by contract. Both are compared before either is written.
    unsafe {
        title_code::compare(base, &sites.map(|(at, bytes, _)| Site { at, bytes }).each_ref())?;
        for (at, old, new) in sites {
            leviak_loader::patch(base + at, old, new).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// # Safety
/// As for [`put_in`].
pub(super) unsafe fn install(base: usize) {
    if !wanted(std::env::var("LEVIAK_FADE_IN").ok().as_deref()) {
        tracing::info!("the engine: things that come near appear as the game has it (LEVIAK_FADE_IN)");
        return;
    }
    // SAFETY: by contract.
    match unsafe { put_in(base) } {
        Ok(()) => tracing::info!("the engine: things that come near fade in over 15 frames"),
        Err(why) => tracing::warn!("the engine: things that come near appear at once: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::title_code::image::Image;
    use super::*;

    #[test]
    fn defaults_on_and_respects_rollback() {
        assert_eq!([None, Some("1"), Some("on"), Some("0"), Some(" Engine "), Some("off")].map(wanted), [true, true, true, false, false, false]);
    }

    #[test]
    fn only_the_immediates_change_and_both_instructions_must_match() {
        assert_eq!(MASK.2[6..], [0b10_0001, 0, 0, 0]);
        assert_eq!((MASK.1.len(), &MASK.1[..6]), (MASK.2.len(), &MASK.2[..6]));
        assert_eq!(MASK.0 + MASK.1.len() + u32::from_le_bytes(MASK.1[2..6].try_into().unwrap()) as usize, 0x9DF_7330);
        assert_eq!(STEP.1[..2], STEP.2[..2]);
        assert_eq!((STEP.1[2] * 5, STEP.2[2] * 15), (255, 255));
        let [step, mask] = [STEP, MASK].map(|(at, bytes, _)| Site { at, bytes });
        let image = Image::new(&[&step, &mask]);
        image.refuses_other_code(&[&step, &mask], put_in);
        // SAFETY: an image of the test's own, which nobody runs.
        unsafe { put_in(image.base) }.unwrap();
        for (at, _, new) in [STEP, MASK] {
            assert_eq!(image.read(at, new.len()), new);
        }
    }
}
