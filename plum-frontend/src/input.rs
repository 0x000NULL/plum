//! Keyboard (minifb) and gamepad (gilrs) -> pad 1's button mask; the gamepads themselves are
//! `basket_app::pads` (one port, `Ports::Assigned`).
//!
//! [`MD_BUTTONS`] describes the twelve buttons to the generic input code in the controller's own
//! bit order (`Genesis::set_buttons`: UP DOWN LEFT RIGHT B C A START, then Z Y X MODE, bit 0 to
//! 11). The live layouts are `ui::input::KeyMap` and `ui::input::PadMap`; the tables here are
//! their defaults. X, Y, Z and MODE are the 6-button pad's: the 3-button pad plum-core reads
//! until M5 has none, but they keep a binding so the mask stays whole (CORE-ABI v1.3's 12 bits).

use crate::ui::input::{ButtonSet, KeyMap, MenuRoles, PadMap};
use gilrs::Button;
use minifb::Key;

pub const UP: u16 = 1 << 0;
pub const DOWN: u16 = 1 << 1;
pub const LEFT: u16 = 1 << 2;
pub const RIGHT: u16 = 1 << 3;
pub const B: u16 = 1 << 4;
pub const C: u16 = 1 << 5;
pub const A: u16 = 1 << 6;
pub const START: u16 = 1 << 7;
pub const Z: u16 = 1 << 8;
pub const Y: u16 = 1 << 9;
pub const X: u16 = 1 << 10;
pub const MODE: u16 = 1 << 11;

/// Every button bit.
pub const ALL: u16 = 0x0FFF;

/// The names plum-test's input scripts use (`plum_test::button_bit`), in bit order.
pub const NAMES: [&str; 12] = ["UP", "DOWN", "LEFT", "RIGHT", "B", "C", "A", "START", "Z", "Y", "X", "MODE"];

/// The console's buttons, ordered as the mask's bits, and the ones the menus use: B confirms
/// (the bottom face button, under the keyboard's X as on the other fruits), C backs out, X and Z
/// turn pages, START starts.
pub const MD_BUTTONS: ButtonSet = ButtonSet {
    names: &NAMES,
    bits: &[UP, DOWN, LEFT, RIGHT, B, C, A, START, Z, Y, X, MODE],
    roles: MenuRoles { up: UP, down: DOWN, left: LEFT, right: RIGHT, confirm: B, back: C, prev_page: X, next_page: Z, start: START },
};

/// The button bit of a button name, as the generic code wants it.
pub fn bit(name: &str) -> u16 {
    NAMES.iter().position(|n| n.eq_ignore_ascii_case(name)).map(|i| MD_BUTTONS.bits[i]).unwrap_or(0)
}

pub fn default_keymap() -> KeyMap {
    KeyMap::new(MD_BUTTONS, KEYBOARD_MAP)
}

pub fn default_padmap() -> PadMap {
    PadMap::new(MD_BUTTONS, GAMEPAD_MAP)
}

/// Default keyboard layout, the pad's rows as they sit: Z X C = A B C, A S D = X Y Z; Enter =
/// START, Right Shift = MODE; arrows.
pub const KEYBOARD_MAP: &[(Key, u16)] = &[
    (Key::Up, UP),
    (Key::Down, DOWN),
    (Key::Left, LEFT),
    (Key::Right, RIGHT),
    (Key::X, B),
    (Key::C, C),
    (Key::Z, A),
    (Key::Enter, START),
    (Key::D, Z),
    (Key::S, Y),
    (Key::A, X),
    (Key::RightShift, MODE),
];

/// Default gamepad layout: the bottom row A B C on West, South, East (left to right, as on the
/// Genesis pad), the top row X Y Z on the left bumper, North and the right bumper; Start, and
/// MODE on Select (Back).
pub const GAMEPAD_MAP: &[(Button, u16)] = &[
    (Button::DPadUp, UP),
    (Button::DPadDown, DOWN),
    (Button::DPadLeft, LEFT),
    (Button::DPadRight, RIGHT),
    (Button::South, B),
    (Button::East, C),
    (Button::West, A),
    (Button::Start, START),
    (Button::RightTrigger, Z),
    (Button::North, Y),
    (Button::LeftTrigger, X),
    (Button::Select, MODE),
];

/// How long MODE+START must be held to open the pause menu from a pad.
pub const PAD_PAUSE_HOLD: std::time::Duration = std::time::Duration::from_secs(1);

/// The controller route to the pause menu (the Fruit Basket couch convention): the Guide button,
/// or MODE+START held for [`PAD_PAUSE_HOLD`]. The hold fires once; both buttons must be released
/// before it can fire again. The game still sees them.
#[derive(Debug, Default)]
pub struct PadPause {
    held_since: Option<std::time::Instant>,
    fired: bool,
}

