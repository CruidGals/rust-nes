use eframe::egui::{self, InputState, Key};

use crate::controller::{ControllerInput, Standard};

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
    fn show_rebind_menu(&mut self, ui: &mut egui::Ui);
}

pub struct StandardControllerKeybinds {
    binds: [(Standard, Key); 8]
}

impl Default for StandardControllerKeybinds {
    fn default() -> Self {
        Self {
            binds: [
                (Standard::A, Key::A),
                (Standard::B, Key::B),
                (Standard::SELECT, Key::ShiftRight),
                (Standard::START, Key::Enter),
                (Standard::UP, Key::ArrowUp),
                (Standard::DOWN, Key::ArrowDown),
                (Standard::LEFT, Key::ArrowLeft),
                (Standard::RIGHT, Key::ArrowRight),
            ]
        }
    }
}

impl ControllerKeybinds for StandardControllerKeybinds {
    fn poll_state(&self, input: &InputState) -> ControllerInput {

        // iteravely build the button pressed/down state
        let mut buttons_pressed = Standard::empty();

        for bind in &self.binds {
            let (button, key) = bind;
            
            if input.key_down(*key) {
                buttons_pressed.set(*button, true);
            }
        }

        ControllerInput::Standard(buttons_pressed)
    }

    fn show_rebind_menu(&mut self, ui: &mut egui::Ui) {
        // TODO: add support for the rebind menu
    }
}

pub struct DisconnectedControllerKeybinds {}
impl ControllerKeybinds for DisconnectedControllerKeybinds {
    fn poll_state(&self, _input: &InputState) -> ControllerInput {
        ControllerInput::None
    }

    fn show_rebind_menu(&mut self, ui: &mut egui::Ui) {
        // TODO: add support for the rebind menu
    }
}