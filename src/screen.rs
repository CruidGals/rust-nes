//! Functionality for displaying the NES screen

use std::{
    error::Error,
    path::PathBuf,
    time::{Duration, Instant},
};

use eframe::{
    CreationContext, Frame,
    egui::{
        self, CentralPanel, Color32, ColorImage, Context, Image, MenuBar, Panel, TextureHandle,
        TextureOptions, Ui, ViewportBuilder,
    },
};

use crate::{
    NES, power_up, screen::MenuAction::{EjectROM, LoadROM}, util::{
        error::NESError, framebuffer::Framebuffer, keybinds::{Keybinds, standard_controller::StandardControllerKeybinds}, palette::{Palette, load_palette_from_file},
    },
};

const FRAME_RATE: f64 = 60.0;

pub fn run_gui() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size([512.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "rust-nes",
        options,
        Box::new(|cc| Ok(Box::new(NESApp::new(cc)))),
    )
}

enum MenuAction {
    LoadROM,
    EjectROM,
}

pub struct NESApp {
    // Game related
    nes: Option<NES>,
    palette: Palette,

    // Screen related
    image: ColorImage,
    texture: TextureHandle,
    frame: usize,
    last_tick: Instant,
    tick_interval: Duration,

    // Logic related
    keybinds: Keybinds,
    show_rebind_menu: bool,
    menu_action: Option<MenuAction>,
}

impl NESApp {
    pub fn new(cc: &CreationContext) -> Self {
        Self::with_context(&cc.egui_ctx)
    }

    pub(crate) fn with_context(ctx: &egui::Context) -> Self {
        let image = ColorImage::filled([Framebuffer::WIDTH, Framebuffer::HEIGHT], Color32::BLACK);
        let texture = ctx.load_texture("framebuffer", image.clone(), TextureOptions::NEAREST);

        Self {
            nes: None,
            palette: NESApp::get_default_palette(),
            image,
            texture,
            frame: 0,
            last_tick: Instant::now(),
            tick_interval: Duration::from_secs_f64(1.0 / FRAME_RATE),
            keybinds: Keybinds::default(),
            show_rebind_menu: false,
            menu_action: None,
        }
    }

    pub fn load_game(&mut self, filepath: PathBuf) -> Result<(), NESError> {
        let rom = std::fs::read(filepath)?;
        self.nes = Some(power_up(&rom)?);
        self.frame = 0;
        self.last_tick = Instant::now();

        // TODO: change to support more controllers, and saving keybinds across use
        self.keybinds.controller_one = Box::new(StandardControllerKeybinds::default());
        self.keybinds.controller_two = Box::new(StandardControllerKeybinds::default());

        Ok(())
    }

    pub fn run_frame(&mut self) -> Result<(), NESError> {
        match &mut self.nes {
            Some(nes) => while !nes.tick(&self.palette)? {},
            None => debug_assert!(false, "Run frame reached when ROM not loaded."),
        }

        Ok(())
    }

    ///
    /// Updates the screen component with the new pixel values and applys
    /// it to the texture
    ///
    pub fn update_screen(&mut self) {
        if let Some(nes) = self.nes.as_ref() {
            self.image
                .pixels
                .copy_from_slice(&nes.ppu.framebuffer.pixels);

            self.texture
                .set(self.image.clone(), TextureOptions::NEAREST);
        }
    }
}

impl NESApp {
    fn load_rom(&mut self) -> Result<(), Box<dyn Error + Send + Sync>> {
        let file = rfd::FileDialog::new()
            .add_filter("NES ROMs", &["nes"])
            .add_filter("All Files", &["*"])
            .set_directory("./")
            .pick_file();

        if let Some(file) = file {
            self.load_game(file)?;
        }

        Ok(())
    }

    fn eject_rom(&mut self) -> Result<(), NESError> {
        self.nes = None;

        // Clear screen
        self.image.pixels.fill(Color32::BLACK);
        self.texture
            .set(self.image.clone(), TextureOptions::NEAREST);

        Ok(())
    }

    pub fn load_palette(&mut self) {
        let file = rfd::FileDialog::new()
            .add_filter("NES Palette", &["pal"])
            .add_filter("All Files", &["*"])
            .set_directory("./")
            .pick_file();

        if let Some(filepath) = file {
            match load_palette_from_file(filepath) {
                Ok(palette) => self.palette = palette,
                Err(e) => eprintln!("Palette load error: {e}"),
            }
        }
    }

    pub fn get_default_palette() -> Palette {
        load_palette_from_file(PathBuf::from("palettes/default.pal"))
            .unwrap_or_else(|_e| panic!("Default palette file is not present in emulator."))
    }
}

/// TODO: Change this logic to support actual PPU drawing
impl eframe::App for NESApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut Frame) {
        let now = Instant::now();

