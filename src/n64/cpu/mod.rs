//! The VR4300: the Nintendo 64's MIPS III CPU, integer core (nr-qwhh.2).
//!
//! 64-bit general registers, HI/LO, delay slots and branch-likely, 32-bit and 64-bit arithmetic,
//! the load/store family including the unaligned and linked forms. One [`Vr4300::step`] runs one
//! instruction and counts one cycle; the pipeline's observable hazards and the real timing are not
//! modelled.
//!
//! What the integer core only *detects*: overflow, traps, SYSCALL/BREAK, address errors, TLB faults
//! and unusable coprocessors come back from `step_raw` as an [`Exception`] with the instruction's
//! results unwritten; [`Vr4300::step`] delivers them through CP0 (vector, EPC, Cause, Status), takes
//! pending interrupts and ticks Count (nr-qwhh.3). The caches and CACHE are in `cache` (nr-qwhh.13).
//! COP1 is the FPU's ([`fpu`], nr-qwhh.4).

mod cache;
pub mod cp0;
mod exec;
pub mod fpu;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cache;
#[cfg(test)]
mod tests_cp0;
#[cfg(test)]
mod tests_fpu;
pub mod tlb;

use crate::n64::bus::Bus;
use cache::{DCache, ICache};
use cp0::{Cp0, code};

/// What the integer core reports instead of executing an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exception {
    /// ADD, ADDI, SUB, DADD, DADDI or DSUB overflowed.
    Overflow,
    /// A conditional trap instruction (TEQ, TGEI, ...) fired.
    Trap,
    Syscall,
    Break,
    /// A misaligned load, store or instruction fetch.
    AddressError {
        vaddr: u64,
        store: bool,
    },
    /// No TLB entry matches the address. `xtlb` selects the 64-bit refill vector.
    TlbMiss {
        vaddr: u64,
        store: bool,
        xtlb: bool,
    },
    /// A TLB entry matches but its V bit is clear.
    TlbInvalid {
        vaddr: u64,
        store: bool,
    },
    /// A store to a page whose D bit is clear.
    TlbModified {
        vaddr: u64,
    },
    /// An FPU exception: FCR31 holds the cause. Code 15 in Cause.
    FloatingPoint,
    /// An opcode that does not exist.
    ReservedInstruction,
    /// A COP2 instruction that does not exist: reserved, with Cause.CE = 2.
    ReservedInstructionCop2,
    /// A coprocessor instruction while its Status.CU bit is clear (COP0 outside kernel mode).
    CoprocessorUnusable(u8),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Vr4300 {
    gpr: [u64; 32],
    hi: u64,
    lo: u64,
    /// Address of the next instruction to execute.
    pc: u64,
    /// Address of the one after it: differs from `pc + 4` while a taken branch's delay slot is next.
    next_pc: u64,
    /// The LLbit, set by LL/LLD and consumed by SC/SCD.
    ll_bit: bool,
    /// Whether the instruction `step` is about to run sits in a branch's delay slot.
    in_delay_slot: bool,
    cycles: u64,
    cp0: Cp0,
    icache: ICache,
    dcache: DCache,
    /// What the COP2 moves read back: the last value written (the VR4300 has no COP2).
    cop2_latch: u64,
    fpu: fpu::Fpu,
}

impl Default for Vr4300 {
    fn default() -> Self {
        Self::new()
    }
}

impl Vr4300 {
    pub fn new() -> Self {
        Self {
            gpr: [0; 32],
            hi: 0,
            lo: 0,
            pc: 0,
            next_pc: 4,
            ll_bit: false,
            in_delay_slot: false,
            cycles: 0,
            cp0: Cp0::new(),
            icache: ICache::new(),
            dcache: DCache::new(),
            cop2_latch: 0,
            fpu: fpu::Fpu::new(),
        }
    }

    /// Starts execution at `pc` with no pending branch.
    pub fn reset_to(&mut self, pc: u64) {
        self.pc = pc;
        self.next_pc = pc.wrapping_add(4);
        self.in_delay_slot = false;
    }

    pub fn pc(&self) -> u64 {
        self.pc
    }

    pub fn next_pc(&self) -> u64 {
        self.next_pc
    }

    pub fn gpr(&self, index: usize) -> u64 {
        self.gpr[index]
    }

    pub fn set_gpr(&mut self, index: usize, value: u64) {
        if index != 0 {
            self.gpr[index] = value;
        }
    }

    pub fn hi(&self) -> u64 {
        self.hi
    }

    pub fn lo(&self) -> u64 {
        self.lo
    }

