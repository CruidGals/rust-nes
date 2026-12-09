//! Sprite evaluation: clearing secondary OAM and copying in-range sprites into it.

use crate::util::error::NESError;
use crate::{
    cartridge::Cartridge,
    ppu::{PPU, PPUCTRL, PPUSTATUS},
};

#[derive(Debug)]
enum SpriteEvalState {
    Copying,                // Copying into secondary OAM
    OverflowCheck,          // Checking for overflow (no writes happen)
    OverflowDummyReads(u8), // After 9th sprite found, count down reads
    Done,                   // Done with everything (no writes happen)
}

#[derive(Debug)]
pub struct OAMEvaluationFields {
    curr_sprite: u8, // Sprite number iterating over on primary OAM
    curr_byte: u8,   // What byte (0-3) within that sprite
    sec_pointer: u8, // Pointing to the next open slot in secondary OAM

    read_buffer: u8,
    eval_state: SpriteEvalState,

    // Toggles when sprite zero is in range.
    sprite_zero_found: bool,
}

impl OAMEvaluationFields {
    pub fn new() -> Self {
        Self {
            curr_sprite: 0,
            curr_byte: 0,
            sec_pointer: 0,
            read_buffer: 0,
            eval_state: SpriteEvalState::Copying,
            sprite_zero_found: false,
        }
    }

    pub fn increment_curr_sprite(&mut self) {
        if self.curr_sprite == 63 {
            self.curr_sprite = 0;

            // Checked through all sprites!
            self.eval_state = SpriteEvalState::Done;
        } else {
            self.curr_sprite += 1;
        }
    }

    pub fn increment_curr_byte(&mut self, overflow_into_sprite: bool) {
        if self.curr_byte == 3 {
            self.curr_byte = 0;

            if overflow_into_sprite {
                self.increment_curr_sprite();
            }
        } else {
            self.curr_byte += 1;
        }
    }

    pub fn increment_sec_pointer(&mut self) {
        if self.sec_pointer == 31 {
            self.eval_state = SpriteEvalState::OverflowCheck;
        } else if self.sec_pointer == 35 {
            self.eval_state = SpriteEvalState::Done;
        }

        self.sec_pointer += 1;
    }
}

impl PPU {
    pub fn secondary_oam_clear(&mut self) -> Result<(), NESError> {
        // If the dots aren't between 1 and 64 (inclusive), there is a serious error
        // in the code. Also check if the scanline is within range
        debug_assert!(
            self.scanline <= 239 && (1..=64).contains(&self.dot),
            "Secondary OAM clear is called outside of expected cycle range or scanline range"
        );

        // Clearing takes two cycles: one is probably reading $FF and next for writing
        // $FF into the byte. Use modulo to time the writes and the dot count to position
        // the writes.
        if self.dot.is_multiple_of(2) {
            self.bus
                .write_secondary_oam((self.dot / 2 - 1) as u8, 0xFF)?;
        }

        Ok(())
    }

