//! The RSP (Reality Signal Processor): a MIPS-subset scalar core with a vector unit (COP2), 4 KiB
//! of DMEM and 4 KiB of IMEM, its DMA engine and its status and semaphore registers.
//!
//! Specification: n64brew `Reality Signal Processor` (`/CPU Core`, `/Interface`). The RSP runs
//! whatever microcode the game loads into IMEM: nothing here knows any microcode.
//!
//! The memories are not owned here: the CPU's bus window and the RSP share `SystemBus::sp_mem`
//! (DMEM at 0, IMEM at 0x1000), so every call that touches them receives [`Env`].

mod decode;
pub mod dma;
#[cfg(test)]
pub(crate) mod fuzz;
#[cfg(test)]
mod pinned_tests;
#[cfg(test)]
mod reference;
pub mod replay;
mod simd;
#[cfg(test)]
mod stretch_tests;
pub mod tape;
mod vector;
mod vmem;

use crate::n64::rdp::Rdp;
use crate::n64::rdram::Rdram;
use decode::{Code, Decoded, Op};
use dma::{Dma, Transfer};
use vector::Vu;

/// The memories and DP registers the RSP reaches.
pub struct Env<'a> {
    /// DMEM then IMEM.
    pub sp: &'a mut [u8],
    pub rdram: &'a mut Rdram,
    /// The RDP, whose command registers are RSP COP0 registers 8..15.
    pub dp: &'a mut Rdp,
    /// Set when a write to them ran a Sync Full: the bus raises the DP interrupt.
    pub dp_synced: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Rsp {
    pub gpr: [u32; 32],
    pc: u32,
    next_pc: u32,
    halted: bool,
    broke: bool,
    intbreak: bool,
    sstep: bool,
    sig: u8,
    interrupt: bool,
    semaphore: bool,
    dma: Dma,
    pub vu: Vu,
    /// IMEM, pre-decoded: not part of a save state, which holds IMEM itself.
    #[serde(skip)]
    code: Code,
    /// RSP clock fraction left over: the RSP runs 2 cycles per 3 CPU cycles.
    budget: u64,
    /// Recording tasks, or replaying one ([`tape`]); never part of a save state.
    #[serde(skip)]
    probe: Option<Box<tape::Probe>>,
    /// Recording tasks: each step is counted. Kept apart from `probe` so a replay's steps pay
    /// nothing the game's do not.
    #[serde(skip)]
    recording: bool,
}

impl Default for Rsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Rsp {
    pub fn new() -> Self {
        Self {
            gpr: [0; 32],
            pc: 0,
            next_pc: 4,
            halted: true,
            broke: false,
            intbreak: false,
            sstep: false,
            sig: 0,
            interrupt: false,
            semaphore: false,
            dma: Dma::default(),
            vu: Vu::new(),
            code: Code::default(),
            budget: 0,
            probe: None,
            recording: false,
        }
    }

    pub fn pc(&self) -> u32 {
        self.pc
    }

    pub fn set_pc(&mut self, v: u32) {
        self.pc = v & 0xFFC;
        self.next_pc = (self.pc + 4) & 0xFFF;
    }

    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// The level of the RSP's interrupt to MI (SP_STATUS INTR).
    pub fn interrupt(&self) -> bool {
        self.interrupt
    }

    /// Reads an RSP register (0..7, the CPU's 0x04040000 window; the same numbers are COP0
    /// registers 0..7 of the RSP). Reading the semaphore sets it.
    pub fn read_reg(&mut self, reg: u32) -> u32 {
        match reg & 7 {
            0 => self.dma.spaddr(),
            1 => self.dma.ramaddr(),
            2 | 3 => self.dma.len_reg(),
            4 => self.status(),
            5 => self.dma.is_full() as u32,
            6 => self.dma.is_busy() as u32,
            _ => std::mem::replace(&mut self.semaphore, true) as u32,
        }
    }

    pub fn status(&self) -> u32 {
        self.halted as u32
            | (self.broke as u32) << 1
            | (self.dma.is_busy() as u32) << 2
            | (self.dma.is_full() as u32) << 3
            | (self.sstep as u32) << 5
            | (self.intbreak as u32) << 6
            | (self.sig as u32) << 7
    }

