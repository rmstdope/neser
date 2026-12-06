//! The VR4300: the Nintendo 64's MIPS III CPU, integer core (nr-qwhh.2).
//!
//! 64-bit general registers, HI/LO, delay slots and branch-likely, 32-bit and 64-bit arithmetic,
//! the load/store family including the unaligned and linked forms. One [`Vr4300::step`] runs one
//! instruction and counts one cycle; the pipeline's observable hazards and the real timing are not
//! modelled.
//!
//! What the integer core only *detects*: overflow, traps, SYSCALL/BREAK, address errors and
//! addresses that need the TLB come back from `step` as an [`Exception`] with the instruction's
//! results unwritten. Delivering them (vector, EPC, Cause, Status) is CP0's (nr-qwhh.3), and so are
//! the COP0 instructions; COP1/COP2 are the FPU's (nr-qwhh.4). Until then those opcodes come back as
//! [`Exception::Coprocessor`].

mod exec;
#[cfg(test)]
mod tests;

use crate::n64::bus::Bus;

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
    /// The address is outside the unmapped KSEG0/KSEG1 windows, so the TLB would decide.
    Unmapped {
        vaddr: u64,
        store: bool,
    },
    /// An opcode that does not exist.
    ReservedInstruction,
    /// A COP0, COP1 or COP2 instruction (or an FPU load/store): not part of the integer core.
    Coprocessor(u8),
}

#[derive(Debug, Clone)]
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

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn in_delay_slot(&self) -> bool {
        self.in_delay_slot
    }

    pub fn ll_bit(&self) -> bool {
        self.ll_bit
    }

    /// Runs one instruction. On `Err` the instruction wrote nothing and `pc` still names it.
    pub fn step(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        if self.pc & 3 != 0 {
            return Err(Exception::AddressError {
                vaddr: self.pc,
                store: false,
            });
        }
        let paddr = Self::translate(self.pc, false)?;
        let instruction = bus.read32(paddr);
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

    /// Virtual to physical for the unmapped segments of 32-bit mode: KSEG0 (cached) and KSEG1
    /// (uncached) are the low 512 MiB. Everything else needs the TLB, which is CP0's.
    pub(crate) fn translate(vaddr: u64, store: bool) -> Result<u32, Exception> {
        let low = vaddr as u32;
        let sign_extended = low as i32 as i64 as u64;
        if sign_extended == vaddr && (0x8000_0000..0xC000_0000).contains(&low) {
            Ok(low & 0x1FFF_FFFF)
        } else {
            Err(Exception::Unmapped { vaddr, store })
        }
    }
}
