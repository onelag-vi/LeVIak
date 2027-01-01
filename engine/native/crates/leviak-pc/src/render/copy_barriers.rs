//! Whether lists on a queue that only copies have barriers in them.
//!
//! In several of the engines before this one a global barrier on such a queue stopped the copy engine of AMD's cards (0x887A0006). Whether it does so
//! here nobody has shown. It is not needed: Direct3D has all of a list be done and seen before the next `ExecuteCommandLists` on that queue begins, so
//! what builds on a copy goes into a later list. By itself so for the files' textures on AMD's cards ([`super::files_card`]), and nowhere for what the
//! processor writes on a PC without Resizable BAR ([`super::carry`]), where it can take many lists. `LEVIAK_PC_COPY_BARRIERS`: `0` no barriers for either
//! on any card, `1` barriers as before. (The finding is mynzjerko's, `cf59e51`, by way of underlight3d in Mandy, `00899e89` and `42d88167`, all
//! GPL-3.0-or-later; written anew for this renderer.)
use std::sync::OnceLock;

fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| said(std::env::var("LEVIAK_PC_COPY_BARRIERS").ok().as_deref()))
}

fn said(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// In the lists that copy the files' textures.
pub(super) fn of_files() -> bool {
    asked().unwrap_or_else(|| super::card::radeon().is_none())
}

/// In the lists that copy what the processor writes.
pub(super) fn of_writes() -> bool {
    asked().unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::super::card::{Radeon, TEST_RADEON};
    use super::*;

    #[test]
    fn the_files_lists_have_none_on_amds_cards() {
        assert_eq!([None, Some("0"), Some(" 1"), Some("yes")].map(said), [None, Some(false), Some(true), None]);
        assert!(of_files(), "another maker's card");
        for card in [Radeon::Rdna2, Radeon::Rdna3, Radeon::Later] {
            TEST_RADEON.set(Some(card));
            assert!(!of_files() && of_writes(), "{card:?}");
        }
        TEST_RADEON.set(None);
    }
}
