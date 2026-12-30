use crate::cartridge::Cartridge;
use crate::controller::ConnectedControllers;
use crate::cpu::InterruptSequence;
use crate::ppu::PPU;

use super::CPU;
/**
 * Instructions for the MOS 6502 CPU
 */
use super::StatusRegister;
use crate::util::error::NESError;

// ==================================================================
// INSTRUCTIONS FOR THE MOS 6502 CPU
//
// Each instruction that is supported by this CPU will
// be implemented in this file. Note that the NES version
// of the CPU has some quirks (e.g. doesn't include decimal mode)
// so this file is specific to that.
//===================================================================

// ------------------------------------------------------------------
// MEMORY ACCESS INSTRUCTIONS

pub fn lda_op(cpu: &mut CPU, value: u8) {
    cpu.a = value;
    cpu.set_zn_flags(cpu.a);
}

pub fn ldx_op(cpu: &mut CPU, value: u8) {
    cpu.x = value;
    cpu.set_zn_flags(cpu.x);
}

pub fn ldy_op(cpu: &mut CPU, value: u8) {
    cpu.y = value;
    cpu.set_zn_flags(cpu.y);
}

pub fn sta_op(cpu: &mut CPU) -> u8 {
    cpu.a
}

pub fn stx_op(cpu: &mut CPU) -> u8 {
    cpu.x
}

pub fn sty_op(cpu: &mut CPU) -> u8 {
    cpu.y
}

// ------------------------------------------------------------------
// ARITHMETIC INSTRUCTIONS

pub fn adc_op(cpu: &mut CPU, value: u8) {
    let carry: u16 = if cpu.p.contains(StatusRegister::CARRY) {
        1
    } else {
        0
    };
    let sum = u16::from(cpu.a) + u16::from(value) + carry;
    let result = sum as u8;

    // Set flags
    cpu.set_zn_flags(result);
    cpu.p.set(StatusRegister::CARRY, sum > 0xFF);
    cpu.p.set(
        StatusRegister::OVERFLOW,
        ((result ^ cpu.a) & (result ^ value) & 0x80) != 0,
    );

    cpu.a = result;
}

// Just does ADC with an inverted value
pub fn sbc_op(cpu: &mut CPU, value: u8) {
    adc_op(cpu, !value);
}

pub fn inc_op(cpu: &mut CPU, value: u8) -> u8 {
    let result = value.wrapping_add(1);
    cpu.set_zn_flags(result);
    result
}

pub fn inx_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.x = cpu.x.wrapping_add(1);
    cpu.set_zn_flags(cpu.x);
}

pub fn iny_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.y = cpu.y.wrapping_add(1);
    cpu.set_zn_flags(cpu.y);
}

pub fn dec_op(cpu: &mut CPU, value: u8) -> u8 {
    let result = value.wrapping_sub(1);
    cpu.set_zn_flags(result);
    result
}

pub fn dex_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.x = cpu.x.wrapping_sub(1);
    cpu.set_zn_flags(cpu.x);
}

pub fn dey_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.y = cpu.y.wrapping_sub(1);
    cpu.set_zn_flags(cpu.y);
}

// ------------------------------------------------------------------
// BITWISE INSTRUCTIONS

pub fn and_op(cpu: &mut CPU, value: u8) {
    cpu.a &= value;
    cpu.set_zn_flags(cpu.a);
}

pub fn ora_op(cpu: &mut CPU, value: u8) {
    cpu.a |= value;
    cpu.set_zn_flags(cpu.a);
}

pub fn eor_op(cpu: &mut CPU, value: u8) {
    cpu.a ^= value;
    cpu.set_zn_flags(cpu.a);
}

pub fn bit_op(cpu: &mut CPU, value: u8) {
    let result = cpu.a & value;

    // Flags are set a bit weirder here
    cpu.p.set(StatusRegister::ZERO, result == 0);
    cpu.p.set(StatusRegister::OVERFLOW, (value & 0x40) != 0);
    cpu.p.set(StatusRegister::NEGATIVE, (value & 0x80) != 0);
}

// ------------------------------------------------------------------
// COMPARE INSTRUCTIONS

pub fn cmp_op(cpu: &mut CPU, value: u8) {
    let result = cpu.a.wrapping_sub(value);
    cpu.set_cmp_flags(cpu.a, result, value);
}

