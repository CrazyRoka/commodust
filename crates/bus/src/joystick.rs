#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoystickPort {
    Port1,
    Port2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoystickButton {
    Up,
    Down,
    Left,
    Right,
    Fire,
}

pub struct Joystick {
    state: u8,
}

impl Default for Joystick {
    fn default() -> Self {
        Self::new()
    }
}

impl Joystick {
    pub fn new() -> Self {
        Self { state: 0xFF }
    }

    pub fn set_button(&mut self, button: JoystickButton, pressed: bool) {
        let bit_pos = match button {
            JoystickButton::Up => 0,
            JoystickButton::Down => 1,
            JoystickButton::Left => 2,
            JoystickButton::Right => 3,
            JoystickButton::Fire => 4,
        };

        if pressed {
            self.state &= !(1 << bit_pos);
        } else {
            self.state |= 1 << bit_pos;
        }
    }

    pub fn reset(&mut self) {
        self.state = 0xFF;
    }

    /// Returns the active-low 8-bit pin mask for CIA #1:
    /// bit 0 = Up, bit 1 = Down, bit 2 = Left, bit 3 = Right, bit 4 = Fire.
    /// Bits 5..=7 are unconnected and always high (1). Idle state is 0xFF.
    pub fn state(&self) -> u8 {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_joystick_is_idle_all_bits_high() {
        let joy = Joystick::new();
        assert_eq!(joy.state(), 0xFF);
    }

    #[test]
    fn each_button_clears_exact_active_low_bit() {
        let cases = [
            (JoystickButton::Up, 1u8 << 0),
            (JoystickButton::Down, 1u8 << 1),
            (JoystickButton::Left, 1u8 << 2),
            (JoystickButton::Right, 1u8 << 3),
            (JoystickButton::Fire, 1u8 << 4),
        ];

        let mut joy = Joystick::new();
        for (button, bit) in cases {
            joy.set_button(button, true);
            assert_eq!(
                joy.state(),
                !bit,
                "Pressing {button:?} must clear bit 0x{bit:02X}"
            );
            assert_eq!(
                joy.state() & 0xE0,
                0xE0,
                "Upper unused bits 5..=7 must always remain high"
            );

            joy.set_button(button, false);
            assert_eq!(
                joy.state(),
                0xFF,
                "Releasing {button:?} must restore idle 0xFF"
            );
        }
    }

    #[test]
    fn diagonal_and_fire_combinations_and_opposite_directions() {
        let mut joy = Joystick::new();

        // Diagonal Up + Right + Fire
        joy.set_button(JoystickButton::Up, true);
        joy.set_button(JoystickButton::Right, true);
        joy.set_button(JoystickButton::Fire, true);
        assert_eq!(joy.state(), !(0x01 | 0x08 | 0x10));

        // Release Right -> Up + Fire remain
        joy.set_button(JoystickButton::Right, false);
        assert_eq!(joy.state(), !(0x01 | 0x10));

        // Opposite directions simultaneously (allowed on hardware pins)
        joy.set_button(JoystickButton::Down, true);
        assert_eq!(joy.state(), !(0x01 | 0x02 | 0x10));
    }

    #[test]
    fn press_and_release_are_idempotent() {
        let mut joy = Joystick::new();

        joy.set_button(JoystickButton::Fire, false);
        assert_eq!(joy.state(), 0xFF);

        joy.set_button(JoystickButton::Fire, true);
        joy.set_button(JoystickButton::Fire, true);
        assert_eq!(joy.state(), 0xEF);

        joy.set_button(JoystickButton::Fire, false);
        joy.set_button(JoystickButton::Fire, false);
        assert_eq!(joy.state(), 0xFF);
    }

    #[test]
    fn reset_clears_all_buttons() {
        let mut joy = Joystick::new();
        joy.set_button(JoystickButton::Up, true);
        joy.set_button(JoystickButton::Left, true);
        joy.set_button(JoystickButton::Fire, true);
        assert_ne!(joy.state(), 0xFF);

        joy.reset();
        assert_eq!(joy.state(), 0xFF);
    }
}