    /// A CPU write to an RSP register.
    pub fn write_reg(&mut self, reg: u32, v: u32, env: &mut Env) {
        let halted = self.halted;
        self.write_own_reg(reg, v, env);
        if self.probe.is_some() && halted != self.halted {
            self.probe_halt_changed(env.sp);
        }
    }

    /// A write to an RSP register, by the CPU or by the RSP's own MTC0.
    fn write_own_reg(&mut self, reg: u32, v: u32, env: &mut Env) {
        let started = match reg & 7 {
            0 => {
                self.dma.pending_spaddr = v & 0x1FF8;
                None
            }
            1 => {
                self.dma.pending_ramaddr = v & 0x00FF_FFF8;
                None
            }
            2 => self.dma.program(v, true, env.sp, env.rdram),
            3 => self.dma.program(v, false, env.sp, env.rdram),
            4 => {
                self.write_status(v);
                None
            }
            // Any write releases the semaphore, whatever the value (nemu64-test).
            7 => {
                self.semaphore = false;
                None
            }
            _ => None,
        };
        if let Some(t) = started {
            self.copied(&t, env.sp);
        }
    }

    /// What follows a DMA transfer that has moved its data.
    fn copied(&mut self, t: &Transfer, sp: &[u8]) {
        if t.to_sp {
            self.imem_written(t.spaddr, t.total_bytes() as usize);
        }
        if self.probe.is_some() {
            self.probe_copied(t, sp);
        }
    }

    /// `len` bytes of SP memory from `spaddr` (bit 12 selects IMEM) have been written: what was
    /// decoded from IMEM there is no longer what it holds. Whoever writes IMEM calls this.
    pub fn imem_written(&mut self, spaddr: u32, len: usize) {
        if spaddr & 0x1000 != 0 {
            self.code.invalidate(spaddr & 0xFFF, len);
        }
    }

    /// What the RSP's MFC0 of COP0 register `reg` reads: the SP registers, then the DP ones.
    fn mfc0(&mut self, reg: u32, env: &mut Env) -> u32 {
        if reg < 8 {
            self.read_reg(reg)
        } else {
            env.dp.read(0x0410_0000 + (reg & 7) * 4)
        }
    }

    fn write_status(&mut self, v: u32) {
        let pair = |clr: u32, set: u32| match (v & clr != 0, v & set != 0) {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        };
        if let Some(h) = pair(1 << 0, 1 << 1) {
            self.halted = h;
        }
        if v & (1 << 2) != 0 {
            self.broke = false;
        }
        match (v & (1 << 3) != 0, v & (1 << 4) != 0) {
            (true, false) => self.interrupt = false,
            (false, true) => self.interrupt = true,
            _ => {}
        }
        if let Some(s) = pair(1 << 5, 1 << 6) {
            self.sstep = s;
        }
        if let Some(s) = pair(1 << 7, 1 << 8) {
            self.intbreak = s;
        }
        for n in 0..8 {
            if let Some(s) = pair(1 << (9 + 2 * n), 1 << (10 + 2 * n)) {
                self.sig = (self.sig & !(1 << n)) | ((s as u8) << n);
            }
        }
    }

    /// Whether [`Self::tick`] would do anything: running, a DMA in flight, or a time budget to
    /// drop after halting.
    #[inline]
    pub fn needs_tick(&self) -> bool {
        !self.halted || self.budget != 0 || self.dma.is_busy()
    }

    /// Takes `cpu_cycles` into the budget when they are all [`Self::tick`] would do with them:
    /// the RSP is running but is not yet due an instruction, no DMA is in flight, and its
    /// interrupt is down (so MI has nothing to follow). False leaves the cycles to `tick`.
    #[inline]
    pub fn bank(&mut self, cpu_cycles: u64) -> bool {
        let budget = self.budget + cpu_cycles * 2;
        let waits = budget < 3 && !self.halted && !self.interrupt && !self.dma.is_busy();
        if waits {
            self.budget = budget;
        }
        waits
    }

