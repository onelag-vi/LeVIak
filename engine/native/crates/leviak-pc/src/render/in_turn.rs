//! Plants that a car throws up in a field, drawn one after the other on AMD's RX 7000 cards.
//!
//! Players with an RX 7900 XT, XTX or GRE lose the card (0x887A0006) as soon as they drive fast through corn (issues 640 and 804, since 3.1.1). One
//! record with names (issue 490) stopped in a run of 22 draws of [`PLANTS`], a mesh program that Coroq found to be the plants a car throws up. Here
//! each of its draws waits for the one before it. The picture is the same, and no other program's draws wait. The finding and the way are Coroq's
//! (`020ea0c9`), by way of OreoFR in Mandy (`74ead144`), both GPL-3.0-or-later; written anew for this renderer. Neither they nor we have tried it on a
//! card that stops; at another program, ropes, waits between the draws did not help (quiet_orbit, issue 490).
//!
//! `LEVIAK_PC_PLANTS_IN_TURN`: `0` never, `1` on any card.
use std::sync::{Once, OnceLock};

use super::card::{self, Radeon};

const PLANTS: u64 = 0xb092_3317_5cb8_6373;

/// Whether a draw with the mesh program `mesh` waits for what was drawn before it.
pub(super) fn waits(mesh: Option<u64>) -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    static SAID: Once = Once::new();
    if mesh != Some(PLANTS) {
        return false;
    }
    let asked = *ASKED.get_or_init(|| asked(std::env::var("LEVIAK_PC_PLANTS_IN_TURN").ok().as_deref()));
    let waits = asked.unwrap_or_else(|| card::radeon() == Some(Radeon::Rdna3));
    SAID.call_once(|| {
        let how = if waits { "one after the other" } else { "as the engine asks" };
        tracing::info!("PC renderer: plants are thrown up in a field: they are drawn {how} (LEVIAK_PC_PLANTS_IN_TURN)");
    });
    waits
}

/// What the switch says: nothing where it is not there, or is another word.
fn asked(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::card::TEST_RADEON;
    use super::*;

    #[test]
    fn the_plants_alone_wait_and_only_on_an_rx_7000() {
        for (card, mesh, expected) in [
            (Radeon::Rdna3, Some(PLANTS), true),
            (Radeon::Rdna3, Some(0x7f7b_42a2_1c8e_68e3), false),
            (Radeon::Rdna3, None, false),
            (Radeon::Rdna2, Some(PLANTS), false),
            (Radeon::Later, Some(PLANTS), false),
        ] {
            TEST_RADEON.set(Some(card));
            assert_eq!(waits(mesh), expected, "{card:?} {mesh:x?}");
        }
        TEST_RADEON.set(None);
    }

    #[test]
    fn the_switch_is_nought_or_one() {
        assert_eq!([None, Some("0"), Some(" 1 "), Some("on")].map(asked), [None, Some(false), Some(true), None]);
    }
}
