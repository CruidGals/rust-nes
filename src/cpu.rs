/***
 * Business logic for the 6502 CPU
 */

use crate::controller::ConnectedControllers;
use crate::util::error::NESError;
pub mod cpubus;
pub mod dma;
pub mod instruction_template;
pub mod instructions;

#[cfg(test)]
use crate::controller::{disconnected::DisconnectedController, standard::StandardController};
#[cfg(test)]
use crate::ppu::ppubus::PPUBus;
use crate::{cartridge::Cartridge, ppu::PPU};

use crate::{cpu::dma::DMA, util::logger::Logger};
use bitflags::bitflags;
use cpubus::CPUBus;

const NMI_VECTOR: u16 = 0xFFFA;
const IRQ_VECTOR: u16 = 0xFFFE;

/// Describes the BRK/IRQ/NMI sequence
#[derive(Debug, Copy, Clone)]
pub struct InterruptSequence {
    pub software: bool, // Checks if caused by software (BRK)
    pub vector: u16,    // Denotes the starting vector of interrupt
}

impl InterruptSequence {
    pub const BRK: Self = Self {
        software: true,
        vector: IRQ_VECTOR,
    };
}

/// A pair of interrupt requests
#[derive(Debug, Default, Copy, Clone)]
struct Lines {
    nmi: bool,
    irq: bool,
}

impl Lines {
    /// Clears and returns the vector of the highest-priority request
    fn take(&mut self) -> Option<u16> {
        if std::mem::take(&mut self.nmi) {
            Some(NMI_VECTOR)
        } else if std::mem::take(&mut self.irq) {
            Some(IRQ_VECTOR)
        } else {
            None
        }
    }
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct StatusRegister: u8 {
        const CARRY     = 0b00000001;
        const ZERO      = 0b00000010;
        const INTERRUPT = 0b00000100;
        const DECIMAL   = 0b00001000;
        const BREAK     = 0b00010000;
        const OVERFLOW  = 0b01000000;
        const NEGATIVE  = 0b10000000;
    }
}

#[derive(Debug)]
pub struct CPU {
    /* Registers */
    pub a: u8,             /* Accumulator */
    pub x: u8,             /* X-Indexed register */
    pub y: u8,             /* Y-Indexed register */
    pub pc: u16,           /* Program Counter */
    pub sp: u8,            /* Stack Pointer */
    pub p: StatusRegister, /* Status register */

    /* Instruction specific */
    saved_opcode: u8,
    curr_opcode: Option<
        fn(&mut CPU, &mut PPU, &mut Cartridge, &mut ConnectedControllers) -> Result<(), NESError>,
    >, /* opcode that is being done (in function form) */
    pub cycle_step: u8,            /* cycle that opcode is on */
    pub low_buffer: u8,            /* low read buffer when grabbing value */
    pub high_buffer: u8,           /* high read buffer when grabbing value */
    pub page_boundary_cross: bool, /* checks if crossed page boundary */
    pub target_addr: u16,          /* store addr for later use during write instructions */
    pub alu_buffer: u8,            /* buffer used to perform ops with ALU */

    /* Debug */
    pub cycle_count: u64,
    pub instructions_ran: u64,
    pub logger: Option<Logger>,

    /* Wiring */
    pub dma: DMA,
    pub bus: CPUBus,

    /* Interrupt handling */
    pub interrupt: Option<InterruptSequence>, // Set while BRK/IRQ/NMI sequence is running
    pub previous_nmi: bool,                   // Captures the previous NMI value to view edge change
    nmi_edge: bool, // NMI edge seen by poll_nmi, not yet visible to sampled
    sampled: Lines, // Latest poll of the interrupt wires
    armed: Lines,   // Poll result that the next opcode fetch acts on
}

impl CPU {
    pub fn new(
        cpu_bus: CPUBus,
        debug_mode: bool,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
    ) -> Result<Self, NESError> {
        let logger = if debug_mode {
            Some(Logger::new()?)
        } else {
            None
        };

        let mut cpu = Self {
            a: 0,
            x: 0,
            y: 0,
            pc: 0,
            sp: 0xFD,
            p: StatusRegister::INTERRUPT,

            saved_opcode: 0,
            curr_opcode: None,
            cycle_step: 1,
            low_buffer: 0,
            high_buffer: 0,
            page_boundary_cross: false,
            target_addr: 0,
            alu_buffer: 0,

            cycle_count: 7,
            instructions_ran: 0,
            logger,

            dma: DMA::new(),
            bus: cpu_bus,

            interrupt: None,
            previous_nmi: false,
            nmi_edge: false,
            sampled: Lines::default(),
            armed: Lines::default(),
        };

        // Grab reset vector and set to PC
        let high_byte = cpu.bus.read(ppu, cartridge, controllers, 0xFFFD)?;
        let low_byte = cpu.bus.read(ppu, cartridge, controllers, 0xFFFC)?;
        cpu.pc = u16::from(high_byte) << 8 | u16::from(low_byte);

        Ok(cpu)
    }

    ///
    /// Controls reset behavior for the CPU. PPU resets before CPU, which ensures
    /// correct NMI behavior.
    /// See https://www.nesdev.org/wiki/CPU_power_up_state
    ///
    pub fn reset(
        &mut self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
    ) -> Result<(), NESError> {
        self.finish_instruction()?;
        self.cycle_count += 6; // cycle_count already incremented on finish_instruction
        self.instructions_ran = 0;
        self.dma = DMA::new();

        // Reset interrupt stuff
        self.armed = Lines::default();
        self.sampled = Lines::default();
        self.nmi_edge = false;
        self.previous_nmi = ppu.nmi;

        self.sp = self.sp.wrapping_sub(3);
        self.p.set(StatusRegister::INTERRUPT, true);

        // Grab reset vector and set to PC
        let high_byte = self.bus.read(ppu, cartridge, controllers, 0xFFFD)?;
        let low_byte = self.bus.read(ppu, cartridge, controllers, 0xFFFC)?;
        self.pc = u16::from(high_byte) << 8 | u16::from(low_byte);

        Ok(())
    }

