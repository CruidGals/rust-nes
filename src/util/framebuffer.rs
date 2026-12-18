use eframe::egui::Color32;

#[derive(Debug)]
pub struct Framebuffer {
    pub pixels: Vec<Color32>,
}

impl Framebuffer {
    pub const WIDTH: usize = 256;
    pub const HEIGHT: usize = 240;

    pub fn new() -> Self {
        Self {
            pixels: vec![Color32::BLACK; Self::WIDTH * Self::HEIGHT],
        }
    }
}