pub fn cpx_op(cpu: &mut CPU, value: u8) {
    let result = cpu.x.wrapping_sub(value);
    cpu.set_cmp_flags(cpu.x, result, value);
}

pub fn cpy_op(cpu: &mut CPU, value: u8) {
    let result = cpu.y.wrapping_sub(value);
    cpu.set_cmp_flags(cpu.y, result, value);
}

// ------------------------------------------------------------------
// BRANCH INSTRUCTIONS

pub fn bcc_op(cpu: &mut CPU) -> bool {
    !cpu.p.contains(StatusRegister::CARRY)
}

pub fn bcs_op(cpu: &mut CPU) -> bool {
    cpu.p.contains(StatusRegister::CARRY)
}

pub fn bne_op(cpu: &mut CPU) -> bool {
    !cpu.p.contains(StatusRegister::ZERO)
}

pub fn beq_op(cpu: &mut CPU) -> bool {
    cpu.p.contains(StatusRegister::ZERO)
}

pub fn bpl_op(cpu: &mut CPU) -> bool {
    !cpu.p.contains(StatusRegister::NEGATIVE)
}

pub fn bmi_op(cpu: &mut CPU) -> bool {
    cpu.p.contains(StatusRegister::NEGATIVE)
}

pub fn bvc_op(cpu: &mut CPU) -> bool {
    !cpu.p.contains(StatusRegister::OVERFLOW)
}

pub fn bvs_op(cpu: &mut CPU) -> bool {
    cpu.p.contains(StatusRegister::OVERFLOW)
}

// ------------------------------------------------------------------
// SHIFT INSTRUCTIONS

pub fn asl_op(cpu: &mut CPU, value: u8) -> u8 {
    let result = value << 1;

    cpu.p.set(StatusRegister::CARRY, (value & 0x80) != 0);
    cpu.set_zn_flags(result);
    result
}

pub fn lsr_op(cpu: &mut CPU, value: u8) -> u8 {
    let result = value >> 1;

    cpu.p.set(StatusRegister::CARRY, (value & 0x01) != 0);
    cpu.set_zn_flags(result);
    result
}

pub fn rol_op(cpu: &mut CPU, value: u8) -> u8 {
    // Rotate value left while moving MSB to LSB
    let carry = if cpu.p.contains(StatusRegister::CARRY) {
        1
    } else {
        0
    };
    let result = (value << 1) | carry;

    cpu.p.set(StatusRegister::CARRY, (value & 0x80) != 0);
    cpu.set_zn_flags(result);
    result
}

pub fn ror_op(cpu: &mut CPU, value: u8) -> u8 {
    // Rotate value left while moving LSB to MSB
    let carry = if cpu.p.contains(StatusRegister::CARRY) {
        1
    } else {
        0
    };
    let result = (value >> 1) | (carry << 7);

    cpu.p.set(StatusRegister::CARRY, (value & 0x01) != 0);
    cpu.set_zn_flags(result);
    result
}

// ------------------------------------------------------------------
// TRANSFER INSTRUCTIONS

pub fn tax_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.x = cpu.a;
    cpu.set_zn_flags(cpu.x);
}

pub fn tay_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.y = cpu.a;
    cpu.set_zn_flags(cpu.y);
}

pub fn txa_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.a = cpu.x;
    cpu.set_zn_flags(cpu.a);
}

pub fn tya_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.a = cpu.y;
    cpu.set_zn_flags(cpu.a);
}

pub fn tsx_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.x = cpu.sp;
    cpu.set_zn_flags(cpu.x);
}
pub fn txs_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.sp = cpu.x;
}

// ------------------------------------------------------------------
// FLAG INSTRUCTIONS

pub fn clc_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.remove(StatusRegister::CARRY);
}

pub fn sec_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.set(StatusRegister::CARRY, true);
}

pub fn cli_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.remove(StatusRegister::INTERRUPT);
}

pub fn sei_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.set(StatusRegister::INTERRUPT, true);
}

pub fn cld_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.remove(StatusRegister::DECIMAL);
}

pub fn sed_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.set(StatusRegister::DECIMAL, true);
}