    pub fn tick(
        &mut self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
    ) -> Result<(), NESError> {
        if let Some(op) = self.curr_opcode {
            self.latch_interrupts(cartridge);

            // Interrupt hijacking. Only hijack if inside a BRK/IRQ sequence. The
            // sequence keeps its break flag; only the vector changes.
            // Note that only NMI does hijacking, IRQ should not hijack a BRK.
            if self.armed.nmi && self.cycle_step <= 5 {
                if let Some(sequence) = &mut self.interrupt {
                    self.armed.nmi = false;
                    self.sampled.nmi = false;
                    sequence.vector = NMI_VECTOR;
                }
            }

            op(self, ppu, cartridge, controllers)?;
        } else if self.dma.enabled {
            self.dma.step(&mut self.bus, ppu, cartridge, controllers)?;
            self.cycle_count += 1;
        } else {
            // Always read the opcode
            self.saved_opcode = self.read(ppu, cartridge, controllers, self.pc)?;

            if let Some(vector) = self.armed.take() {
                if vector == NMI_VECTOR {
                    self.sampled.nmi = false;
                }
                self.interrupt = Some(InterruptSequence {
                    software: false,
                    vector,
                });

                // Discard opcode and throw in 0x00 (BRK) instead
                self.saved_opcode = 0x00;
            } else {
                // No interrupt, free to increment the program counter
                if self.saved_opcode == 0x00 {
                    self.interrupt = Some(InterruptSequence::BRK);
                }
                self.increment_pc();
            }

            self.curr_opcode = self.choose_opcode(self.saved_opcode)?;
            // Debug
            if let Some(logger) = &mut self.logger {
                logger.reset_cpu_state(
                    self.pc,
                    self.a,
                    self.x,
                    self.y,
                    self.p.bits() | 0x20,
                    self.sp,
                    self.cycle_count,
                );
                logger.add_opcode(self.saved_opcode);
            }

            self.step_cycle();
        }

        // NMI edges reach `sampled` one CPU cycle after poll_nmi sees them, so
        // this tick's latch_interrupts could not have used them
        if std::mem::take(&mut self.nmi_edge) {
            self.sampled.nmi = true;
        }

        Ok(())
    }

    ///
    /// Polls the NMI wire from the PPU.
    /// In a 3 dot PPU sequence, this polling must happen in between
    /// dots 1-2 to ensure correct PPU polling timing. This should be
    /// done in the master tick function.
    ///
    pub fn poll_nmi(&mut self, ppu: &mut PPU) {
        // Detect an edge change (ideally from high to low)
        if !self.previous_nmi && ppu.nmi {
            // Moved into `sampled` at the end of the next tick (one cycle delay)
            self.nmi_edge = true;
        }

        // Constantly poll the NMI wire
        self.previous_nmi = ppu.nmi;
    }

    ///
    /// Polls the IRQ wire to see if an interrupt must happen.
    /// Due to a quirk in NES hardware, when the interrupt flag changes from
    /// set to clear, one instruction must run before the armed IRQ flag
    /// turns on. Thus polling must "lag behind".
    ///
    /// TODO: Check APU's IRQ wire
    ///
    pub fn poll_irq(&mut self, cartridge: &mut Cartridge) {
        self.sampled.irq = cartridge.irq_pending() && !self.p.contains(StatusRegister::INTERRUPT);
    }

    ///
    /// Copies the latest poll into the flags that the next opcode fetch acts on.
    /// Taken branches skip some polls: a taken branch without a page cross
    /// ignores the poll of its last cycle, and one with a page cross accumulates
    /// the poll of its last cycle with the earlier one.
    ///
    fn latch_interrupts(&mut self, cartridge: &mut Cartridge) {
        self.poll_irq(cartridge);

        // Branch opcodes always fall on some multiple of this
        let is_branch = self.saved_opcode & 0x1F == 0x10;

        if is_branch && self.cycle_step == 4 {
            self.armed.nmi |= self.sampled.nmi;
            self.armed.irq |= self.sampled.irq;
        } else if !is_branch || self.cycle_step != 3 {
            self.armed = self.sampled;
        }
    }

