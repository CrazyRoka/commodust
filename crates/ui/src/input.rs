use std::collections::{HashMap, HashSet};

use ::keyboard::C64Key;
use iced::keyboard::key::Code;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardEvent {
    None,
    Restore,
    One(C64Key),
    Two(C64Key, C64Key),
}

pub struct KeyboardMapper {
    host_keys: HashSet<Code>,
    keys: HashMap<C64Key, u8>,
    restore: bool,
}

impl KeyboardMapper {
    pub fn new() -> Self {
        Self {
            host_keys: HashSet::new(),
            keys: HashMap::new(),
            restore: false,
        }
    }

    pub fn handle_key_pressed(&mut self, code: Code) -> KeyboardEvent {
        match map_keycode(code) {
            KeyboardEvent::None => KeyboardEvent::None,
            KeyboardEvent::Restore => {
                if !self.restore {
                    self.restore = true;
                    KeyboardEvent::Restore
                } else {
                    KeyboardEvent::None
                }
            }
            KeyboardEvent::One(key) => {
                if self.host_keys.insert(code) {
                    let value = self.keys.entry(key).or_insert(0);
                    *value += 1;

                    if *value == 1 {
                        KeyboardEvent::One(key)
                    } else {
                        KeyboardEvent::None
                    }
                } else {
                    KeyboardEvent::None
                }
            }
            KeyboardEvent::Two(key1, key2) => {
                if self.host_keys.insert(code) {
                    let value1 = {
                        let value = self.keys.entry(key1).or_insert(0);
                        *value += 1;
                        *value
                    };
                    let value2 = {
                        let value = self.keys.entry(key2).or_insert(0);
                        *value += 1;
                        *value
                    };

                    if value1 == 1 && value2 == 1 {
                        KeyboardEvent::Two(key1, key2)
                    } else if value1 == 1 {
                        KeyboardEvent::One(key1)
                    } else if value2 == 1 {
                        KeyboardEvent::One(key2)
                    } else {
                        KeyboardEvent::None
                    }
                } else {
                    KeyboardEvent::None
                }
            }
        }
    }

    pub fn handle_key_released(&mut self, code: Code) -> KeyboardEvent {
        match map_keycode(code) {
            KeyboardEvent::None => KeyboardEvent::None,
            KeyboardEvent::Restore => {
                if self.restore {
                    self.restore = false;
                    KeyboardEvent::Restore
                } else {
                    KeyboardEvent::None
                }
            }
            KeyboardEvent::One(key) => {
                if self.host_keys.remove(&code) {
                    let value = self.keys.entry(key).or_insert(0);
                    *value -= 1;

                    if *value == 0 {
                        KeyboardEvent::One(key)
                    } else {
                        KeyboardEvent::None
                    }
                } else {
                    KeyboardEvent::None
                }
            }
            KeyboardEvent::Two(key1, key2) => {
                if self.host_keys.remove(&code) {
                    let value1 = {
                        let value = self.keys.entry(key1).or_insert(0);
                        *value -= 1;
                        *value
                    };
                    let value2 = {
                        let value = self.keys.entry(key2).or_insert(0);
                        *value -= 1;
                        *value
                    };

                    if value1 == 0 && value2 == 0 {
                        KeyboardEvent::Two(key1, key2)
                    } else if value1 == 0 {
                        KeyboardEvent::One(key1)
                    } else if value2 == 0 {
                        KeyboardEvent::One(key2)
                    } else {
                        KeyboardEvent::None
                    }
                } else {
                    KeyboardEvent::None
                }
            }
        }
    }
}

