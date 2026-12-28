pub mod background_rendering_unit;
pub mod memfetch;
pub mod ppubus;
pub mod rendering;
pub mod sprite_eval;
pub mod sprite_rendering_unit;

use crate::screen::NESApp;
use crate::util::error::{AccessType, NESError};
use crate::util::framebuffer::Framebuffer;
use crate::util::palette::Palette;
use crate::{
    cartridge::Cartridge,
    ppu::{
        background_rendering_unit::BackgroundRenderingUnit, ppubus::PPUBus,
        sprite_eval::OAMEvaluationFields, sprite_rendering_unit::SpriteRenderingUnit,
    },
};
use bitflags::bitflags;
use eframe::egui::Color32;

/***
 * Business logic for NES PPU
 */

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PPUCTRL: u8 {
        const VRAM_ADDR_INC           = 0b0000_0100; // 0: add 1 ; 1: add 32
        const SPRITE_PATTERN_ADDR     = 0b0000_1000; // 0: $0000 ; 1: $1000
        const BACKGROUND_PATTERN_ADDR = 0b0001_0000; // 0: $0000 ; 1: $1000
        const SPRITE_SIZE             = 0b0010_0000; // 0: 8x8   ; 1: 8x16
        const MASTER_SLAVE_SELECT     = 0b0100_0000; // 0: read backdrop ; 1: output color
        const VBLANK_NMI              = 0b1000_0000; // 0: off   ; 1: on
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PPUMASK: u8 {
        const GREYSCALE            = 0b0000_0001; // 1: grayscale on
        const BACKGROUND_LEFT_SHOW = 0b0000_0010; // 1: show background on left 8 pixels of screen
        const SPRITE_LEFT_SHOW     = 0b0000_0100; // 1: show sprites on left 8 pixels of screen
        const BACKGROUND_RENDERING = 0b0000_1000; // 1: enable background rendering
        const SPRITE_RENDERING     = 0b0001_0000; // 1: enable sprite rendering
        const EMPHASIZE_RED        = 0b0010_0000; // 1: emphasize red coloring
        const EMPHASIZE_GREEN      = 0b0100_0000; // 1: emphasize green coloring
        const EMPHASIZE_BLUE       = 0b1000_0000; // 1: emphasize blue coloring
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PPUSTATUS: u8 {
        const SPRITE_OVERFLOW = 0b0010_0000;
        const SPRITE_ZERO_HIT = 0b0100_0000;
        const VBLANK          = 0b1000_0000;
    }
}

#[derive(Debug)]
enum ControlledDelay {
    None,
    PPUADDRSecondWrite(usize),
}

#[derive(Debug)]
pub struct PPU {
    /* PPU Internal registers */
    v: u16, // Only use 15 bits
    t: u16, // Only use 15 bits
    x: u8,  // Only use 3 bits
    w: bool,

    /* PPU Register flags */
    ppuctrl: PPUCTRL,
    ppumask: PPUMASK,
    ppustatus: PPUSTATUS,
    oamaddr: u8,
    read_buffer: u8, // Simulate the read buffer
    warmup: bool,    // flags if PPU is in warmup or not
    delay: ControlledDelay, // Needed for delayed functionality

    /* Wires */
    pub nmi: bool,

    /* Rendering attributes */
    scanline: u16,
    dot: u16,
    cycle_count: u64,
    background_rendering_unit: BackgroundRenderingUnit,
    sprite_rendering_units: [SpriteRenderingUnit; 8],
    odd_frame: bool,
    framebuffer: Framebuffer,

    /* Sprite mem fetch latches */
    pub sprite_empty: bool,
    pub sprite_fine_y: u16,
    pub sprite_tile_id: u8,
    pub horizontal_flip: bool,

    /* OAM buffering variables */
    oam_eval_props: OAMEvaluationFields,

    /* Wiring */
    data_bus: u8, // USED FOR CPU COMMUNICATION
    bus: PPUBus,
}

impl PPU {
    pub fn new(bus: PPUBus) -> Self {
        Self {
            /* PPU Internal flags */
            v: 0,
            t: 0,
            x: 0,
            w: false,

            /* PPU Register flags */
            ppuctrl: PPUCTRL::empty(),
            ppumask: PPUMASK::empty(),
            ppustatus: PPUSTATUS::VBLANK | PPUSTATUS::SPRITE_OVERFLOW,
            oamaddr: 0,
            read_buffer: 0,
            warmup: true,
            delay: ControlledDelay::None,

            /* Wiring */
            nmi: false,

            /* Rendering attributes */
            scanline: 0,
            dot: 21,         // Follow cycle_count below
            cycle_count: 21, // Starts at 21 PPU cycles (7 cpu cycles * 3)
            background_rendering_unit: BackgroundRenderingUnit::new(),

            // Disregard the current units, will be replaced once sprite data is filled.
            sprite_rendering_units: [SpriteRenderingUnit::new(0, 0, 0, 0, false); 8],

            odd_frame: false,
            framebuffer: Framebuffer::new(),

            /* Sprite specific mem fetch */
            sprite_empty: false,
            sprite_fine_y: 0,
            sprite_tile_id: 0,
            horizontal_flip: false,

            /* OAM buffering variables */
            oam_eval_props: OAMEvaluationFields::new(),

            /* Wiring */
            data_bus: 0,
            bus,
        }
    }

    pub fn reset(&mut self) {
        // After ever reset, CPU runs a 7 cycle sequence that
        // we just hardcode
        self.cycle_count += 21;
        self.dot = 21;
        self.scanline = 0;
        self.framebuffer = Framebuffer::new();

        // Register related
        self.ppuctrl = PPUCTRL::empty();
        self.ppumask = PPUMASK::empty();
        self.read_buffer = 0;
        self.w = false;
        self.t = 0;
        self.x = 0;
        self.odd_frame = false;
        self.warmup = true;
        self.delay = ControlledDelay::None;

        // Other
        self.nmi = false;
    }

    /// Performs a "tick", meaning take a PPU cycle.
    pub fn tick(
        &mut self,
        cartridge: &mut Cartridge,
        palette: &Palette,
        screen: &mut NESApp,
    ) -> Result<(), NESError> {
        let pixel_color_info;

        match self.scanline {
            0..=239 | 261 => {
                // Grab pixels, even if rendering is off. Note that during warmup, rendering is
                // turned off, so this function will give 0x00 as the pixel
                if self.scanline != 261 && (1..=256).contains(&self.dot) {
                    pixel_color_info = self.determine_pixel();

                    let mut color_index =
                        self.bus.read(cartridge, 0x3F00 | u16::from(pixel_color_info))? & 0x3F;

                    // Apply the greyscale
                    if self.ppumask.contains(PPUMASK::GREYSCALE) {
                        color_index &= 0x30;
                    }

                    // Grab and set the pixel (the dot is 1-indexed)
                    let pos =
                        (self.scanline as usize) * Framebuffer::WIDTH + ((self.dot as usize) - 1);
                    self.framebuffer.pixels[pos] =
                        self.grab_color_from_palette(color_index, palette);

                    // If reached the end scanline and end dot, send an update to the screen
                    if self.scanline == 239 && self.dot == 256 {
                        screen.update_screen(&self.framebuffer.pixels);
                    }
                }

                // Clear NMI and VBlank
                if self.scanline == 261 && self.dot == 1 {
                    self.ppustatus.remove(
                        PPUSTATUS::VBLANK | PPUSTATUS::SPRITE_OVERFLOW | PPUSTATUS::SPRITE_ZERO_HIT,
                    );
                    self.toggle_nmi();

                    // Turn off warmup
                    self.warmup = false;
                }

                // Regardless of whether rendering is on, clear sprite props on dot 321
                if self.dot == 321 {
                    self.oam_eval_props = OAMEvaluationFields::new();
                }

                // DOTS 1-256: Visible part of the horizontal scanline. During rendering,
                // three things happen:
                //  1. Pixel fetching. From the background and sprite unit shift registers,
                //     we grab the pixel to draw. This happens above in the code in
                //     determine_pixel()
                //  2. Background memory fetch. This is an 8 cycle process that grabs the
                //     nametable byte, attribute byte, and pattern table bytes to push
                //     onto the shift registers
                //  3. Sprite memory fetch. Another 8 cycle process that grabs information
                //     about the sprite from OAM data, and fills the secondary OAM to be
                //     used in the sprite rendering units.
                //
                // Fetching pixel data must happen first. This also happens regardless of
                // whether rendering is on or not, so the determine pixel function happens
                // outside of the if statement.
                if self.rendering_enabled() {
                    // Fetch background memory
                    self.fetch_background_memory(cartridge)?;

                    // Performs the increments on coarse X and Y methodically
                    self.adjust_vram_address();

                    // Fetch sprite data and perform sprite evaluation
                    self.fetch_sprite_memory(cartridge)?;
                }
            }

            // Set VBlank
            241 if self.dot == 1 => {
                self.ppustatus.set(PPUSTATUS::VBLANK, true);

                // If nmi enable on, trigger it
                self.toggle_nmi();
            }

            // Idle scanlines
            240..=260 => {}
            _ => debug_assert!(
                false,
                "Scanline has a value above 261, the max value it should have."
            ),
        }

        // Handle anything that is currently being delayed
        self.handle_delay();

        // Step forward in the cycle
        self.step_cycle();
        Ok(())
    }
}

impl PPU {
    pub fn read(&self, cartridge: &mut Cartridge, address: u16) -> Result<u8, NESError> {
        self.bus.read(cartridge, address)
    }

    pub fn write(
        &mut self,
        cartridge: &mut Cartridge,
        address: u16,
        value: u8,
    ) -> Result<(), NESError> {
        self.bus.write(cartridge, address, value)
    }

    // CPU-specific memory-mapped IO functions
    // CPU will NEVER read in the OAMDMA address $4014. Instead, the CPU
    // will handle its own read and writes

    /// Given a memory-mapped address from CPU, return the expected contents.
    /// Will be given a raw address from CPU (e.g. $2002 PPUSTATUS)
    pub fn memory_mapped_read(
        &mut self,
        cartridge: &mut Cartridge,
        address: u16,
    ) -> Result<u8, NESError> {
        match address {
            // PPUSTATUS
            0x2002 => {
                // Or it with the open low 5 bits
                self.data_bus = self.ppustatus.bits() | (self.data_bus & 0x1F);
                self.w = false; // Always set this to false

                // Clear the vblank flag
                self.ppustatus.remove(PPUSTATUS::VBLANK);
                self.toggle_nmi();

                Ok(self.data_bus)
            }

            // OAMDATA
            0x2004 => {
                // During secondary OAM clear (scanline 0-239, dots 1-64), reads to this
                // return 0xFF:
                //
                // see: https://www.nesdev.org/wiki/PPU_sprite_evaluation
                if self.rendering_enabled() && (0..240).contains(&self.scanline) && (1..=64).contains(&self.dot) {
                    self.data_bus = 0xFF;
                } else {
                    self.data_bus = self.bus.read_oam(self.oamaddr)
                }

                Ok(self.data_bus)
            }

            // PPUDATA
            0x2007 => {
                let wrapped_val = self.v & 0x3FFF;

                if (0x3F00..=0x3FFF).contains(&wrapped_val) {
                    let mut palette_bits = self.bus.read(cartridge, wrapped_val)?;

                    if self.ppumask.contains(PPUMASK::GREYSCALE) {
                        palette_bits &= 0x30;
                    }

                    self.data_bus = (self.data_bus & 0xC0) | (palette_bits & 0x3F);
                    self.read_buffer = self.read(cartridge, wrapped_val & 0x2FFF)?
                } else {
                    // Simulate one call delay
                    self.data_bus = self.read_buffer;
                    self.read_buffer = self.read(cartridge, wrapped_val)?;
                }

                self.increment_vram_addr();
                Ok(self.data_bus)
            }

            // All other MMIO read calls just returns whatever was left last
            // in the data bus
            0x2000..=0x2007 => Ok(self.data_bus),
            _ => Err(NESError::Unmapped {
                address,
                access_type: AccessType::PPUMMIORead,
            }),
        }
    }

    pub fn memory_mapped_write(
        &mut self,
        cartridge: &mut Cartridge,
        address: u16,
        value: u8,
    ) -> Result<(), NESError> {
        // Invariant to all calls
        self.data_bus = value;

        // Return early if warming up.
        // Only returns on PPUCTRL, PPUMASK, PPUSCROLL, and PPUADDR
        if self.warmup && matches!(address & 0x07, 0 | 1 | 5 | 6) {
            return Ok(());
        }

        match address {
            // PPUCTRL
            0x2000 => {
                // Set nametable bytes
                self.t = (self.t & 0x73FF) | u16::from(value & 0x03) << 10;

                self.ppuctrl = PPUCTRL::from_bits_truncate(value);
                self.toggle_nmi(); // Make sure to toggle nmi if there

                Ok(())
            }

            // PPUMASK
            0x2001 => {
                self.ppumask = PPUMASK::from_bits_truncate(value);
                Ok(())
            }

            // OAMADDR
            0x2003 => {
                self.oamaddr = value;
                Ok(())
            }

            // OAMDATA
            0x2004 => {
                // Writes during the pre-render or visible scanlines during rendering to OAMDATA increment
                // the high 6 bits of oam_addr and doesn't actually perform a write
                //
                // see: https://www.nesdev.org/wiki/PPU_registers#OAMDATA_-_Sprite_RAM_data_($2004_read/write)
                if self.rendering_enabled()
                    && ((0..240).contains(&self.scanline) || self.scanline == 261)
                {
                    let mut high_bits = self.oamaddr >> 2;
                    high_bits = (high_bits + 1) & 0x3F;
                    self.oamaddr = (high_bits << 2) | (self.oamaddr & 0x03);
                } else {
                    self.bus.write_oam(self.oamaddr, value);
                    self.increment_oam_addr();
                }

                Ok(())
            }

            // PPUSCROLL
            0x2005 => {
                if self.w {
                    // 2nd write, mimic:
                    // t: FGH..AB CDE..... <- d: ABCDEFGH
                    let fgh = u16::from(value & 0x7) << 12;
                    let abcde = u16::from(value >> 3) << 5;

                    // Assemble to mask (make all untouched bits equal to 1 with 0xC1F)
                    self.t = fgh | abcde | (self.t & 0x0C1F);
                    self.w = false;
                } else {
                    // 1st write, mimic:
                    // t: ....... ...ABCDE <- d: ABCDE...
                    // x:              FGH <- d: .....FGH
                    let abcde = u16::from(value >> 3);
                    let fgh = value & 0x7;

                    // Set the registers (mask of 0x7FE0 sets all untouched bits equal to 1)
                    self.t = abcde | (self.t & 0x7FE0);
                    self.x = fgh;
                    self.w = true;
                }

                Ok(())
            }

            // PPUADDR
            0x2006 => {
                if self.w {
                    // 2nd write, mimic:
                    // t: ....... ABCDEFGH <- d: ABCDEFGH
                    self.t = (self.t & 0x7F00) | u16::from(value);
                    self.w = false;

                    // v is copied from t 2 PPU cycles after the second write
                    self.delay = ControlledDelay::PPUADDRSecondWrite(2);
                } else {
                    // 1st write, mimic:
                    // t: .CDEFGH ........ <- d: ..CDEFGH
                    // <unused>     <- d: AB......
                    // t: Z...... ........ <- 0 (bit Z is cleared)
                    self.t = (self.t & 0x00FF) | (u16::from(value << 2) << 6);
                    self.w = true;
                }

                Ok(())
            }

            // PPUDATA
            0x2007 => {
                let wrapped_val = self.v & 0x3FFF;
                self.write(cartridge, wrapped_val, value)?;
                self.increment_vram_addr();
                Ok(())
            }

            // All other MMIO read calls fills the data bus with with whatever
            // value was passed in
            0x2002 => Ok(()),

            _ => Err(NESError::Unmapped {
                address,
                access_type: AccessType::PPUMMIOWrite,
            }),
        }
    }
}

/**
 * Helper functions for PPU methods
 */
impl PPU {
    /// Increments VRAM address by a perdetermined amount based on
    /// the state of bit 2 in $2000
    /// Quirk: if in active rendering, perform a hori(v) and vert(v)
    /// instead of incrementing vram address
    fn increment_vram_addr(&mut self) {
        if self.rendering_enabled() && ((0..240).contains(&self.scanline) || self.scanline == 261) {
            self.increment_horizontal_v();
            self.increment_vertical_v();
        } else {
            self.v += if self.ppuctrl.contains(PPUCTRL::VRAM_ADDR_INC) {
                32
            } else {
                1
            };
    
            // Ensure that it stays within 15 bits (wrapping add)
            self.v &= 0x7FFF;
        }
    }

    /// Increments OAM address using wrapping add
    fn increment_oam_addr(&mut self) {
        self.oamaddr = self.oamaddr.wrapping_add(1);
    }

    /// Increments scanline safely
    fn increment_scanline(&mut self) {
        debug_assert!(
            self.scanline <= 261,
            "Scanline has a value above 261, the max value it should have."
        );

        if self.scanline == 261 {
            // CHECK IF NEED TO SKIP A DOT (if odd frame and rendering enabled)
            if self.odd_frame && self.rendering_enabled() {
                self.dot = 1;
            }

            self.scanline = 0;
            self.odd_frame = !self.odd_frame;
        } else {
            self.scanline += 1;
        }
    }

    /// Increments the cycle counts (the dots). This handles dot increment
    /// and wrapping of scanline
    fn step_cycle(&mut self) {
        debug_assert!(
            self.dot <= 340,
            "Dot has a value above 340, the max value it should have."
        );

        if self.dot == 340 {
            // Increment the scanline
            self.dot = 0;
            self.increment_scanline();
        } else {
            self.dot += 1;
        }

        self.cycle_count += 1;
    }

    /// Increments coarse X (simulates inc hori(v) )
    fn increment_horizontal_v(&mut self) {
        if (self.v & 0x001F) == 31 {
            // Reset coarse X to zero and switch nametable
            self.v &= !0x001F;
            self.v ^= 0x0400;
        } else {
            self.v += 1;
        }
    }

    /// Increments coarse Y (simulates inc vert(v) )
    fn increment_vertical_v(&mut self) {
        // Increment fine Y if it hasn't reached 7
        if (self.v & 0x7000) != 0x7000 {
            self.v += 0x1000;
            return;
        }

        // Set fine y to zero
        self.v &= !0x7000;
        let mut coarse_y = (self.v & 0x03E0) >> 5;

        if coarse_y == 29 {
            // Wrap coarse y and switch nametable
            coarse_y = 0;
            self.v ^= 0x0800;
        } else if coarse_y == 31 {
            // Edge case
            coarse_y = 0;
        } else {
            // Increment coarse y
            coarse_y += 1;
        }

        // Put coarse_y back into v
        self.v = (self.v & !0x03E0) | (coarse_y << 5);
    }

    fn rendering_enabled(&self) -> bool {
        self.ppumask
            .intersects(PPUMASK::BACKGROUND_RENDERING | PPUMASK::SPRITE_RENDERING)
    }

    /// Sets or clear the NMI wire based on whether both NMI enable
    /// and VBlank flag is turned on.
    fn toggle_nmi(&mut self) {
        let nmi_enable = self.ppuctrl.contains(PPUCTRL::VBLANK_NMI);
        let vblank = self.ppustatus.contains(PPUSTATUS::VBLANK);

        self.nmi = nmi_enable && vblank;
    }

    fn grab_color_from_palette(&mut self, color_index: u8, palette: &Palette) -> Color32 {
        debug_assert!(
            color_index <= 0x3F,
            "Color index not available in the palette."
        );

        // Build the color emphasis code (always from 0-7)
        // Always in order of BGR
        let emphasis = self.ppumask.bits() >> 5;

        // Return the color at the chosen palette
        palette.palettes[emphasis as usize][color_index as usize]
    }

    fn handle_delay(&mut self) {
        match self.delay {
            ControlledDelay::PPUADDRSecondWrite(count) => {
                if count <= 1 {
                    // Perform this delayed write
                    self.v = self.t;
                    self.delay = ControlledDelay::None;
                } else {
                    self.delay = ControlledDelay::PPUADDRSecondWrite(count - 1);
                }
            }

            ControlledDelay::None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::test_cartridge;
    use crate::util::palette::load_palette_from_file;

    /// A PPU that is past its warm-up period, so register writes take effect.
    fn new_ppu() -> PPU {
        let mut ppu = PPU::new(PPUBus::new());
        ppu.warmup = false;
        ppu
    }

    #[test]
    fn test_warmup_ignores_ctrl_mask_scroll_and_addr_writes() {
        let cartridge = &mut test_cartridge();
        let mut ppu = PPU::new(PPUBus::new());
        assert!(ppu.warmup);

        write(&mut ppu, cartridge, 0x2000, 0xFF);
        write(&mut ppu, cartridge, 0x2001, 0xFF);
        write(&mut ppu, cartridge, 0x2005, 0xFF);
        write(&mut ppu, cartridge, 0x2006, 0x3F);
        assert_eq!(ppu.ppuctrl, PPUCTRL::empty());
        assert_eq!(ppu.ppumask, PPUMASK::empty());
        assert_eq!(ppu.t, 0);
        assert!(!ppu.w);

        // Other registers still work during warm-up.
        write(&mut ppu, cartridge, 0x2003, 0x12);
        assert_eq!(ppu.oamaddr, 0x12);
    }

    #[test]
    fn test_warmup_ends_at_the_first_prerender_line() {
        let cartridge = &mut test_cartridge();
        let mut ppu = PPU::new(PPUBus::new());
        let palette = load_palette_from_file("palettes/2C02G_wiki.pal").unwrap();
        let ctx = eframe::egui::Context::default();
        let mut screen = NESApp::with_context(&ctx);

        while ppu.scanline != 261 || ppu.dot != 1 {
            ppu.tick(cartridge, &palette, &mut screen).unwrap();
        }
        assert!(ppu.warmup);
        ppu.tick(cartridge, &palette, &mut screen).unwrap();
        assert!(!ppu.warmup);

        write(&mut ppu, cartridge, 0x2000, 0x80);
        assert_eq!(ppu.ppuctrl, PPUCTRL::VBLANK_NMI);
    }

    #[test]
    fn test_reset_restarts_warmup() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();
        ppu.reset();

        write(&mut ppu, cartridge, 0x2000, 0x80);
        assert_eq!(ppu.ppuctrl, PPUCTRL::empty());
    }

    fn write(ppu: &mut PPU, cartridge: &mut Cartridge, address: u16, value: u8) {
        ppu.memory_mapped_write(cartridge, address, value).unwrap();
    }

    fn read(ppu: &mut PPU, cartridge: &mut Cartridge, address: u16) -> u8 {
        ppu.memory_mapped_read(cartridge, address).unwrap()
    }

    /// Finish the delayed copy from `t` into `v` after the second `$2006` write.
    fn apply_ppuaddr(ppu: &mut PPU) {
        for _ in 0..2 {
            ppu.handle_delay();
        }
    }

    /// Byte at `addr`, as a later `$2007` read would return it.
    fn read_vram(ppu: &mut PPU, cartridge: &mut Cartridge, addr: u16) -> u8 {
        read(ppu, cartridge, 0x2002);
        write(ppu, cartridge, 0x2006, (addr >> 8) as u8);
        write(ppu, cartridge, 0x2006, addr as u8);
        apply_ppuaddr(ppu);
        let _stale = read(ppu, cartridge, 0x2007);
        read(ppu, cartridge, 0x2007)
    }

    #[test]
    fn test_write_only_registers_read_back_the_last_bus_byte() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2000, 0xA4);
        assert_eq!(read(&mut ppu, cartridge, 0x2000), 0xA4);

        write(&mut ppu, cartridge, 0x2001, 0x18);
        assert_eq!(read(&mut ppu, cartridge, 0x2001), 0x18);
        assert_eq!(read(&mut ppu, cartridge, 0x2005), 0x18);
        assert_eq!(read(&mut ppu, cartridge, 0x2006), 0x18);

        // $2003 selects OAM. A read of $2003 itself is still the bus byte.
        write(&mut ppu, cartridge, 0x2003, 0x10);
        assert_eq!(read(&mut ppu, cartridge, 0x2005), 0x10);
        // Rendering is on now ($2001 = $18), so move past dots 1-64 where
        // $2004 reads return $FF during secondary OAM clear.
        ppu.dot = 100;
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x00);

        // Writing $2002 does not clear the write latch: the following $2006
        // is still the low byte, so the data lands at $2040.
        write(&mut ppu, cartridge, 0x2006, 0x20);
        write(&mut ppu, cartridge, 0x2002, 0x7F);
        assert_eq!(read(&mut ppu, cartridge, 0x2005), 0x7F);
        write(&mut ppu, cartridge, 0x2006, 0x40);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x5A);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2040), 0x5A);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2000), 0x00);
    }

    #[test]
    fn test_ppustatus_read_returns_powerup_flags() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        assert_eq!(
            read(&mut ppu, cartridge, 0x2002),
            (PPUSTATUS::VBLANK | PPUSTATUS::SPRITE_OVERFLOW).bits()
        );
        assert_eq!(read(&mut ppu, cartridge, 0x2000), 0xA0);
    }

    #[test]
    fn test_ppuscroll_second_write_changes_where_ppudata_lands() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // High address, vertical scroll, then a horizontal scroll so the latch is
        // armed again, then the low address. $C2 moves the byte from $2010 to $2310.
        write(&mut ppu, cartridge, 0x2006, 0x20);
        write(&mut ppu, cartridge, 0x2005, 0xC2);
        write(&mut ppu, cartridge, 0x2005, 0x00);
        write(&mut ppu, cartridge, 0x2006, 0x10);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x5A);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2310), 0x5A);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2010), 0x00);
    }

    #[test]
    fn test_ppustatus_read_restarts_ppuscroll_writes() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // The status read clears the latch, so $C2 is a horizontal scroll write.
        // The byte lands at $2010 instead of $2310.
        write(&mut ppu, cartridge, 0x2006, 0x20);
        read(&mut ppu, cartridge, 0x2002);
        write(&mut ppu, cartridge, 0x2005, 0xC2);
        write(&mut ppu, cartridge, 0x2006, 0x10);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x5A);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2010), 0x5A);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2310), 0x00);
    }

    #[test]
    fn test_ppuaddr_second_write_selects_the_stored_byte() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2006, 0x2C);
        write(&mut ppu, cartridge, 0x2006, 0x34);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0xAB);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2C34), 0xAB);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2C00), 0x00);
    }

    #[test]
    fn test_ppustatus_read_restarts_ppuaddr_writes() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // Status makes $21 another high byte. The low byte is the following $40,
        // so the data is at $2140. Without the status read it would be at $2021.
        write(&mut ppu, cartridge, 0x2006, 0x20);
        read(&mut ppu, cartridge, 0x2002);
        write(&mut ppu, cartridge, 0x2006, 0x21);
        write(&mut ppu, cartridge, 0x2006, 0x40);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0xAB);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2140), 0xAB);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2021), 0x00);
    }

    #[test]
    fn test_ppuaddr_after_scroll_still_addresses_the_requested_byte() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // Second scroll write sets the high address bit. The following address
        // writes still store at $2000.
        write(&mut ppu, cartridge, 0x2005, 0x00);
        write(&mut ppu, cartridge, 0x2005, 0x07);
        write(&mut ppu, cartridge, 0x2006, 0x20);
        write(&mut ppu, cartridge, 0x2006, 0x00);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x5A);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2000), 0x5A);
    }

    #[test]
    fn test_oamdata_write_is_read_back_at_that_slot_only() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2003, 0x10);
        write(&mut ppu, cartridge, 0x2004, 0x99);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x00);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x00);

        write(&mut ppu, cartridge, 0x2003, 0x10);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x99);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x99);
    }

    #[test]
    fn test_oamdata_write_at_ff_is_read_back_from_ff() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2003, 0xFF);
        write(&mut ppu, cartridge, 0x2004, 0x5A);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x00);

        write(&mut ppu, cartridge, 0x2003, 0xFF);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x5A);
        assert_eq!(read(&mut ppu, cartridge, 0x2004), 0x5A);
    }

    #[test]
    fn test_ppudata_read_returns_the_previous_byte() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2006, 0x2C);
        write(&mut ppu, cartridge, 0x2006, 0x34);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x11);
        write(&mut ppu, cartridge, 0x2007, 0x22);

        write(&mut ppu, cartridge, 0x2006, 0x2C);
        write(&mut ppu, cartridge, 0x2006, 0x34);
        apply_ppuaddr(&mut ppu);
        assert_eq!(read(&mut ppu, cartridge, 0x2007), 0x00);
        assert_eq!(read(&mut ppu, cartridge, 0x2007), 0x11);
        assert_eq!(read(&mut ppu, cartridge, 0x2007), 0x22);
    }

    #[test]
    fn test_ppudata_second_byte_lands_32_ahead_when_ctrl_bit_set() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        write(&mut ppu, cartridge, 0x2000, 0x04);
        write(&mut ppu, cartridge, 0x2006, 0x20);
        write(&mut ppu, cartridge, 0x2006, 0x00);
        apply_ppuaddr(&mut ppu);
        write(&mut ppu, cartridge, 0x2007, 0x77);
        write(&mut ppu, cartridge, 0x2007, 0x88);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2000), 0x77);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2020), 0x88);
        assert_eq!(read_vram(&mut ppu, cartridge, 0x2001), 0x00);
    }

    #[test]
    fn test_mmio_rejects_address_outside_registers() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        assert!(ppu.memory_mapped_read(cartridge, 0x4014).is_err());
        assert!(ppu.memory_mapped_write(cartridge, 0x4014, 0x00).is_err());
    }

    /// Ticks until the PPU is about to run the given scanline and dot.
    fn tick_until(
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        scanline: u16,
        dot: u16,
    ) -> Result<(), NESError> {
        let palette = load_palette_from_file("palettes/2C02G_wiki.pal")?;
        let ctx = eframe::egui::Context::default();
        let mut screen = NESApp::with_context(&ctx);

        while ppu.scanline != scanline || ppu.dot != dot {
            ppu.tick(cartridge, &palette, &mut screen)?;
        }
        Ok(())
    }

    #[test]
    fn test_ppudata_mirrors_addresses_above_3fff() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // Backdrop color, read back through its mirror at the end
        write(&mut ppu, cartridge, 0x2006, 0x3F);
        write(&mut ppu, cartridge, 0x2006, 0x00);
        tick_until(&mut ppu, cartridge, 0, 30).unwrap();
        write(&mut ppu, cartridge, 0x2007, 0x21);

        // $2006 can only reach $3FFF, so step past it 32 bytes at a time
        write(&mut ppu, cartridge, 0x2000, 0x04);
        write(&mut ppu, cartridge, 0x2006, 0x3F);
        write(&mut ppu, cartridge, 0x2006, 0xE0);
        tick_until(&mut ppu, cartridge, 0, 40).unwrap();
        for _ in (0x3FE0..0x6000).step_by(32) {
            read(&mut ppu, cartridge, 0x2007);
        }

        // $6000 mirrors $2000
        write(&mut ppu, cartridge, 0x2007, 0x5A);

        // $7F00 mirrors $3F00, and palette reads are not delayed by a read
        for _ in (0x6020..0x7F00).step_by(32) {
            read(&mut ppu, cartridge, 0x2007);
        }
        assert_eq!(read(&mut ppu, cartridge, 0x2007) & 0x3F, 0x21);

        assert_eq!(read_vram(&mut ppu, cartridge, 0x2000), 0x5A);
    }

    #[test]
    fn test_sprite_evaluation_restarts_after_rendering_is_toggled_mid_line() {
        let cartridge = &mut test_cartridge();
        let mut ppu = new_ppu();

        // Eight sprites at Y = 100 fill secondary OAM, the rest are off screen
        write(&mut ppu, cartridge, 0x2003, 0x00);
        for sprite in 0..64 {
            let y = if sprite < 8 { 100 } else { 0xFF };
            for byte in [y, 0x00, 0x00, 0x00] {
                write(&mut ppu, cartridge, 0x2004, byte);
            }
        }

        // Rendering is off while evaluation would normally be reset (dot 321)
        tick_until(&mut ppu, cartridge, 100, 0).unwrap();
        write(&mut ppu, cartridge, 0x2001, 0x18);
        tick_until(&mut ppu, cartridge, 100, 300).unwrap();
        write(&mut ppu, cartridge, 0x2001, 0x00);
        tick_until(&mut ppu, cartridge, 100, 325).unwrap();
        write(&mut ppu, cartridge, 0x2001, 0x18);

        // The next line must evaluate from scratch and find the sprites again
        tick_until(&mut ppu, cartridge, 101, 257).unwrap();
        for slot in 0..8 {
            assert_eq!(ppu.bus.read_secondary_oam(slot * 4).unwrap(), 100);
        }
    }
}
