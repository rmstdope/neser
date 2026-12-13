//! The VR4300: the Nintendo 64's MIPS III CPU, integer core (nr-qwhh.2).
//!
//! 64-bit general registers, HI/LO, delay slots and branch-likely, 32-bit and 64-bit arithmetic,
//! the load/store family including the unaligned and linked forms. One [`Vr4300::step`] runs one
//! instruction and counts one cycle, plus the few the console is measured to spend on top of it
//! (nr-99pa.10.6): two for MTC0/DMTC0 and ERET, one for the annulled slot of a not-taken likely
//! branch, one for the first reader of an MFC0 result, and 4 to 6 for an exception's entry; and the
//! multiply and divide unit's and the FPU's latencies (nr-99pa.10.2), the cache line fills and
//! write-backs (nr-99pa.10.3) and the waits for uncached memory and the RCP's registers, stores
//! posted through the write buffer (nr-99pa.10.4); and one for an instruction naming the register
//! the load just before it wrote, the load-use interlock (nr-99pa.10.5). The pipeline's other
//! hazards are not modelled.
//!
//! What the integer core only *detects*: overflow, traps, SYSCALL/BREAK, address errors, TLB faults
//! and unusable coprocessors come back from `step_raw` as an [`Exception`] with the instruction's
//! results unwritten; [`Vr4300::step`] delivers them through CP0 (vector, EPC, Cause, Status), takes
//! pending interrupts and ticks Count (nr-qwhh.3). The caches and CACHE are in `cache` (nr-qwhh.13).
//! COP1 is the FPU's ([`fpu`], nr-qwhh.4).

mod cache;
pub mod cp0;
mod decode;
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
#[cfg(test)]
mod tests_timing;
#[cfg(test)]
mod tests_uncached;
pub mod tlb;
mod write_buffer;

use crate::n64::bus::Bus;
use cache::{DCache, ICache, LoggedBus, RecentWrites};
use cp0::{Cp0, code};
use decode::Decoded;
use write_buffer::WriteBuffer;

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

