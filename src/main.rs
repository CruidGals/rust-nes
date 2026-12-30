use std::error::Error;

use crate::util::error::NESError;

use crate::util::palette::{self, Palette, load_palette_from_file};
use crate::{
    cartridge::Cartridge,
    cpu::{CPU, cpubus::CPUBus},
    ppu::{PPU, ppubus::PPUBus},
    screen::run_gui,
};

mod cartridge;
mod cpu;
mod ppu;
mod screen;
mod util;
mod controller;

pub struct NES {
    pub cartridge: Cartridge,
    pub cpu: CPU,
    pub ppu: PPU,
}

impl NES {
    pub fn tick(&mut self, palette: &Palette) -> Result<bool, NESError> {
        let mut frame_done = self.ppu.tick(&mut self.cartridge, palette)?;
        self.cpu.poll_nmi(&mut self.ppu);
        frame_done |= self.ppu.tick(&mut self.cartridge, palette)?;
        frame_done |= self.ppu.tick(&mut self.cartridge, palette)?;
        self.cpu.tick(&mut self.ppu, &mut self.cartridge)?;

        Ok(frame_done)
    }
}

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    // TODO: Load the screen (not started yet)

    run_gui()?;

    // Try using test rom
    let rom = std::fs::read("roms/nestest.nes")?;
    let mut nes = power_up(&rom)?;

    // Setup the nestest
    nes.cpu.pc = 0xC000;
    while nes.cpu.instructions_ran < 8991 {
        nes.cpu.tick(&mut nes.ppu, &mut nes.cartridge)?;
    }

    Ok(())
}

/// Power up function for the NES. Creates entirely new dependencies.
/// For now it just returns an NES struct containing the dependencies
/// required to use an NES
fn power_up(rom: &[u8]) -> Result<NES, NESError> {
    let mut cartridge = Cartridge::new(rom)?;
    let mut ppu = PPU::new(PPUBus::new());
    let cpu = CPU::new(CPUBus::new(), false, &mut ppu, &mut cartridge)?;

    Ok(NES {
        cartridge,
        cpu,
        ppu,
    })
}

fn reset() {
    todo!()
}

fn tick() {
    todo!()
}