    /// Runs the RSP for `cpu_cycles` of the VR4300's clock, and the DMA engine alongside.
    pub fn tick(&mut self, cpu_cycles: u64, env: &mut Env) {
        if let Some(t) = self.dma.tick(cpu_cycles, env.sp, env.rdram) {
            self.copied(&t, env.sp);
        }
        if self.halted {
            self.budget = 0;
            return;
        }
        self.budget += cpu_cycles * 2;
        // The owner left the RCP's time at the end of these cycles in the RDP: an instruction
        // runs `budget` thirds of an RDP cycle before it, and one RDP cycle apart from the last.
        let end = env.dp.clock3;
        while self.budget >= 3 && !self.halted {
            env.dp.clock3 = end.wrapping_sub(self.budget);
            self.budget -= 3;
            self.step(env);
        }
        env.dp.clock3 = end;
    }

    /// Up to `cpu_cycles` cycles in one call, leaving exactly what that many one-cycle
    /// [`Self::tick`]s would (cycles [`Self::bank`] takes included): how many ran. It stops after
    /// the cycle in which the RSP does something the rest of the console sees: it halts, moves its
    /// interrupt, runs a Sync Full (`env.dp_synced`) or starts a DMA. A DMA already running is
    /// left short of its end, which only `tick` reaches. So 0 means: tick one cycle.
    ///
    /// `time` is the RCP's time as the stretch starts, in thirds of an RDP cycle.
    ///
    /// One call for many instructions is what a CPU that only waits lets the bus do (nr-99pa.19).
    pub fn run_stretch(&mut self, cpu_cycles: u64, time: u64, env: &mut Env) -> u64 {
        if self.halted {
            return 0;
        }
        let dma_left = self.dma.cycles_left();
        let in_flight = dma_left > 0;
        let most = if in_flight {
            cpu_cycles.min(dma_left - 1)
        } else {
            cpu_cycles
        };
        let interrupt = self.interrupt;
        // The last cycle a tick would have run the RSP in, rather than banked.
        let (mut ran, mut last) = (0, 0);
        while ran < most {
            ran += 1;
            self.budget += 2;
            if self.budget < 3 {
                continue;
            }
            last = ran;
            // As in `tick`, each instruction runs `budget` thirds before the cycle's end.
            let end = time + 2 * ran;
            while self.budget >= 3 && !self.halted {
                env.dp.clock3 = end.wrapping_sub(self.budget);
                self.budget -= 3;
                self.step(env);
            }
            if self.halted
                || self.interrupt != interrupt
                || env.dp_synced
                || (!in_flight && self.dma.is_busy())
            {
                break;
            }
        }
        // With the interrupt up or a DMA in flight, nothing is banked.
        if interrupt || in_flight {
            last = ran;
            if in_flight {
                self.dma.pass(ran);
            }
        }
        if last > 0 {
            env.dp.clock3 = time + 2 * last;
        }
        ran
    }

    /// How many CPU cycles the RSP may be left behind the CPU: while it owes fewer, all it would
    /// have done in them is its own, to its registers and SP memory, so nothing tells them from
    /// cycles run at once ([`Self::run_lagged`]), as long as they are run before anything looks
    /// at the RSP or SP memory. 0 where every step has to be ticked: halted, its interrupt up, a
    /// DMA running, or single-stepping.
    pub fn quiet_cycles(&mut self, sp: &[u8]) -> u64 {
        if self.halted || self.interrupt || self.sstep || self.dma.is_busy() {
            return 0;
        }
        // The first instruction that may reach outside runs when the budget, two thirds a CPU
        // cycle, pays for the quiet ones before it and for itself.
        let instructions = u64::from(self.code.quiet(self.pc, self.next_pc, sp)) + 1;
        (3 * instructions).saturating_sub(self.budget).div_ceil(2)
    }

    /// The `cycles` (fewer than [`Self::quiet_cycles`] told) of the CPU steps the RSP was left
    /// behind by, ending at `end`, the RCP's time in thirds of an RDP cycle; `last_single` says
    /// that the last of those steps was one cycle. Leaves what [`Self::bank`] and [`Self::tick`]
    /// would have, step by step, the RDP's clock included.
    pub fn run_lagged(&mut self, cycles: u64, last_single: bool, end: u64, env: &mut Env) {
        // Not an instruction among them: every one of those steps only banked.
        if self.budget + cycles * 2 < 3 {
            self.budget += cycles * 2;
            return;
        }
        env.dp.clock3 = end;
        self.tick(cycles, env);
        // A last step of one cycle only banked when it left two thirds: the one before it was
        // then the last to run the RSP, and set the clock.
        if last_single && self.budget == 2 {
            env.dp.clock3 = end - 2;
        }
    }