impl PadPause {
    /// `pad_pressed`: pad buttons that went down this frame; `mask`: the buttons held now. True
    /// when the pause menu should toggle.
    pub fn update(&mut self, pad_pressed: &[Button], mask: u16, now: std::time::Instant) -> bool {
        let combo = MODE | START;
        let mut toggle = pad_pressed.contains(&Button::Mode);
        if mask & combo == combo {
            let since = *self.held_since.get_or_insert(now);
            if !self.fired && now.duration_since(since) >= PAD_PAUSE_HOLD {
                self.fired = true;
                toggle = true;
            }
        } else {
            self.held_since = None;
            self.fired = false;
        }
        toggle
    }
}

/// Drop simultaneous opposite directions (possible when keyboard and pad disagree); the
/// console's pad cannot report them and some games misbehave.
pub fn sanitize(mask: u16) -> u16 {
    let mut m = mask & ALL;
    if m & (LEFT | RIGHT) == (LEFT | RIGHT) {
        m &= !(LEFT | RIGHT);
    }
    if m & (UP | DOWN) == (UP | DOWN) {
        m &= !(UP | DOWN);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use basket_app::pads::stick_to_dpad;

    const ROLES: &MenuRoles = &MD_BUTTONS.roles;

    #[test]
    fn pad_pause_is_guide_or_a_one_second_mode_start_hold() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let combo = MODE | START;
        let mut p = PadPause::default();
        assert!(p.update(&[Button::Mode], 0, at(0)), "Guide toggles at once");
        assert!(!p.update(&[], 0, at(16)));
        assert!(!p.update(&[], combo, at(100)));
        assert!(!p.update(&[], combo | B, at(1099)));
        assert!(p.update(&[], combo, at(1100)), "a 1 s hold fires");
        assert!(!p.update(&[], combo, at(3000)), "once per hold");
        assert!(!p.update(&[], START, at(3016)));
        assert!(!p.update(&[], combo, at(3600)));
        assert!(p.update(&[], combo, at(4600)), "release, then hold again");
    }

    #[test]
    fn the_set_is_the_controllers_bit_order() {
        assert_eq!(MD_BUTTONS.names.len(), MD_BUTTONS.bits.len());
        for (n, b) in MD_BUTTONS.names.iter().zip(MD_BUTTONS.bits) {
            assert_eq!(bit(n), *b, "{n}");
            assert_eq!(plum_test::button_bit(n), Some(*b), "{n}: as plum-test's input scripts name it");
        }
        assert!(MD_BUTTONS.bits.iter().enumerate().all(|(i, b)| *b == 1 << i), "the mask's bit order");
        assert_eq!(MD_BUTTONS.bits.iter().fold(0, |m, b| m | b), ALL);
        assert_eq!(bit("nonsense"), 0);
    }

    #[test]
    fn default_maps_match_the_tables_and_never_take_a_hotkey() {
        let m = default_keymap();
        for (k, b) in
            [(Key::Z, A), (Key::X, B), (Key::C, C), (Key::A, X), (Key::S, Y), (Key::D, Z), (Key::Enter, START), (Key::RightShift, MODE)]
        {
            assert_eq!(m.key_for(b), k);
        }
        assert_eq!(m.mask(|k| matches!(k, Key::X | Key::Left)), B | LEFT);
        for k in &m.keys {
            assert!(!crate::debug_ui::HOTKEYS.iter().any(|(h, _)| h == k), "{k:?} is a hotkey");
        }
        let p = default_padmap();
        assert_eq!((p.button_for(A), p.button_for(B), p.button_for(C)), (Button::West, Button::South, Button::East));
        assert_eq!((p.button_for(X), p.button_for(Y), p.button_for(Z)), (Button::LeftTrigger, Button::North, Button::RightTrigger));
        assert_eq!(p.mask(|b| matches!(b, Button::South | Button::DPadLeft)), B | LEFT);
        // the menus: B (keyboard X) confirms, C backs out, X/Z page, START starts
        let acts = crate::ui::input::actions(&m, &[Key::X, Key::C, Key::A, Key::D, Key::Enter], &[Key::Up], 0, 0);
        use crate::ui::input::Action::*;
        assert_eq!(acts, vec![Up, Confirm, Back, PrevPage, NextPage, Start]);
    }

    #[test]
    fn stick_mapping() {
        assert_eq!(stick_to_dpad(0.0, 0.0, 0.5, ROLES), 0);
        assert_eq!(stick_to_dpad(1.0, 0.0, 0.5, ROLES), RIGHT);
        assert_eq!(stick_to_dpad(-0.6, 0.9, 0.5, ROLES), LEFT | UP);
        assert_eq!(stick_to_dpad(0.0, -1.0, 0.5, ROLES), DOWN);
    }

    #[test]
    fn sanitize_opposites() {
        assert_eq!(sanitize(LEFT | RIGHT | B), B);
        assert_eq!(sanitize(UP | DOWN | LEFT), LEFT);
        assert_eq!(sanitize(0xFFFF), ALL & !(LEFT | RIGHT | UP | DOWN));
    }
}
