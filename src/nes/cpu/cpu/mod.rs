use super::master_clock::MasterClock;
use super::opcode::{AddrMode, Mnemonic, OpCode};
use crate::nes::apu::Apu;
use crate::nes::bus::Bus;
use crate::nes::console::TimingMode;
use crate::nes::ppu::Ppu;
use crate::trace_cpu;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;

/// CPU register and internal state for save-state support.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CpuState {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub p: u8,
    pub total_cycles: u64,
    pub halted: bool,
    pub nmi_pending: bool,
    pub irq_pending: bool,
    pub prev_need_nmi: bool,
    pub prev_run_irq: bool,
    pub run_irq: bool,
    pub delayed_i_flag: Option<bool>,
    pub forced_irq_pending: bool,
    pub skip_interrupt_latch_this_cycle: bool,
    pub master_clock: u64,
    pub master_clock_ppu: u64,
    pub dmc_dma_phase: DmcDmaPhase,
    pub interrupt_stack: Vec<crate::nes::cpu::InterruptKind>,
    pub current_tick_info: Option<(u8, u8)>,
}

/// NES 6502 CPU
pub struct Cpu {
    /// Accumulator
    a: u8,
    /// X register
    x: u8,
    /// Y register
    y: u8,
    /// Stack pointer
    sp: u8,
    /// Program counter
    pc: u16,
    /// Status register (processor flags)
    /// Bit 7: N (Negative)
    /// Bit 6: V (Overflow)
    /// Bit 5: - (unused, always 1)
    /// Bit 4: B (Break)
    /// Bit 3: D (Decimal mode, not used on NES)
    /// Bit 2: I (Interrupt disable)
    /// Bit 1: Z (Zero)
    /// Bit 0: C (Carry)
    p: u8,
    /// Memory
    bus: Rc<RefCell<Bus>>,
    /// PPU
    ppu: Rc<RefCell<Ppu>>,
    /// APU
    #[allow(dead_code)]
    apu: Rc<RefCell<Apu>>,
    /// Halted state (set by KIL instruction)
    halted: bool,
    /// Total cycles executed since last reset
    total_cycles: u64,
    /// NMIs the CPU has entered since power-on. A trace aid (nr-ggx), not machine state:
    /// it is left out of save states.
    nmis_taken: u64,
    /// Instructions executed since power-on; interrupt entries, DMA and a jammed CPU's
    /// cycles do not count. A trace aid (nr-ggx), not machine state.
    instructions_executed: u64,
    /// Delayed I flag value for IRQ polling
    /// When Some(value), use this value instead of the actual I flag for IRQ polling
    /// This implements the 1-instruction delay for CLI/PLP
    /// Set to Some(old_i_value) when CLI/PLP modifies I flag, cleared after next instruction
    delayed_i_flag: Option<bool>,
    /// NMI pending flag - set by external hardware (NES loop)
    /// Checked during BRK execution to determine vector hijacking
    nmi_pending: bool,

    // --- Interrupt timing (latched at end of CPU cycles) ---
    prev_need_nmi: bool,
    prev_run_irq: bool,
    run_irq: bool,
    /// IRQ pending flag - set by external hardware (APU/mapper)
    /// IRQ is level-triggered and maskable by the I flag
    irq_pending: bool,
    /// Test-only / externally-forced IRQ assertion.
    ///
    /// The NES IRQ line is level-triggered and should be sampled each CPU cycle.
    /// Some unit tests use `set_irq_pending(true)` to force an asserted IRQ.
    forced_irq_pending: bool,
    /// Master clock (timing model)
    master_clock: MasterClock,
    /// When set, the next CPU cycle will not latch IRQ/NMI line state at the end of the cycle.
    ///
    /// This is used to model edge-case timing where certain instructions (notably taken
    /// non-page-crossing branches) ignore interrupts during their final clock.
    ///
    /// NMI is delayed here as well as IRQ, as the NESdev "CPU interrupts" page describes for
    /// all interrupts. Mesen2 delays only IRQ, so games that wait for NMI in a branch loop
    /// can drift from Mesen2 captures (Vs. Duck Hunt from frame ~950). The navigator chose
    /// to keep the specification's behaviour in nr-046; Zap Ruder's X-tracking test also
    /// depends on it. The navigator confirmed the choice in nr-nb0, where it alone puts
    /// Metal Mech, Toki, Ikari III, Days of Thunder and Last Action Hero a frame behind
    /// Mesen2's scene changes.
    skip_interrupt_latch_this_cycle: bool,
    /// Which rule that skipped cycle follows for NMI. A debug setting, not machine state:
    /// left out of save states and kept across reset.
    branch_nmi_rule: BranchNmiRule,
    /// Whether a DMC fetch activates the 2A03 register it aliases (`RegionParams`),
    /// fixed at power-on with the region.
    dma_activates_aliased_registers: bool,

    // DMC DMA state machine
    dmc_dma_phase: DmcDmaPhase,

