//! Instruction decode and execution.

use super::cache::{CachedData, DCache};
use super::{Exception, Vr4300, cp0};
use crate::n64::bus::Bus;

fn sext32(value: u32) -> u64 {
    value as i32 as i64 as u64
}

fn rs_of(i: u32) -> usize {
    ((i >> 21) & 31) as usize
}

fn rt_of(i: u32) -> usize {
    ((i >> 16) & 31) as usize
}

fn rd_of(i: u32) -> usize {
    ((i >> 11) & 31) as usize
}

fn sa_of(i: u32) -> u32 {
    (i >> 6) & 31
}

/// The 16-bit immediate, sign-extended.
fn imm_s(i: u32) -> u64 {
    i as u16 as i16 as i64 as u64
}

/// The 16-bit immediate, zero-extended.
fn imm_u(i: u32) -> u64 {
    (i & 0xFFFF) as u64
}

/// LWR: a partial word leaves the upper half of the register alone; only a whole one (`shift` 0)
/// sign-extends. This departs from ares (which always sign-extends) on the evidence of
/// nemu64-test, which was checked on hardware: do not "fix" it back.
fn lwr_result(old: u64, word: u32, shift: u32) -> u64 {
    if shift == 0 {
        sext32(word)
    } else {
        (old & !0xFFFF_FFFF) | word as u64
    }
}

fn trap(condition: bool) -> Result<(), Exception> {
    if condition {
        Err(Exception::Trap)
    } else {
        Ok(())
    }
}

/// Whether instruction `i` is MFC0 or DMFC0 of Count.
#[inline]
pub(super) fn reads_count(i: u32) -> bool {
    i >> 26 == 0x10 && rs_of(i) <= 1 && rd_of(i) == 9
}

/// Whether instruction `i` reads GPR `r` (not 0) as a source: what the interlock after a CP0 move
/// looks at. Immediate ALU operations, loads and the register moves out of a coprocessor write
/// their `rt`; a store, a branch or a register ALU operation reads it.
pub(super) fn reads_gpr(i: u32, r: usize) -> bool {
    let (rs, rt) = (rs_of(i) == r, rt_of(i) == r);
    match i >> 26 {
        0x00 => match i & 0x3F {
            // Shifts by an immediate read rt alone, JR/JALR/MTHI/MTLO rs alone; MFHI, MFLO,
            // SYNC, SYSCALL and BREAK read no register (BREAK's code overlaps the fields).
            0x00 | 0x02 | 0x03 | 0x38 | 0x3A | 0x3B | 0x3C | 0x3E | 0x3F => rt,
            0x08 | 0x09 | 0x11 | 0x13 => rs,
            0x0C | 0x0D | 0x0F | 0x10 | 0x12 => false,
            _ => rs || rt,
        },
        // REGIMM compares or traps on rs; J and JAL read nothing.
        0x01 | 0x06 | 0x07 | 0x16 | 0x17 => rs,
        0x02 | 0x03 => false,
        0x04 | 0x05 | 0x14 | 0x15 => rs || rt,
        0x08..=0x0F | 0x18 | 0x19 => rs,
        // Only the moves *to* a coprocessor read a GPR (MTC, DMTC, CTC).
        0x10..=0x12 => matches!(rs_of(i), 4..=6) && rt,
        // The partial loads merge into rt; every other load only takes its base.
        0x1A | 0x1B | 0x22 | 0x26 => rs || rt,
        0x20 | 0x21 | 0x23 | 0x24 | 0x25 | 0x27 | 0x30 | 0x34 | 0x37 => rs,
        0x28..=0x2E | 0x38 | 0x3C | 0x3F => rs || rt,
        // CACHE's rt is the operation; the coprocessor loads and stores take a base.
        0x2F | 0x31 | 0x32 | 0x35 | 0x36 | 0x39 | 0x3A | 0x3D | 0x3E => rs,
        _ => rs || rt,
    }
}

/// Whether instruction `i` waits for a load that has just written GPR `r` (not 0): the VR4300
/// compares the register with the `rs` and `rt` fields, whether or not they are sources (n64brew,
/// *Load Delay Interlock*). J and JAL have no register fields, the COP1 moves compare `rt` alone,
/// FPU operations and BC1 nothing, and a coprocessor's loads and stores their base alone, their
/// `rt` being a coprocessor register (nemu64-test, `Timing: CPU register dependency`; the COP2
/// forms are unmeasured and taken as COP1's memory transfers and COP0's moves). So is what the
/// field rule makes of ERET and the TLB instructions, whose CO bit sits in `rs`: they wait after
/// a load into r16.
fn waits_for_gpr_load(i: u32, r: usize) -> bool {
    let (rs, rt) = (rs_of(i) == r, rt_of(i) == r);
    match i >> 26 {
        0x02 | 0x03 => false,
        0x11 => matches!(rs_of(i), 0..=2 | 4..=6) && rt,
        0x31 | 0x32 | 0x35 | 0x36 | 0x39 | 0x3A | 0x3D | 0x3E => rs,
        _ => rs || rt,
    }
}

