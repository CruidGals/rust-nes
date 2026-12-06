//! Defines the error enum used throughout the entire create
use core::fmt;

use thiserror::Error;

#[derive(Error, Debug)]
pub enum NESError {
    #[error("Error loading rom: {reason}")]
    Rom { reason: String },

    #[error("Palette with filepath: {file} is invalid.")]
    Palette { file: String },

    #[error("Unimplemented mapper requested: {number}")]
    Mapper { number: u16 },

    #[error("Size mismatch when loading bank: {reason}")]
    BankLimit { reason: String },

    #[error("Error accessing {address:#X} on following access_type: {access_type}")]
    Unmapped {
        address: u16,
        access_type: AccessType,
    },

    #[error("DMCDMA is not implemented.")]
    UnimplementedDMCDMA,

    #[error("Illegal opcode called: {0}")]
    IllegalOpcode(u8),

    #[error("Cycle step {step} is out of range for op_type: {op_type}")]
    CycleStepOutOfBounds { step: u8, op_type: String },

    #[error("I/O failure: {0}")]
    Io(#[from] std::io::Error),
}

/// Specifying the access type
#[derive(Debug)]
pub enum AccessType {
    CPURead,
    CPUWrite,
    PPURead,
    PPUWrite,
    PPUMMIORead,
    PPUMMIOWrite,
    SecondaryOAMRead,
    SecondaryOAMWrite,
}

impl fmt::Display for AccessType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            AccessType::CPURead => "CPU read",
            AccessType::CPUWrite => "CPU write",
            AccessType::PPURead => "PPU read",
            AccessType::PPUWrite => "PPU write",
            AccessType::PPUMMIORead => "PPU MMIO read",
            AccessType::PPUMMIOWrite => "PPU MMIO write",
            AccessType::SecondaryOAMRead => "Secondary OAM read",
            AccessType::SecondaryOAMWrite => "Secondary OAM write",
        };
        write!(f, "{}", text)
    }
}
