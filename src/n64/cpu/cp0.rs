//! The VR4300's system control coprocessor (CP0): the register file, exception entry, interrupt
//! lines and the Count/Compare/Random counters. The TLB it owns lives in [`super::tlb`].
//!
//! Register layout and widths follow the n64brew `VR4300` page and the NEC VR4300 user's manual.
//! `Cp0` has no bus: it is plain state the CPU core drives, so it is tested on its own.

use super::tlb::TlbEntry;

pub const INDEX: usize = 0;
pub const RANDOM: usize = 1;
pub const ENTRY_LO0: usize = 2;
pub const ENTRY_LO1: usize = 3;
pub const CONTEXT: usize = 4;
pub const PAGE_MASK: usize = 5;
pub const WIRED: usize = 6;
pub const BAD_VADDR: usize = 8;
pub const COUNT: usize = 9;
pub const ENTRY_HI: usize = 10;
pub const COMPARE: usize = 11;
pub const STATUS: usize = 12;
pub const CAUSE: usize = 13;
pub const EPC: usize = 14;
pub const PRID: usize = 15;
pub const CONFIG: usize = 16;
pub const LL_ADDR: usize = 17;
pub const WATCH_LO: usize = 18;
pub const WATCH_HI: usize = 19;
pub const XCONTEXT: usize = 20;
pub const PERR: usize = 26;
pub const CACHE_ERR: usize = 27;
pub const TAG_LO: usize = 28;
pub const TAG_HI: usize = 29;
pub const ERROR_EPC: usize = 30;

pub const STATUS_IE: u32 = 1;
pub const STATUS_EXL: u32 = 1 << 1;
pub const STATUS_ERL: u32 = 1 << 2;
pub const STATUS_UX: u32 = 1 << 5;
pub const STATUS_SX: u32 = 1 << 6;
pub const STATUS_KX: u32 = 1 << 7;
pub const STATUS_BEV: u32 = 1 << 22;
pub const STATUS_RE: u32 = 1 << 25;
pub const CAUSE_BD: u32 = 1 << 31;
/// Cause.IP7: the timer interrupt.
pub const CAUSE_TIMER: u32 = 1 << 15;

/// Cycles between Count reaching Compare and the interrupt showing in Cause (nemu64-test,
/// Compare (signalling 2): a polling loop sees it that much later than Count itself).
const TIMER_LAG: u64 = 1;

/// Exception codes, Cause bits 6:2.
pub mod code {
    pub const INT: u32 = 0;
    pub const MOD: u32 = 1;
    pub const TLBL: u32 = 2;
    pub const TLBS: u32 = 3;
    pub const ADEL: u32 = 4;
    pub const ADES: u32 = 5;
    pub const SYS: u32 = 8;
    pub const BP: u32 = 9;
    pub const RI: u32 = 10;
    pub const CPU: u32 = 11;
    pub const OV: u32 = 12;
    pub const TR: u32 = 13;
    pub const FPE: u32 = 15;
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Cp0 {
    pub(super) index: u32,
    pub(super) entry_lo0: u64,
    pub(super) entry_lo1: u64,
    pub(super) context: u64,
    pub(super) page_mask: u32,
    pub(super) wired: u32,
    pub(super) bad_vaddr: u64,
    pub(super) entry_hi: u64,
    compare: u32,
    pub(super) status: u32,
    pub(super) cause: u32,
    pub(super) epc: u64,
    config: u32,
    ll_addr: u32,
    watch_lo: u32,
    watch_hi: u32,
    pub(super) xcontext: u64,
    perr: u32,
    tag_lo: u32,
    pub(super) error_epc: u64,
    /// The last value written to any register: what the unused registers read back.
    latch: u64,
    // Random, Count and the timer are worked out from the cycles and instructions run when
    // something asks, so that a step costs a few adds and one compare.
    /// CPU cycles run since power-on.
    cycles: u64,
    /// Instructions run since power-on: Random counts these, not cycles.
    #[serde(default)]
    instructions: u64,
    /// The instruction at which Random last held 31 because of a reset (power-on, or two
    /// instructions after a Wired write).
    random_from: u64,
    /// Count is this plus half the cycles, with `count_phase` in front: it ticks on every second one.
    count_base: u32,
    /// 0 or 1: whether the cycle count is odd where Count last got its half cycle back to zero
    /// (a Count write sets it so that Count held exactly the written value one cycle after).
    #[serde(default)]
    count_phase: u64,
    /// The cycle whose tick brings Count to Compare.
    timer_at: u64,
    pub(super) tlb: [TlbEntry; 32],
}

impl Default for Cp0 {
    fn default() -> Self {
        Self::new()
    }
}

impl Cp0 {
    /// The state after power-on: ERL and BEV set, Random at 31, and the registers the hardware leaves
    /// all ones (EPC, ErrorEPC, BadVAddr, the BadVPN2 fields of Context and XContext).
    pub fn new() -> Self {
        Self {
            index: 0,
            entry_lo0: 0,
            entry_lo1: 0,
            context: 0x007F_FFF0,
            page_mask: 0,
            wired: 0,
            bad_vaddr: u64::MAX,
            entry_hi: 0,
            compare: 0,
            status: STATUS_ERL | STATUS_BEV,
            cause: 0,
            epc: u64::MAX,
            config: 0x7006_E463,
            ll_addr: 0,
            watch_lo: 0,
            watch_hi: 0,
            xcontext: 0x0000_0001_FFFF_FFF0,
            perr: 0,
            tag_lo: 0,
            error_epc: u64::MAX,
            latch: 0,
            cycles: 0,
            instructions: 0,
            random_from: 0,
            count_base: 0,
            count_phase: 0,
            timer_at: 2 << 32,
            tlb: [TlbEntry::unmapped(); 32],
        }
    }