    ///
    /// Creates the instruction given opcode.
    ///
    fn choose_opcode(
        &mut self,
        opcode: u8,
    ) -> Result<
        Option<
            fn(
                &mut CPU,
                &mut PPU,
                &mut Cartridge,
                &mut ConnectedControllers,
            ) -> Result<(), NESError>,
        >,
        NESError,
    > {
        Ok(match opcode {
            0x00 => Some(instructions::interrupt_op),
            0x01 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x02 => return Err(NESError::IllegalOpcode(opcode)),
            0x03 => return Err(NESError::IllegalOpcode(opcode)),
            0x04 => return Err(NESError::IllegalOpcode(opcode)),
            0x05 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x06 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::asl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x07 => return Err(NESError::IllegalOpcode(opcode)),
            0x08 => Some(instructions::php_op),
            0x09 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x0A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::accumulator_addr(instructions::asl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x0B => return Err(NESError::IllegalOpcode(opcode)),
            0x0C => return Err(NESError::IllegalOpcode(opcode)),
            0x0D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x0E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::asl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x0F => return Err(NESError::IllegalOpcode(opcode)),
            0x10 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bpl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x11 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x12 => return Err(NESError::IllegalOpcode(opcode)),
            0x13 => return Err(NESError::IllegalOpcode(opcode)),
            0x14 => return Err(NESError::IllegalOpcode(opcode)),
            0x15 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x16 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::asl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x17 => return Err(NESError::IllegalOpcode(opcode)),
            0x18 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::clc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x19 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x1A => return Err(NESError::IllegalOpcode(opcode)),
            0x1B => return Err(NESError::IllegalOpcode(opcode)),
            0x1C => return Err(NESError::IllegalOpcode(opcode)),
            0x1D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::ora_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x1E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::asl_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x1F => return Err(NESError::IllegalOpcode(opcode)),
            0x20 => Some(instructions::jsr_op),
            0x21 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x22 => return Err(NESError::IllegalOpcode(opcode)),
            0x23 => return Err(NESError::IllegalOpcode(opcode)),
            0x24 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::bit_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x25 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x26 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::rol_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x27 => return Err(NESError::IllegalOpcode(opcode)),
            0x28 => Some(instructions::plp_op),
            0x29 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x2A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::accumulator_addr(instructions::rol_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x2B => return Err(NESError::IllegalOpcode(opcode)),
            0x2C => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::bit_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x2D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x2E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::rol_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x2F => return Err(NESError::IllegalOpcode(opcode)),
            0x30 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bmi_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x31 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x32 => return Err(NESError::IllegalOpcode(opcode)),
            0x33 => return Err(NESError::IllegalOpcode(opcode)),
            0x34 => return Err(NESError::IllegalOpcode(opcode)),
            0x35 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x36 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::rol_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x37 => return Err(NESError::IllegalOpcode(opcode)),
            0x38 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::sec_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x39 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x3A => return Err(NESError::IllegalOpcode(opcode)),
            0x3B => return Err(NESError::IllegalOpcode(opcode)),
            0x3C => return Err(NESError::IllegalOpcode(opcode)),
            0x3D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::and_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x3E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::rol_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x3F => return Err(NESError::IllegalOpcode(opcode)),
            0x40 => Some(instructions::rti_op),
            0x41 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x42 => return Err(NESError::IllegalOpcode(opcode)),
            0x43 => return Err(NESError::IllegalOpcode(opcode)),
            0x44 => return Err(NESError::IllegalOpcode(opcode)),
            0x45 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x46 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::lsr_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x47 => return Err(NESError::IllegalOpcode(opcode)),
            0x48 => Some(instructions::pha_op),
            0x49 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x4A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::accumulator_addr(instructions::lsr_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x4B => return Err(NESError::IllegalOpcode(opcode)),
            0x4C => Some(instructions::jmp_op_absolute),
            0x4D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x4E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::lsr_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x4F => return Err(NESError::IllegalOpcode(opcode)),
            0x50 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bvc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x51 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x52 => return Err(NESError::IllegalOpcode(opcode)),
            0x53 => return Err(NESError::IllegalOpcode(opcode)),
            0x54 => return Err(NESError::IllegalOpcode(opcode)),
            0x55 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x56 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::lsr_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x57 => return Err(NESError::IllegalOpcode(opcode)),
            0x58 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::cli_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x59 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x5A => return Err(NESError::IllegalOpcode(opcode)),
            0x5B => return Err(NESError::IllegalOpcode(opcode)),
            0x5C => return Err(NESError::IllegalOpcode(opcode)),
            0x5D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::eor_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x5E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::lsr_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x5F => return Err(NESError::IllegalOpcode(opcode)),
            0x60 => Some(instructions::rts_op),
            0x61 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x62 => return Err(NESError::IllegalOpcode(opcode)),
            0x63 => return Err(NESError::IllegalOpcode(opcode)),
            0x64 => return Err(NESError::IllegalOpcode(opcode)),
            0x65 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x66 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::ror_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x67 => return Err(NESError::IllegalOpcode(opcode)),
            0x68 => Some(instructions::pla_op),
            0x69 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x6A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::accumulator_addr(instructions::ror_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x6B => return Err(NESError::IllegalOpcode(opcode)),
            0x6C => Some(instructions::jmp_op_indirect),
            0x6D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x6E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::ror_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x6F => return Err(NESError::IllegalOpcode(opcode)),
            0x70 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bvs_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x71 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x72 => return Err(NESError::IllegalOpcode(opcode)),
            0x73 => return Err(NESError::IllegalOpcode(opcode)),
            0x74 => return Err(NESError::IllegalOpcode(opcode)),
            0x75 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x76 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::ror_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x77 => return Err(NESError::IllegalOpcode(opcode)),
            0x78 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::sei_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x79 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x7A => return Err(NESError::IllegalOpcode(opcode)),
            0x7B => return Err(NESError::IllegalOpcode(opcode)),
            0x7C => return Err(NESError::IllegalOpcode(opcode)),
            0x7D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::adc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x7E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::ror_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x7F => return Err(NESError::IllegalOpcode(opcode)),
            0x80 => return Err(NESError::IllegalOpcode(opcode)),
            0x81 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x82 => return Err(NESError::IllegalOpcode(opcode)),
            0x83 => return Err(NESError::IllegalOpcode(opcode)),
            0x84 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_w(instructions::sty_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x85 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x86 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_w(instructions::stx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x87 => return Err(NESError::IllegalOpcode(opcode)),
            0x88 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::dey_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x89 => return Err(NESError::IllegalOpcode(opcode)),
            0x8A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::txa_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x8B => return Err(NESError::IllegalOpcode(opcode)),
            0x8C => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_w(instructions::sty_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x8D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x8E => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_w(instructions::stx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x8F => return Err(NESError::IllegalOpcode(opcode)),
            0x90 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bcc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x91 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x92 => return Err(NESError::IllegalOpcode(opcode)),
            0x93 => return Err(NESError::IllegalOpcode(opcode)),
            0x94 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_w(instructions::sty_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x95 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x96 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_y_addr_w(instructions::stx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x97 => return Err(NESError::IllegalOpcode(opcode)),
            0x98 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::tya_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x99 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x9A => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::txs_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x9B => return Err(NESError::IllegalOpcode(opcode)),
            0x9C => return Err(NESError::IllegalOpcode(opcode)),
            0x9D => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_w(instructions::sta_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0x9E => return Err(NESError::IllegalOpcode(opcode)),
            0x9F => return Err(NESError::IllegalOpcode(opcode)),
            0xA0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::ldy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA2 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::ldx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA3 => return Err(NESError::IllegalOpcode(opcode)),
            0xA4 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::ldy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::ldx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA7 => return Err(NESError::IllegalOpcode(opcode)),
            0xA8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::tay_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xA9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xAA => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::tax_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xAB => return Err(NESError::IllegalOpcode(opcode)),
            0xAC => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::ldy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xAD => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xAE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::ldx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xAF => return Err(NESError::IllegalOpcode(opcode)),
            0xB0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bcs_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB2 => return Err(NESError::IllegalOpcode(opcode)),
            0xB3 => return Err(NESError::IllegalOpcode(opcode)),
            0xB4 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::ldy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_y_addr_r(instructions::ldx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB7 => return Err(NESError::IllegalOpcode(opcode)),
            0xB8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::clv_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xB9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xBA => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::tsx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xBB => return Err(NESError::IllegalOpcode(opcode)),
            0xBC => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::ldy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xBD => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::lda_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xBE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::ldx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xBF => return Err(NESError::IllegalOpcode(opcode)),
            0xC0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::cpy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC2 => return Err(NESError::IllegalOpcode(opcode)),
            0xC3 => return Err(NESError::IllegalOpcode(opcode)),
            0xC4 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::cpy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::dec_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC7 => return Err(NESError::IllegalOpcode(opcode)),
            0xC8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::iny_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xC9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xCA => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::dex_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xCB => return Err(NESError::IllegalOpcode(opcode)),
            0xCC => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::cpy_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xCD => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xCE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::dec_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xCF => return Err(NESError::IllegalOpcode(opcode)),
            0xD0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::bne_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xD1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xD2 => return Err(NESError::IllegalOpcode(opcode)),
            0xD3 => return Err(NESError::IllegalOpcode(opcode)),
            0xD4 => return Err(NESError::IllegalOpcode(opcode)),
            0xD5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xD6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::dec_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xD7 => return Err(NESError::IllegalOpcode(opcode)),
            0xD8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::cld_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xD9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xDA => return Err(NESError::IllegalOpcode(opcode)),
            0xDB => return Err(NESError::IllegalOpcode(opcode)),
            0xDC => return Err(NESError::IllegalOpcode(opcode)),
            0xDD => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::cmp_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xDE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::dec_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xDF => return Err(NESError::IllegalOpcode(opcode)),
            0xE0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::cpx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indexed_indirect_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE2 => return Err(NESError::IllegalOpcode(opcode)),
            0xE3 => return Err(NESError::IllegalOpcode(opcode)),
            0xE4 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::cpx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_addr_rmw(instructions::inc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE7 => return Err(NESError::IllegalOpcode(opcode)),
            0xE8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::inx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xE9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::immediate_addr(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xEA => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::nop_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xEB => return Err(NESError::IllegalOpcode(opcode)),
            0xEC => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::cpx_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xED => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xEE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_addr_rmw(instructions::inc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xEF => return Err(NESError::IllegalOpcode(opcode)),
            0xF0 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::relative_addr(instructions::beq_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xF1 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::indirect_indexed_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xF2 => return Err(NESError::IllegalOpcode(opcode)),
            0xF3 => return Err(NESError::IllegalOpcode(opcode)),
            0xF4 => return Err(NESError::IllegalOpcode(opcode)),
            0xF5 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xF6 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::zero_page_indexed_x_addr_rmw(instructions::inc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xF7 => return Err(NESError::IllegalOpcode(opcode)),
            0xF8 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::implied_addr(instructions::sed_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xF9 => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_y_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xFA => return Err(NESError::IllegalOpcode(opcode)),
            0xFB => return Err(NESError::IllegalOpcode(opcode)),
            0xFC => return Err(NESError::IllegalOpcode(opcode)),
            0xFD => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_r(instructions::sbc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xFE => Some(|cpu, ppu, cartridge, controllers| {
                instruction_template::absolute_indexed_x_addr_rmw(instructions::inc_op)(
                    cpu,
                    ppu,
                    cartridge,
                    controllers,
                )
            }),
            0xFF => return Err(NESError::IllegalOpcode(opcode)),
        })
    }
}

// Instruction specific functions
impl CPU {
    ///
    /// Steps through a cycle in the instruction. Increments cycle_step
    ///
    pub fn step_cycle(&mut self) {
        self.cycle_step += 1;
        self.cycle_count += 1;
    }

    ///
    /// Concludes the current instruction being ran. Resets the
    /// current opcode being ran and the cycle step counter. Resets
    /// all necessary buffers.
    ///
    pub fn finish_instruction(&mut self) -> Result<(), NESError> {
        self.saved_opcode = 0;
        self.curr_opcode = None;
        self.cycle_step = 1;
        self.low_buffer = 0;
        self.high_buffer = 0;
        self.page_boundary_cross = false;
        self.target_addr = 0;
        self.alu_buffer = 0;
        self.cycle_count += 1;
        self.interrupt = None;

        /* Debug */
        self.instructions_ran += 1;
        if let Some(logger) = &mut self.logger {
            logger.log()?;
        }
        Ok(())
    }

    ///
    /// Sets the zero and negative flags. Common for a lot
    /// of instructions from NES CPU
    ///
    pub fn set_zn_flags(&mut self, result: u8) {
        self.p.set(StatusRegister::ZERO, result == 0);
        self.p.set(StatusRegister::NEGATIVE, result & 0x80 != 0);
    }

    pub fn set_cmp_flags(&mut self, register: u8, result: u8, value: u8) {
        self.p.set(StatusRegister::CARRY, register >= value);
        self.p.set(StatusRegister::ZERO, register == value);
        self.p.set(StatusRegister::NEGATIVE, result & 0x80 != 0);
    }
}

// Separate functions for navigating pointers and
// simplifying semantics
impl CPU {
    #[inline]
    pub fn increment_pc(&mut self) {
        self.pc = self.pc.wrapping_add(1);
    }

    #[inline]
    pub fn increment_sp(&mut self) {
        self.sp = self.sp.wrapping_add(1);
    }

    #[inline]
    pub fn decrement_sp(&mut self) {
        self.sp = self.sp.wrapping_sub(1);
    }

    pub fn read(
        &self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
        address: u16,
    ) -> Result<u8, NESError> {
        self.bus.read(ppu, cartridge, controllers, address)
    }

    pub fn write(
        &mut self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
        address: u16,
        value: u8,
    ) -> Result<(), NESError> {
        // Intercept OAMDMA writes
        if address == 0x4014 {
            self.dma.begin_oamdma(self.cycle_count, value);
            return Ok(());
        }

        self.bus.write(ppu, cartridge, controllers, address, value)
    }

    /// Fetches the byte at current program counter, and increments program counter
    pub fn fetch(
        &mut self,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
    ) -> Result<u8, NESError> {
        let byte = self.read(ppu, cartridge, controllers, self.pc)?;
        if let Some(logger) = &mut self.logger {
            logger.add_opcode(byte);
        }
        self.increment_pc();
        Ok(byte)
    }
}

#[cfg(test)]
pub(crate) fn test_cartridge() -> Cartridge {
    test_cartridge_with_prg(&[])
}

#[cfg(test)]
pub(crate) fn test_cartridge_with_prg(prg_rom: &[u8]) -> Cartridge {
    const PRG_BANK: usize = 16 * 1024;
    const CHR_BANK: usize = 8 * 1024;

    let prg_banks = prg_rom.len().max(1).div_ceil(PRG_BANK);
    assert!(prg_banks <= 2, "NROM PRG ROM is at most 32KB");

    let mut rom = vec![0u8; 16 + prg_banks * PRG_BANK + CHR_BANK];
    rom[..4].copy_from_slice(b"NES\x1A");
    rom[4] = prg_banks as u8;
    rom[5] = 1;
    rom[16..16 + prg_rom.len()].copy_from_slice(prg_rom);

    Cartridge::new(&rom).unwrap()
}

#[cfg(test)]
pub(crate) fn test_ppu() -> PPU {
    let bus = PPUBus::new();
    PPU::new(bus)
}

/// Same setup as `power_up`: a standard controller in port one, nothing in port two.
#[cfg(test)]
pub(crate) fn test_controllers() -> ConnectedControllers {
    ConnectedControllers::new(
        Box::new(StandardController::new()),
        Box::new(DisconnectedController {}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{ControllerInput, Standard};
    use crate::cpu::cpubus::CPUBus;

    fn run_until(
        cpu: &mut CPU,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
        end_pc: u16,
        cycles_ran: i32,
    ) {
        for _ in 0..cycles_ran {
            if cpu.pc == end_pc && cpu.cycle_step == 1 {
                return;
            }
            cpu.tick(ppu, cartridge, controllers).unwrap();
        }
        panic!(
            "did not reach {end_pc:#06X} (pc={:#06X}, cycle_step={})",
            cpu.pc, cpu.cycle_step
        );
    }

    #[test]
    fn test_tick_instruction_sequence() {
        // Program lives in NROM PRG ROM at $8000 so opcode fetches go through the
        // cartridge, not internal RAM. Workspace is $50-$53 (internal RAM) plus
        // $6000 (PRG RAM). Subroutine is at $8100 so it cannot overlap the program.
        //
        // LDA #$10 / TAX / TAY / INX / INY / TXA / CLC / ADC #$01 / STA $50 / LDA $50
        // ASL A / LSR A / ORA #$80 / AND #$F0 / EOR #$10 / SEC / SBC #$01
        // PHA / LDA #$00 / PLA / STX $0052 / STY $0053 / CMP #$7F
        // BNE (not taken) / NOP / NOP / BEQ (taken, skips LDA #$AA)
        // LDX #$05 / INC $50 / DEC $50 / BIT $50 / DEY / DEX
        // JSR $8100 / NOP / NOP / LDA #$77 / STA $6000 / LDA $6000
        let program = [
            0xA9, 0x10, // LDA #$10
            0xAA, // TAX
            0xA8, // TAY
            0xE8, // INX
            0xC8, // INY
            0x8A, // TXA
            0x18, // CLC
            0x69, 0x01, // ADC #$01
            0x85, 0x50, // STA $50
            0xA5, 0x50, // LDA $50
            0x0A, // ASL A
            0x4A, // LSR A
            0x09, 0x80, // ORA #$80
            0x29, 0xF0, // AND #$F0
            0x49, 0x10, // EOR #$10
            0x38, // SEC
            0xE9, 0x01, // SBC #$01
            0x48, // PHA
            0xA9, 0x00, // LDA #$00
            0x68, // PLA
            0x8E, 0x52, 0x00, // STX $0052
            0x8C, 0x53, 0x00, // STY $0053
            0xC9, 0x7F, // CMP #$7F
            0xD0, 0x02, // BNE +2 (not taken)
            0xEA, // NOP
            0xEA, // NOP
            0xF0, 0x02, // BEQ +2 (taken)
            0xA9, 0xAA, // LDA #$AA (skipped)
            0xA2, 0x05, // LDX #$05
            0xE6, 0x50, // INC $50
            0xC6, 0x50, // DEC $50
            0x24, 0x50, // BIT $50
            0x88, // DEY
            0xCA, // DEX
            0x20, 0x00, 0x81, // JSR $8100
            0xEA, // NOP
            0xEA, // NOP
            0xA9, 0x77, // LDA #$77
            0x8D, 0x00, 0x60, // STA $6000
            0xAD, 0x00, 0x60, // LDA $6000
        ];

        let mut prg_rom = vec![0u8; 16 * 1024];
        prg_rom[..program.len()].copy_from_slice(&program);

        // Subroutine at $8100: LDA #$42 / STA $51 / RTS
        prg_rom[0x0100] = 0xA9;
        prg_rom[0x0101] = 0x42;
        prg_rom[0x0102] = 0x85;
        prg_rom[0x0103] = 0x51;
        prg_rom[0x0104] = 0x60;

        let mut cart = test_cartridge_with_prg(&prg_rom);
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(bus, false, &mut ppu, &mut cart, &mut controllers).unwrap();

        // Fetch must come from PRG ROM. A CPU write to $8000 is an NROM no-op, so
        // this would stay LDA #$10 only if the cart mapping is real.
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x8000)
                .unwrap(),
            0xA9
        );
        cpu.write(&mut ppu, &mut cart, &mut controllers, 0x8000, 0x00)
            .unwrap();
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x8000)
                .unwrap(),
            0xA9
        );

        cpu.pc = 0x8000;
        run_until(&mut cpu, &mut ppu, &mut cart, &mut controllers, 0x8044, 500);

        // A=$77 from the PRG-RAM load; X/Y after INX/INY, LDX #$05, DEX, DEY
        assert_eq!(cpu.a, 0x77);
        assert_eq!(cpu.x, 0x04);
        assert_eq!(cpu.y, 0x10);
        assert_eq!(cpu.sp, 0xFD);
        assert_eq!(cpu.pc, 0x8044);
        assert_eq!(cpu.cycle_step, 1);

        // $50 ended at $12 (STA $12, INC, DEC). $51 written by the JSR target.
        // $52/$53 captured X/Y before LDX #$05.
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x0050)
                .unwrap(),
            0x12
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x0051)
                .unwrap(),
            0x42
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x0052)
                .unwrap(),
            0x11
        );
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x0053)
                .unwrap(),
            0x11
        );

        // $6000 must land in the mapper, not only look correct through CPUBus.
        assert_eq!(
            cpu.read(&mut ppu, &mut cart, &mut controllers, 0x6000)
                .unwrap(),
            0x77
        );
        assert_eq!(cart.cpu_read(0x6000).unwrap(), 0x77);

        // CMP left C set. LDA #$77 left Z and N clear. BIT $50 cleared V.
        assert!(cpu.p.contains(StatusRegister::CARRY));
        assert!(!cpu.p.contains(StatusRegister::ZERO));
        assert!(!cpu.p.contains(StatusRegister::NEGATIVE));
        assert!(!cpu.p.contains(StatusRegister::OVERFLOW));
    }

    #[test]
    fn test_oamdma() {
        // Try copying a sequence of 256 bytes from 0x00 -> 0xFF
        let bytes: Vec<u8> = (0x00..=0xFF).collect();

        // Make a small program to trigger OAMDMA
        let write_program = [
            0xA9, 0x00, // LDA $00   (prepare OAMADDR)
            0x8D, 0x03, 0x20, // STA $2003 (store $00 into OAMADDR)
            0xA9, 0x80, // LDA $80   (prepare to store $8000 - $80FF to PPU OAM)
            0x8D, 0x14, 0x40, // STA $4014 (trigger OAMDMA)
            0xEA, // NOP       (to have a specific end to pc)
        ];

        // Start these line of bytes at start of PRG_ROM
        let mut prg_rom = vec![0u8; 16 * 1024];
        prg_rom[..bytes.len()].copy_from_slice(&bytes);

        // Store the program starting at $9000
        prg_rom[0x1000..0x1000 + write_program.len()].copy_from_slice(&write_program);

        let mut cart = test_cartridge_with_prg(&prg_rom);
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let bus = CPUBus::new();
        let mut cpu = CPU::new(bus, false, &mut ppu, &mut cart, &mut controllers).unwrap();

        // Ensure all bytes in PRG_ROM are set correctly
        for val in 0u8..=0xFF {
            assert_eq!(
                cpu.read(
                    &mut ppu,
                    &mut cart,
                    &mut controllers,
                    0x8000 | u16::from(val)
                )
                .unwrap(),
                val
            );
        }
        for val in 0..write_program.len() {
            assert_eq!(
                cpu.read(
                    &mut ppu,
                    &mut cart,
                    &mut controllers,
                    0x9000 | u16::from(val as u8)
                )
                .unwrap(),
                write_program[val]
            );
        }

        // Run the program
        cpu.pc = 0x9000;
        run_until(
            &mut cpu,
            &mut ppu,
            &mut cart,
            &mut controllers,
            0x900B,
            1000,
        );
        assert_eq!(cpu.cycle_count, 534); // Program takes 527 cycles, CPU starts at 7

        for val in 0u8..=0xFF {
            ppu.memory_mapped_write(&mut cart, 0x2003, val).unwrap();
            assert_eq!(ppu.memory_mapped_read(&mut cart, 0x2004).unwrap(), val);
        }
    }

    #[test]
    fn test_controller_reads_through_cpu() {
        // Strobes $4016, then reads both ports 10 times into $10-$19 and $20-$29.
        // Only bit 0 is kept, since the upper bits of a port read are open bus.
        let program = [
            0xA9, 0x01, // LDA #$01
            0x8D, 0x16, 0x40, // STA $4016 (strobe high)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x16, 0x40, // STA $4016 (strobe low, latches both controllers)
            0xA2, 0x00, // LDX #$00
            // loop ($800C):
            0xAD, 0x16, 0x40, // LDA $4016
            0x29, 0x01, // AND #$01
            0x95, 0x10, // STA $10,X
            0xAD, 0x17, 0x40, // LDA $4017
            0x29, 0x01, // AND #$01
            0x95, 0x20, // STA $20,X
            0xA9, 0x01, // LDA #$01
            0x8D, 0x17, 0x40, // STA $4017 (APU frame counter, must not strobe)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x17, 0x40, // STA $4017
            0xE8, // INX
            0xE0, 0x0A, // CPX #$0A
            0xD0, 0xE3, // BNE loop
            0xEA, // NOP       (to have a specific end to pc)
        ];

        let mut cart = test_cartridge_with_prg(&program);
        let mut ppu = test_ppu();

        // Different buttons in each port, so swapped ports are noticed
        let mut controllers = ConnectedControllers::new(
            Box::new(StandardController::new()),
            Box::new(StandardController::new()),
        );
        controllers
            .controller_one
            .update_state(ControllerInput::Standard(
                Standard::A | Standard::START | Standard::LEFT,
            ));
        controllers
            .controller_two
            .update_state(ControllerInput::Standard(Standard::B | Standard::RIGHT));

        let bus = CPUBus::new();
        let mut cpu = CPU::new(bus, false, &mut ppu, &mut cart, &mut controllers).unwrap();
        cpu.pc = 0x8000;
        run_until(
            &mut cpu,
            &mut ppu,
            &mut cart,
            &mut controllers,
            0x8029,
            1000,
        );

        let mut read_10 = |start: u16| -> [u8; 10] {
            std::array::from_fn(|i| {
                cpu.read(&mut ppu, &mut cart, &mut controllers, start + i as u16)
                    .unwrap()
            })
        };

        // A, B, Select, Start, Up, Down, Left, Right, then 1s
        assert_eq!(read_10(0x0010), [1, 0, 0, 1, 0, 0, 1, 0, 1, 1]);
        assert_eq!(read_10(0x0020), [0, 1, 0, 0, 0, 0, 0, 1, 1, 1]);
    }
}

/// Interrupt expectations from the 6502, checked by calling `tick`, `poll_nmi`,
/// and `interrupt_op`. The assertions are the hardware results, not a trace of
/// the current control flow.
#[cfg(test)]
mod interrupt_tests {
    use super::*;
    use crate::cpu::cpubus::CPUBus;

    const NMI_HANDLER: u16 = 0xC000;
    const IRQ_HANDLER: u16 = 0xD000;

    fn vectors() -> (CPU, PPU, Cartridge, ConnectedControllers) {
        let mut prg_rom = vec![0u8; 16 * 1024];
        let place = |rom: &mut [u8], addr: u16, value: u16| {
            let offset = (addr & 0x3FFF) as usize;
            rom[offset] = value as u8;
            rom[offset + 1] = (value >> 8) as u8;
        };
        place(&mut prg_rom, 0xFFFA, NMI_HANDLER);
        place(&mut prg_rom, 0xFFFE, IRQ_HANDLER);

        let cartridge = test_cartridge_with_prg(&prg_rom);
        let mut ppu = test_ppu();
        let mut controllers = test_controllers();
        let mut cartridge = cartridge;
        let cpu = CPU::new(
            CPUBus::new(),
            false,
            &mut ppu,
            &mut cartridge,
            &mut controllers,
        )
        .unwrap();
        (cpu, ppu, cartridge, controllers)
    }

    fn raise_nmi(cpu: &mut CPU, ppu: &mut PPU) {
        ppu.nmi = false;
        cpu.poll_nmi(ppu);
        ppu.nmi = true;
        cpu.poll_nmi(ppu);
    }

    fn stack(
        cpu: &CPU,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
        address: u16,
    ) -> u8 {
        cpu.read(ppu, cartridge, controllers, address).unwrap()
    }

    /// Six cycles of the interrupt sequence, starting at cycle 2.
    fn run_interrupt_sequence(
        cpu: &mut CPU,
        ppu: &mut PPU,
        cartridge: &mut Cartridge,
        controllers: &mut ConnectedControllers,
    ) {
        for _ in 0..6 {
            instructions::interrupt_op(cpu, ppu, cartridge, controllers).unwrap();
        }
    }

    #[test]
    fn poll_nmi_latches_only_the_rising_edge() {
        let (mut cpu, mut ppu, _, _) = vectors();

        ppu.nmi = false;
        cpu.poll_nmi(&mut ppu);
        assert!(!cpu.nmi_edge);

        raise_nmi(&mut cpu, &mut ppu);
        assert!(cpu.nmi_edge);
        // Not visible to the CPU until the end of its next tick.
        assert!(!cpu.sampled.nmi);

        // The line staying high is not another edge.
        cpu.nmi_edge = false;
        cpu.poll_nmi(&mut ppu);
        assert!(!cpu.nmi_edge);

        // Dropping the line does not itself request an NMI.
        ppu.nmi = false;
        cpu.poll_nmi(&mut ppu);
        assert!(!cpu.nmi_edge);

        ppu.nmi = true;
        cpu.poll_nmi(&mut ppu);
        assert!(cpu.nmi_edge);
    }

    #[test]
    fn software_brk_pushes_pc_plus_two_and_the_break_flag() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x0201;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.interrupt = Some(InterruptSequence::BRK);
        cpu.p = StatusRegister::CARRY;

        run_interrupt_sequence(&mut cpu, &mut ppu, &mut cartridge, &mut controllers);

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB),
            0b0011_0001
        );
        assert_eq!(cpu.pc, IRQ_HANDLER);
        assert!(cpu.p.contains(StatusRegister::INTERRUPT));
        assert_eq!(cpu.sp, 0xFA);
    }

    #[test]
    fn hardware_irq_pushes_the_interrupted_pc_with_break_clear() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x1234;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.interrupt = Some(InterruptSequence {
            software: false,
            vector: IRQ_VECTOR,
        });
        cpu.p = StatusRegister::CARRY;

        run_interrupt_sequence(&mut cpu, &mut ppu, &mut cartridge, &mut controllers);

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x12
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x34
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB),
            0b0010_0001
        );
        assert_eq!(cpu.pc, IRQ_HANDLER);
        assert!(cpu.p.contains(StatusRegister::INTERRUPT));
    }

    #[test]
    fn hardware_nmi_uses_the_nmi_vector_and_clears_break() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x1234;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.interrupt = Some(InterruptSequence {
            software: false,
            vector: NMI_VECTOR,
        });
        cpu.p = StatusRegister::CARRY;

        run_interrupt_sequence(&mut cpu, &mut ppu, &mut cartridge, &mut controllers);

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x12
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x34
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB),
            0b0010_0001
        );
        assert_eq!(cpu.pc, NMI_HANDLER);
    }

    #[test]
    fn brk_hijacked_by_nmi_keeps_the_break_flag_and_uses_the_nmi_vector() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        // Cycle 2 has not consumed the padding byte yet. PC is BRK + 1.
        cpu.pc = 0x0201;
        cpu.sp = 0xFD;
        cpu.cycle_step = 2;
        cpu.interrupt = Some(InterruptSequence {
            software: true,
            vector: NMI_VECTOR,
        });
        cpu.p = StatusRegister::CARRY;

        run_interrupt_sequence(&mut cpu, &mut ppu, &mut cartridge, &mut controllers);

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB),
            0b0011_0001
        );
        assert_eq!(cpu.pc, NMI_HANDLER);
    }

    #[test]
    fn tick_services_a_latched_nmi_instead_of_the_fetched_opcode() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x0200;
        cpu.sp = 0xFD;
        cpu.p = StatusRegister::empty();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0xEA)
            .unwrap();
        cpu.armed.nmi = true;

        for _ in 0..7 {
            cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
                .unwrap();
        }

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x00
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB) & 0b0001_0000,
            0
        );
        assert_eq!(cpu.pc, NMI_HANDLER);
        assert!(cpu.p.contains(StatusRegister::INTERRUPT));
    }

    #[test]
    fn tick_services_a_latched_irq_with_break_clear() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x0200;
        cpu.sp = 0xFD;
        cpu.p = StatusRegister::empty();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0xEA)
            .unwrap();
        cpu.armed.irq = true;

        for _ in 0..7 {
            cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
                .unwrap();
        }

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x00
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB) & 0b0001_0000,
            0
        );
        assert_eq!(cpu.pc, IRQ_HANDLER);
    }

    #[test]
    fn nmi_between_brk_cycles_4_and_5_hijacks_the_vector_only() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        cpu.pc = 0x0200;
        cpu.sp = 0xFD;
        cpu.p = StatusRegister::CARRY;
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0x00)
            .unwrap();

        // Opcode fetch plus the next two cycles.
        for _ in 0..3 {
            cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
                .unwrap();
        }
        // The edge reaches `sampled` one cycle late, so raising it during the
        // PCL push makes it visible when the vector is chosen (before P is pushed).
        raise_nmi(&mut cpu, &mut ppu);
        for _ in 0..4 {
            cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
                .unwrap();
        }

        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FD),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FC),
            0x02
        );
        assert_eq!(
            stack(&cpu, &mut ppu, &mut cartridge, &mut controllers, 0x01FB) & 0b0011_0000,
            0b0011_0000
        );
        assert_eq!(cpu.pc, NMI_HANDLER);
    }

    #[test]
    fn nmi_on_the_last_cycle_of_a_branch_lets_the_next_instruction_run() {
        let (mut cpu, mut ppu, mut cartridge, mut controllers) = vectors();
        // BPL with N set is not taken: two cycles. The following byte is NOP.
        cpu.pc = 0x0200;
        cpu.sp = 0xFD;
        cpu.p = StatusRegister::NEGATIVE;
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0200, 0x10)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0201, 0x00)
            .unwrap();
        cpu.write(&mut ppu, &mut cartridge, &mut controllers, 0x0202, 0xEA)
            .unwrap();

        cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
            .unwrap();
        // The edge becomes visible on the branch's last cycle.
        raise_nmi(&mut cpu, &mut ppu);
        cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
            .unwrap();
        cpu.tick(&mut ppu, &mut cartridge, &mut controllers)
            .unwrap();

        assert_eq!(cpu.saved_opcode, 0xEA);
        assert_eq!(cpu.pc, 0x0203);
        assert!(cpu.interrupt.is_none());
    }
}