pub fn clv_op(
    cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
    cpu.p.remove(StatusRegister::OVERFLOW);
}

// ------------------------------------------------------------------
// STACK INSTRUCTIONS

// These instructions don't have a template to go off of,
// so these are the raw implementations

pub fn pha_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, cpu.a)?;
            cpu.decrement_sp();
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "pha_op".to_string(),
        }),
    }
}

pub fn php_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let status = cpu.p.bits() | 0b00110000; // Set break and unused flag
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, status)?;
            cpu.decrement_sp();
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "php_op".to_string(),
        }),
    }
}

pub fn pla_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.a = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.set_zn_flags(cpu.a);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "pla_op".to_string(),
        }),
    }
}

pub fn plp_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let mut status = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;

            // Clear break bit and set unused flag
            status &= 0b11101111;
            status |= 0b00100000;

            cpu.p = StatusRegister::from_bits_retain(status);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "plp_op".to_string(),
        }),
    }
}

// ------------------------------------------------------------------
// JUMP INSTRUCTIONS

// These instructions don't have a template to go off of,
// so these are the raw implementations

pub fn jmp_op_absolute(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.low_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.high_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.pc = (u16::from(cpu.high_buffer) << 8) | u16::from(cpu.low_buffer);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "jmp_op_absolute".to_string(),
        }),
    }
}

pub fn jmp_op_indirect(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.low_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.high_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            cpu.target_addr = (u16::from(cpu.high_buffer) << 8) | u16::from(cpu.low_buffer);
            cpu.low_buffer = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.step_cycle();
            Ok(())
        }
        5 => {
            let low_ptr = cpu.target_addr as u8;
            cpu.target_addr = (cpu.target_addr & 0xFF00) | (u16::from(low_ptr.wrapping_add(1)));
            cpu.high_buffer = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;

            // Copy into PC
            cpu.pc = (u16::from(cpu.high_buffer) << 8) | u16::from(cpu.low_buffer);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "jmp_op_indirect".to_string(),
        }),
    }
}

pub fn jsr_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            cpu.low_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);

            // Dummy read
            cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            let high_byte = (cpu.pc >> 8) as u8;
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, high_byte)?;
            cpu.decrement_sp();
            cpu.step_cycle();
            Ok(())
        }
        5 => {
            let low_byte = cpu.pc as u8;
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, low_byte)?;
            cpu.decrement_sp();
            cpu.step_cycle();
            Ok(())
        }
        6 => {
            cpu.high_buffer = cpu.fetch(ppu, cartridge, controllers)?;
            cpu.pc = (u16::from(cpu.high_buffer) << 8) | u16::from(cpu.low_buffer);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "jsr_op".to_string(),
        }),
    }
}

pub fn rts_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            // Dummy read
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let low_byte = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.pc = (cpu.pc & 0xFF00) | u16::from(low_byte);
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        5 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let high_byte = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.pc = (cpu.pc & 0xFF) | (u16::from(high_byte) << 8);
            cpu.step_cycle();
            Ok(())
        }
        6 => {
            cpu.pc = cpu.pc.wrapping_add(1);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "rts_op".to_string(),
        }),
    }
}

pub fn rti_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    match cpu.cycle_step {
        2 => {
            // Dummy read
            cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            cpu.step_cycle();
            Ok(())
        }
        3 => {
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let mut status = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;

            // Clear break bit and set unused flag
            status &= 0b11101111;
            status |= 0b00100000;

            cpu.p = StatusRegister::from_bits_retain(status);
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        5 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let low_byte = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.pc = (cpu.pc & 0xFF00) | u16::from(low_byte);
            cpu.increment_sp();
            cpu.step_cycle();
            Ok(())
        }
        6 => {
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            let high_byte = cpu.read(ppu, cartridge, controllers, cpu.target_addr)?;
            cpu.pc = (cpu.pc & 0xFF) | (u16::from(high_byte) << 8);
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "rti_op".to_string(),
        }),
    }
}