    pub fn sprite_evaluation(&mut self) -> Result<(), NESError> {
        debug_assert!(
            self.scanline <= 239 && (65..=256).contains(&self.dot),
            "Sprite evaluation is called outside of expected cycle range or scanline range"
        );

        // Read from primary oam odd cycle, write to secondary even cycle
        let address = self.oam_eval_props.curr_sprite * 4 + self.oam_eval_props.curr_byte;
        if self.dot % 2 == 1 {
            self.oam_eval_props.read_buffer = self.bus.read_oam(address);
            return Ok(());
        }

        match self.oam_eval_props.eval_state {
            SpriteEvalState::Copying => {
                // Write
                self.bus.write_secondary_oam(
                    self.oam_eval_props.sec_pointer,
                    self.oam_eval_props.read_buffer,
                )?;

                // Check the y coordinate if in range or not iterating over y coordinate
                let in_range = sprite_y_in_range(
                    self.scanline as u8,
                    self.oam_eval_props.read_buffer,
                    self.ppuctrl.contains(PPUCTRL::SPRITE_SIZE),
                );

                if (self.oam_eval_props.curr_byte == 0 && in_range)
                    || (self.oam_eval_props.curr_byte > 0)
                {
                    // Check if found the zeroth sprite
                    if self.oam_eval_props.curr_sprite == 0 {
                        self.oam_eval_props.sprite_zero_found = true;
                    }

                    self.oam_eval_props.increment_sec_pointer();
                    self.oam_eval_props.increment_curr_byte(true);
                } else {
                    // Not in range
                    self.oam_eval_props.increment_curr_sprite();
                }
            }
            SpriteEvalState::OverflowCheck => {
                // Check if in range
                let in_range = sprite_y_in_range(
                    self.scanline as u8,
                    self.oam_eval_props.read_buffer,
                    self.ppuctrl.contains(PPUCTRL::SPRITE_SIZE),
                );

                if in_range {
                    // Found a sprite to overflow
                    self.ppustatus.set(PPUSTATUS::SPRITE_OVERFLOW, true);
                    self.oam_eval_props.eval_state = SpriteEvalState::OverflowDummyReads(2);
                    self.oam_eval_props.increment_curr_byte(true);
                } else {
                    // Not in range, update sprite and byte
                    self.oam_eval_props.increment_curr_sprite();
                    self.oam_eval_props.increment_curr_byte(false);
                }
            }
            SpriteEvalState::OverflowDummyReads(count) => {
                self.oam_eval_props.increment_curr_byte(true);

                if count == 0 {
                    self.oam_eval_props.eval_state = SpriteEvalState::Done;
                } else {
                    self.oam_eval_props.eval_state = SpriteEvalState::OverflowDummyReads(count - 1);
                }
            }
            SpriteEvalState::Done => {
                // Just keep incrementing n
                self.oam_eval_props.increment_curr_sprite();
            }
        }

        Ok(())
    }

    pub fn sprite_memory_fetch(&mut self, cartridge: &mut Cartridge) -> Result<(), NESError> {
        debug_assert!(
            (self.scanline <= 239 || self.scanline == 261) && (257..=320).contains(&self.dot),
            "Sprite memory fetch is called outside of expected cycle range or scanline range"
        );

        // Set the sprite zero flag if found
        self.sprite_rendering_units[0].is_zero_sprite = self.oam_eval_props.sprite_zero_found;

        // 8 sprites for 8 cycles, find what sprite number using floor division
        let sprite_num = (self.dot - 257) / 8;
        self.step_sprite_memory_fetch(cartridge, sprite_num as usize)?;

        Ok(())
    }

    /// Dummy reads to the read buffer while background shift registers
    /// are initializing.
    pub fn sprite_dummy_read(&mut self) -> Result<(), NESError> {
        debug_assert!(
            (self.scanline <= 239 || self.scanline == 261) && (self.dot == 0 || self.dot >= 321),
            "Sprite dummy read is called outside of expected cycle range or scanline range"
        );

        self.oam_eval_props.read_buffer = self
            .bus
            .read_secondary_oam(self.oam_eval_props.sec_pointer)?;
        Ok(())
    }
}