    fn dmem_read(sp: &[u8], addr: u32, n: u32) -> u32 {
        let mut v = 0;
        for i in 0..n {
            v = v << 8 | sp[((addr + i) & 0xFFF) as usize] as u32;
        }
        v
    }

    fn dmem_write(sp: &mut [u8], addr: u32, n: u32, v: u32) {
        for i in 0..n {
            sp[((addr + i) & 0xFFF) as usize] = (v >> (8 * (n - 1 - i))) as u8;
        }
    }

    /// One instruction. Inlined into its callers' loops: about 4% on 64Beats' boot in Chrome (nr-s5kz).
    #[inline(always)]
    pub fn step(&mut self, env: &mut Env) {
        let at = self.pc;
        let d = self.code.get(at);
        debug_assert!(
            d.op == Op::Stale || d == Decoded::new(Self::imem_word(env.sp, at), at),
            "IMEM was written without Rsp::imem_written, at {at:#05x}"
        );
        self.pc = self.next_pc;
        self.next_pc = (self.next_pc + 4) & 0xFFF;
        self.execute(d, at, env);
        self.gpr[0] = 0;
        if self.sstep {
            self.halted = true;
        }
        if self.recording {
            self.probe_stepped(env.sp);
        }
    }

    fn imem_word(sp: &[u8], pc: u32) -> u32 {
        let a = 0x1000 + (pc & 0xFFC) as usize;
        u32::from_be_bytes(sp[a..a + 4].try_into().unwrap())
    }

    /// Decodes the stale entry at `at` from IMEM and runs it. Kept out of line, and reached
    /// through `execute`'s own jump table: a test for it before the table made `step` slower
    /// (nr-99pa.15).
    #[cold]
    #[inline(never)]
    fn execute_stale(&mut self, at: u32, env: &mut Env) {
        let d = Decoded::new(Self::imem_word(env.sp, at), at);
        self.code.set(at, d);
        self.execute(d, at, env);
    }

