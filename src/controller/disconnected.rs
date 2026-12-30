//! Dummy controller to simulate a unplugged controller

use crate::controller::{Controller, ControllerInput};

pub struct DisconnectedController {}

impl Controller for DisconnectedController {
    fn load_snapshot(&mut self, _strobe: bool) {}

    fn poll(&mut self) -> u8 {
        0
    }

    fn update_state(&mut self, state: ControllerInput) {
        debug_assert!(
            matches!(state, ControllerInput::None),
            "Expected ControllerInput::None, got {:?}.",
            state
        );
    }
}
