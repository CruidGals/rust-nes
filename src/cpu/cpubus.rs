/***
 * Bus speciically to connect CPU components
 */

use crate::{ppu::PPU, util::error::AccessType};

use super::super::cartridge::Cartridge;
use crate::util::error::NESError;

#[derive(Debug)]
pub struct CPUBus {
    vram: [u8; 2048], // 2KB of internal vram
}

impl CPUBus {
    pub fn new() -> Self {
        Self { vram: [0; 2048] }
    }

    ///
    /// Read from CPU vram or through memory mapped I/O
    ///
    pub fn read(
        &self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        address: u16,
    ) -> Result<u8, NESError> {
        match address {
            // 2KB Internal VRAM is mirrored 4 times
            0x0000..=0x1FFF => Ok(self.vram[(address & 0x7FF) as usize]),

            // Memory mapped reads
            0x2000..=0x3FFF => Ok(ppu.memory_mapped_read(cartridge, 0x2000 | (address & 0x07))?),

            // TODO: Placeholder controller reads, make sure to implement before testing
            0x4000..=0x5FFF => Ok(0x40),

            // Catridge reads (hold interrupt vectors too)
            0x6000..=0xFFFF => cartridge.cpu_read(address),

            _ => Err(NESError::Unmapped {
                address,
                access_type: AccessType::CPURead,
            }),
        }
    }

    ///
    /// Write to CPU vram or through memory mapped I/O
    ///
    pub fn write(
        &mut self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        address: u16,
        value: u8,
    ) -> Result<(), NESError> {
        match address {
            // 2KB Internal VRAM is mirrored 4 times
            0x0000..=0x1FFF => {
                self.vram[(address & 0x7FF) as usize] = value;
                Ok(())
            }

            // Memory mapped writes
            // TODO: Make sure implement ignore writes to certain registers until reach
            // prerender scanline of next frame
            0x2000..=0x3FFF => {
                Ok(ppu.memory_mapped_write(cartridge, 0x2000 | (address & 0x07), value)?)
            }

            // Writing to either ram or bank switching
            0x4000..=0xFFFF => cartridge.cpu_write(address, value),
        }
    }
}
