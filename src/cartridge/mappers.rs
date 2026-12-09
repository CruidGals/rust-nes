/***
 * Mapper trait declaration
 */

use crate::util::error::NESError;
automod::dir!("src/cartridge/mappers");

/// Helper function for mappers to ensure ROM sizes don't go past their limits
pub fn check_size(name: &str, size: usize, max_size: usize) -> Result<(), NESError> {
    if size > max_size {
        Err(NESError::BankLimit {
            reason: format!(
                "{name} size is outside of maximum for this mapper: {size} > {max_size}"
            ),
        })
    } else {
        Ok(())
    }
}

pub trait Mapper: std::fmt::Debug {
    /// Wrapper function to capture CPU reads to PRG_ROM and PRG_RAM. The raw CPU
    /// read address must be preserved in the addr argument (e.g a 0x8000 should
    /// be passed in as 0x8000 rather than 0x0000). Structs that implement this
    /// function will handle this offset accordingly.
    fn cpu_read(&self, addr: u16) -> Result<u8, NESError>;

    /// Wrapper function to capture CPU writes to the cartridge. Functionality is
    /// often used in bank switching; mapper controls the behavior of this.
    fn cpu_write(&mut self, addr: u16, value: u8) -> Result<(), NESError>;

    /// Wrapper function to capture PPU reads to CHR_ROM and CHR_RAM. The raw PPU
    /// read address must be preserved in the addr argument (e.g a 0x3000 should
    /// be passed in as 0x3000 rather than 0x1000). Structs that implement this
    /// function will handle this offset accordingly.
    fn ppu_read(&self, addr: u16) -> Result<u8, NESError>;

    /// Wrapper function to capture PPUP writes to the cartridge. Functionality is
    /// often used in bank switching; mapper controls the behavior of this.
    fn ppu_write(&mut self, addr: u16, value: u8) -> Result<(), NESError>;

    /// For advanced mappers, mappers can trigger the IRQ. By default, this
    /// return false.
    fn irq_pending(&self) -> bool {
        false
    }
}

pub fn choose_mapper(
    mapper_number: u16,
    submapper_number: u8,
    prg_rom: Vec<u8>,
    chr_rom: Vec<u8>,
    prg_ram: Vec<u8>,
    _chr_ram: Vec<u8>,
    _prg_nvram: Vec<u8>,
    _chr_nvram: Vec<u8>,
    trainer_data: Option<Vec<u8>>,
) -> Result<Box<dyn Mapper>, NESError> {
    match (mapper_number, submapper_number) {
        (0, 0) => Ok(Box::new(nrom::NROM::new(
            prg_rom,
            chr_rom,
            prg_ram,
            trainer_data,
        )?)),
        _ => Err(NESError::Mapper {
            number: mapper_number,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_size() {
        assert!(check_size("PRG_ROM", 16 * 1024, 32 * 1024).is_ok());
        assert!(check_size("PRG_ROM", 32 * 1024, 32 * 1024).is_ok());
        assert!(check_size("PRG_ROM", 32 * 1024 + 1, 32 * 1024).is_err());
    }
}