/// Checks if the sprite y is in range given scanline, y coordinate, and if
/// the sprite is 8x16 or not.
fn sprite_y_in_range(scanline: u8, y_coord: u8, sprite_size_enabled: bool) -> bool {
    if sprite_size_enabled {
        y_coord <= scanline && scanline - y_coord < 16
    } else {
        y_coord <= scanline && scanline - y_coord < 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cartridge::Cartridge, ppu::ppubus::PPUBus};

    fn new_ppu() -> PPU {
        PPU::new(PPUBus::new())
    }

    /// PPU plus the NROM cartridge whose CHR ROM holds the given (address, byte) pairs.
    fn ppu_with_chr(chr_bytes: &[(usize, u8)]) -> (PPU, Cartridge) {
        const PRG_BANK: usize = 16 * 1024;
        const CHR_BANK: usize = 8 * 1024;

        let mut rom = vec![0u8; 16 + PRG_BANK + CHR_BANK];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        for &(address, value) in chr_bytes {
            rom[16 + PRG_BANK + address] = value;
        }

        (PPU::new(PPUBus::new()), Cartridge::new(&rom).unwrap())
    }

    /// Fills OAM with $FF (every sprite off screen) and clears the power-up overflow flag
    fn hide_all_sprites(ppu: &mut PPU) {
        for address in 0..=255u8 {
            ppu.bus.write_oam(address, 0xFF);
        }
        ppu.ppustatus.remove(PPUSTATUS::SPRITE_OVERFLOW);
    }

    /// Writes Y, tile, attribute, X for one sprite in primary OAM
    fn write_sprite(ppu: &mut PPU, index: u8, bytes: [u8; 4]) {
        for (offset, byte) in bytes.into_iter().enumerate() {
            ppu.bus.write_oam(index * 4 + offset as u8, byte);
        }
    }

    fn secondary_sprite(ppu: &PPU, slot: u8) -> [u8; 4] {
        std::array::from_fn(|offset| ppu.bus.read_secondary_oam(slot * 4 + offset as u8).unwrap())
    }

    /// Runs dots 1-256 of a visible scanline: secondary OAM clear, then evaluation
    fn evaluate_scanline(ppu: &mut PPU, scanline: u16) {
        ppu.scanline = scanline;
        ppu.oam_eval_props = OAMEvaluationFields::new();
        for dot in 1..=64 {
            ppu.dot = dot;
            ppu.secondary_oam_clear().unwrap();
        }
        for dot in 65..=256 {
            ppu.dot = dot;
            ppu.sprite_evaluation().unwrap();
        }
    }

    /// Runs dots 257-320 of the current scanline
    fn fetch_sprites(ppu: &mut PPU, cartridge: &mut Cartridge) {
        for dot in 257..=320 {
            ppu.dot = dot;
            ppu.sprite_memory_fetch(cartridge).unwrap();
        }
    }

    #[test]
    fn sprite_evaluation_selects_the_first_eight_sprites_on_the_line() {
        // On scanline 20, a sprite is in range when Y is 13..=20 (8x8) or 5..=20 (8x16)
        let mut ppu = new_ppu();
        hide_all_sprites(&mut ppu);
        write_sprite(&mut ppu, 2, [20, 0x11, 0x01, 0x21]); // Top row
        write_sprite(&mut ppu, 3, [21, 0x12, 0x02, 0x22]); // Starts one line lower
        write_sprite(&mut ppu, 4, [12, 0x13, 0x03, 0x23]); // Ninth row, only exists in 8x16
        write_sprite(&mut ppu, 5, [13, 0x14, 0x20, 0x24]); // Bottom row
        write_sprite(&mut ppu, 40, [16, 0x15, 0xC0, 0x25]);
        write_sprite(&mut ppu, 63, [0xF0, 0x16, 0x00, 0x26]);

        evaluate_scanline(&mut ppu, 20);
        assert_eq!(secondary_sprite(&ppu, 0), [20, 0x11, 0x01, 0x21]);
        assert_eq!(secondary_sprite(&ppu, 1), [13, 0x14, 0x20, 0x24]);
        assert_eq!(secondary_sprite(&ppu, 2), [16, 0x15, 0xC0, 0x25]);
        // Out-of-range Y bytes are still written to the next free slot, so it ends with sprite 63's Y
        assert_eq!(secondary_sprite(&ppu, 3), [0xF0, 0xFF, 0xFF, 0xFF]);
        for slot in 4..8 {
            assert_eq!(secondary_sprite(&ppu, slot), [0xFF; 4]);
        }
        assert!(!ppu.ppustatus.contains(PPUSTATUS::SPRITE_OVERFLOW));

        // 8x16 sprites are 16 lines tall, so sprite 4 joins in OAM order
        ppu.ppuctrl.insert(PPUCTRL::SPRITE_SIZE);
        evaluate_scanline(&mut ppu, 20);
        assert_eq!(secondary_sprite(&ppu, 0), [20, 0x11, 0x01, 0x21]);
        assert_eq!(secondary_sprite(&ppu, 1), [12, 0x13, 0x03, 0x23]);
        assert_eq!(secondary_sprite(&ppu, 2), [13, 0x14, 0x20, 0x24]);
        assert_eq!(secondary_sprite(&ppu, 3), [16, 0x15, 0xC0, 0x25]);
        ppu.ppuctrl.remove(PPUCTRL::SPRITE_SIZE);

        // Exactly eight sprites on the line fit without overflow
        hide_all_sprites(&mut ppu);
        for index in 0..8 {
            write_sprite(&mut ppu, index, [20, index, 0x00, index]);
        }
        evaluate_scanline(&mut ppu, 20);
        for slot in 0..8 {
            assert_eq!(secondary_sprite(&ppu, slot), [20, slot, 0x00, slot]);
        }
        assert!(!ppu.ppustatus.contains(PPUSTATUS::SPRITE_OVERFLOW));

        // A ninth sprite is dropped and sets the overflow flag
        write_sprite(&mut ppu, 8, [20, 8, 0x00, 8]);
        evaluate_scanline(&mut ppu, 20);
        for slot in 0..8 {
            assert_eq!(secondary_sprite(&ppu, slot), [20, slot, 0x00, slot]);
        }
        assert!(ppu.ppustatus.contains(PPUSTATUS::SPRITE_OVERFLOW));

        // Overflow bug, false positive: after a miss on sprite 8, the PPU reads
        // sprite 9's tile byte as its Y coordinate
        hide_all_sprites(&mut ppu);
        for index in 0..8 {
            write_sprite(&mut ppu, index, [20, index, 0x00, index]);
        }
        write_sprite(&mut ppu, 9, [0xF0, 20, 0xFF, 0xFF]);
        evaluate_scanline(&mut ppu, 20);
        assert!(ppu.ppustatus.contains(PPUSTATUS::SPRITE_OVERFLOW));

        // Overflow bug, false negative: sprite 9 is on the line, but its Y is never checked
        hide_all_sprites(&mut ppu);
        for index in 0..8 {
            write_sprite(&mut ppu, index, [20, index, 0x00, index]);
        }
        write_sprite(&mut ppu, 9, [20, 0xFF, 0xFF, 0xFF]);
        evaluate_scanline(&mut ppu, 20);
        assert!(!ppu.ppustatus.contains(PPUSTATUS::SPRITE_OVERFLOW));
    }

    #[test]
    fn sprite_memory_fetch_loads_each_unit_with_its_row() {
        let (mut ppu, mut cartridge) = ppu_with_chr(&[
            // Tile $02, row 3
            (0x0023, 0b1100_0000),
            (0x002B, 0b0000_0011),
            // Tile $03, row 2 (row 5 when flipped vertically) and row 5
            (0x0032, 0b1110_0000),
            (0x003A, 0b0000_0001),
            (0x0035, 0xAA),
            (0x003D, 0x55),
            // Tile $FF, row 0, which empty slots fetch
            (0x0FF0, 0xFF),
            (0x0FF8, 0xFF),
            // 8x16 tile pair $04/$05 in $1000: row 2 of the top and bottom tile
            (0x1042, 0x11),
            (0x104A, 0x22),
            (0x1052, 0b0011_1100),
            (0x105A, 0b0001_1000),
        ]);
        hide_all_sprites(&mut ppu);
        write_sprite(&mut ppu, 0, [17, 0x02, 0x01, 40]); // Row 3, palette 1, in front
        write_sprite(&mut ppu, 1, [15, 0x03, 0xE2, 100]); // Row 5, both flips, behind, palette 2

        // Leftover pattern data from an earlier line
        for unit in ppu.sprite_rendering_units.iter_mut() {
            unit.pattern_low_shift_reg = 0xFF;
            unit.pattern_high_shift_reg = 0xFF;
        }

        evaluate_scanline(&mut ppu, 20);
        fetch_sprites(&mut ppu, &mut cartridge);

        let units = ppu.sprite_rendering_units;
        assert_eq!(units[0].pattern_low_shift_reg, 0b1100_0000);
        assert_eq!(units[0].pattern_high_shift_reg, 0b0000_0011);
        assert_eq!(units[0].attribute_data, 0b001);
        assert_eq!(units[0].down_counter, 40);
        assert!(units[0].is_zero_sprite);

        assert_eq!(units[1].pattern_low_shift_reg, 0b0000_0111);
        assert_eq!(units[1].pattern_high_shift_reg, 0b1000_0000);
        assert_eq!(units[1].attribute_data, 0b110);
        assert_eq!(units[1].down_counter, 100);

        for unit in &units[2..] {
            assert_eq!(unit.pattern_low_shift_reg, 0x00);
            assert_eq!(unit.pattern_high_shift_reg, 0x00);
        }

        // Pre-render line evaluates nothing, so no sprites draw on scanline 0
        ppu.scanline = 261;
        ppu.oam_eval_props = OAMEvaluationFields::new();
        fetch_sprites(&mut ppu, &mut cartridge);
        for unit in &ppu.sprite_rendering_units {
            assert_eq!(unit.pattern_low_shift_reg, 0x00);
            assert_eq!(unit.pattern_high_shift_reg, 0x00);
        }
        assert!(!ppu.sprite_rendering_units[0].is_zero_sprite);

        // 8x16: odd tile selects $1000, row 10 is row 2 of the bottom tile.
        // Sprite 3 lands in unit 0 but is not OAM sprite 0.
        ppu.ppuctrl.insert(PPUCTRL::SPRITE_SIZE);
        hide_all_sprites(&mut ppu);
        write_sprite(&mut ppu, 3, [20, 0x05, 0x00, 8]);
        evaluate_scanline(&mut ppu, 30);
        fetch_sprites(&mut ppu, &mut cartridge);
        assert_eq!(
            ppu.sprite_rendering_units[0].pattern_low_shift_reg,
            0b0011_1100
        );
        assert_eq!(
            ppu.sprite_rendering_units[0].pattern_high_shift_reg,
            0b0001_1000
        );
        assert_eq!(ppu.sprite_rendering_units[0].down_counter, 8);
        assert!(!ppu.sprite_rendering_units[0].is_zero_sprite);
    }

    #[test]
    fn sprite_dummy_read_reads_the_first_secondary_oam_byte() {
        let mut ppu = new_ppu();
        ppu.bus.write_secondary_oam(0, 0x42).unwrap();
        ppu.bus.write_secondary_oam(1, 0x43).unwrap();
        ppu.bus.write_secondary_oam(31, 0x5F).unwrap();

        for scanline in [0, 239, 261] {
            ppu.scanline = scanline;
            ppu.oam_eval_props = OAMEvaluationFields::new();
            for dot in 321..=340 {
                ppu.dot = dot;
                ppu.sprite_dummy_read().unwrap();
                assert_eq!(ppu.oam_eval_props.read_buffer, 0x42);
            }
        }

        // Reads leave secondary OAM untouched
        assert_eq!(ppu.bus.read_secondary_oam(0).unwrap(), 0x42);
        assert_eq!(ppu.bus.read_secondary_oam(1).unwrap(), 0x43);
        assert_eq!(ppu.bus.read_secondary_oam(31).unwrap(), 0x5F);
    }

    #[test]
    fn secondary_oam_clear_correctly_clears() {
        let mut ppu = new_ppu();

        // Fill secondary OAM with arbitrary numbers
        for i in 0..32 {
            ppu.bus.write_secondary_oam(i, i).unwrap();
        }

        // Assert that the secondary OAM is NOT empty anywhere
        for i in 0..32 {
            assert_ne!(ppu.bus.read_secondary_oam(i).unwrap(), 0xFF);
        }

        // Try the clear
        ppu.dot = 1;
        for _ in 0..64 {
            ppu.secondary_oam_clear().unwrap();
            ppu.dot += 1;
        }

        // Assert that secondary OAM is ALL empty
        for i in 0..32 {
            assert_eq!(ppu.bus.read_secondary_oam(i).unwrap(), 0xFF);
        }
    }
}