    pub fn status(&self) -> u32 {
        self.status
    }

    /// Sets Cause whole, as only an exception can: the boot code's leftovers (CE) in a test setup.
    pub fn set_cause_raw(&mut self, value: u32) {
        self.cause = value;
    }

    pub fn cause(&self) -> u32 {
        self.cause
    }

    pub fn epc(&self) -> u64 {
        self.epc
    }

    pub fn count(&self) -> u32 {
        self.count_base
            .wrapping_add(((self.cycles + self.count_phase) >> 1) as u32)
    }

    /// CPU cycles run since power-on.
    pub(super) fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn compare(&self) -> u32 {
        self.compare
    }

    pub fn bad_vaddr(&self) -> u64 {
        self.bad_vaddr
    }

    /// KSU: 0 kernel, 1 supervisor, 2 user (3 is reserved and behaves as user).
    fn ksu(&self) -> u32 {
        (self.status >> 3) & 3
    }

    /// EXL and ERL force kernel mode whatever KSU says.
    pub fn kernel_mode(&self) -> bool {
        self.status & (STATUS_EXL | STATUS_ERL) != 0 || self.ksu() == 0
    }

    /// Status.RE reverses the byte order of user-mode accesses.
    pub fn reverse_endian(&self) -> bool {
        self.status & STATUS_RE != 0 && !self.kernel_mode() && !self.supervisor_mode()
    }

    pub fn supervisor_mode(&self) -> bool {
        !self.kernel_mode() && self.ksu() == 1
    }

    /// Whether the current privilege mode addresses memory with 64-bit segments.
    pub fn addressing_64(&self) -> bool {
        let bit = if self.kernel_mode() {
            STATUS_KX
        } else if self.supervisor_mode() {
            STATUS_SX
        } else {
            STATUS_UX
        };
        self.status & bit != 0
    }

    /// Status.FR: 32 independent 64-bit FPU registers instead of 16 paired ones.
    pub fn fr(&self) -> bool {
        self.status & (1 << 26) != 0
    }

    /// Whether COP`n` instructions may run: CU`n`, or for CP0 also kernel mode.
    pub fn coprocessor_usable(&self, n: u8) -> bool {
        self.status & (1 << (28 + n)) != 0 || (n == 0 && self.kernel_mode())
    }

    /// Asserts or releases the external interrupt line `line` (0..=4, Cause.IP2..IP6). Line 0 is the
    /// MI's, the others belong to the cartridge, the NMI pre-notification and the debug port.
    pub fn set_interrupt_line(&mut self, line: u8, asserted: bool) {
        let bit = 1u32 << (10 + line as u32);
        if asserted {
            self.cause |= bit;
        } else {
            self.cause &= !bit;
        }
    }

