//! Functionality for displaying the NES screen

use std::time::{Duration, Instant};

use eframe::{
    CreationContext, Frame,
    egui::{
        self, CentralPanel, Color32, ColorImage, Context, Image, TextureHandle, TextureOptions, Ui,
        ViewportBuilder,
    },
};

use crate::{NES, power_up, util::{error::NESError, framebuffer::Framebuffer, palette::{Palette, load_palette_from_file}}};

const FRAME_RATE: f64 = 60.0;

pub fn run_gui() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size([512.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Constant Speed Pixel Buffer",
        options,
        Box::new(|cc| Ok(Box::new(NESApp::new(cc)))),
    )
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
}

impl NESApp {
    pub fn new(cc: &CreationContext) -> Self {
        Self::with_context(&cc.egui_ctx)
    }

    pub(crate) fn with_context(ctx: &egui::Context) -> Self {
        let image = ColorImage::filled([Framebuffer::WIDTH, Framebuffer::HEIGHT], Color32::BLACK);
        let texture = ctx.load_texture("framebuffer", image.clone(), TextureOptions::NEAREST);

        // Load the default palette for now
        let palette = load_palette_from_file("palettes/2C02G_wiki.pal")
            .unwrap_or_else(|_e| panic!("Default palette file is not present in emulator."));

        // TEMPORARY
        let rom = std::fs::read("roms/Super Mario Bros. (Japan, USA).nes").unwrap();
        let nes = power_up(&rom).unwrap();

        Self {
            nes: Some(nes),
            palette,
            image,
            texture,
            frame: 0,
            last_tick: Instant::now(),
            tick_interval: Duration::from_secs_f64(1.0 / FRAME_RATE),
        }
    }

    pub fn load_game(&mut self, rom: &[u8]) -> Result<(), NESError> {
        self.nes = Some(power_up(rom)?);
        self.frame = 0;
        self.last_tick = Instant::now();

        Ok(())
    }

    pub fn load_palette(&mut self, filepath: String) {
        match load_palette_from_file(&filepath) {
            Ok(palette) => self.palette = palette,
            Err(e) => eprintln!("Palette load error: {e}"),
        }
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
            self.image.pixels.copy_from_slice(&nes.ppu.framebuffer.pixels);

            self.texture
                .set(self.image.clone(), TextureOptions::NEAREST);
        }
    }
}

/// TODO: Change this logic to support actual PPU drawing
impl eframe::App for NESApp {
    fn logic(&mut self, _ctx: &Context, _frame: &mut Frame) {
        let now = Instant::now();

        // Only advance the pixel buffer when the exact interval has passed
        if now.duration_since(self.last_tick) >= self.tick_interval {
            self.last_tick = (self.last_tick + self.tick_interval).max(now - self.tick_interval);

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
                },
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut Frame) {
        let panel_frame = egui::Frame::central_panel(ui.style())
            .inner_margin(0.0)
            .fill(Color32::BLACK);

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