    #[inline(always)]
    fn execute(&mut self, d: Decoded, at: u32, env: &mut Env) {
        // The masks drop the bounds checks.
        let rs = (d.rs & 31) as usize;
        let rt = (d.rt & 31) as usize;
        let rd = (d.rd & 31) as usize;
        let imm = d.imm;
        let (a, b) = (self.gpr[rs], self.gpr[rt]);
        let link = (at + 8) & 0xFFF;
        match d.op {
            Op::Stale => self.execute_stale(at, env),
            Op::Nop => {}
            Op::Sll => self.gpr[rd] = b << imm,
            Op::Srl => self.gpr[rd] = b >> imm,
            Op::Sra => self.gpr[rd] = ((b as i32) >> imm) as u32,
            Op::Sllv => self.gpr[rd] = b << (a & 31),
            Op::Srlv => self.gpr[rd] = b >> (a & 31),
            Op::Srav => self.gpr[rd] = ((b as i32) >> (a & 31)) as u32,
            Op::Jr => self.next_pc = a & 0xFFC,
            Op::Jalr => {
                self.next_pc = a & 0xFFC;
                self.gpr[rd] = link;
            }
            Op::Break => {
                self.halted = true;
                self.broke = true;
                if self.intbreak {
                    self.interrupt = true;
                }
            }
            Op::Add => self.gpr[rd] = a.wrapping_add(b),
            Op::Sub => self.gpr[rd] = a.wrapping_sub(b),
            Op::And => self.gpr[rd] = a & b,
            Op::Or => self.gpr[rd] = a | b,
            Op::Xor => self.gpr[rd] = a ^ b,
            Op::Nor => self.gpr[rd] = !(a | b),
            Op::Slt => self.gpr[rd] = ((a as i32) < (b as i32)) as u32,
            Op::Sltu => self.gpr[rd] = (a < b) as u32,
            Op::Bltz => {
                if (a as i32) < 0 {
                    self.next_pc = imm;
                }
            }
            Op::Bgez => {
                if (a as i32) >= 0 {
                    self.next_pc = imm;
                }
            }
            // The linking forms link whether or not they branch.
            Op::Bltzal => {
                self.gpr[31] = link;
                if (a as i32) < 0 {
                    self.next_pc = imm;
                }
            }
            Op::Bgezal => {
                self.gpr[31] = link;
                if (a as i32) >= 0 {
                    self.next_pc = imm;
                }
            }
            Op::J => self.next_pc = imm,
            Op::Jal => {
                self.gpr[31] = link;
                self.next_pc = imm;
            }
            Op::Beq => {
                if a == b {
                    self.next_pc = imm;
                }
            }
            Op::Bne => {
                if a != b {
                    self.next_pc = imm;
                }
            }
            Op::Blez => {
                if (a as i32) <= 0 {
                    self.next_pc = imm;
                }
            }
            Op::Bgtz => {
                if (a as i32) > 0 {
                    self.next_pc = imm;
                }
            }
            Op::Addi => self.gpr[rt] = a.wrapping_add(imm),
            Op::Slti => self.gpr[rt] = ((a as i32) < (imm as i32)) as u32,
            Op::Sltiu => self.gpr[rt] = (a < imm) as u32,
            Op::Andi => self.gpr[rt] = a & imm,
            Op::Ori => self.gpr[rt] = a | imm,
            Op::Xori => self.gpr[rt] = a ^ imm,
            Op::Lui => self.gpr[rt] = imm,
            Op::Mfc0 => {
                let reg = rd as u32;
                self.gpr[rt] = if self.probe.is_some() {
                    self.probe_mfc0(reg, env)
                } else {
                    self.mfc0(reg, env)
                };
            }
            Op::Mtc0 => {
                let reg = rd as u32;
                if self.probe.is_some() && self.probe_mtc0(reg, b) {
                    // Replaying: compared with the recording, and nothing else is made.
                } else if reg < 8 {
                    self.write_own_reg(reg, b, env);
                } else if reg < 16 {
                    let addr = 0x0410_0000 + (reg & 7) * 4;
                    env.dp_synced |= env.dp.write(addr, b, env.rdram, env.sp);
                }
            }
            Op::Vector => self.vu.execute(imm),
            Op::Mfc2 => {
                let e = d.element();
                let hi = self.vu.byte(rd, e);
                let lo = self.vu.byte(rd, (e + 1) & 15);
                self.gpr[rt] = i16::from_be_bytes([hi, lo]) as i32 as u32;
            }
            Op::Cfc2 => self.gpr[rt] = self.vu.control(rd) as i16 as i32 as u32,
            Op::Mtc2 => {
                let e = d.element();
                self.vu.set_byte(rd, e, (b >> 8) as u8);
                if e < 15 {
                    self.vu.set_byte(rd, e + 1, b as u8);
                }
            }
            Op::Ctc2 => self.vu.set_control(rd, b as u16),
            Op::Lb => {
                self.gpr[rt] = Self::dmem_read(env.sp, a.wrapping_add(imm), 1) as i8 as i32 as u32
            }
            Op::Lh => {
                self.gpr[rt] = Self::dmem_read(env.sp, a.wrapping_add(imm), 2) as i16 as i32 as u32
            }
            Op::Lw => self.gpr[rt] = Self::dmem_read(env.sp, a.wrapping_add(imm), 4),
            Op::Lbu => self.gpr[rt] = Self::dmem_read(env.sp, a.wrapping_add(imm), 1),
            Op::Lhu => self.gpr[rt] = Self::dmem_read(env.sp, a.wrapping_add(imm), 2),
            Op::Sb => Self::dmem_write(env.sp, a.wrapping_add(imm), 1, b),
            Op::Sh => Self::dmem_write(env.sp, a.wrapping_add(imm), 2, b),
            Op::Sw => Self::dmem_write(env.sp, a.wrapping_add(imm), 4, b),
            // `rd` is the load's or store's kind and `rt` the vector register.
            Op::Lwc2 => {
                let (op, e, off) = (rd as u32, d.element(), d.offset());
                vmem::load(&mut self.vu, env.sp, op, rt, e, off, a);
            }
            Op::Swc2 => {
                let (op, e, off) = (rd as u32, d.element(), d.offset());
                vmem::store(&self.vu, env.sp, op, rt, e, off, a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        rsp: Rsp,
        sp: Vec<u8>,
        rdram: Rdram,
        dp: Rdp,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                rsp: Rsp::new(),
                sp: vec![0; 0x2000],
                rdram: Rdram::new(0x1000),
                dp: Rdp::new(),
            }
        }

        fn load(&mut self, program: &[u32]) {
            for (i, w) in program.iter().enumerate() {
                self.sp[0x1000 + 4 * i..0x1004 + 4 * i].copy_from_slice(&w.to_be_bytes());
            }
        }

        fn write(&mut self, reg: u32, v: u32) {
            let mut env = Env {
                sp: &mut self.sp,
                rdram: &mut self.rdram,
                dp: &mut self.dp,
                dp_synced: false,
            };
            self.rsp.write_reg(reg, v, &mut env);
        }

        /// Releases the halt and runs for plenty of cycles.
        fn run(&mut self) {
            self.write(4, 1);
            let mut env = Env {
                sp: &mut self.sp,
                rdram: &mut self.rdram,
                dp: &mut self.dp,
                dp_synced: false,
            };
            self.rsp.tick(1000, &mut env);
        }
    }

    const BREAK: u32 = 0x0000_000D;
    const NOP: u32 = 0;
    fn addiu(rt: u32, rs: u32, imm: u16) -> u32 {
        0x2400_0000 | rs << 21 | rt << 16 | imm as u32
    }
    fn vop(op: u32, e: u32, vt: u32, vs: u32, vd: u32) -> u32 {
        0x4A00_0000 | e << 21 | vt << 16 | vs << 11 | vd << 6 | op
    }
    fn mtc2(rt: u32, vs: u32, byte: u32) -> u32 {
        0x4880_0000 | rt << 16 | vs << 11 | byte << 7
    }

    /// Runs `addiu r1,r0,1 ; break` once, then again after `change` has put another first
    /// instruction there: what r1 then holds says which of the two ran.
    fn runs_again_after(change: impl FnOnce(&mut Rig)) -> u32 {
        let mut r = Rig::new();
        r.load(&[addiu(1, 0, 1), BREAK]);
        r.run();
        assert_eq!(r.rsp.gpr[1], 1);
        change(&mut r);
        r.rsp.set_pc(0);
        r.run();
        r.rsp.gpr[1]
    }

    /// `addiu r1,r0,2 ; break` at RDRAM `at`, for a DMA of 8 bytes.
    fn second_program(rig: &mut Rig, at: usize) {
        rig.rdram.write32(at, addiu(1, 0, 2));
        rig.rdram.write32(at + 4, BREAK);
    }

    #[test]
    fn code_a_dma_writes_over_code_that_has_run_is_what_runs_next() {
        let ran = runs_again_after(|r| {
            second_program(r, 0x100);
            r.write(0, 0x1000); // IMEM
            r.write(1, 0x100);
            r.write(2, 7); // RDLEN: 8 bytes
        });
        assert_eq!(ran, 2);
    }

    #[test]
    fn code_a_queued_dma_writes_over_code_that_has_run_is_what_runs_next() {
        let ran = runs_again_after(|r| {
            second_program(r, 0x100);
            r.write(0, 0); // DMEM, to keep the engine busy
            r.write(1, 0x200);
            r.write(2, 7);
            r.write(0, 0x1000);
            r.write(1, 0x100);
            r.write(2, 7);
            assert!(r.rsp.dma.is_full(), "the second transfer waits");
        });
        assert_eq!(ran, 2);
    }

    #[test]
    fn code_a_dma_wraps_round_the_end_of_imem_over_is_what_runs_next() {
        let ran = runs_again_after(|r| {
            // 16 bytes from IMEM 0xFF8: the second 8 land on address 0.
            second_program(r, 0x108);
            r.write(0, 0x1FF8);
            r.write(1, 0x100);
            r.write(2, 15);
        });
        assert_eq!(ran, 2);
    }

    #[test]
    fn a_state_loaded_over_code_that_has_run_runs_its_own_imem() {
        let ran = runs_again_after(|r| {
            let state = serde_json::to_string(&r.rsp).unwrap();
            r.rsp = serde_json::from_str(&state).unwrap();
            r.sp[0x1000..0x1004].copy_from_slice(&addiu(1, 0, 2).to_be_bytes());
        });
        assert_eq!(ran, 2);
    }

    #[test]
    fn banked_cycles_run_the_same_instructions_as_ticked_ones() {
        let program = [addiu(1, 1, 1), 0x0800_0000, NOP];
        let (mut ticked, mut banked) = (Rig::new(), Rig::new());
        for rig in [&mut ticked, &mut banked] {
            rig.load(&program);
            rig.write(4, 1);
        }
        let mut skipped = 0;
        for cycle in 0..100 {
            for (rig, may_bank) in [(&mut ticked, false), (&mut banked, true)] {
                if may_bank && rig.rsp.bank(1) {
                    skipped += 1;
                    continue;
                }
                let mut env = Env {
                    sp: &mut rig.sp,
                    rdram: &mut rig.rdram,
                    dp: &mut rig.dp,
                    dp_synced: false,
                };
                rig.rsp.tick(1, &mut env);
            }
            assert_eq!(banked.rsp.pc(), ticked.rsp.pc(), "cycle {cycle}");
            assert_eq!(banked.rsp.gpr, ticked.rsp.gpr, "cycle {cycle}");
        }
        assert!(skipped > 0);
    }

    #[test]
    fn a_halted_interrupting_or_transferring_rsp_banks_nothing() {
        let mut r = Rsp::new();
        assert!(!r.bank(1), "halted");
        r.write_status(1);
        r.write_status(1 << 4);
        assert!(!r.bank(1), "its interrupt is up");

        let mut rig = Rig::new();
        rig.write(4, 1);
        assert!(rig.rsp.bank(1), "running with nothing else to do");
        rig.write(2, 7);
        assert!(!rig.rsp.bank(0), "a DMA is in flight");
    }

    #[test]
    fn the_rsp_starts_halted_with_nothing_set() {
        let mut r = Rsp::new();
        assert_eq!(r.read_reg(4), 1);
    }

    #[test]
    fn writing_both_the_set_and_the_clear_bit_of_a_flag_changes_nothing() {
        let mut r = Rig::new();
        r.write(4, 0b11); // CLR_HALT | SET_HALT
        assert_eq!(r.rsp.status() & 1, 1);
        r.write(4, 1 << 10); // SET_SIG0
        assert_eq!(r.rsp.status() >> 7 & 1, 1);
        r.write(4, 3 << 9); // both: unchanged
        assert_eq!(r.rsp.status() >> 7 & 1, 1);
        r.write(4, 1 << 9); // CLR_SIG0
        assert_eq!(r.rsp.status() >> 7 & 1, 0);
    }

    #[test]
    fn the_semaphore_is_taken_by_a_read_and_released_by_any_write() {
        let mut r = Rsp::new();
        assert_eq!(r.read_reg(7), 0);
        assert_eq!(r.read_reg(7), 1);
        let mut rig = Rig::new();
        rig.rsp.read_reg(7);
        rig.write(7, 0xFFFF_FFFF);
        assert_eq!(rig.rsp.read_reg(7), 0);
    }

    #[test]
    fn break_halts_sets_broke_and_interrupts_only_with_intbreak() {
        let mut r = Rig::new();
        r.load(&[NOP, BREAK]);
        r.run();
        assert_eq!(r.rsp.status() & 3, 3, "halted and broke");
        assert_eq!(r.rsp.pc(), 8);
        assert!(!r.rsp.interrupt());
        r.write(4, 1 << 2 | 1 << 8); // CLR_BROKE | SET_INTBREAK
        r.rsp.set_pc(0);
        r.run();
        assert!(r.rsp.interrupt());
        r.write(4, 1 << 3); // CLR_INTR
        assert!(!r.rsp.interrupt());
    }

    #[test]
    fn the_instruction_after_a_taken_branch_still_runs() {
        let mut r = Rig::new();
        // beq r0,r0,+2 ; addiu r1,r0,5 (delay slot) ; addiu r2,r0,9 (skipped) ; target: break
        r.load(&[0x1000_0002, addiu(1, 0, 5), addiu(2, 0, 9), BREAK]);
        r.run();
        assert_eq!((r.rsp.gpr[1], r.rsp.gpr[2]), (5, 0));
    }

    #[test]
    fn loads_and_stores_wrap_inside_dmem_and_need_no_alignment() {
        let mut r = Rig::new();
        r.sp[0xFFF] = 0xAA;
        r.sp[0] = 0xBB;
        r.sp[1] = 0xCC;
        r.sp[2] = 0xDD;
        // addiu r1,r0,0xFFF ; lw r2,0(r1) ; break
        r.load(&[addiu(1, 0, 0xFFF), 0x8C22_0000, BREAK]);
        r.run();
        assert_eq!(r.rsp.gpr[2], 0xAABB_CCDD);
    }

    #[test]
    fn the_program_counter_wraps_at_the_end_of_imem() {
        let mut r = Rig::new();
        r.sp[0x1FFC..0x2000].copy_from_slice(&addiu(1, 0, 7).to_be_bytes());
        r.load(&[BREAK]);
        r.rsp.set_pc(0xFFC);
        r.run();
        assert_eq!(r.rsp.gpr[1], 7);
        assert_eq!(r.rsp.pc(), 4);
    }

    #[test]
    fn mtc0_to_the_status_register_halts_the_rsp_itself() {
        let mut r = Rig::new();
        // addiu r1,r0,2 (SET_HALT) ; mtc0 r1,c4 ; addiu r2,r0,1 (must not run)
        r.load(&[addiu(1, 0, 2), 0x4081_2000, addiu(2, 0, 1)]);
        r.run();
        assert_eq!(r.rsp.gpr[2], 0);
        assert!(r.rsp.is_halted());
    }

    #[test]
    fn vmulf_rounds_and_clamps_the_product() {
        let mut r = Rig::new();
        // v1 lane 0 = 0x4000, v2 lane 0 = 0x4000; vmulf v3,v1,v2 ; break
        r.load(&[
            addiu(1, 0, 0x4000),
            mtc2(1, 1, 0),
            mtc2(1, 2, 0),
            addiu(2, 0, 0x8000),
            mtc2(2, 1, 2),
            mtc2(2, 2, 2),
            vop(0x00, 0, 2, 1, 3),
            BREAK,
        ]);
        r.run();
        assert_eq!(r.rsp.vu.lane(3, 0), 0x2000, "0.5 * 0.5 = 0.25");
        assert_eq!(r.rsp.vu.lane(3, 1), 0x7FFF, "-1 * -1 clamps");
    }

    #[test]
    fn vadd_saturates_and_leaves_the_wrapped_sum_in_the_accumulator() {
        let mut r = Rig::new();
        r.load(&[
            addiu(1, 0, 0x7FFF),
            mtc2(1, 1, 0),
            addiu(2, 0, 2),
            mtc2(2, 2, 0),
            vop(0x10, 0, 2, 1, 3),
            BREAK,
        ]);
        r.run();
        assert_eq!(r.rsp.vu.lane(3, 0), 0x7FFF);
        assert_eq!(r.rsp.vu.acc(0) & 0xFFFF, 0x8001);
    }

    #[test]
    fn vrcp_of_one_is_just_below_two_to_the_31st() {
        let mut r = Rig::new();
        // vrcp v3[0] = rcp(v1 lane 0); vrcph v4[0] reads the high half
        r.load(&[
            addiu(1, 0, 1),
            mtc2(1, 1, 0),
            vop(0x30, 8, 1, 0, 3),
            vop(0x32, 8, 1, 0, 4),
            BREAK,
        ]);
        r.run();
        assert_eq!(r.rsp.vu.lane(3, 0), 0xC000);
        assert_eq!(r.rsp.vu.lane(4, 0), 0x7FFF);
    }
}