pub fn interrupt_op(
    cpu: &mut CPU,
    ppu: &mut PPU,
    cartridge: &mut Cartridge,
    controllers: &mut ConnectedControllers,
) -> Result<(), NESError> {
    // The fetch sets this before the first cycle, so it is always present here
    // Read it every cycle because an NMI can change the vector mid-sequence
    debug_assert!(
        cpu.interrupt.is_some(),
        "interrupt_op called without an active interrupt sequence"
    );
    let sequence = cpu.interrupt.unwrap_or(InterruptSequence::BRK);

    match cpu.cycle_step {
        2 => {
            // Split up the read (taken from fetch function)
            let byte = cpu.read(ppu, cartridge, controllers, cpu.pc)?;
            if let Some(logger) = &mut cpu.logger {
                logger.add_opcode(byte);
            }

            // Only a real BRK skips its padding byte, even if an NMI later
            // hijacks the vector
            if sequence.software {
                cpu.increment_pc();
            }

            cpu.step_cycle();
            Ok(())
        }
        3 => {
            let high_byte = (cpu.pc >> 8) as u8;
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, high_byte)?;
            cpu.decrement_sp();
            cpu.step_cycle();
            Ok(())
        }
        4 => {
            let low_byte = cpu.pc as u8;
            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, low_byte)?;
            cpu.decrement_sp();
            cpu.step_cycle();
            Ok(())
        }
        5 => {
            let status = if sequence.software {
                cpu.p.bits() | 0b00110000 // Set break and unused flag
            } else {
                (cpu.p.bits() & 0b11101111) | 0b00100000 // Clear break flag, set unused
            };

            cpu.target_addr = 0x0100 | u16::from(cpu.sp);
            cpu.write(ppu, cartridge, controllers, cpu.target_addr, status)?;
            cpu.decrement_sp();
            cpu.step_cycle();
            Ok(())
        }
        6 => {
            cpu.p.set(StatusRegister::INTERRUPT, true);
            cpu.low_buffer = cpu.read(ppu, cartridge, controllers, sequence.vector)?;
            cpu.pc = (cpu.pc & 0xFF00) | u16::from(cpu.low_buffer);
            cpu.step_cycle();
            Ok(())
        }
        7 => {
            cpu.high_buffer = cpu.read(ppu, cartridge, controllers, sequence.vector + 1)?;
            cpu.pc = (cpu.pc & 0xFF) | u16::from(cpu.high_buffer) << 8;

            // The first instruction of the handler always runs. Drop any
            // interrupt sampled during this sequence; a still-latched NMI
            // edge is re-sampled on that instruction's own cycles.
            cpu.armed = Default::default();
            cpu.finish_instruction()?;
            Ok(())
        }
        _ => Err(NESError::CycleStepOutOfBounds {
            step: cpu.cycle_step,
            op_type: "brk_op".to_string(),
        }),
    }
}

// ------------------------------------------------------------------
// EXTRA INSTRUCTIONS

// No-op instruction has no functionality
pub fn nop_op(
    _cpu: &mut CPU,
    _ppu: &mut PPU,
    _cartridge: &mut Cartridge,
    _controllers: &mut ConnectedControllers,
) {
}

