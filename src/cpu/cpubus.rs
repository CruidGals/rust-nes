/***
 * Bus speciically to connect CPU components
 */

use crate::{controller::ConnectedControllers, ppu::PPU, util::error::AccessType};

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
        controllers: &mut ConnectedControllers,
        address: u16,
    ) -> Result<u8, NESError> {
        match address {
            // 2KB Internal VRAM is mirrored 4 times
            0x0000..=0x1FFF => Ok(self.vram[(address & 0x7FF) as usize]),

            // Memory mapped reads
            0x2000..=0x3FFF => Ok(ppu.memory_mapped_read(cartridge, 0x2000 | (address & 0x07))?),

            // Poll the value of each controller
            // TODO: handle open bus behavior, creating a data bus for all read/write to flow
            0x4016 => Ok(controllers.controller_one.poll()),
            0x4017 => Ok(controllers.controller_two.poll()),

            // TODO: Placeholder controller reads and APU functionality, implement before testing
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
        controllers: &mut ConnectedControllers,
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
            0x2000..=0x3FFF => {
                Ok(ppu.memory_mapped_write(cartridge, 0x2000 | (address & 0x07), value)?)
            }

            // Writing the strobe to both controllers
            0x4016 => {
                let strobe = (value & 1) == 1;

                controllers.controller_one.load_snapshot(strobe);
                controllers.controller_two.load_snapshot(strobe);

                Ok(())
            }

            // Writing to either ram or bank switching
            0x4000..=0xFFFF => cartridge.cpu_write(address, value),
        }
    }
}
