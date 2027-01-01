//! The frame rate in a small box, while no panel says it (F4, the menu's "FPS at the top"): the small panel without its details, at the same place.
use std::sync::Arc;

use super::super::Pane;
use super::super::figures::Figures;
use super::small::Said;
use super::{Overlay, Says, look};
use crate::settings;

#[derive(Default)]
pub(in super::super) struct Line(Overlay);

impl Line {
    /// The box for a picture of this size; `full`: with a frame's time and the slowest hundredth of the last minute's. None: there is no frame yet, or
    /// it cannot be painted.
    pub(in super::super) fn pane(&mut self, numbers: &Figures, full: bool, picture: [u32; 2]) -> Option<Arc<Pane>> {
        let slow = numbers.slow.filter(|_| numbers.last.len() >= super::ENOUGH).map(|s| s[0]);
        let says = Says::Little(Said::of(Some(numbers.frame?), slow, numbers.shown, full));
        let painted = self.0.painted(says, look::now(), picture, settings::panel_scale(), !settings::panel_left());
        painted.inspect_err(|why| tracing::debug!("panels: the frame rate: {why}")).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_lies_where_the_small_panel_does() {
        assert!(Line::default().pane(&Figures::default(), true, [2560, 1440]).is_none());
        let numbers = Figures { frame: Some(16.9), shown: Some(118), slow: Some([20.0; 3]), last: vec![16.9; 200], ..Figures::default() };
        let pane = Line::default().pane(&numbers, false, [2560, 1440]).unwrap();
        let small = Overlay::default().painted(Says::Little(Said::of(Some(16.9), Some(20.0), Some(118), true)), look::now(), [2560, 1440], 1.0, false).unwrap();
        assert_eq!((pane.at, pane.size[1]), (small.at, small.size[1]));
        assert!(pane.size[0] < small.size[0]);
        let full = Line::default().pane(&numbers, true, [2560, 1440]).unwrap();
        assert_eq!((full.at, full.size, &full.texels), (small.at, small.size, &small.texels), "all of it is what the small panel says");
    }
}
