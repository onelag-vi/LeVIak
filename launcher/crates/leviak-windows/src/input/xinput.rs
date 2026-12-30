//! The pads Windows gives through XInput: Xbox ones, and those whose driver passes for one.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use super::{
    A, B, CREATE, ControllerState, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW,
    X, Y, icons,
};

const SLOTS: usize = 4;
/// Asking for a pad that is not there takes long enough to matter each frame.
const RESCAN: Duration = Duration::from_secs(1);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct State {
    packet: u32,
    buttons: u16,
    triggers: [u8; 2],
    left: [i16; 2],
    right: [i16; 2],
}

#[link(name = "xinput1_4", kind = "raw-dylib")]
unsafe extern "system" {
    fn XInputGetState(slot: u32, state: *mut State) -> u32;
    fn XInputSetState(slot: u32, motors: *mut [u16; 2]) -> u32;
}

/// `XINPUT_GAMEPAD_*`, and what each is here.
const BUTTONS: [(u16, u32); 14] = [
    (0x1, UP),
    (0x2, DOWN),
    (0x4, LEFT),
    (0x8, RIGHT),
    (0x10, MENU),
    (0x20, VIEW),
    (0x40, LEFT_STICK),
    (0x80, RIGHT_STICK),
    (0x100, LEFT_SHOULDER),
    (0x200, RIGHT_SHOULDER),
    (0x1000, A),
    (0x2000, B),
    (0x4000, X),
    (0x8000, Y),
];

fn normalized(state: &State) -> ControllerState {
    let axis = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
    let buttons = BUTTONS.iter().filter(|(bit, _)| state.buttons & bit != 0).fold(0, |all, (_, b)| all | b);
    ControllerState {
        buttons,
        left_trigger: f32::from(state.triggers[0]) / 255.0,
        right_trigger: f32::from(state.triggers[1]) / 255.0,
        left_x: axis(state.left[0]),
        left_y: axis(state.left[1]),
        right_x: axis(state.right[0]),
        right_y: axis(state.right[1]),
        extras: if buttons & VIEW != 0 { CREATE } else { 0 },
    }
}

/// Whether someone plays with a pad: one that lies there, or passes for one, takes no seat.
#[derive(Clone, Copy, Default)]
enum Activity {
    #[default]
    Unread,
    Rest(ControllerState),
    Used,
}

impl Activity {
    fn observe(&mut self, state: ControllerState) {
        let axes = |s: ControllerState| [s.left_x, s.left_y, s.right_x, s.right_y, s.left_trigger, s.right_trigger];
        match *self {
            Self::Unread => *self = Self::Rest(state),
            Self::Rest(rest)
                if state.buttons & !rest.buttons != 0
                    || axes(state).into_iter().zip(axes(rest)).any(|(at, start)| (at - start).abs() > 0.3) =>
            {
                *self = Self::Used;
            }
            Self::Rest(ref mut rest) => rest.buttons &= state.buttons,
            Self::Used => {}
        }
    }
}

#[derive(Default)]
pub struct Controllers {
    ids: [Option<u64>; SLOTS],
    activity: [Activity; SLOTS],
    scanned: Option<Instant>,
    next_id: u64,
}

impl Controllers {
    /// The pads read the same whether or not the title's window has the focus.
    pub fn connected(&mut self, _focused: bool) -> Vec<(u64, ControllerState)> {
        self.poll(false)
    }

    /// Those of [`Self::connected`] that someone has touched.
    pub fn in_use(&mut self, _focused: bool) -> Vec<(u64, ControllerState)> {
        self.poll(true)
    }

    fn poll(&mut self, used_only: bool) -> Vec<(u64, ControllerState)> {
        let scan = self.scanned.is_none_or(|at| at.elapsed() >= RESCAN);
        if scan {
            self.scanned = Some(Instant::now());
        }
        let mut out = Vec::new();
        for (slot, id) in self.ids.iter_mut().enumerate() {
            if id.is_none() && !scan {
                continue;
            }
            let mut state = State::default();
            // SAFETY: a slot below 4 and a valid out-pointer.
            if unsafe { XInputGetState(slot as u32, &mut state) } != 0 {
                self.activity[slot] = Activity::Unread;
                if id.take().is_some() {
                    tracing::info!(slot, "XInput pad disconnected");
                }
                continue;
            }
            let id = *id.get_or_insert_with(|| {
                tracing::info!(slot, "XInput pad connected");
                self.next_id += 1;
                self.next_id - 1
            });
            let state = normalized(&state);
            let activity = &mut self.activity[slot];
            activity.observe(state);
            if !used_only || matches!(activity, Activity::Used) {
                out.push((id, state));
            }
        }
        out
    }

    /// A pad that fails to read is let go of at once.
    pub fn is_readable(&self, _id: u64) -> bool {
        true
    }

    /// XInput has no Create button.
    pub fn create_pressed<const N: usize>(&self, _seats: &[Option<u64>; N]) -> [bool; N] {
        [false; N]
    }

    /// Whether the prompts show PlayStation buttons. XInput says no maker, so only the player's choice does.
    pub fn is_sony(&self, _id: u64) -> bool {
        icons::shown(icons::Family::Xbox) == icons::Family::PlayStation
    }

    pub fn is_nintendo(&self, _id: u64) -> bool {
        icons::shown(icons::Family::Xbox) == icons::Family::Nintendo
    }

    pub fn rumble(&mut self, id: u64, low: u16, high: u16) {
        if let Some(slot) = self.ids.iter().position(|seated| *seated == Some(id)) {
            // SAFETY: a slot below 4 and its two motors' speeds.
            unsafe { XInputSetState(slot as u32, &mut [low, high]) };
        }
    }
}

const _: () = assert!(size_of::<State>() == 16 && size_of::<*mut c_void>() == 8);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pads_buttons_sticks_and_triggers_are_where_the_title_looks() {
        let state = State {
            packet: 1,
            buttons: 0x1000 | 0x8 | 0x10 | 0x200,
            triggers: [255, 0],
            left: [i16::MIN, i16::MAX],
            right: [0, -16384],
        };
        let got = normalized(&state);
        assert_eq!(got.buttons, A | RIGHT | MENU | RIGHT_SHOULDER);
        assert_eq!((got.left_trigger, got.right_trigger), (1.0, 0.0));
        assert_eq!((got.left_x, got.left_y, got.right_x), (-1.0, 1.0, 0.0));
        assert!((got.right_y + 0.5).abs() < 0.001);
    }

    #[test]
    fn a_pad_is_in_use_once_a_button_goes_down_or_a_stick_moves() {
        let rest = ControllerState { buttons: A, ..Default::default() };
        let cases = [
            ("as it was found", rest, false),
            ("held since before, let go", ControllerState::default(), false),
            ("a button", ControllerState { buttons: A | B, ..rest }, true),
            ("a stick that drifts", ControllerState { left_x: 0.1, ..rest }, false),
            ("a stick", ControllerState { left_x: 0.5, ..rest }, true),
        ];
        for (name, state, used) in cases {
            let mut activity = Activity::Unread;
            activity.observe(rest);
            activity.observe(state);
            assert_eq!(matches!(activity, Activity::Used), used, "{name}");
        }
    }

    #[test]
    fn a_seated_pad_keeps_its_id() {
        let mut pads = Controllers::default();
        let ids = |pads: &mut Controllers| pads.connected(true).iter().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids(&mut pads), ids(&mut pads));
    }
}