/// Whether instruction `i` waits for a load that has just written FPR `f`: only an instruction of
/// the FPU does (n64brew), through the fields naming FPRs: `fs` and `ft` of an operation, used or
/// not as with the result of an operation (nr-99pa.10.2), `fs` of MFC1 and DMFC1, `ft` of a load
/// or a store. No test measures this side.
fn waits_for_fpr_load(i: u32, f: usize) -> bool {
    let (fs, ft) = (rd_of(i) == f, rt_of(i) == f);
    match i >> 26 {
        0x11 => match rs_of(i) {
            0 | 1 => fs,
            16..=31 => fs || ft,
            _ => false,
        },
        0x31 | 0x35 | 0x39 | 0x3D => ft,
        _ => false,
    }
}

/// `pending_load`'s mark for the GPR of a memory load; the plain register number is a CP0 move's.
pub(super) const LOADED_GPR: u8 = 32;
/// `pending_load`'s mark for the FPR of LWC1 or LDC1, F0 included.
pub(super) const LOADED_FPR: u8 = 64;

/// Whether instruction `i` waits for `pending`, what the instruction before it left on its way.
pub(super) fn interlocks(i: u32, pending: u8) -> bool {
    let r = usize::from(pending & 31);
    match pending & !31 {
        LOADED_GPR => waits_for_gpr_load(i, r),
        LOADED_FPR => waits_for_fpr_load(i, r),
        _ => reads_gpr(i, r),
    }
}

impl Vr4300 {
    /// Whether `i` is a real FPU operation on a fixed-point (W or L) format, which the VR4300 has
    /// none of: it raises the unimplemented-operation exception, a cycle later than the others.
    fn is_fixed_point_operation(i: u32) -> bool {
        matches!((i >> 21) & 31, 20 | 21)
            && matches!(i & 0x3F, 0x00..=0x0F | 0x24 | 0x25 | 0x30..=0x3F)
    }

    /// Runs a COP1 arithmetic, convert or compare instruction.
    fn fpu_execute(&mut self, i: u32, fr: bool) -> Result<(), Exception> {
        let result = self.fpu.execute(i, fr);
        if matches!(result, Err(Exception::FloatingPoint)) && Self::is_fixed_point_operation(i) {
            self.cycles += 1;
        }
        result
    }

    /// Takes the branch to `target` after the delay slot.
    fn take_branch(&mut self, target: u64) {
        self.next_pc = target;
        self.in_delay_slot = true;
    }

    /// A conditional relative branch. A likely branch that is not
    /// taken annuls its delay slot; any other one runs it.
    fn branch(&mut self, i: u32, condition: bool, likely: bool, link: bool) {
        if link {
            // The address after the delay slot, which is not pc + 8 when this branch itself sits in
            // a delay slot: self.pc is where execution goes next.
            self.set_gpr(31, self.pc.wrapping_add(4));
        }
        if condition {
            // The offset is added to the address fetched after the branch (`self.pc`), which is
            // pc + 4 unless the branch sits in a jump's delay slot: then it is the jump's target
            // (nemu64-test "BEQ: Within delay slot of J").
            let target = self.pc.wrapping_add(imm_s(i) << 2);
            self.take_branch(target);
        } else if likely {
            // The annulled delay slot still takes its cycle in the pipeline.
            self.cycles += 1;
            // The annulled instruction is the next one fetched (`self.pc`), which is the jump's
            // target when the branch sits in a jump's delay slot (ares `pipeline.skip()`).
            self.pc = self.pc.wrapping_add(4);
            self.next_pc = self.pc.wrapping_add(4);
        } else {
            self.in_delay_slot = true;
        }
    }

