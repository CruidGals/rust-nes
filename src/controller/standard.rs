//! Functionality for the standard controller in NES
//!

use crate::controller::{Controller, ControllerInput, Standard};

#[derive(Debug, Clone, Copy)]
pub struct StandardController {
    shift_reg: u8,
    strobe: bool,
    state: Standard,
}

impl StandardController {
    pub fn new() -> Self {
        Self {
            shift_reg: 0,
            strobe: false,
            state: Standard::empty(),
        }
    }
}

impl Controller for StandardController {
    fn load_snapshot(&mut self, strobe: bool) {
        if self.strobe && !strobe {
            self.shift_reg = self.state.bits();
        }

        self.strobe = strobe;
    }

    fn poll(&mut self) -> u8 {
        if self.strobe {
            self.state.bits() & 0x01
        } else {
            let captured_bit = self.shift_reg & 0x01;

            // Push a 1 from the left (because reads after the 8th are always 1)
            self.shift_reg = (self.shift_reg >> 1) | 0x80;

            captured_bit
        }
    }

    fn update_state(&mut self, state: ControllerInput) {
        let ControllerInput::Standard(new_state) = state else {
            debug_assert!(
                false,
                "Expected ControllerInput::Standard enum, got {:?}",
                state
            );
            return;
        };

        self.state = new_state;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(controller: &mut StandardController, buttons: Standard) {
        controller.update_state(ControllerInput::Standard(buttons));
    }

    /// Strobe high then low, like a game writing 1 then 0 to $4016.
    fn latch(controller: &mut StandardController) {
        controller.load_snapshot(true);
        controller.load_snapshot(false);
    }

    fn poll_8(controller: &mut StandardController) -> [u8; 8] {
        std::array::from_fn(|_| controller.poll())
    }

    #[test]
    fn test_latched_buttons_shift_out_in_order() {
        let mut controller = StandardController::new();
        press(
            &mut controller,
            Standard::A | Standard::START | Standard::LEFT,
        );
        latch(&mut controller);

        // Neither new input nor another strobe low may disturb the latched snapshot.
        press(&mut controller, Standard::B | Standard::RIGHT);
        controller.load_snapshot(false);

        // A, B, Select, Start, Up, Down, Left, Right
        assert_eq!(poll_8(&mut controller), [1, 0, 0, 1, 0, 0, 1, 0]);

        // Every read after the 8th returns 1.
        assert_eq!(poll_8(&mut controller), [1; 8]);

        // Latching again picks up the new input.
        latch(&mut controller);
        assert_eq!(poll_8(&mut controller), [0, 1, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn test_strobe_high_polls_live_a_button() {
        let mut controller = StandardController::new();
        controller.load_snapshot(true);

        // Always reads A, and never shifts along to the other buttons.
        press(&mut controller, Standard::A);
        assert_eq!(poll_8(&mut controller), [1; 8]);

        press(&mut controller, Standard::B);
        assert_eq!(poll_8(&mut controller), [0; 8]);

        // The snapshot is what's held when the strobe drops, not when it rose.
        controller.load_snapshot(false);
        assert_eq!(poll_8(&mut controller), [0, 1, 0, 0, 0, 0, 0, 0]);
    }
}
