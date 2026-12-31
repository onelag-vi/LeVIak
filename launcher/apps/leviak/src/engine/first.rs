//! The settings a player starts with: the engine's shipped ones, lighter where the card's memory or the PC's ask for it, at a size that
//! suits the screen. All of it is the player's to change after.
//!
//! The tiers of the card follow the engine's `scripts/first-settings.ps1` (victory-bogdy, GPL-3.0-or-later). The one of the PC's memory
//! is ours: at 1920x1080 the title commits 14 GB, and up to 24 GB at 3840x2160.

use super::ini::Change;

/// What a first start goes by. What is not known asks for nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pc {
    /// The memory of the card and of the PC, in bytes.
    pub card: Option<u64>,
    pub ram: Option<u64>,
    /// The screen's own size.
    pub screen: Option<(u32, u32)>,
}

const GIB: u64 = 1 << 30;
/// The driver keeps a little of a card's memory, and the firmware some of the PC's: a card of 8 GB is under the first, one of 12 GB
/// under the second, and a PC of 16 GB under the last.
const SMALL_CARD: u64 = 19 * GIB / 2;
const MIDDLE_CARD: u64 = 29 * GIB / 2;
const SMALL_PC: u64 = 20 * GIB;
/// What the shipped settings draw at.
const SHIPPED: (u32, u32) = (2560, 1440);

impl Pc {
    pub fn small_card(&self) -> bool {
        self.card.is_some_and(|card| card > 0 && card < SMALL_CARD)
    }

    fn small(&self) -> bool {
        self.small_card() || self.ram.is_some_and(|ram| ram < SMALL_PC)
    }

    /// The size to start at, of those `offered`: the screen's own or the largest of its shape, but no more than 1440 lines, and 1080 on
    /// a PC or a card with little memory. More is the player's to choose.
    pub fn size(&self, offered: &[(u32, u32)]) -> Option<(u32, u32)> {
        let lines = if self.small() { 1080 } else { 1440 };
        let (width, height) = self.screen.unwrap_or(SHIPPED);
        let shape = |(width, height): (u32, u32)| f64::from(width) / f64::from(height.max(1));
        let screen = shape((width, height));
        offered
            .iter()
            .copied()
            .filter(|&size| size.0 <= width && size.1 <= height && size.1 <= lines && (shape(size) / screen - 1.0).abs() < 0.03)
            .max_by_key(|size| u64::from(size.0) * u64::from(size.1))
    }

    /// What differs from the shipped settings, at the size the player `picked` or the one this PC asks for.
    pub fn changes(&self, picked: Option<(u32, u32)>, offered: &[(u32, u32)]) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut put = |section: &str, key: &str, value: &str| changes.push((section.to_owned(), key.to_owned(), value.to_owned()));
        if let Some((width, height)) = picked.or_else(|| self.size(offered)) {
            put("picture", "resolution", &format!("{width}x{height}"));
        }
        if self.small_card() {
            put("picture", "upscaler_mode", "balanced");
            put("picture", "rt_preset", "lite");
        } else if self.small() || self.card.is_some_and(|card| card > 0 && card < MIDDLE_CARD) {
            put("picture", "upscaler_mode", "quality");
        } else {
            return changes;
        }
        put("untested", "texture_distance_all", "1");
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFFERED: [(u32, u32); 7] = [(3840, 2160), (3440, 1440), (2560, 1600), (2560, 1440), (2560, 1080), (1920, 1200), (1920, 1080)];

    fn pc(card: u64, ram: u64, screen: (u32, u32)) -> Pc {
        Pc { card: Some(card * GIB - GIB / 4), ram: Some(ram * GIB - GIB / 4), screen: Some(screen) }
    }

    fn said(changes: &[Change]) -> Vec<String> {
        changes.iter().map(|(_, key, value)| format!("{key}={value}")).collect()
    }

    #[test]
    fn a_pc_with_little_memory_starts_lighter() {
        assert_eq!(said(&pc(16, 32, (3840, 2160)).changes(None, &OFFERED)), ["resolution=2560x1440"]);
        assert_eq!(said(&pc(16, 16, (2560, 1440)).changes(None, &OFFERED)), ["resolution=1920x1080", "upscaler_mode=quality", "texture_distance_all=1"]);
        assert_eq!(said(&pc(12, 32, (2560, 1440)).changes(None, &OFFERED)), ["resolution=2560x1440", "upscaler_mode=quality", "texture_distance_all=1"]);
        let small = said(&pc(8, 16, (1920, 1080)).changes(None, &OFFERED));
        assert_eq!(small, ["resolution=1920x1080", "upscaler_mode=balanced", "rt_preset=lite", "texture_distance_all=1"]);
    }

    #[test]
    fn the_size_has_the_screens_shape_and_the_players_word_counts() {
        assert_eq!(pc(16, 32, (3440, 1440)).size(&OFFERED), Some((3440, 1440)));
        assert_eq!(pc(16, 16, (3440, 1440)).size(&OFFERED), Some((2560, 1080)));
        assert_eq!(pc(16, 32, (1366, 768)).size(&OFFERED), None, "a screen no size fits keeps the shipped one");
        assert_eq!(Pc::default().size(&OFFERED), Some((2560, 1440)), "nothing known");
        assert_eq!(said(&pc(16, 16, (3840, 2160)).changes(Some((3840, 2160)), &OFFERED))[0], "resolution=3840x2160");
    }
}