// ------------------------------------------------------------------
// INSTRUCTIONS TEST

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::{
        CPU, cpubus::CPUBus, test_cartridge, test_cartridge_with_prg, test_controllers, test_ppu,
    };

    #[test]
    fn test_adc_op_overflow() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0x50;
        adc_op(&mut cpu, 0x50);

        // Assert value
        assert_eq!(cpu.a, 0xA0);

        // Assert the correct flags
        assert!(cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::CARRY));
    }

    #[test]
    fn test_adc_op_unsigned_carry() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0xFF;
        adc_op(&mut cpu, 0x01);

        // Assert value wrapped to zero
        assert_eq!(cpu.a, 0x00);

        // Assert the correct flags
        assert!(!cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(cpu.p.contains(StatusRegister::ZERO));
        assert!(cpu.p.contains(StatusRegister::CARRY));
    }

    #[test]
    fn test_adc_op_existing_carry() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0xFD;
        cpu.p.set(StatusRegister::CARRY, true);
        adc_op(&mut cpu, 0x01);

        // Assert value is correct
        assert_eq!(cpu.a, 0xFF);

        // Assert the correct flags
        assert!(!cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::CARRY));
    }

    #[test]
    fn test_sbc_op_borrow() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // C = 1 means no incoming borrow
        cpu.a = 0x50;
        cpu.p.set(StatusRegister::CARRY, true);
        sbc_op(&mut cpu, 0xF0);

        // 0x50 - 0xF0 = 0x60, but a borrow is generated
        assert_eq!(cpu.a, 0x60);

        // Assert the correct flags
        assert!(!cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::CARRY));
    }

    #[test]
    fn test_bit_op_nv_from_operand() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // A & value == 0, but bits 7 and 6 of the operand are set
        cpu.a = 0x00;
        bit_op(&mut cpu, 0xC0);

        // Assert accumulator is unchanged
        assert_eq!(cpu.a, 0x00);

        // N and V are copied from operand bits 7 and 6, not from A & value
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(cpu.p.contains(StatusRegister::ZERO));
    }

    #[test]
    fn test_bit_op_zero_from_and() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // Same operand bits 7/6, but A & value != 0
        cpu.a = 0xC0;
        bit_op(&mut cpu, 0xC0);

        // Assert accumulator is unchanged
        assert_eq!(cpu.a, 0xC0);

        // N and V still come from the operand; Z only reflects A & value
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
    }

    #[test]
    fn test_cmp_op_register_greater() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0x50;
        cmp_op(&mut cpu, 0x20);

        // Assert accumulator is unchanged
        assert_eq!(cpu.a, 0x50);

        // Register > Memory: C = 1, Z = 0
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
    }

    #[test]
    fn test_cmp_op_register_equal() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0x50;
        cmp_op(&mut cpu, 0x50);

        // Assert accumulator is unchanged
        assert_eq!(cpu.a, 0x50);

        // Register == Memory: C = 1, Z = 1
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert!(cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
    }

    #[test]
    fn test_cmp_op_register_less() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.a = 0x20;
        cmp_op(&mut cpu, 0x50);

        // Assert accumulator is unchanged
        assert_eq!(cpu.a, 0x20);

        // Register < Memory: C = 0, Z = 0
        assert!(!cpu.p.contains(StatusRegister::CARRY));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
    }

    #[test]
    fn test_rol_op_carry_through() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // Bit 7 shifts into C; previous C shifts into bit 0
        cpu.p.set(StatusRegister::CARRY, true);
        let result = rol_op(&mut cpu, 0x80);

        // Assert value
        assert_eq!(result, 0x01);

        // Assert the correct flags
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
    }

    #[test]
    fn test_ror_op_carry_through() {
        let cartridge = test_cartridge();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // Bit 0 shifts into C; previous C shifts into bit 7
        cpu.p.set(StatusRegister::CARRY, true);
        let result = ror_op(&mut cpu, 0x01);

        // Assert value
        assert_eq!(result, 0x80);

        // Assert the correct flags
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
    }

    #[test]
    fn test_jmp_op_indirect_page_wrap() {
        let mut cartridge = test_cartridge();
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // JMP ($02FF): low byte at $02FF, high byte wraps to $0200
        cpu.pc = 0x0000;
        cpu.cycle_step = 2;
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0000, 0xFF)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0001, 0x02)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x02FF, 0x34)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0x12)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0300, 0xAB)
            .unwrap();

        jmp_op_indirect(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jmp_op_indirect(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jmp_op_indirect(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jmp_op_indirect(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        // PC must come from $0200, not $0300
        assert_eq!(cpu.pc, 0x1234);
        assert_eq!(cpu.cycle_step, 1);
    }

    #[test]
    fn test_jsr_op_pushes_third_byte() {
        let mut cartridge = test_cartridge();
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // JSR $1234 at $01FF: operands at $0200/$0201; third byte is $0201
        cpu.pc = 0x0200;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0x34)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0201, 0x12)
            .unwrap();

        jsr_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jsr_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jsr_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jsr_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        jsr_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        // Pushed PC - 1 (address of the third byte), SP decremented twice
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FD)
                .unwrap(),
            0x02
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FC)
                .unwrap(),
            0x01
        );
        assert_eq!(cpu.sp, 0xFB);
        assert_eq!(cpu.pc, 0x1234);
        assert_eq!(cpu.cycle_step, 1);
    }

    #[test]
    fn test_rts_op_pulls_and_increments_pc() {
        let mut cartridge = test_cartridge();
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // Stack holds the JSR-style return address $0201
        cpu.pc = 0x0000;
        cpu.sp = 0xFB;
        cpu.cycle_step = 2;
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x01FC, 0x01)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x01FD, 0x02)
            .unwrap();

        rts_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        rts_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        rts_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        rts_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        rts_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        // Reconstructs $0201, then adds +1; SP incremented twice
        assert_eq!(cpu.pc, 0x0202);
        assert_eq!(cpu.sp, 0xFD);
        assert_eq!(cpu.cycle_step, 1);
    }

    #[test]
    fn test_php_op_sets_break_and_unused() {
        let mut cartridge = test_cartridge();
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        cpu.pc = 0x0000;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.p.set(StatusRegister::CARRY, true);

        php_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        php_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        let pushed = cpu
            .read(&mut ppu, &mut cartridge, &mut controllers, 0x01FD)
            .unwrap();

        // Bit 4 (B) and bit 5 (unused) are forced set; other flags are preserved
        assert_eq!(pushed & 0b00110000, 0b00110000);
        assert_eq!(pushed & 0b00000001, 0b00000001);
        assert_eq!(cpu.sp, 0xFC);
        assert_eq!(cpu.cycle_step, 1);
    }

    #[test]
    fn test_plp_op_clears_break_sets_unused() {
        let mut cartridge = test_cartridge();
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // Stack byte has B set and unused clear
        cpu.pc = 0x0000;
        cpu.sp = 0xFC;
        cpu.cycle_step = 2;
        cpu.write(
            &mut ppu,
            &mut cartridge,
            &mut controllers,
            0x01FD,
            0b11011111,
        )
        .unwrap();

        plp_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        plp_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        plp_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        // B is cleared, unused is forced set, remaining flags come from the stack
        assert!(!cpu.p.contains(StatusRegister::BREAK));
        assert_eq!(cpu.p.bits() & 0b00100000, 0b00100000);
        assert!(cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(cpu.p.contains(StatusRegister::OVERFLOW));
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert_eq!(cpu.sp, 0xFD);
        assert_eq!(cpu.cycle_step, 1);
    }

    #[test]
    fn test_brk_op_stack_and_vector() {
        // IRQ/BRK vector is in PRG ROM; NROM ignores CPU writes to $FFFE/$FFFF.
        // 16K NROM mirrors $C000-$FFFF onto the same bank, so $FFFE is offset $3FFE.
        let mut prg_rom = vec![0u8; 16 * 1024];
        prg_rom[0x3FFE] = 0x00;
        prg_rom[0x3FFF] = 0x03;
        let mut cartridge = test_cartridge_with_prg(&prg_rom);
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(
            bus,
            false,
            &mut test_ppu(),
            &mut test_cartridge(),
            &mut test_controllers(),
        )
        .unwrap();

        // BRK at $0200: after the opcode fetch, PC is $0201 and BRK pushes PC + 2
        cpu.pc = 0x0201;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.interrupt = Some(InterruptSequence::BRK);
        cpu.p.set(StatusRegister::CARRY, true);

        // Vector is in ROM. Writing $FFFE must not be what supplies $0300.
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0xFFFE)
                .unwrap(),
            0x00
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0xFFFF)
                .unwrap(),
            0x03
        );
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0xFFFE, 0xFF)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0xFFFF, 0xFF)
            .unwrap();
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0xFFFE)
                .unwrap(),
            0x00
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0xFFFF)
                .unwrap(),
            0x03
        );

        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();
        interrupt_op(&mut cpu, &mut ppu, &mut cartridge, &mut controllers).unwrap();

        // Pushed PC + 2 ($0202), then P with B and unused set
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FD)
                .unwrap(),
            0x02
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FC)
                .unwrap(),
            0x02
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FB)
                .unwrap()
                & 0b00110000,
            0b00110000
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cartridge, &mut controllers, 0x01FB)
                .unwrap()
                & 0b00000001,
            0b00000001
        );

        // I is set on the live register; PC comes from $FFFE/$FFFF
        assert!(cpu.p.contains(StatusRegister::INTERRUPT));
        assert_eq!(cpu.pc, 0x0300);
        assert_eq!(cpu.sp, 0xFA);
        assert_eq!(cpu.cycle_step, 1);
    }
}