    /// Whether an interrupt would be taken before the next instruction.
    pub fn interrupt_pending(&self) -> bool {
        self.status & (STATUS_IE | STATUS_EXL | STATUS_ERL) == STATUS_IE
            && (self.cause & self.status) & 0xFF00 != 0
    }

    /// One instruction that took `cycles` CPU cycles: Count, Random and the timer interrupt.
    #[inline]
    pub fn tick(&mut self, cycles: u64) {
        self.instructions += 1;
        self.stall(cycles);
    }

    /// `cycles` CPU cycles that are no instruction of their own (a stall before one, say).
    #[inline]
    pub fn stall(&mut self, cycles: u64) {
        self.cycles += cycles;
        if self.cycles >= self.timer_at {
            self.cause |= CAUSE_TIMER;
            // Count comes round to Compare again after a whole wrap.
            self.timer_at += 2 << 32;
        }
    }

    /// How many one-cycle instructions can run before the one in which the timer interrupt
    /// rises.
    #[inline]
    pub(super) fn cycles_before_timer(&self) -> u64 {
        (self.timer_at - self.cycles).saturating_sub(1)
    }

    /// `steps` instructions of one cycle each, as [`Self::tick`] would take them one at a time.
    pub(super) fn pass(&mut self, steps: u64) {
        self.instructions += steps;
        self.stall(steps);
    }

    /// Random counts down within 6 bits from 31, once per instruction, and reloads 31 on reaching
    /// Wired, so a Wired of 32 or more makes it run through 0..=63. A Wired write puts it back at
    /// 31 two instructions later (an MFC0 three instructions after the MTC0 reads 30).
    pub(super) fn random(&self) -> u32 {
        let period = i64::from((31u32.wrapping_sub(self.wired) & 63) + 1);
        let since = self.instructions.wrapping_sub(self.random_from) as i64;
        31u32.wrapping_sub(since.rem_euclid(period) as u32) & 63
    }

    /// Finds the cycle that next brings Count to Compare, after either has been written.
    fn arm_timer(&mut self) {
        // In full-rate cycles: Count passes through Compare on the cycle it first holds it.
        let now = 2 * u64::from(self.count()) + ((self.cycles + self.count_phase) & 1);
        let away = match (2 * u64::from(self.compare)).wrapping_sub(now) & ((2 << 32) - 1) {
            0 => 2 << 32,
            n => n,
        };
        self.timer_at = self.cycles + away + TIMER_LAG;
    }

    /// DMFC0: a register's value, 32-bit ones zero-extended (MFC0 sign-extends the low word).
    pub fn read(&self, reg: usize) -> u64 {
        match reg {
            INDEX => self.index as u64,
            RANDOM => self.random() as u64,
            ENTRY_LO0 => self.entry_lo0,
            ENTRY_LO1 => self.entry_lo1,
            CONTEXT => self.context,
            PAGE_MASK => self.page_mask as u64,
            WIRED => self.wired as u64,
            BAD_VADDR => self.bad_vaddr,
            COUNT => self.count() as u64,
            ENTRY_HI => self.entry_hi,
            COMPARE => self.compare as u64,
            STATUS => self.status as u64,
            CAUSE => self.cause as u64,
            EPC => self.epc,
            PRID => 0x0B22,
            CONFIG => self.config as u64,
            LL_ADDR => self.ll_addr as u64,
            WATCH_LO => self.watch_lo as u64,
            WATCH_HI => self.watch_hi as u64,
            XCONTEXT => self.xcontext,
            PERR => self.perr as u64,
            CACHE_ERR => 0,
            TAG_LO => self.tag_lo as u64,
            TAG_HI => 0,
            ERROR_EPC => self.error_epc,
            _ => self.latch,
        }
    }