    /// Whether both caches have all their lines, as a loaded state must.
    pub(crate) fn caches_are_whole(&self) -> bool {
        self.icache.is_whole() && self.dcache.is_whole()
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn in_delay_slot(&self) -> bool {
        self.in_delay_slot
    }

    pub fn ll_bit(&self) -> bool {
        self.ll_bit
    }

    pub fn fcr31(&self) -> u32 {
        self.fpu.fcr31()
    }

    pub fn set_fcr31(&mut self, value: u32) {
        self.fpu.set_fcr31(value);
    }

    /// FPU register `n` as the register file holds it (no FR = 0 pairing).
    pub fn fpr_raw(&self, n: usize) -> u64 {
        self.fpu.raw(n)
    }

    pub fn set_fpr_raw(&mut self, n: usize, value: u64) {
        self.fpu.set_raw(n, value);
    }

    pub fn cp0(&self) -> &Cp0 {
        &self.cp0
    }

    pub fn cp0_mut(&mut self) -> &mut Cp0 {
        &mut self.cp0
    }

    /// Asserts or releases an external interrupt line (see [`Cp0::set_interrupt_line`]).
    pub fn set_interrupt_line(&mut self, line: u8, asserted: bool) {
        self.cp0.set_interrupt_line(line, asserted);
    }

    /// Runs one instruction, or takes the interrupt or exception that preempts it: afterwards `pc`
    /// is the next instruction to run, or the exception vector.
    pub fn step(&mut self, bus: &mut impl Bus) {
        if self.cp0.interrupt_pending() {
            self.deliver(code::INT, None, None);
        } else if let Err(e) = self.step_raw(bus) {
            self.deliver_exception(e);
        }
        self.cp0.tick();
    }

    /// Enters the exception handler for `e`, whose instruction `pc` still names.
    fn deliver_exception(&mut self, e: Exception) {
        use Exception::*;
        match e {
            Overflow => self.deliver(code::OV, None, None),
            Trap => self.deliver(code::TR, None, None),
            Syscall => self.deliver(code::SYS, None, None),
            Break => self.deliver(code::BP, None, None),
            FloatingPoint => self.deliver(code::FPE, None, None),
            ReservedInstruction => self.deliver(code::RI, None, None),
            ReservedInstructionCop2 => self.deliver(code::RI, Some(2), None),
            CoprocessorUnusable(n) => self.deliver(code::CPU, Some(n), None),
            AddressError { vaddr, store } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(if store { code::ADES } else { code::ADEL }, None, None);
            }
            TlbMiss { vaddr, store, xtlb } => {
                self.cp0.note_tlb_fault(vaddr);
                let offset = if xtlb { 0x80 } else { 0 };
                self.deliver(
                    if store { code::TLBS } else { code::TLBL },
                    None,
                    Some(offset),
                );
            }
            TlbInvalid { vaddr, store } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(if store { code::TLBS } else { code::TLBL }, None, None);
            }
            TlbModified { vaddr } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(code::MOD, None, None);
            }
        }
    }

    fn deliver(&mut self, exc_code: u32, coprocessor: Option<u8>, refill: Option<u64>) {
        let vector =
            self.cp0
                .enter_exception(exc_code, coprocessor, self.pc, self.in_delay_slot, refill);
        self.pc = vector;
        self.next_pc = vector.wrapping_add(4);
        self.in_delay_slot = false;
        self.cycles += 1;
    }

    /// Runs one instruction. On `Err` the instruction wrote nothing and `pc` still names it.
    pub fn step_raw(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        if self.pc & 3 != 0 {
            return Err(Exception::AddressError {
                vaddr: self.pc,
                store: false,
            });
        }
        let (paddr, cached) = self.translate(self.pc, false)?;
        // Reverse-endian user mode fetches the other word of the doubleword.
        let paddr = if self.cp0.reverse_endian() {
            paddr ^ 4
        } else {
            paddr
        };
        let instruction = if cached {
            self.icache.fetch(bus, self.pc, paddr)
        } else {
            bus.read32(paddr)
        };
        let (pc, next_pc, in_delay_slot) = (self.pc, self.next_pc, self.in_delay_slot);
        self.pc = next_pc;
        self.next_pc = next_pc.wrapping_add(4);
        self.in_delay_slot = false;
        self.cycles += 1;
        let result = self.execute(instruction, pc, bus);
        if result.is_err() {
            self.pc = pc;
            self.next_pc = next_pc;
            self.in_delay_slot = in_delay_slot;
            self.cycles -= 1;
        }
        result
    }

    /// Virtual to physical through the segments and the TLB.
    #[inline]
    pub(crate) fn translate(&self, vaddr: u64, store: bool) -> Result<(u32, bool), Exception> {
        self.cp0.translate(vaddr, store)
    }
}
