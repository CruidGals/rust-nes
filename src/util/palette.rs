//! Functionality to load in palette of choice

use std::path::PathBuf;

use super::error::NESError;
use eframe::egui::Color32;

pub struct Palette {
    pub palettes: [Vec<Color32>; 8],
}

/// Read ALL color palettes (if available)
pub fn load_palette_from_file(filepath: PathBuf) -> Result<Palette, NESError> {
    // Read the file
    let palette_file = std::fs::read(&filepath)?;

    // Grab the first one
    let base_palette =
        load_palette(&palette_file, false, false, false).ok_or_else(|| NESError::Palette {
            file: filepath.to_string_lossy().to_string(),
        })?;

    let palettes = std::array::from_fn(|emphasis| {
        if emphasis == 0 {
            return base_palette.clone();
        }

        let blue_emphasis = (emphasis & 0b100) != 0;
        let green_emphasis = (emphasis & 0b010) != 0;
        let red_emphasis = (emphasis & 0b001) != 0;

        load_palette(&palette_file, blue_emphasis, green_emphasis, red_emphasis).unwrap_or_else(
            || emphasize_palette(&base_palette, blue_emphasis, green_emphasis, red_emphasis),
        )
    });

    // Fill the palette struct
    Ok(Palette { palettes })
}

/// Loads a palette given a .pal file. Based on the emphasis given from PPUMASK,
/// different parts of the .pal file are extracted to retrieve a palette:
///
/// (BGR, if the bit is on the color is emphasized)
///
/// PPUMASK Bits (BGR) | Byte Range
/// -------------------|-----------
/// 000                | 0x000 - 0x0BF
/// 001                | 0x0C0 – 0x17F
/// 010                | 0x180 – 0x23F
/// 011                | 0x240 – 0x2FF
/// 100                | 0x300 – 0x3BF
/// 101                | 0x3C0 – 0x47F
/// 110                | 0x480 – 0x53F
/// 111                | 0x540 – 0x5FF
///
fn load_palette(
    palette_file: &[u8],
    blue_emphasis: bool,
    green_emphasis: bool,
    red_emphasis: bool,
) -> Option<Vec<Color32>> {
    let start_range: usize = match (blue_emphasis, green_emphasis, red_emphasis) {
        (false, false, false) => 0x000,
        (false, false, true) => 0x0C0,
        (false, true, false) => 0x180,
        (false, true, true) => 0x240,
        (true, false, false) => 0x300,
        (true, false, true) => 0x3C0,
        (true, true, false) => 0x480,
        (true, true, true) => 0x540,
    };

    // Ensure the range is within the read range
    if palette_file.len() < start_range + 0xC0 {
        return None;
    }

    // Instantiate the palette
    let palette: Vec<Color32> = palette_file[start_range..start_range + 0xC0]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|color| Color32::from_rgb(color[0], color[1], color[2]))
        .collect();

    // Palette can ONLY be 64 colors
    assert_eq!(palette.len(), 64);

    Some(palette)
}

///
/// Function used to manually emphasize the colors if not explicitly given in
/// the palette. Each color is multiplied by the attentuation factor below
///
fn emphasize(
    color: Color32,
    blue_emphasis: bool,
    green_emphasis: bool,
    red_emphasis: bool,
) -> Color32 {
    // Attentuation factor
    const ATTENUATION: f32 = 0.746;

    let mut r = color.r() as f32;
    let mut g = color.g() as f32;
    let mut b = color.b() as f32;

    if red_emphasis {
        g *= ATTENUATION;
        b *= ATTENUATION;
    }
    if green_emphasis {
        r *= ATTENUATION;
        b *= ATTENUATION;
    }
    if blue_emphasis {
        r *= ATTENUATION;
        g *= ATTENUATION;
    }

    Color32::from_rgb(r.round() as u8, g.round() as u8, b.round() as u8)
}

///
/// Emphasize all colors of a palette
///
fn emphasize_palette(
    palette: &[Color32],
    blue_emphasis: bool,
    green_emphasis: bool,
    red_emphasis: bool,
) -> Vec<Color32> {
    palette
        .iter()
        .copied()
        .map(|color| emphasize(color, blue_emphasis, green_emphasis, red_emphasis))
        .collect()
}