/// `opcode << 5 | rs` of CTC1, the top 11 bits of the instruction word.
const COP1_CTC1: u32 = (0x11 << 5) | 0x06;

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
    /// What the last instruction has on its way to a register, 0 for nothing: the GPR of MFC0 or
    /// DMFC0 (nr-99pa.10.6), or the register of a memory load, marked `decode::LOADED_GPR` or
    /// `decode::LOADED_FPR` (nr-99pa.10.5). The next instruction stalls a cycle if it needs it
    /// (`Decoded::waits_for`).
    #[serde(default)]
    pending_load: u8,
    /// The register the last COP1 operation wrote, and the cycle count the next instruction sees
    /// if it starts right after it: only that one can wait for the result (nr-99pa.10.2).
    #[serde(default)]
    fpu_dest: u8,
    #[serde(default)]
    fpu_dest_at: u64,
    cp0: Cp0,
    icache: ICache,
    dcache: DCache,
    /// The uncached writes still on their way out (nr-99pa.10.4).
    #[serde(default)]
    write_buffer: WriteBuffer,
    /// What the COP2 moves read back: the last value written (the VR4300 has no COP2).
    cop2_latch: u64,
    fpu: fpu::Fpu,
    /// The word `step_raw` fetched last, which is what raised the exception it returned.
    #[serde(skip)]
    fetched: u32,
    /// Instructions run so far, which the fetch's view of recent stores is counted in.
    #[serde(skip)]
    instr_count: u64,
    #[serde(skip)]
    recent_writes: Option<Box<RecentWrites>>,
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
            pending_load: 0,
            fpu_dest: 0,
            fpu_dest_at: 0,
            cp0: Cp0::new(),
            icache: ICache::new(),
            dcache: DCache::new(),
            write_buffer: WriteBuffer::default(),
            cop2_latch: 0,
            fpu: fpu::Fpu::new(),
            fetched: 0,
            instr_count: 0,
            recent_writes: None,
        }
    }

    /// Starts execution at `pc` with no pending branch.
    pub fn reset_to(&mut self, pc: u64) {
        self.pc = pc;
        self.next_pc = pc.wrapping_add(4);
        self.in_delay_slot = false;
        // A new start: nothing is in flight from before it.
        self.pending_load = 0;
        self.recent_writes = None;
        self.icache.forget_invalidate();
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
        self.step_inline(bus);
    }

    /// Steps until `most` have run, one is due to start at or past cycle `until`, or `after`,
    /// given each step's cycles, says to stop. Returns how many ran.
    #[inline(never)]
    pub(crate) fn run_steps<B: Bus>(
        &mut self,
        bus: &mut B,
        most: u64,
        until: u64,
        mut after: impl FnMut(&mut B, u64) -> bool,
    ) -> u64 {
        let mut ran = 0;
        while ran < most && self.cycles < until {
            let before = self.cycles;
            self.step_inline(bus);
            ran += 1;
            if after(bus, self.cycles - before) {
                break;
            }
        }
        ran
    }

    #[inline(always)]
    fn step_inline(&mut self, bus: &mut impl Bus) {
        let (cycles, ticked) = (self.cycles, self.cp0.cycles());
        if self.cp0.interrupt_pending() {
            self.deliver(code::INT, None, None, 1);
        } else if let Err(e) = self.step_raw(bus) {
            if e == Exception::FloatingPoint && self.fetched >> 21 == COP1_CTC1 {
                // CTC1 raises its exception while the next instruction is already in the pipeline,
                // which decides Cause.CE (nemu64-test "Fire exception through CTC1").
                let ce = self.coprocessor_of_next(bus);
                self.deliver(code::FPE, ce, None, 5);
            } else {
                self.deliver_exception(e);
            }
        }
        // CP0 has already run the cycles spent before the instruction (a stall) alongside it. A
        // step counts as one instruction for Random whatever it did: an instruction, a fault or an
        // interrupt taken in its place (no test measures the last two).
        let ran = self.cycles - cycles - (self.cp0.cycles() - ticked);
        self.cp0.tick(ran);
    }

    /// Spends `n` cycles before the instruction that runs next, so that Count, Random and Compare
    /// see them first.
    #[inline]
    fn stall(&mut self, n: u64) {
        self.cycles += n;
        self.cp0.stall(n);
    }

    /// The coprocessor the instruction at `next_pc` addresses, if it is a COPz instruction; read
    /// from RDRAM only (a read there has no side effects), `None` anywhere else or when it cannot
    /// be fetched.
    fn coprocessor_of_next(&mut self, bus: &mut impl Bus) -> Option<u8> {
        let (paddr, _) = self.translate(self.next_pc, false).ok()?;
        if paddr >= 0x0080_0000 {
            return None;
        }
        let word = bus.read32(paddr);
        (word >> 28 == 4).then_some(((word >> 26) & 3) as u8)
    }

    /// Enters the exception handler for `e`, whose instruction `pc` still names. The cycles are the
    /// instruction's own and the entry's together, measured on a console from the instruction to
    /// the handler's first one (nemu64-test, Timing: Exceptions): an exception found at the
    /// register fetch (BREAK, SYSCALL, a reserved opcode, an unusable coprocessor) takes 4, one
    /// found in the execute or data stage (overflow, traps, address and TLB errors, an
    /// unimplemented FPU operation) takes 5, and the FPU's real operations on an integer format 6.
    fn deliver_exception(&mut self, e: Exception) {
        use Exception::*;
        match e {
            Overflow => self.deliver(code::OV, None, None, 5),
            Trap => self.deliver(code::TR, None, None, 5),
            Syscall => self.deliver(code::SYS, None, None, 4),
            Break => self.deliver(code::BP, None, None, 4),
            FloatingPoint => self.deliver(code::FPE, None, None, 5),
            ReservedInstruction => self.deliver(code::RI, None, None, 4),
            ReservedInstructionCop2 => self.deliver(code::RI, Some(2), None, 4),
            CoprocessorUnusable(n) => self.deliver(code::CPU, Some(n), None, 4),
            AddressError { vaddr, store } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(if store { code::ADES } else { code::ADEL }, None, None, 5);
            }
            TlbMiss { vaddr, store, xtlb } => {
                self.cp0.note_tlb_fault(vaddr);
                let offset = if xtlb { 0x80 } else { 0 };
                self.deliver(
                    if store { code::TLBS } else { code::TLBL },
                    None,
                    Some(offset),
                    5,
                );
            }
            TlbInvalid { vaddr, store } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(if store { code::TLBS } else { code::TLBL }, None, None, 5);
            }
            TlbModified { vaddr } => {
                self.cp0.note_tlb_fault(vaddr);
                self.deliver(code::MOD, None, None, 5);
            }
        }
    }

    fn deliver(
        &mut self,
        exc_code: u32,
        coprocessor: Option<u8>,
        refill: Option<u64>,
        cycles: u64,
    ) {
        let vector =
            self.cp0
                .enter_exception(exc_code, coprocessor, self.pc, self.in_delay_slot, refill);
        self.pc = vector;
        self.next_pc = vector.wrapping_add(4);
        self.in_delay_slot = false;
        self.pending_load = 0;
        self.cycles += cycles;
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
        let decoded = if cached {
            self.icache.fetch(
                bus,
                self.pc,
                paddr,
                self.recent_writes.as_deref(),
                self.instr_count,
            )
        } else {
            self.wait_for_read(bus, paddr, 4);
            Decoded::new(bus.read32(paddr))
        };
        self.fetched = decoded.word();
        if cached {
            self.charge_icache(bus);
        }
        if self.pending_load != 0 {
            let pending = std::mem::take(&mut self.pending_load);
            if decoded.waits_for(pending) {
                self.stall(1);
            }
        }
        if decoded.reads_count() {
            self.fill_ahead(bus);
        }
        let (pc, next_pc, in_delay_slot) = (self.pc, self.next_pc, self.in_delay_slot);
        self.pc = next_pc;
        self.next_pc = next_pc.wrapping_add(4);
        self.in_delay_slot = false;
        self.cycles += 1;
        let mut log = self.recent_writes.take().unwrap_or_default();
        let mut logged = LoggedBus {
            bus,
            log: &mut log,
            now: self.instr_count,
        };
        let result = self.execute(decoded, pc, &mut logged);
        self.recent_writes = Some(log);
        self.instr_count += 1;
        if result.is_err() {
            self.pc = pc;
            self.next_pc = next_pc;
            self.in_delay_slot = in_delay_slot;
            self.cycles -= 1;
        }
        result
    }

    /// Fills the instruction cache from the first 8 KiB of RAM, free of charge: a test that
    /// counts cycles measures its program, not the line fills (nr-99pa.10.3).
    #[cfg(test)]
    pub(crate) fn warm_icache(&mut self, bus: &mut impl Bus) {
        for paddr in (0..0x2000u32).step_by(32) {
            let _ = self.icache.fetch(
                bus,
                0xFFFF_FFFF_8000_0000 | u64::from(paddr),
                paddr,
                None,
                0,
            );
        }
        self.icache.take_penalty();
    }

    /// The line fill of the instruction `FETCH_AHEAD` bytes past `pc`'s, made before `pc`'s
    /// instruction runs: the fetch runs three instructions ahead of an MFC0 reading Count, so a
    /// miss stalls the pipeline before the count is read, and the count holds the fill of a line
    /// the read is about to run into (nemu64-test, "RSP Timing: Clock CPU vs RDP", which reads
    /// Count three instructions before the end of a line and then the RDP's clock).
    ///
    /// It takes the code to run straight on: a branch or jump within those instructions can
    /// leave before the line is reached, and the line is then filled, and paid for, all the same.
    /// No test says what the console does there.
    #[inline(never)]
    fn fill_ahead(&mut self, bus: &mut impl Bus) {
        const FETCH_AHEAD: u64 = 12;
        let vaddr = self.pc.wrapping_add(FETCH_AHEAD);
        if let Ok((paddr, true)) = self.translate(vaddr, false) {
            let now = self.instr_count;
            let log = self.recent_writes.as_deref();
            let _ = self.icache.fetch(bus, vaddr, paddr, log, now);
            self.charge_icache(bus);
        }
    }

    /// Spends the cycles an instruction line fill took, if the last fetch made one, and those it
    /// waited for the write buffer first. The devices are told at once: the instruction about to
    /// run reads their clocks after the fill.
    #[inline]
    fn charge_icache(&mut self, bus: &mut impl Bus) {
        let fill = self.icache.take_penalty();
        if fill != 0 {
            self.wait_on_bus(bus, self.write_buffer.drain_wait(self.cycles) + fill);
        }
    }

    /// Spends the cycles the data cache's last access took on line fills and write-backs.
    #[inline]
    fn charge_dcache(&mut self) {
        let fill = self.dcache.take_penalty();
        if fill != 0 {
            self.stall(self.write_buffer.drain_wait(self.cycles) + fill);
        }
    }

    /// Spends the cycles of an uncached read of `size` bytes at `paddr`: the writes still in the
    /// buffer leave first, then the device answers.
    fn wait_for_read(&mut self, bus: &mut impl Bus, paddr: u32, size: u64) {
        self.wait_on_bus(bus, self.write_buffer.drain_wait(self.cycles));
        let wait = bus.read_wait(paddr, size);
        self.wait_on_bus(bus, wait);
    }

    /// Posts an uncached write to `paddr`, waiting only for a free entry of the write buffer.
    fn wait_to_write(&mut self, bus: &mut impl Bus, paddr: u32) {
        let drain = bus.write_drain(paddr);
        let wait = self.write_buffer.push(self.cycles, drain);
        self.wait_on_bus(bus, wait);
    }

    /// Stalls `cycles` on the bus, which the devices see as time passed.
    #[inline]
    fn wait_on_bus(&mut self, bus: &mut impl Bus, cycles: u64) {
        if cycles != 0 {
            self.stall(cycles);
            bus.elapse(cycles);
        }
    }

    /// Virtual to physical through the segments and the TLB.
    #[inline]
    pub(crate) fn translate(&self, vaddr: u64, store: bool) -> Result<(u32, bool), Exception> {
        self.cp0.translate(vaddr, store)
    }
}