    /// Runs the instruction `i`, which sits at `pc`. `pc`/`next_pc` already point past it.
    pub(super) fn execute(&mut self, i: u32, pc: u64, bus: &mut impl Bus) -> Result<(), Exception> {
        // The mode first: it is nearly always kernel, and cheaper to see than the opcode.
        if !self.cp0.kernel_mode() && !self.cp0.addressing_64() && self.is_wide_instruction(i) {
            // The 64-bit instructions are reserved outside kernel mode until 64-bit addressing is
            // switched on for that mode.
            return Err(Exception::ReservedInstruction);
        }
        let (rs, rt) = (rs_of(i), rt_of(i));
        let (a, b) = (self.gpr[rs], self.gpr[rt]);
        match i >> 26 {
            0x00 => return self.special(i),
            0x01 => return self.regimm(i),
            0x02 | 0x03 => {
                if i >> 26 == 3 {
                    self.set_gpr(31, self.pc.wrapping_add(4));
                }
                let target =
                    (pc.wrapping_add(4) & !0x0FFF_FFFF) | (((i & 0x03FF_FFFF) as u64) << 2);
                self.take_branch(target);
            }
            0x04 => self.branch(i, a == b, false, false),
            0x05 => self.branch(i, a != b, false, false),
            0x06 => self.branch(i, (a as i64) <= 0, false, false),
            0x07 => self.branch(i, (a as i64) > 0, false, false),
            0x14 => self.branch(i, a == b, true, false),
            0x15 => self.branch(i, a != b, true, false),
            0x16 => self.branch(i, (a as i64) <= 0, true, false),
            0x17 => self.branch(i, (a as i64) > 0, true, false),
            0x08 => {
                let r = (a as u32 as i32)
                    .checked_add(imm_s(i) as i32)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rt, r as i64 as u64);
            }
            0x09 => self.set_gpr(rt, sext32((a as u32).wrapping_add(imm_s(i) as u32))),
            0x0A => self.set_gpr(rt, ((a as i64) < (imm_s(i) as i64)) as u64),
            0x0B => self.set_gpr(rt, (a < imm_s(i)) as u64),
            0x0C => self.set_gpr(rt, a & imm_u(i)),
            0x0D => self.set_gpr(rt, a | imm_u(i)),
            0x0E => self.set_gpr(rt, a ^ imm_u(i)),
            0x0F => self.set_gpr(rt, sext32(i << 16)),
            0x18 => {
                let r = (a as i64)
                    .checked_add(imm_s(i) as i64)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rt, r as u64);
            }
            0x19 => self.set_gpr(rt, a.wrapping_add(imm_s(i))),
            0x10 => return self.cop0(i),
            0x11 => return self.cop1(i),
            0x31 | 0x35 | 0x39 | 0x3D => return self.fpu_memory(i, bus),
            0x12 | 0x32 | 0x36 | 0x3A | 0x3E => return self.cop2(i),
            0x1A | 0x1B | 0x20..=0x2F | 0x30 | 0x34 | 0x37 | 0x38 | 0x3C | 0x3F => {
                return self.memory(i, bus);
            }
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    /// The MIPS III additions: doubleword arithmetic, shifts, loads and linked stores.
    fn is_wide_instruction(&self, i: u32) -> bool {
        match i >> 26 {
            0x00 => matches!(
                i & 0x3F,
                0x14 | 0x16 | 0x17 | 0x1C..=0x1F | 0x2C..=0x2F | 0x38 | 0x3A..=0x3C | 0x3E | 0x3F
            ),
            0x18 | 0x19 | 0x1A | 0x1B | 0x2C | 0x2D | 0x34 | 0x37 | 0x3C | 0x3F => true,
            _ => false,
        }
    }

