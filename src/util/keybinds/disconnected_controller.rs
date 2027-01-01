use eframe::egui::{self, InputState};

use crate::{controller::ControllerInput, util::keybinds::ControllerKeybinds};

pub struct DisconnectedControllerKeybinds {}

impl ControllerKeybinds for DisconnectedControllerKeybinds {
    fn poll_state(&self, _input: &InputState) -> ControllerInput {
        ControllerInput::None
    }

    fn show_rebind_menu(&mut self, ui: &mut egui::Ui, _label: String) {
        ui.label("Controller Disconnected");
    }

    fn cancel_rebind_requests(&mut self) {}
}