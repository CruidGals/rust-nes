use eframe::egui::{self, InputState, Key};

use crate::{controller::{ControllerInput, Standard}, util::keybinds::ControllerKeybinds};

struct Bind {
    button: Standard,
    key: Key,
    is_rebinding: bool,
}

pub struct StandardControllerKeybinds {
    // Key map, actual key, is rebinding?
    binds: [Bind; 8],
}

impl Default for StandardControllerKeybinds {
    fn default() -> Self {
        Self {
            binds: [
                Bind {
                    button: Standard::A,
                    key: Key::A,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::B,
                    key: Key::B,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::SELECT,
                    key: Key::ShiftRight,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::START,
                    key: Key::Enter,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::UP,
                    key: Key::ArrowUp,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::DOWN,
                    key: Key::ArrowDown,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::LEFT,
                    key: Key::ArrowLeft,
                    is_rebinding: false,
                },
                Bind {
                    button: Standard::RIGHT,
                    key: Key::ArrowRight,
                    is_rebinding: false,
                },
            ],
        }
    }
}

impl ControllerKeybinds for StandardControllerKeybinds {
    fn poll_state(&self, input: &InputState) -> ControllerInput {
        // iteravely build the button pressed/down state
        let mut buttons_pressed = Standard::empty();

        for bind in &self.binds {
            if input.key_down(bind.key) {
                buttons_pressed.set(bind.button, true);
            }
        }

        ControllerInput::Standard(buttons_pressed)
    }

    fn show_rebind_menu(&mut self, ui: &mut egui::Ui, label: String) {
        egui::Grid::new(format!("{label} Menu")).show(ui, |ui| {
            ui.label(label);
            ui.end_row();

            for i in 0..8 {
                self.rebind_tab(ui, i);
                ui.end_row();
            }
        });
    }

    fn cancel_rebind_requests(&mut self) {
        for bind in &mut self.binds {
            bind.is_rebinding = false;
        }
    }
}

impl StandardControllerKeybinds {
    fn rebind_tab(&mut self, ui: &mut egui::Ui, bind_idx: usize) {
        let bind = &mut self.binds[bind_idx];

        ui.label(bind.button.to_string());

        if bind.is_rebinding {
            if ui.button("Press any key...").clicked() {}

            // Capture whatever key press
            ui.input(|i| {
                if let Some(key) = i.keys_down.iter().next() {
                    bind.key = *key;
                    bind.is_rebinding = false;
                }
            });
        }  else {
            if ui.button(bind.key.name()).clicked() {
                bind.is_rebinding = true;
            }
        }
    }
}