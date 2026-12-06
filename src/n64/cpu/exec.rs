//! Instruction decode and execution.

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

fn trap(condition: bool) -> Result<(), Exception> {
    if condition {
        Err(Exception::Trap)
    } else {
        Ok(())
    }
}

impl Vr4300 {
    /// Takes the branch to `target` after the delay slot.
    fn take_branch(&mut self, target: u64) {
        self.next_pc = target;
        self.in_delay_slot = true;
    }

    /// A conditional relative branch. `pc` is the branch's own address. A likely branch that is not
    /// taken annuls its delay slot; any other one runs it.
    fn branch(&mut self, pc: u64, i: u32, condition: bool, likely: bool, link: bool) {
        if link {
            self.set_gpr(31, pc.wrapping_add(8));
        }
        if condition {
            let target = pc.wrapping_add(4).wrapping_add(imm_s(i) << 2);
            self.take_branch(target);
        } else if likely {
            self.pc = pc.wrapping_add(8);
            self.next_pc = pc.wrapping_add(12);
        } else {
            self.in_delay_slot = true;
        }
    }

    /// Runs the instruction `i`, which sits at `pc`. `pc`/`next_pc` already point past it.
    pub(super) fn execute(&mut self, i: u32, pc: u64, bus: &mut impl Bus) -> Result<(), Exception> {
        let (rs, rt) = (rs_of(i), rt_of(i));
        let (a, b) = (self.gpr[rs], self.gpr[rt]);
        match i >> 26 {
            0x00 => return self.special(i, pc),
            0x01 => return self.regimm(i, pc),
            0x02 | 0x03 => {
                if i >> 26 == 3 {
                    self.set_gpr(31, pc.wrapping_add(8));
                }
                let target =
                    (pc.wrapping_add(4) & !0x0FFF_FFFF) | (((i & 0x03FF_FFFF) as u64) << 2);
                self.take_branch(target);
            }
            0x04 => self.branch(pc, i, a == b, false, false),
            0x05 => self.branch(pc, i, a != b, false, false),
            0x06 => self.branch(pc, i, (a as i64) <= 0, false, false),
            0x07 => self.branch(pc, i, (a as i64) > 0, false, false),
            0x14 => self.branch(pc, i, a == b, true, false),
            0x15 => self.branch(pc, i, a != b, true, false),
            0x16 => self.branch(pc, i, (a as i64) <= 0, true, false),
            0x17 => self.branch(pc, i, (a as i64) > 0, true, false),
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
            // The FPU is nr-qwhh.4: until it lands a usable COP1 instruction does nothing.
            0x11 | 0x31 | 0x35 | 0x39 | 0x3D => {
                if !self.cp0.coprocessor_usable(1) {
                    return Err(Exception::CoprocessorUnusable(1));
                }
            }
            0x12 | 0x32 | 0x36 | 0x3A | 0x3E => return self.cop2(i),
            0x1A | 0x1B | 0x20..=0x2F | 0x30 | 0x34 | 0x37 | 0x38 | 0x3C | 0x3F => {
                return self.memory(i, bus);
            }
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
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
            0x04 | 0x05 | 0x06 => self.cop2_latch = self.gpr[rt],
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
            0x00 => self.set_gpr(rt, sext32(self.cp0.read(rd) as u32)),
            0x01 => self.set_gpr(rt, self.cp0.read(rd)),
            0x04 => self.cp0.write(rd, self.gpr[rt]),
            0x05 => self.cp0.write(rd, self.gpr[rt]),
            0x10..=0x1F => match i & 0x3F {
                0x01 => self.cp0.tlb_read(),
                0x02 => self.cp0.tlb_write(self.cp0.index as usize),
                0x06 => self.cp0.tlb_write(self.cp0.random as usize),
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
                }
                _ => return Err(Exception::ReservedInstruction),
            },
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    fn special(&mut self, i: u32, pc: u64) -> Result<(), Exception> {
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
                self.set_gpr(rd, pc.wrapping_add(8));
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
                let p = (a as u32 as i32 as i64) * (b as u32 as i32 as i64);
                self.lo = sext32(p as u32);
                self.hi = sext32((p >> 32) as u32);
            }
            0x19 => {
                let p = (a as u32 as u64) * (b as u32 as u64);
                self.lo = sext32(p as u32);
                self.hi = sext32((p >> 32) as u32);
            }
            0x1A => {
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
                let p = (a as i64 as i128) * (b as i64 as i128);
                self.lo = p as u64;
                self.hi = (p >> 64) as u64;
            }
            0x1D => {
                let p = (a as u128) * (b as u128);
                self.lo = p as u64;
                self.hi = (p >> 64) as u64;
            }
            0x1E => {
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
            0x1F => match a.checked_div(b) {
                Some(q) => {
                    self.lo = q;
                    self.hi = a % b;
                }
                None => {
                    self.lo = u64::MAX;
                    self.hi = a;
                }
            },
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

    fn regimm(&mut self, i: u32, pc: u64) -> Result<(), Exception> {
        let a = self.gpr[rs_of(i)];
        let s = a as i64;
        let imm = imm_s(i) as i64;
        match rt_of(i) {
            0x00 => self.branch(pc, i, s < 0, false, false),
            0x01 => self.branch(pc, i, s >= 0, false, false),
            0x02 => self.branch(pc, i, s < 0, true, false),
            0x03 => self.branch(pc, i, s >= 0, true, false),
            0x08 => return trap(s >= imm),
            0x09 => return trap(a >= imm as u64),
            0x0A => return trap(s < imm),
            0x0B => return trap(a < imm as u64),
            0x0C => return trap(s == imm),
            0x0E => return trap(s != imm),
            0x10 => self.branch(pc, i, s < 0, false, true),
            0x11 => self.branch(pc, i, s >= 0, false, true),
            0x12 => self.branch(pc, i, s < 0, true, true),
            0x13 => self.branch(pc, i, s >= 0, true, true),
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }

    /// Loads, stores, the unaligned and linked forms, and CACHE.
    fn memory(&mut self, i: u32, bus: &mut impl Bus) -> Result<(), Exception> {
        let op = i >> 26;
        let rt = rt_of(i);
        if op == 0x2F {
            // CACHE: no cache is modelled.
            return Ok(());
        }
        let vaddr = self.gpr[rs_of(i)].wrapping_add(imm_s(i));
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
        let paddr = self.translate(vaddr, store)?;
        let t = self.gpr[rt];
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
                self.set_gpr(rt, sext32((word >> shift) | keep));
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
            0x28 => bus.write8(paddr, t as u8),
            0x29 => bus.write16(paddr, t as u16),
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
                self.set_gpr(rt, self.ll_bit as u64);
                self.ll_bit = false;
            }
            0x3C => {
                if self.ll_bit {
                    bus.write64(paddr, t);
                }
                self.set_gpr(rt, self.ll_bit as u64);
                self.ll_bit = false;
            }
            _ => return Err(Exception::ReservedInstruction),
        }
        Ok(())
    }
}