fn map_keycode(code: Code) -> KeyboardEvent {
    match code {
        Code::Enter | Code::NumpadEnter => KeyboardEvent::One(C64Key::Return),
        Code::Space => KeyboardEvent::One(C64Key::Space),
        Code::Backspace => KeyboardEvent::One(C64Key::Del),
        Code::ShiftLeft => KeyboardEvent::One(C64Key::LeftShift),
        Code::ShiftRight => KeyboardEvent::One(C64Key::RightShift),
        Code::ControlLeft | Code::ControlRight => KeyboardEvent::One(C64Key::Ctrl),
        Code::Escape => KeyboardEvent::One(C64Key::RunStop),
        Code::Home => KeyboardEvent::One(C64Key::Home),

        // Letters
        Code::KeyA => KeyboardEvent::One(C64Key::A),
        Code::KeyB => KeyboardEvent::One(C64Key::B),
        Code::KeyC => KeyboardEvent::One(C64Key::C),
        Code::KeyD => KeyboardEvent::One(C64Key::D),
        Code::KeyE => KeyboardEvent::One(C64Key::E),
        Code::KeyF => KeyboardEvent::One(C64Key::F),
        Code::KeyG => KeyboardEvent::One(C64Key::G),
        Code::KeyH => KeyboardEvent::One(C64Key::H),
        Code::KeyI => KeyboardEvent::One(C64Key::I),
        Code::KeyJ => KeyboardEvent::One(C64Key::J),
        Code::KeyK => KeyboardEvent::One(C64Key::K),
        Code::KeyL => KeyboardEvent::One(C64Key::L),
        Code::KeyM => KeyboardEvent::One(C64Key::M),
        Code::KeyN => KeyboardEvent::One(C64Key::N),
        Code::KeyO => KeyboardEvent::One(C64Key::O),
        Code::KeyP => KeyboardEvent::One(C64Key::P),
        Code::KeyQ => KeyboardEvent::One(C64Key::Q),
        Code::KeyR => KeyboardEvent::One(C64Key::R),
        Code::KeyS => KeyboardEvent::One(C64Key::S),
        Code::KeyT => KeyboardEvent::One(C64Key::T),
        Code::KeyU => KeyboardEvent::One(C64Key::U),
        Code::KeyV => KeyboardEvent::One(C64Key::V),
        Code::KeyW => KeyboardEvent::One(C64Key::W),
        Code::KeyX => KeyboardEvent::One(C64Key::X),
        Code::KeyY => KeyboardEvent::One(C64Key::Y),
        Code::KeyZ => KeyboardEvent::One(C64Key::Z),

        // Digits
        Code::Digit0 => KeyboardEvent::One(C64Key::Zero),
        Code::Digit1 => KeyboardEvent::One(C64Key::One),
        Code::Digit2 => KeyboardEvent::One(C64Key::Two),
        Code::Digit3 => KeyboardEvent::One(C64Key::Three),
        Code::Digit4 => KeyboardEvent::One(C64Key::Four),
        Code::Digit5 => KeyboardEvent::One(C64Key::Five),
        Code::Digit6 => KeyboardEvent::One(C64Key::Six),
        Code::Digit7 => KeyboardEvent::One(C64Key::Seven),
        Code::Digit8 => KeyboardEvent::One(C64Key::Eight),
        Code::Digit9 => KeyboardEvent::One(C64Key::Nine),

        // Symbols
        Code::Equal => KeyboardEvent::One(C64Key::Equal),
        Code::Minus => KeyboardEvent::One(C64Key::Minus),
        Code::NumpadAdd => KeyboardEvent::One(C64Key::Plus),
        Code::Comma => KeyboardEvent::One(C64Key::Comma),
        Code::Period => KeyboardEvent::One(C64Key::Dot),
        Code::Slash => KeyboardEvent::One(C64Key::Slash),
        Code::Semicolon => KeyboardEvent::One(C64Key::Colon),
        Code::Quote => KeyboardEvent::One(C64Key::Semicolon),
        Code::Tab | Code::AltLeft => KeyboardEvent::One(C64Key::CEqual),
        Code::Backquote => KeyboardEvent::One(C64Key::ArrowLeft),
        Code::BracketLeft => KeyboardEvent::One(C64Key::At),
        Code::BracketRight | Code::NumpadMultiply => KeyboardEvent::One(C64Key::Star),
        Code::Backslash => KeyboardEvent::One(C64Key::ArrowUp),
        Code::Insert => KeyboardEvent::One(C64Key::Pound),
        Code::End => KeyboardEvent::One(C64Key::Plus),

        // Function Keys
        Code::F1 => KeyboardEvent::One(C64Key::F1),
        Code::F2 => KeyboardEvent::Two(C64Key::F1, C64Key::LeftShift),
        Code::F3 => KeyboardEvent::One(C64Key::F3),
        Code::F4 => KeyboardEvent::Two(C64Key::F3, C64Key::LeftShift),
        Code::F5 => KeyboardEvent::One(C64Key::F5),
        Code::F6 => KeyboardEvent::Two(C64Key::F5, C64Key::LeftShift),
        Code::F7 => KeyboardEvent::One(C64Key::F7),
        Code::F8 => KeyboardEvent::Two(C64Key::F7, C64Key::LeftShift),

        // Cursor
        Code::ArrowUp => KeyboardEvent::Two(C64Key::CrsrVertical, C64Key::LeftShift),
        Code::ArrowDown => KeyboardEvent::One(C64Key::CrsrVertical),
        Code::ArrowLeft => KeyboardEvent::Two(C64Key::CrsrHorizontal, C64Key::LeftShift),
        Code::ArrowRight => KeyboardEvent::One(C64Key::CrsrHorizontal),

        // Restore
        Code::PageUp => KeyboardEvent::Restore,

        _ => KeyboardEvent::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::keyboard::Keyboard;

    struct TestHarness {
        mapper: KeyboardMapper,
        kbd: Keyboard,
        restore: bool,
    }

    impl TestHarness {
        fn new() -> Self {
            Self {
                mapper: KeyboardMapper::new(),
                kbd: Keyboard::new(),
                restore: false,
            }
        }

        fn apply_pressed(&mut self, event: KeyboardEvent) -> KeyboardEvent {
            match event {
                KeyboardEvent::None => {}
                KeyboardEvent::Restore => self.restore = true,
                KeyboardEvent::One(k) => self.kbd.press_key(&k),
                KeyboardEvent::Two(k1, k2) => {
                    self.kbd.press_key(&k1);
                    self.kbd.press_key(&k2);
                }
            }
            event
        }

        fn apply_released(&mut self, event: KeyboardEvent) -> KeyboardEvent {
            match event {
                KeyboardEvent::None => {}
                KeyboardEvent::Restore => self.restore = false,
                KeyboardEvent::One(k) => self.kbd.release_key(&k),
                KeyboardEvent::Two(k1, k2) => {
                    self.kbd.release_key(&k1);
                    self.kbd.release_key(&k2);
                }
            }
            event
        }

        fn press(&mut self, code: Code) -> KeyboardEvent {
            let event = self.mapper.handle_key_pressed(code);
            self.apply_pressed(event)
        }

        fn release(&mut self, code: Code) -> KeyboardEvent {
            let event = self.mapper.handle_key_released(code);
            self.apply_released(event)
        }

        fn any_shift_pressed(&self) -> bool {
            self.kbd.is_pressed(&C64Key::LeftShift) || self.kbd.is_pressed(&C64Key::RightShift)
        }

        fn pressed_keys(&self) -> Vec<C64Key> {
            C64Key::ALL_KEYS
                .iter()
                .copied()
                .filter(|k| self.kbd.is_pressed(k))
                .collect()
        }
    }

    #[test]
    fn unshifted_cursor_and_odd_function_keys_do_not_press_shift() {
        let cases = [
            (Code::ArrowDown, C64Key::CrsrVertical),
            (Code::ArrowRight, C64Key::CrsrHorizontal),
            (Code::F1, C64Key::F1),
            (Code::F3, C64Key::F3),
            (Code::F5, C64Key::F5),
            (Code::F7, C64Key::F7),
        ];

        let mut h = TestHarness::new();
        for (code, expected) in cases {
            h.press(code);
            assert!(
                h.kbd.is_pressed(&expected),
                "{code:?} must press {expected:?}"
            );
            assert!(!h.any_shift_pressed(), "{code:?} must not press Shift");

            h.release(code);
            assert!(
                h.pressed_keys().is_empty(),
                "releasing {code:?} must leave no keys pressed"
            );
        }
    }

    #[test]
    fn shifted_cursor_and_even_function_keys_synthesize_shift() {
        let cases = [
            (Code::ArrowUp, C64Key::CrsrVertical),
            (Code::ArrowLeft, C64Key::CrsrHorizontal),
            (Code::F2, C64Key::F1),
            (Code::F4, C64Key::F3),
            (Code::F6, C64Key::F5),
            (Code::F8, C64Key::F7),
        ];

        let mut h = TestHarness::new();
        for (code, expected_base) in cases {
            h.press(code);
            assert!(
                h.kbd.is_pressed(&expected_base),
                "{code:?} must press base key {expected_base:?}"
            );
            assert!(h.any_shift_pressed(), "{code:?} must synthesize Shift");

            h.release(code);
            assert!(
                h.pressed_keys().is_empty(),
                "releasing {code:?} must release both {expected_base:?} and synthetic Shift"
            );
        }
    }

    #[test]
    fn releasing_shifted_key_does_not_clobber_held_physical_shift() {
        let mut h = TestHarness::new();

        // Hold physical LeftShift, then tap ArrowUp.
        h.press(Code::ShiftLeft);
        h.press(Code::ArrowUp);
        assert!(h.kbd.is_pressed(&C64Key::LeftShift));
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));

        h.release(Code::ArrowUp);
        assert!(!h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(
            h.kbd.is_pressed(&C64Key::LeftShift),
            "Physical LeftShift must stay pressed after releasing ArrowUp"
        );

        h.release(Code::ShiftLeft);
        assert!(h.pressed_keys().is_empty());

        // Reverse order: hold ArrowUp, tap physical LeftShift, release LeftShift first.
        h.press(Code::ArrowUp);
        h.press(Code::ShiftLeft);
        h.release(Code::ShiftLeft);
        assert!(
            h.any_shift_pressed(),
            "Synthetic Shift must remain pressed while ArrowUp is still held"
        );
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));

        h.release(Code::ArrowUp);
        assert!(h.pressed_keys().is_empty());
    }

    #[test]
    fn simultaneous_shifted_keys_keep_shift_until_all_released() {
        let mut h = TestHarness::new();

        h.press(Code::ArrowUp);
        h.press(Code::ArrowLeft);
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.kbd.is_pressed(&C64Key::CrsrHorizontal));
        assert!(h.any_shift_pressed());

        // Releasing ArrowUp while ArrowLeft is still held must keep Shift active.
        h.release(Code::ArrowUp);
        assert!(!h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.kbd.is_pressed(&C64Key::CrsrHorizontal));
        assert!(
            h.any_shift_pressed(),
            "Shift must remain active while ArrowLeft is still held"
        );

        h.release(Code::ArrowLeft);
        assert!(h.pressed_keys().is_empty());
    }

    #[test]
    fn shifted_key_overlapping_existing_base_key_or_both_keys() {
        let mut h = TestHarness::new();

        // Case 1: Base key (ArrowDown -> CrsrVertical) is already held, Shift is not.
        // Pressing ArrowUp must emit only Shift, and releasing ArrowUp must release only Shift.
        assert_eq!(
            h.press(Code::ArrowDown),
            KeyboardEvent::One(C64Key::CrsrVertical)
        );
        assert_eq!(
            h.press(Code::ArrowUp),
            KeyboardEvent::One(C64Key::LeftShift)
        );
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.kbd.is_pressed(&C64Key::LeftShift));

        assert_eq!(
            h.release(Code::ArrowUp),
            KeyboardEvent::One(C64Key::LeftShift)
        );
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(!h.any_shift_pressed());

        assert_eq!(
            h.release(Code::ArrowDown),
            KeyboardEvent::One(C64Key::CrsrVertical)
        );
        assert!(h.pressed_keys().is_empty());

        // Case 2: Both base key (ArrowDown) AND ShiftLeft are already held.
        // Pressing/releasing ArrowUp must emit KeyboardEvent::None.
        h.press(Code::ArrowDown);
        h.press(Code::ShiftLeft);
        assert_eq!(h.press(Code::ArrowUp), KeyboardEvent::None);
        assert_eq!(h.release(Code::ArrowUp), KeyboardEvent::None);
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.kbd.is_pressed(&C64Key::LeftShift));

        // Case 3: Press ArrowUp while both are held, then release ArrowDown & ShiftLeft first;
        // both keys must stay held until ArrowUp is released last.
        assert_eq!(h.press(Code::ArrowUp), KeyboardEvent::None);
        assert_eq!(h.release(Code::ArrowDown), KeyboardEvent::None);
        assert_eq!(h.release(Code::ShiftLeft), KeyboardEvent::None);
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.kbd.is_pressed(&C64Key::LeftShift));

        assert_eq!(
            h.release(Code::ArrowUp),
            KeyboardEvent::Two(C64Key::CrsrVertical, C64Key::LeftShift)
        );
        assert!(h.pressed_keys().is_empty());
    }

    #[test]
    fn os_key_repeat_is_idempotent_and_does_not_stick_shift_or_restore() {
        let mut h = TestHarness::new();

        // Simulate OS auto-repeat sending KeyPressed multiple times before release.
        h.press(Code::ArrowUp);
        for _ in 0..5 {
            let repeated = h.press(Code::ArrowUp);
            assert_eq!(
                repeated,
                KeyboardEvent::None,
                "Repeated KeyPressed for held key should emit KeyboardEvent::None"
            );
        }
        assert!(h.kbd.is_pressed(&C64Key::CrsrVertical));
        assert!(h.any_shift_pressed());

        h.release(Code::ArrowUp);
        assert!(
            h.pressed_keys().is_empty(),
            "Single release after key repeat must clear both base key and Shift"
        );

        // Same for a regular single key (e.g. holding 'A' in BASIC).
        h.press(Code::KeyA);
        for _ in 0..5 {
            assert_eq!(h.press(Code::KeyA), KeyboardEvent::None);
        }
        h.release(Code::KeyA);
        assert!(
            h.pressed_keys().is_empty(),
            "Single release after key repeat must clear regular key"
        );

        // Same for RESTORE.
        assert_eq!(h.press(Code::PageUp), KeyboardEvent::Restore);
        assert_eq!(h.press(Code::PageUp), KeyboardEvent::None);
        assert_eq!(h.release(Code::PageUp), KeyboardEvent::Restore);
        assert!(!h.restore);
    }

    #[test]
    fn alias_host_keys_keep_c64_key_held_until_all_aliases_released() {
        let mut h = TestHarness::new();

        // Both ControlLeft and ControlRight map to C64Key::Ctrl.
        h.press(Code::ControlLeft);
        h.press(Code::ControlRight);
        assert!(h.kbd.is_pressed(&C64Key::Ctrl));

        h.release(Code::ControlLeft);
        assert!(
            h.kbd.is_pressed(&C64Key::Ctrl),
            "C64Key::Ctrl must stay pressed while ControlRight is still held"
        );

        h.release(Code::ControlRight);
        assert!(!h.kbd.is_pressed(&C64Key::Ctrl));
    }

    #[test]
    fn releasing_unpressed_or_unmapped_keys_is_a_noop() {
        let mut h = TestHarness::new();

        assert_eq!(h.release(Code::KeyA), KeyboardEvent::None);
        assert_eq!(h.release(Code::ArrowUp), KeyboardEvent::None);
        assert_eq!(h.release(Code::PageUp), KeyboardEvent::None);
        assert_eq!(h.press(Code::F12), KeyboardEvent::None);
        assert_eq!(h.release(Code::F12), KeyboardEvent::None);
        assert!(h.pressed_keys().is_empty());
        assert!(!h.restore);
    }

    #[test]
    fn restore_key_emits_restore_action_without_matrix_keys() {
        let mut h = TestHarness::new();

        assert_eq!(h.press(Code::PageUp), KeyboardEvent::Restore);
        assert!(h.restore);
        assert!(h.pressed_keys().is_empty());

        assert_eq!(h.release(Code::PageUp), KeyboardEvent::Restore);
        assert!(!h.restore);
    }

    #[test]
    fn previously_missing_c64_keys_are_mapped() {
        let cases = [
            (Code::Tab, C64Key::CEqual),
            (Code::AltLeft, C64Key::CEqual),
            (Code::Backquote, C64Key::ArrowLeft),
            (Code::BracketLeft, C64Key::At),
            (Code::BracketRight, C64Key::Star),
            (Code::NumpadMultiply, C64Key::Star),
            (Code::Backslash, C64Key::ArrowUp),
            (Code::Insert, C64Key::Pound),
            (Code::NumpadAdd, C64Key::Plus),
            (Code::End, C64Key::Plus),
        ];

        let mut h = TestHarness::new();
        for (code, expected) in cases {
            h.press(code);
            assert!(
                h.kbd.is_pressed(&expected),
                "{code:?} must press {expected:?}"
            );
            h.release(code);
            assert!(h.pressed_keys().is_empty());
        }
    }

    #[test]
    fn all_64_c64_matrix_keys_are_reachable() {
        use std::collections::HashSet;

        let host_codes = [
            Code::Enter,
            Code::NumpadEnter,
            Code::Space,
            Code::Backspace,
            Code::ShiftLeft,
            Code::ShiftRight,
            Code::ControlLeft,
            Code::ControlRight,
            Code::Escape,
            Code::Home,
            Code::Tab,
            Code::AltLeft,
            Code::Backquote,
            Code::BracketLeft,
            Code::BracketRight,
            Code::Backslash,
            Code::Insert,
            Code::End,
            Code::NumpadAdd,
            Code::NumpadMultiply,
            Code::Equal,
            Code::Minus,
            Code::Comma,
            Code::Period,
            Code::Slash,
            Code::Semicolon,
            Code::Quote,
            Code::F1,
            Code::F2,
            Code::F3,
            Code::F4,
            Code::F5,
            Code::F6,
            Code::F7,
            Code::F8,
            Code::ArrowUp,
            Code::ArrowDown,
            Code::ArrowLeft,
            Code::ArrowRight,
            Code::Digit0,
            Code::Digit1,
            Code::Digit2,
            Code::Digit3,
            Code::Digit4,
            Code::Digit5,
            Code::Digit6,
            Code::Digit7,
            Code::Digit8,
            Code::Digit9,
            Code::KeyA,
            Code::KeyB,
            Code::KeyC,
            Code::KeyD,
            Code::KeyE,
            Code::KeyF,
            Code::KeyG,
            Code::KeyH,
            Code::KeyI,
            Code::KeyJ,
            Code::KeyK,
            Code::KeyL,
            Code::KeyM,
            Code::KeyN,
            Code::KeyO,
            Code::KeyP,
            Code::KeyQ,
            Code::KeyR,
            Code::KeyS,
            Code::KeyT,
            Code::KeyU,
            Code::KeyV,
            Code::KeyW,
            Code::KeyX,
            Code::KeyY,
            Code::KeyZ,
        ];

        let mut reachable = HashSet::new();
        let mut h = TestHarness::new();
        for code in host_codes {
            h.press(code);
            for k in h.pressed_keys() {
                reachable.insert(k);
            }
            h.release(code);
        }

        let missing: Vec<_> = C64Key::ALL_KEYS
            .iter()
            .copied()
            .filter(|k| !reachable.contains(k))
            .collect();
        assert!(
            missing.is_empty(),
            "All 64 C64 matrix keys must be reachable, missing: {missing:?}"
        );
    }
}