    /// Tracks whether the CPU is currently executing inside an interrupt handler.
    ///
    /// This is derived from interrupt entry (IRQ/NMI) and cleared on RTI.
    interrupt_stack: Vec<InterruptKind>,
    /// Tracks the current tick number and total ticks for tracing
    current_tick_info: Option<(u8, u8)>,
    /// The most recent non-dummy write address during the current instruction, if any.
    last_cpu_write_addr: Option<u16>,
    /// Cached from the inserted cartridge's mapper capabilities.
    /// True when the mapper provides expansion audio channels (e.g. VRC6, MMC5, Namco 163).
    /// Used to skip the expensive nested RefCell borrow chain when no expansion audio is present.
    mapper_has_expansion_audio: bool,
    /// Cached from the inserted cartridge's mapper capabilities.
    /// True when the mapper can generate IRQ interrupts.
    /// Used to skip the mapper IRQ poll when the mapper cannot generate IRQs.
    mapper_has_irq: bool,
}

// Status register flags
const FLAG_CARRY: u8 = 0b0000_0001;
const FLAG_ZERO: u8 = 0b0000_0010;
const FLAG_INTERRUPT: u8 = 0b0000_0100;
const FLAG_DECIMAL: u8 = 0b0000_1000;
const FLAG_BREAK: u8 = 0b0001_0000;
const FLAG_UNUSED: u8 = 0b0010_0000;
const FLAG_OVERFLOW: u8 = 0b0100_0000;
const FLAG_NEGATIVE: u8 = 0b1000_0000;

const NMI_VECTOR: u16 = 0xFFFA;
const RESET_VECTOR: u16 = 0xFFFC;
const IRQ_VECTOR: u16 = 0xFFFE;

/// Whether the NMI line is latched in the last cycle of a taken same-page branch, a debug
/// switch for comparing with Mesen2 (nr-dt39). The rules differ for an NMI that first
/// appears during the branch's second cycle: that last-cycle latch is the poll it needs.
///
/// Both rules skip the IRQ latch there (blargg `cpu_interrupts_v2/5-branch_delays_irq`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BranchNmiRule {
    /// NESdev "CPU interrupts": the NMI waits one more instruction, as after a two-cycle
    /// instruction. The emulator's behaviour, kept by the navigator in nr-046.
    #[default]
    Nesdev,
    /// Mesen2 (`NesCpu.h` `BranchRelative`) delays only IRQ, so an NMI that first appears
    /// in the branch's second cycle is taken straight after the branch. Rerun a game with this to rule the nr-046 difference in or out.
    Mesen2,
}

impl BranchNmiRule {
    /// The values `--nes-debug-nmi-rule` takes.
    pub const CLI_VALUES: &'static str = "nesdev, mesen2";

    /// The rule a `--nes-debug-nmi-rule` value names, ignoring case.
    pub fn from_cli_value(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("nesdev") {
            Some(Self::Nesdev)
        } else if value.eq_ignore_ascii_case("mesen2") {
            Some(Self::Mesen2)
        } else {
            None
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptKind {
    Nmi,
    Irq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DmaReadOutcome {
    NoDma,
    RetryRead,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmcDmaPhase {
    #[default]
    Idle,
    Halt,
    Dummy,
    Aligning,
    Reading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub struct CpuRegisters {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub p: u8,
}

impl Cpu {
    /// The rule a taken same-page branch's last cycle follows for NMI.
    pub fn branch_nmi_rule(&self) -> BranchNmiRule {
        self.branch_nmi_rule
    }

    /// Choose the rule a taken same-page branch's last cycle follows for NMI.
    pub fn set_branch_nmi_rule(&mut self, rule: BranchNmiRule) {
        self.branch_nmi_rule = rule;
    }

    /// Create a new CPU with default register values at power-on
    pub fn new(
        tv_system: TimingMode,
        memory: Rc<RefCell<Bus>>,
        ppu: Rc<RefCell<Ppu>>,
        apu: Rc<RefCell<Apu>>,
    ) -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            sp: 0x00, // Stack pointer starts at 0x00 at power-on. The automatic reset
            // sequence then subtracts 3, resulting in SP=0xFD when the reset
            // handler first runs.
            pc: 0,   // Program counter will be loaded from reset vector
            p: 0x20, // Status at power-on before reset: only unused bit set (bit 5)
            // 0x20 = 0b00100000
            // The reset sequence will set the I flag, resulting in 0x24.
            // Note: B flag (bit 4) is not actually stored in P register,
            // it only appears when P is pushed to stack during BRK/PHP
            bus: memory,
            ppu,
            apu,
            halted: false,
            total_cycles: 0,
            nmis_taken: 0,
            instructions_executed: 0,
            delayed_i_flag: None,
            nmi_pending: false,
            prev_need_nmi: false,
            prev_run_irq: false,
            run_irq: false,
            irq_pending: false,
            forced_irq_pending: false,
            master_clock: MasterClock::new(tv_system),

            skip_interrupt_latch_this_cycle: false,
            branch_nmi_rule: BranchNmiRule::Nesdev,
            dma_activates_aliased_registers: tv_system.region().dma_activates_aliased_registers,

            // DMC DMA state machine
            dmc_dma_phase: DmcDmaPhase::Idle,

            interrupt_stack: Vec::with_capacity(2),
            current_tick_info: None,
            last_cpu_write_addr: None,
            mapper_has_expansion_audio: false,
            mapper_has_irq: false,
        }
    }
}

mod alu;
mod bus;
mod dma;
mod execute;
mod interrupts;
mod state;
mod timing;

#[cfg(test)]
mod tests;