    /// MTC0/DMTC0. `value` is the full 64-bit register; 32-bit registers take its low word.
    pub fn write(&mut self, reg: usize, value: u64) {
        self.latch = value;
        let low = value as u32;
        match reg {
            INDEX => self.index = low & 0x8000_003F,
            RANDOM => {}
            ENTRY_LO0 => self.entry_lo0 = value & 0x3FFF_FFFF,
            ENTRY_LO1 => self.entry_lo1 = value & 0x3FFF_FFFF,
            CONTEXT => self.context = (self.context & 0x007F_FFF0) | (value & !0x007F_FFFF),
            PAGE_MASK => {
                // Only the upper bit of each pair of mask bits counts, and sets both.
                self.page_mask = low & 0x01FF_E000;
            }
            WIRED => {
                self.wired = low & 0x3F;
                self.random_from = self.instructions + 2;
            }
            COUNT => {
                // Count holds exactly `low` one cycle from now, with no half cycle left over.
                let at = self.cycles + 1;
                self.count_phase = at & 1;
                self.count_base = low.wrapping_sub(((at + self.count_phase) >> 1) as u32);
                self.arm_timer();
            }
            ENTRY_HI => self.entry_hi = value & 0xC000_00FF_FFFF_E0FF,
            COMPARE => {
                self.compare = low;
                self.cause &= !CAUSE_TIMER;
                self.arm_timer();
            }
            STATUS => self.status = low & 0xFFF7_FFFF,
            CAUSE => self.cause = (self.cause & !0x300) | (low & 0x300),
            EPC => self.epc = value,
            CONFIG => self.config = (self.config & !0x0F00_800F) | (low & 0x0F00_800F),
            LL_ADDR => self.ll_addr = low,
            WATCH_LO => self.watch_lo = low & 0xFFFF_FFFB,
            WATCH_HI => self.watch_hi = low & 0xF,
            XCONTEXT => {
                self.xcontext =
                    (self.xcontext & 0x0000_0001_FFFF_FFFF) | (value & !0x0000_0001_FFFF_FFFF)
            }
            PERR => self.perr = low & 0xFF,
            TAG_LO => self.tag_lo = low,
            ERROR_EPC => self.error_epc = value,
            _ => {}
        }
    }

    /// TagLo, where the CACHE instruction's load and store tag operations meet the cache.
    pub fn tag_lo(&self) -> u32 {
        self.tag_lo
    }

    pub fn set_tag_lo(&mut self, value: u32) {
        self.tag_lo = value;
    }

    /// Records the physical address of an LL/LLD.
    pub fn set_ll_addr(&mut self, paddr: u32) {
        self.ll_addr = paddr >> 4;
    }

    /// Exception entry for everything but the TLB's side effects. `epc` is the address of the
    /// faulting instruction, `delay_slot` whether it sits in a branch's delay slot. Returns the
    /// vector to continue at. `refill_offset` is Some(0 or 0x80) only for a TLB refill.
    pub fn enter_exception(
        &mut self,
        exc_code: u32,
        coprocessor: Option<u8>,
        epc: u64,
        delay_slot: bool,
        refill_offset: Option<u64>,
    ) -> u64 {
        let was_exl = self.status & STATUS_EXL != 0;
        if !was_exl {
            if delay_slot {
                self.epc = epc.wrapping_sub(4);
                self.cause |= CAUSE_BD;
            } else {
                self.epc = epc;
                self.cause &= !CAUSE_BD;
            }
        }
        self.cause = (self.cause & !(0x7C | 0x3000_0000)) | (exc_code << 2);
        if let Some(n) = coprocessor {
            self.cause |= (n as u32) << 28;
        }
        self.status |= STATUS_EXL;
        let base = if self.status & STATUS_BEV != 0 {
            0xFFFF_FFFF_BFC0_0200u64
        } else {
            0xFFFF_FFFF_8000_0000u64
        };
        let offset = match refill_offset {
            Some(o) if !was_exl => o,
            _ => 0x180,
        };
        base + offset
    }

    /// The BadVAddr, Context, XContext and EntryHi side effects of an address that missed, was
    /// invalid or was write-protected in the TLB.
    pub(super) fn note_tlb_fault(&mut self, vaddr: u64) {
        self.bad_vaddr = vaddr;
        self.context = (self.context & !0x007F_FFF0) | (((vaddr >> 13) & 0x7FFFF) << 4);
        self.xcontext = (self.xcontext & 0xFFFF_FFFE_0000_0000)
            | (((vaddr >> 62) & 3) << 31)
            | (((vaddr >> 13) & 0x7FF_FFFF) << 4);
        self.entry_hi = (self.entry_hi & 0xFF) | (vaddr & 0xC000_00FF_FFFF_E000);
    }
}