        // Only advance the pixel buffer when the exact interval has passed
        if now.duration_since(self.last_tick) >= self.tick_interval {
            self.last_tick = (self.last_tick + self.tick_interval).max(now - self.tick_interval);

            // Perform the menu action synchrounously
            if let Some(menu_action) = self.menu_action.take() {
                match menu_action {
                    MenuAction::LoadROM => {
                        self.load_rom().unwrap_or_else(|err| {
                            // TODO: Give an on GUI error message or smth
                            eprintln!("Error loading rom: {:?}", err);
                        });
                    }

                    MenuAction::EjectROM => {
                        self.eject_rom().unwrap_or_else(|err| {
                            // TODO: Give an on GUI error message or smth
                            eprintln!("Error ejecting rom: {:?}", err);
                        });
                    }
                }
            }

            // Check for key presses for both controllers
            // Deliberatly happens before the guard in case for other keybind reads
            if !ctx.text_edit_focused() {
                ctx.input(|i| {
                    if let Some(nes) = &mut self.nes {
                        let controller_one_input = self.keybinds.controller_one.poll_state(i);
                        let controller_two_input = self.keybinds.controller_two.poll_state(i);

                        nes.controllers
                            .controller_one
                            .update_state(controller_one_input);
                        nes.controllers
                            .controller_two
                            .update_state(controller_two_input);
                    }
                })
            }

            if self.show_rebind_menu {
                ctx.show_viewport_immediate(
                    egui::ViewportId::from_hash_of("edit_keybind_viewport"),
                    egui::ViewportBuilder::default()
                        .with_title("Edit Keybinds")
                        .with_max_inner_size([400.0, 300.0]),

                        |ctx, class| {
                            // fallback
                            if class == egui::ViewportClass::EmbeddedWindow {
                                egui::Window::new("Edit Keybinds")
                                    .open(&mut self.show_rebind_menu)
                                    .show(ctx, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| self.keybinds.controller_one.show_rebind_menu(ui, "Controller One".to_string()));
                                            ui.vertical(|ui| self.keybinds.controller_two.show_rebind_menu(ui, "Controller Two".to_string()));
                                        })
                                    });

                                // Perform cleanup after closing the menu
                                if !self.show_rebind_menu {
                                    self.keybinds.controller_one.cancel_rebind_requests();
                                    self.keybinds.controller_two.cancel_rebind_requests();
                                }

                            } else {
                                CentralPanel::default().show(ctx, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| self.keybinds.controller_one.show_rebind_menu(ui, "Controller One".to_string()));
                                        ui.vertical(|ui| self.keybinds.controller_two.show_rebind_menu(ui, "Controller Two".to_string()));
                                    })
                                });

                                if ctx.input(|i| i.viewport().close_requested()) {
                                    self.keybinds.controller_one.cancel_rebind_requests();
                                    self.keybinds.controller_two.cancel_rebind_requests();
                                    self.show_rebind_menu = false;
                                }
                            }
                        }
                    )
            }

            // Return early if no rom loaded
            if self.nes.is_none() {
                return;
            }

            self.frame += 1;

            // Advance a frame's worth of computation
            match self.run_frame() {
                Ok(()) => self.update_screen(),
                Err(e) => {
                    eprintln!("Emulation error: {e}");
                    self.nes = None;
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut Frame) {
        let panel_frame = egui::Frame::central_panel(ui.style())
            .inner_margin(0.0)
            .fill(Color32::BLACK);

        Panel::top("top_nav").show(ui, |ui| {
            MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Load ROM").clicked() {
                        self.menu_action = Some(LoadROM);
                    }

                    if ui.button("Eject ROM").clicked() {
                        self.menu_action = Some(EjectROM);
                    }

                    if ui.button("Reset").clicked() {
                        if let Some(nes) = &mut self.nes {
                            nes.reset().unwrap_or_else(|e| eprintln!("Error resetting NES: {e}"));
                        }
                    }

                    if ui.button("Quit").clicked() {
                        ui.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });

                ui.menu_button("View", |ui| {
                    ui.menu_button("Load Palette", |ui| {
                        if ui.button("From File...").clicked() {
                            self.load_palette();
                        }

                        if ui.button("Default Palette").clicked() {
                            self.palette = NESApp::get_default_palette();
                        }
                    })
                });

                ui.menu_button("Controls", |ui| {
                    if ui.button("Edit Keybinds").clicked() {
                        self.show_rebind_menu = true;
                    }
                });
            });
        });

        CentralPanel::default().frame(panel_frame).show(ui, |ui| {
            ui.centered_and_justified(|ui| {
                ui.add(Image::new(&self.texture).fit_to_exact_size(ui.available_size()));
            });
        });

        // Wake up right when the next pixel tick is due
        let remaining = self.tick_interval.saturating_sub(self.last_tick.elapsed());
        ui.request_repaint_after(remaining);
    }
}