    /// COP1: register moves, the FP branches and the FPU's own operations.
    fn cop1(&mut self, i: u32) -> Result<(), Exception> {
        if !self.cp0.coprocessor_usable(1) {
            return Err(Exception::CoprocessorUnusable(1));
        }
        let fr = self.cp0.fr();
        let (rt, fs) = (rt_of(i), rd_of(i));
        match rs_of(i) {
            0x00 => self.set_gpr(rt, sext32(self.fpu.word(fs, fr))),
            0x01 => self.set_gpr(rt, self.fpu.dword(fs, fr)),
            0x02 => self.set_gpr(rt, sext32(self.fpu.control(fs))),
            0x04 => self.fpu.set_word(fs, fr, self.gpr[rt] as u32),
            0x05 => self.fpu.set_dword(fs, fr, self.gpr[rt]),
            0x06 => return self.fpu.write_control(fs, self.gpr[rt] as u32),
            // BC1 with a condition field above 3 is reserved: an unimplemented operation.
            0x08 if (i >> 16) & 31 >= 4 => return self.fpu_execute(0, fr),
            0x08 => {
                self.fpu.begin_branch();
                let want = i & (1 << 16) != 0;
                let likely = i & (1 << 17) != 0;
                self.branch(i, self.fpu.condition() == want, likely, false);
            }
            // DCFC1 and DCTC1 do not exist on the VR4300: the FPU reports an unimplemented operation.
            _ => {
                // Spent even when the operation raises an exception: `step_raw` only takes back
                // the instruction's own cycle. An operation reading what the one just before it
                // wrote waits one cycle more, through ft even when it ignores ft.
                let (ft, fd) = (rt_of(i) as u8, ((i >> 6) & 31) as u8);
                let waits = self.fpu_dest_at == self.cycles
                    && (fs as u8 == self.fpu_dest || ft == self.fpu_dest);
                self.cycles += self.fpu.cycles(i, fr) - 1 + u64::from(waits);
                self.fpu_execute(i, fr)?;
                // A compare writes no register, and neither does anything that is not a COP1
                // operation (MTC1 and DMTC1 never make the next one wait).
                if i & 0x30 != 0x30 && (16..=21).contains(&rs_of(i)) {
                    self.fpu_dest = fd;
                    self.fpu_dest_at = self.cycles + 1;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// LWC1, LDC1, SWC1 and SDC1.
    fn fpu_memory(&mut self, i: u32, bus: &mut impl Bus) -> Result<(), Exception> {
        if !self.cp0.coprocessor_usable(1) {
            return Err(Exception::CoprocessorUnusable(1));
        }
        let fr = self.cp0.fr();
        let op = i >> 26;
        let ft = rt_of(i);
        let vaddr = self.gpr[rs_of(i)].wrapping_add(imm_s(i));
        let store = op >= 0x38;
        let size = if op & 4 != 0 { 8 } else { 4 };
        if vaddr & (size - 1) != 0 {
            return Err(Exception::AddressError { vaddr, store });
        }
        let (paddr, cached) = self.translate(vaddr, store)?;
        if cached {
            // As in `memory`: the data cache sits between the FPU transfer and the bus.
            let mut cache = std::mem::replace(&mut self.dcache, DCache::taken());
            let mut view = CachedData::new(&mut cache, bus, vaddr);
            self.fpu_access(op, ft, fr, paddr, size, &mut view);
            self.dcache = cache;
            self.charge_dcache();
        } else {
            if store {
                self.wait_to_write(bus, paddr);
            } else {
                self.wait_for_read(bus, paddr, size);
            }
            self.fpu_access(op, ft, fr, paddr, size, bus);
        }
        if !store {
            self.pending_load = LOADED_FPR | ft as u8;
        }
        Ok(())
    }

    /// The transfer of LWC1, LDC1, SWC1 or SDC1 at physical address `paddr`, through `bus`.
    fn fpu_access(
        &mut self,
        op: u32,
        ft: usize,
        fr: bool,
        paddr: u32,
        size: u64,
        bus: &mut impl Bus,
    ) {
        // In user mode with Status.RE the data bus is read as little endian: a word swaps halves.
        let paddr = if self.cp0.reverse_endian() && size == 4 {
            paddr ^ 4
        } else {
            paddr
        };
        match op {
            0x31 => self.fpu.set_word(ft, fr, bus.read32(paddr)),
            0x35 => self.fpu.set_dword(ft, fr, bus.read64(paddr)),
            0x39 => bus.write32(paddr, self.fpu.word(ft, fr)),
            _ => bus.write64(paddr, self.fpu.dword(ft, fr)),
        }
    }

    /// COP2: the VR4300 has none, but MFC2, DMFC2, CFC2, MTC2, DMTC2 and CTC2 exist and move the
    /// value through a single latch; the loads and stores do nothing here, and anything else is a
    /// reserved instruction that still reports the coprocessor number.
    fn cop2(&mut self, i: u32) -> Result<(), Exception> {
        if !self.cp0.coprocessor_usable(2) {
            return Err(Exception::CoprocessorUnusable(2));
        }
        if i >> 26 != 0x12 {
            return Ok(());
        }
        let rt = rt_of(i);
        match rs_of(i) {
            0x00 | 0x02 => self.set_gpr(rt, sext32(self.cop2_latch as u32)),
            0x01 => self.set_gpr(rt, self.cop2_latch),
            0x04..=0x06 => self.cop2_latch = self.gpr[rt],
            _ => return Err(Exception::ReservedInstructionCop2),
        }
        Ok(())
    }

    /// COP0: register moves, the TLB instructions and ERET.
    fn cop0(&mut self, i: u32) -> Result<(), Exception> {
        if !self.cp0.coprocessor_usable(0) {
            return Err(Exception::CoprocessorUnusable(0));
        }
        let (rt, rd) = (rt_of(i), rd_of(i));
        match rs_of(i) {
            0x00 => {
                self.set_gpr(rt, sext32(self.cp0.read(rd) as u32));
                self.pending_load = rt as u8;
            }
            0x01 => {
                self.set_gpr(rt, self.cp0.read(rd));
                self.pending_load = rt as u8;
            }
            // MTC0 hands the whole register on: nemu64-test's Context, EntryHi, EPC and XContext
            // tests show the console does not sign-extend the low word first. A write takes two
            // cycles.
            0x04 => {
                self.cp0.write(rd, self.gpr[rt]);
                self.cycles += 1;
            }
            // CFC0, CTC0 and BC0 are recognised and do nothing.
            0x02 | 0x06 | 0x08 => {}
            0x05 => {
                self.cp0.write(rd, self.gpr[rt]);
                self.cycles += 1;
            }
            0x10..=0x1F => match i & 0x3F {
                0x01 => self.cp0.tlb_read(),
                0x02 => self.cp0.tlb_write(self.cp0.index as usize),
                0x06 => self.cp0.tlb_write(self.cp0.random() as usize),
                0x08 => self.cp0.tlb_probe(),
                0x18 => {
                    let target = if self.cp0.status & cp0::STATUS_ERL != 0 {
                        self.cp0.status &= !cp0::STATUS_ERL;
                        self.cp0.error_epc
                    } else {
                        self.cp0.status &= !cp0::STATUS_EXL;
                        self.cp0.epc
                    };
                    self.pc = target;
                    self.next_pc = target.wrapping_add(4);
                    self.ll_bit = false;
                    // The instruction fetched after ERET is thrown away.
                    self.cycles += 1;
                }
                0x10 => return Err(Exception::ReservedInstruction),
                // The other CO functions are reserved and do nothing.
                _ => {}
            },
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    fn special(&mut self, i: u32) -> Result<(), Exception> {
        let (rs, rt, rd) = (rs_of(i), rt_of(i), rd_of(i));
        let (a, b) = (self.gpr[rs], self.gpr[rt]);
        let sa = sa_of(i);
        match i & 0x3F {
            0x00 => self.set_gpr(rd, sext32((b as u32) << sa)),
            0x02 => self.set_gpr(rd, sext32((b as u32) >> sa)),
            0x03 => self.set_gpr(rd, sext32(((b as i64) >> sa) as u32)),
            0x04 => self.set_gpr(rd, sext32((b as u32) << (a & 31))),
            0x06 => self.set_gpr(rd, sext32((b as u32) >> (a & 31))),
            0x07 => self.set_gpr(rd, sext32(((b as i64) >> (a & 31)) as u32)),
            0x08 => self.take_branch(a),
            0x09 => {
                self.set_gpr(rd, self.pc.wrapping_add(4));
                self.take_branch(a);
            }
            0x0C => return Err(Exception::Syscall),
            0x0D => return Err(Exception::Break),
            0x0F => {}
            0x10 => self.set_gpr(rd, self.hi),
            0x11 => self.hi = a,
            0x12 => self.set_gpr(rd, self.lo),
            0x13 => self.lo = a,
            0x14 => self.set_gpr(rd, b << (a & 63)),
            0x16 => self.set_gpr(rd, b >> (a & 63)),
            0x17 => self.set_gpr(rd, ((b as i64) >> (a & 63)) as u64),
            0x18 => {
                self.cycles += 5 - 1; // MULT
                // Measured on the console (nemu64-test): rs enters whole, rt as its low 35 bits
                // sign-extended, so operands that are not sign-extended 32-bit values
                // still leave HI and LO as the console does.
                let p = (a as i64).wrapping_mul(((b << 29) as i64) >> 29);
                self.lo = sext32(p as u32);
                self.hi = sext32((p >> 32) as u32);
            }
            0x19 => {
                self.cycles += 5 - 1; // MULTU
                let p = (a as u32 as u64) * (b as u32 as u64);
                self.lo = sext32(p as u32);
                self.hi = sext32((p >> 32) as u32);
            }
            0x1A => {
                self.cycles += 37 - 1; // DIV
                let (n, d) = (a as u32 as i32, b as u32 as i32);
                if d == 0 {
                    self.lo = if n < 0 { 1 } else { u64::MAX };
                    self.hi = n as i64 as u64;
                } else if n == i32::MIN && d == -1 {
                    self.lo = n as i64 as u64;
                    self.hi = 0;
                } else {
                    self.lo = (n / d) as i64 as u64;
                    self.hi = (n % d) as i64 as u64;
                }
            }
            0x1B => {
                self.cycles += 37 - 1; // DIVU
                let n = a as u32;
                match n.checked_div(b as u32) {
                    Some(q) => {
                        self.lo = sext32(q);
                        self.hi = sext32(n % b as u32);
                    }
                    None => {
                        self.lo = u64::MAX;
                        self.hi = sext32(n);
                    }
                }
            }
            0x1C => {
                self.cycles += 8 - 1; // DMULT
                let p = (a as i64 as i128) * (b as i64 as i128);
                self.lo = p as u64;
                self.hi = (p >> 64) as u64;
            }
            0x1D => {
                self.cycles += 8 - 1; // DMULTU
                let p = (a as u128) * (b as u128);
                self.lo = p as u64;
                self.hi = (p >> 64) as u64;
            }
            0x1E => {
                self.cycles += 69 - 1; // DDIV
                let (n, d) = (a as i64, b as i64);
                if d == 0 {
                    self.lo = if n < 0 { 1 } else { u64::MAX };
                    self.hi = n as u64;
                } else if n == i64::MIN && d == -1 {
                    self.lo = n as u64;
                    self.hi = 0;
                } else {
                    self.lo = (n / d) as u64;
                    self.hi = (n % d) as u64;
                }
            }
            0x1F => {
                self.cycles += 69 - 1; // DDIVU
                match a.checked_div(b) {
                    Some(q) => {
                        self.lo = q;
                        self.hi = a % b;
                    }
                    None => {
                        self.lo = u64::MAX;
                        self.hi = a;
                    }
                }
            }
            0x20 => {
                let r = (a as u32 as i32)
                    .checked_add(b as u32 as i32)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rd, r as i64 as u64);
            }
            0x21 => self.set_gpr(rd, sext32((a as u32).wrapping_add(b as u32))),
            0x22 => {
                let r = (a as u32 as i32)
                    .checked_sub(b as u32 as i32)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rd, r as i64 as u64);
            }
            0x23 => self.set_gpr(rd, sext32((a as u32).wrapping_sub(b as u32))),
            0x24 => self.set_gpr(rd, a & b),
            0x25 => self.set_gpr(rd, a | b),
            0x26 => self.set_gpr(rd, a ^ b),
            0x27 => self.set_gpr(rd, !(a | b)),
            0x2A => self.set_gpr(rd, ((a as i64) < (b as i64)) as u64),
            0x2B => self.set_gpr(rd, (a < b) as u64),
            0x2C => {
                let r = (a as i64)
                    .checked_add(b as i64)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rd, r as u64);
            }
            0x2D => self.set_gpr(rd, a.wrapping_add(b)),
            0x2E => {
                let r = (a as i64)
                    .checked_sub(b as i64)
                    .ok_or(Exception::Overflow)?;
                self.set_gpr(rd, r as u64);
            }
            0x2F => self.set_gpr(rd, a.wrapping_sub(b)),
            0x30 => return trap((a as i64) >= (b as i64)),
            0x31 => return trap(a >= b),
            0x32 => return trap((a as i64) < (b as i64)),
            0x33 => return trap(a < b),
            0x34 => return trap(a == b),
            0x36 => return trap(a != b),
            0x38 => self.set_gpr(rd, b << sa),
            0x3A => self.set_gpr(rd, b >> sa),
            0x3B => self.set_gpr(rd, ((b as i64) >> sa) as u64),
            0x3C => self.set_gpr(rd, b << (sa + 32)),
            0x3E => self.set_gpr(rd, b >> (sa + 32)),
            0x3F => self.set_gpr(rd, ((b as i64) >> (sa + 32)) as u64),
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    fn regimm(&mut self, i: u32) -> Result<(), Exception> {
        let a = self.gpr[rs_of(i)];
        let s = a as i64;
        let imm = imm_s(i) as i64;
        match rt_of(i) {
            0x00 => self.branch(i, s < 0, false, false),
            0x01 => self.branch(i, s >= 0, false, false),
            0x02 => self.branch(i, s < 0, true, false),
            0x03 => self.branch(i, s >= 0, true, false),
            0x08 => return trap(s >= imm),
            0x09 => return trap(a >= imm as u64),
            0x0A => return trap(s < imm),
            0x0B => return trap(a < imm as u64),
            0x0C => return trap(s == imm),
            0x0E => return trap(s != imm),
            0x10 => self.branch(i, s < 0, false, true),
            0x11 => self.branch(i, s >= 0, false, true),
            0x12 => self.branch(i, s < 0, true, true),
            0x13 => self.branch(i, s >= 0, true, true),
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    /// Loads, stores, the unaligned and linked forms, and CACHE.
    fn memory(&mut self, i: u32, bus: &mut impl Bus) -> Result<(), Exception> {
        let op = i >> 26;
        let rt = rt_of(i);
        let vaddr = self.gpr[rs_of(i)].wrapping_add(imm_s(i));
        if op == 0x2F {
            // CACHE is a COP0-class instruction: kernel mode or Status.CU0 only.
            if !self.cp0.coprocessor_usable(0) {
                return Err(Exception::CoprocessorUnusable(0));
            }
            return self.cache_op(rt as u32, vaddr, bus);
        }
        let store = matches!(op, 0x28..=0x2E | 0x38 | 0x3C | 0x3F);
        let size = match op {
            0x21 | 0x25 | 0x29 => 2,
            0x23 | 0x27 | 0x2B | 0x30 | 0x38 => 4,
            0x37 | 0x3F | 0x34 | 0x3C => 8,
            _ => 1,
        };
        if vaddr & (size - 1) != 0 {
            return Err(Exception::AddressError { vaddr, store });
        }
        let (paddr, cached) = self.translate(vaddr, store)?;
        if cached {
            // The cache is taken out of `self` so the view can borrow it beside the registers.
            let mut cache = std::mem::replace(&mut self.dcache, DCache::taken());
            let mut view = CachedData::new(&mut cache, bus, vaddr);
            let result = self.memory_access(op, rt, paddr, size, &mut view);
            self.dcache = cache;
            self.charge_dcache();
            self.note_load(store, rt);
            result
        } else {
            // Charged by the instruction, not by what it does on the bus: SWL and its kind read
            // and write there, but are one write; SC with the LLbit clear writes nothing.
            if !store {
                self.wait_for_read(bus, paddr, size);
            } else if !matches!(op, 0x38 | 0x3C) || self.ll_bit {
                self.wait_to_write(bus, paddr);
            }
            let result = self.memory_access(op, rt, paddr, size, bus);
            self.note_load(store, rt);
            result
        }
    }

    /// A load into `rt` makes the next instruction wait if it names it; R0 never does.
    #[inline]
    fn note_load(&mut self, store: bool, rt: usize) {
        if !store && rt != 0 {
            self.pending_load = LOADED_GPR | rt as u8;
        }
    }

    /// A load or store of kind `op` at physical address `paddr`, through `bus`.
    fn memory_access(
        &mut self,
        op: u32,
        rt: usize,
        paddr: u32,
        size: u64,
        bus: &mut impl Bus,
    ) -> Result<(), Exception> {
        let t = self.gpr[rt];
        if self.cp0.reverse_endian() {
            // User mode with Status.RE: the data bus is read as little endian.
            return self.memory_reversed(op, rt, paddr, size, bus);
        }
        match op {
            0x20 => self.set_gpr(rt, bus.read8(paddr) as i8 as i64 as u64),
            0x21 => self.set_gpr(rt, bus.read16(paddr) as i16 as i64 as u64),
            0x23 => self.set_gpr(rt, sext32(bus.read32(paddr))),
            0x24 => self.set_gpr(rt, bus.read8(paddr) as u64),
            0x25 => self.set_gpr(rt, bus.read16(paddr) as u64),
            0x27 => self.set_gpr(rt, bus.read32(paddr) as u64),
            0x37 => self.set_gpr(rt, bus.read64(paddr)),
            0x22 => {
                let shift = (paddr & 3) * 8;
                let word = bus.read32(paddr & !3);
                let keep = (t as u32) & ((1u32 << shift) - 1);
                self.set_gpr(rt, sext32((word << shift) | keep));
            }
            0x26 => {
                let shift = (3 - (paddr & 3)) * 8;
                let word = bus.read32(paddr & !3);
                let keep = (t as u32) & !(u32::MAX >> shift);
                self.set_gpr(rt, lwr_result(t, (word >> shift) | keep, shift));
            }
            0x1A => {
                let shift = (paddr & 7) * 8;
                let word = bus.read64(paddr & !7);
                let keep = t & ((1u64 << shift) - 1);
                self.set_gpr(rt, (word << shift) | keep);
            }
            0x1B => {
                let shift = (7 - (paddr & 7)) * 8;
                let word = bus.read64(paddr & !7);
                let keep = t & !(u64::MAX >> shift);
                self.set_gpr(rt, (word >> shift) | keep);
            }
            0x28 => bus.store8(paddr, t),
            0x29 => bus.store16(paddr, t),
            0x2B => bus.write32(paddr, t as u32),
            0x3F => bus.write64(paddr, t),
            0x2A => {
                let shift = (paddr & 3) * 8;
                let word = bus.read32(paddr & !3);
                let kept = word & !(u32::MAX >> shift);
                bus.write32(paddr & !3, kept | ((t as u32) >> shift));
            }
            0x2E => {
                let shift = (3 - (paddr & 3)) * 8;
                let word = bus.read32(paddr & !3);
                let kept = word & !(u32::MAX << shift);
                bus.write32(paddr & !3, kept | ((t as u32) << shift));
            }
            0x2C => {
                let shift = (paddr & 7) * 8;
                let word = bus.read64(paddr & !7);
                let kept = word & !(u64::MAX >> shift);
                bus.write64(paddr & !7, kept | (t >> shift));
            }
            0x2D => {
                let shift = (7 - (paddr & 7)) * 8;
                let word = bus.read64(paddr & !7);
                let kept = word & !(u64::MAX << shift);
                bus.write64(paddr & !7, kept | (t << shift));
            }
            0x30 => {
                self.set_gpr(rt, sext32(bus.read32(paddr)));
                self.ll_bit = true;
                self.cp0.set_ll_addr(paddr);
            }
            0x34 => {
                self.set_gpr(rt, bus.read64(paddr));
                self.ll_bit = true;
                self.cp0.set_ll_addr(paddr);
            }
            0x38 => {
                if self.ll_bit {
                    bus.write32(paddr, t as u32);
                }
                // SC leaves the LLbit set: only ERET clears it (nemu64-test).
                self.set_gpr(rt, self.ll_bit as u64);
            }
            0x3C => {
                if self.ll_bit {
                    bus.write64(paddr, t);
                }
                // SC leaves the LLbit set: only ERET clears it (nemu64-test).
                self.set_gpr(rt, self.ll_bit as u64);
            }
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    /// A load or store with the user-mode reverse-endian bit set. The doubleword on the bus is
    /// read as a little-endian integer: aligned accesses address the mirrored bytes (address
    /// XOR 7, 6 or 4 for bytes, halfwords and words), and the partial accesses work on the
    /// little-endian view of their word or doubleword.
    fn memory_reversed(
        &mut self,
        op: u32,
        rt: usize,
        paddr: u32,
        size: u64,
        bus: &mut impl Bus,
    ) -> Result<(), Exception> {
        let t = self.gpr[rt];
        let plain = paddr
            ^ match size {
                1 => 7,
                2 => 6,
                4 => 4,
                _ => 0,
            };
        let o = paddr & 3;
        let word_addr = (paddr & !3) ^ 4;
        let o8 = (paddr & 7) as u64;
        let dword_addr = paddr & !7;
        match op {
            0x20 => self.set_gpr(rt, bus.read8(plain) as i8 as i64 as u64),
            0x21 => self.set_gpr(rt, bus.read16(plain) as i16 as i64 as u64),
            0x23 => self.set_gpr(rt, sext32(bus.read32(plain))),
            0x24 => self.set_gpr(rt, bus.read8(plain) as u64),
            0x25 => self.set_gpr(rt, bus.read16(plain) as u64),
            0x27 => self.set_gpr(rt, bus.read32(plain) as u64),
            0x37 => self.set_gpr(rt, bus.read64(plain)),
            0x28 => bus.store8(plain, t),
            0x29 => bus.store16(plain, t),
            0x2B => bus.write32(plain, t as u32),
            0x3F => bus.write64(plain, t),
            0x22 => {
                let shift = (3 - o) * 8;
                let word = bus.read32(word_addr);
                let keep = (t as u32) & ((1u32 << shift) - 1);
                self.set_gpr(rt, sext32((word << shift) | keep));
            }
            0x26 => {
                let shift = o * 8;
                let word = bus.read32(word_addr);
                let keep = (t as u32) & !(u32::MAX >> shift);
                self.set_gpr(rt, lwr_result(t, (word >> shift) | keep, shift));
            }
            0x1A => {
                let shift = (7 - o8) * 8;
                let keep = t & ((1u64 << shift) - 1);
                self.set_gpr(rt, (bus.read64(dword_addr) << shift) | keep);
            }
            0x1B => {
                let shift = o8 * 8;
                let keep = t & !(u64::MAX >> shift);
                self.set_gpr(rt, (bus.read64(dword_addr) >> shift) | keep);
            }
            0x2A => {
                let word = bus.read32(word_addr);
                let kept = word & u32::MAX.checked_shl((o + 1) * 8).unwrap_or(0);
                bus.write32(word_addr, kept | ((t as u32) >> ((3 - o) * 8)));
            }
            0x2E => {
                let word = bus.read32(word_addr);
                let kept = word & !(u32::MAX << (o * 8));
                bus.write32(word_addr, kept | ((t as u32) << (o * 8)));
            }
            0x2C => {
                let d = bus.read64(dword_addr);
                let kept = d & u64::MAX.checked_shl(((o8 + 1) * 8) as u32).unwrap_or(0);
                bus.write64(dword_addr, kept | (t >> ((7 - o8) * 8)));
            }
            0x2D => {
                let d = bus.read64(dword_addr);
                let kept = d & !(u64::MAX << (o8 * 8));
                bus.write64(dword_addr, kept | (t << (o8 * 8)));
            }
            0x30 => {
                self.set_gpr(rt, sext32(bus.read32(plain)));
                self.ll_bit = true;
                self.cp0.set_ll_addr(paddr);
            }
            0x34 => {
                self.set_gpr(rt, bus.read64(plain));
                self.ll_bit = true;
                self.cp0.set_ll_addr(paddr);
            }
            0x38 => {
                if self.ll_bit {
                    bus.write32(plain, t as u32);
                }
                // SC leaves the LLbit set: only ERET clears it (nemu64-test).
                self.set_gpr(rt, self.ll_bit as u64);
            }
            0x3C => {
                if self.ll_bit {
                    bus.write64(plain, t);
                }
                // SC leaves the LLbit set: only ERET clears it (nemu64-test).
                self.set_gpr(rt, self.ll_bit as u64);
            }
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }
}
