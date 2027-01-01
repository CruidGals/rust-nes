pub mod standard_controller;
pub mod disconnected_controller;

use eframe::egui::{self, InputState};

use crate::{controller::ControllerInput, util::keybinds::disconnected_controller::DisconnectedControllerKeybinds};

pub struct Keybinds {
    pub controller_one: Box<dyn ControllerKeybinds>,
    pub controller_two: Box<dyn ControllerKeybinds>,
}

impl Default for Keybinds {
    fn default() -> Self {
        Self {
            controller_one: Box::new(DisconnectedControllerKeybinds {}),
            controller_two: Box::new(DisconnectedControllerKeybinds {}),
        }
    }
}

pub trait ControllerKeybinds {
    fn poll_state(&self, input: &InputState) -> ControllerInput;
    fn show_rebind_menu(&mut self, ui: &mut egui::Ui, label: String);
    fn cancel_rebind_requests(&mut self);
}