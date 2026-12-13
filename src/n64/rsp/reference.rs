//! The vector unit's scalar reference (nr-99pa.3): every COP2 computational instruction, lane by
//! lane, which the fuzzer ([`super::fuzz`]) holds the SIMD route ([`super::simd`]) to. The game
//! runs the SIMD route; this is compiled for the tests only.
// The eight lanes are parallel arrays (`s`, `t`, `out`, the accumulator): indexing them together by
// lane is the clearest form, and a lane's flag updates sit beside its result.
#![allow(clippy::needless_range_loop, clippy::needless_late_init)]

use super::vector::{Lanes, Vu, broadcast};

/// Sign-extends a 48-bit accumulator value.
fn wrap48(v: i64) -> i64 {
    (v << 16) >> 16
}

/// Clamps the accumulator's upper 32 bits (hi:mid) to a signed 16-bit result.
fn clamp_signed(acc: i64) -> u16 {
    ((acc >> 16).clamp(-32768, 32767)) as i16 as u16
}

/// Clamps for the "low slice" multiplies: the accumulator's low 16 bits, unless hi:mid does not
/// fit a signed 16-bit value.
fn clamp_low(acc: i64) -> u16 {
    let hi = (acc >> 32) as i16;
    let md = (acc >> 16) as i16;
    if hi < 0 {
        if hi != -1 || md >= 0 { 0 } else { acc as u16 }
    } else if hi != 0 || md < 0 {
        0xFFFF
    } else {
        acc as u16
    }
}

/// Unsigned clamp for VMULU/VMACU: negative to 0, above 0x7FFF to 0xFFFF.
fn clamp_unsigned(acc: i64) -> u16 {
    let v = acc >> 16;
    if v < 0 {
        0
    } else if v > 0x7FFF {
        0xFFFF
    } else {
        v as u16
    }
}

impl Vu {
    fn c(&self, i: usize) -> bool {
        self.vco >> i & 1 != 0
    }
    fn n(&self, i: usize) -> bool {
        self.vco >> (8 + i) & 1 != 0
    }
    fn le(&self, i: usize) -> bool {
        self.vcc >> i & 1 != 0
    }
    fn ge(&self, i: usize) -> bool {
        self.vcc >> (8 + i) & 1 != 0
    }
    fn ce(&self, i: usize) -> bool {
        self.vce >> i & 1 != 0
    }

    fn set_flag(reg: &mut u16, bit: usize, v: bool) {
        *reg = (*reg & !(1 << bit)) | ((v as u16) << bit);
    }

    fn set_acc_lo(&mut self, i: usize, v: u16) {
        self.acc.lo[i] = v;
    }

    /// The scalar reference for every instruction, which the SIMD route is fuzzed against.
    pub fn execute_scalar(&mut self, instr: u32) {
        let op = instr & 0x3F;
        let e = (instr >> 21 & 0xF) as usize;
        let vt = (instr >> 16 & 31) as usize;
        let vs = (instr >> 11 & 31) as usize;
        let vd = (instr >> 6 & 31) as usize;
        let t: Lanes = std::array::from_fn(|i| self.vpr[vt][broadcast(e, i)]);
        let s = self.vpr[vs];
        let mut out = [0u16; 8];
        match op {
            0x00 | 0x01 | 0x08 | 0x09 => {
                // VMULF, VMULU, VMACF, VMACU
                for i in 0..8 {
                    let p = (s[i] as i16 as i64) * (t[i] as i16 as i64) * 2;
                    let a = if op < 8 {
                        p + 0x8000
                    } else {
                        self.acc.get(i) + p
                    };
                    let a = wrap48(a);
                    self.acc.set(i, a);
                    out[i] = if op & 1 == 0 {
                        clamp_signed(a)
                    } else {
                        clamp_unsigned(a)
                    };
                }
            }
            0x04 | 0x05 | 0x06 | 0x07 | 0x0C | 0x0D | 0x0E | 0x0F => {
                for i in 0..8 {
                    let (su, ss) = (s[i] as i64, s[i] as i16 as i64);
                    let (tu, ts) = (t[i] as i64, t[i] as i16 as i64);
                    let p = match op & 3 {
                        0 => (su * tu) >> 16, // VMUDL / VMADL
                        1 => ss * tu,         // VMUDM / VMADM
                        2 => su * ts,         // VMUDN / VMADN
                        _ => (ss * ts) << 16, // VMUDH / VMADH
                    };
                    let a = wrap48(if op < 8 { p } else { self.acc.get(i) + p });
                    self.acc.set(i, a);
                    out[i] = match op & 3 {
                        0 | 2 => clamp_low(a),
                        _ => clamp_signed(a),
                    };
                }
            }
            0x02 | 0x0A => {
                // VRNDP, VRNDN: round the accumulator by the (shifted) VT.
                for i in 0..8 {
                    let mut p = t[i] as i16 as i64;
                    if vs & 1 != 0 {
                        p <<= 16;
                    }
                    let mut a = self.acc.get(i);
                    if (op == 0x02 && a >= 0) || (op == 0x0A && a < 0) {
                        a = wrap48(a + p);
                        self.acc.set(i, a);
                    }
                    out[i] = clamp_signed(a);
                }
            }
            0x03 => {
                // VMULQ
                for i in 0..8 {
                    let mut p = (s[i] as i16 as i32) * (t[i] as i16 as i32);
                    if p < 0 {
                        p += 31;
                    }
                    self.acc.set(i, (p as i64) << 16);
                    out[i] = ((p >> 1).clamp(-32768, 32767) as u16) & !15;
                }
            }
            0x0B => {
                // VMACQ: nudge the accumulator by 0x20_0000 towards zero when its bit 21 is clear.
                for i in 0..8 {
                    let acc = self.acc.get(i);
                    let acc = if acc & 0x20_0000 == 0 {
                        let upper = (acc >> 22) as i32;
                        if upper < 0 {
                            acc + 0x20_0000
                        } else if upper > 0 {
                            acc - 0x20_0000
                        } else {
                            acc
                        }
                    } else {
                        acc
                    };
                    self.acc.set(i, acc);
                    let r = if acc < 0 {
                        if (!acc) >> 32 != 0 {
                            0x8000
                        } else {
                            (acc >> 17) as u16
                        }
                    } else if acc >> 32 != 0 {
                        0x7FFF
                    } else {
                        (acc >> 17) as u16
                    };
                    out[i] = r & 0xFFF0;
                }
            }
            0x10 | 0x11 => {
                // VADD, VSUB with carry in
                for i in 0..8 {
                    let c = self.c(i) as i32;
                    let r = if op == 0x10 {
                        s[i] as i16 as i32 + t[i] as i16 as i32 + c
                    } else {
                        s[i] as i16 as i32 - t[i] as i16 as i32 - c
                    };
                    self.set_acc_lo(i, r as u16);
                    out[i] = r.clamp(-32768, 32767) as i16 as u16;
                }
                self.vco = 0;
            }
            0x13 => {
                // VABS
                for i in 0..8 {
                    let sv = s[i] as i16;
                    let tv = t[i] as i16 as i32;
                    let r = match sv {
                        0 => 0,
                        x if x < 0 => -tv,
                        _ => tv,
                    };
                    self.set_acc_lo(i, r as u16);
                    out[i] = r.clamp(-32768, 32767) as i16 as u16;
                }
            }
            0x14 => {
                // VADDC
                let mut co = 0;
                for i in 0..8 {
                    let r = s[i] as u32 + t[i] as u32;
                    self.set_acc_lo(i, r as u16);
                    out[i] = r as u16;
                    co |= ((r >> 16) & 1) << i;
                }
                self.vco = co as u16;
            }
            0x15 => {
                // VSUBC
                let mut co = 0u16;
                for i in 0..8 {
                    let r = s[i] as i32 - t[i] as i32;
                    self.set_acc_lo(i, r as u16);
                    out[i] = r as u16;
                    co |= ((r < 0) as u16) << i | ((r != 0) as u16) << (8 + i);
                }
                self.vco = co;
            }
            0x1D => {
                // VSAR: a slice of the accumulator selected by the element field.
                out = match e {
                    8 => self.acc.hi,
                    9 => self.acc.md,
                    10 => self.acc.lo,
                    _ => [0; 8],
                };
            }
            0x20..=0x23 => {
                // VLT, VEQ, VNE, VGE
                let mut cc = 0u16;
                for i in 0..8 {
                    let (sv, tv) = (s[i] as i16, t[i] as i16);
                    let flag = match op {
                        0x20 => sv < tv || (sv == tv && self.n(i) && self.c(i)),
                        0x21 => sv == tv && !self.n(i),
                        0x22 => sv != tv || (sv == tv && self.n(i)),
                        _ => sv > tv || (sv == tv && !(self.n(i) && self.c(i))),
                    };
                    cc |= (flag as u16) << i;
                    let r = if flag { s[i] } else { t[i] };
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
                self.vcc = cc;
                self.vco = 0;
            }
            0x24 => {
                // VCL
                for i in 0..8 {
                    let (sv, tv) = (s[i], t[i]);
                    let r;
                    if self.c(i) {
                        if !self.n(i) {
                            let sum = sv as u32 + tv as u32;
                            let carry = sum > 0xFFFF;
                            let low_zero = sum & 0xFFFF == 0;
                            let le = if self.ce(i) {
                                low_zero || !carry
                            } else {
                                low_zero && !carry
                            };
                            Self::set_flag(&mut self.vcc, i, le);
                        }
                        r = if self.le(i) { tv.wrapping_neg() } else { sv };
                    } else {
                        if !self.n(i) {
                            Self::set_flag(&mut self.vcc, 8 + i, sv >= tv);
                        }
                        r = if self.ge(i) { tv } else { sv };
                    }
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
                self.vco = 0;
                self.vce = 0;
            }
            0x25 => {
                // VCH
                let (mut co, mut cc, mut ce) = (0u16, 0u16, 0u8);
                for i in 0..8 {
                    let (sv, tv) = (s[i] as i16 as i32, t[i] as i16 as i32);
                    let r;
                    if (sv ^ tv) < 0 {
                        let sum = sv + tv;
                        let le = sum <= 0;
                        let ge = tv < 0;
                        let e_ = sum == -1;
                        co |= 1 << i | ((sum != 0 && !e_) as u16) << (8 + i);
                        ce |= (e_ as u8) << i;
                        cc |= (le as u16) << i | (ge as u16) << (8 + i);
                        r = if le { (-tv) as u16 } else { s[i] };
                    } else {
                        let diff = sv - tv;
                        let le = tv < 0;
                        let ge = diff >= 0;
                        co |= ((diff != 0) as u16) << (8 + i);
                        cc |= (le as u16) << i | (ge as u16) << (8 + i);
                        r = if ge { t[i] } else { s[i] };
                    }
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
                self.vco = co;
                self.vcc = cc;
                self.vce = ce;
            }
            0x26 => {
                // VCR
                let mut cc = 0u16;
                for i in 0..8 {
                    let (sv, tv) = (s[i] as i16 as i32, t[i] as i16 as i32);
                    let r;
                    if (sv ^ tv) < 0 {
                        let ge = tv < 0;
                        let le = sv + tv < 0; // sv + tv + 1 <= 0
                        cc |= (le as u16) << i | (ge as u16) << (8 + i);
                        r = if le { !t[i] } else { s[i] };
                    } else {
                        let le = tv < 0;
                        let ge = sv - tv >= 0;
                        cc |= (le as u16) << i | (ge as u16) << (8 + i);
                        r = if ge { t[i] } else { s[i] };
                    }
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
                self.vcc = cc;
                self.vco = 0;
                self.vce = 0;
            }
            0x27 => {
                // VMRG
                for i in 0..8 {
                    let r = if self.le(i) { s[i] } else { t[i] };
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
                self.vco = 0;
            }
            0x28..=0x2D => {
                for i in 0..8 {
                    let r = match op {
                        0x28 => s[i] & t[i],
                        0x29 => !(s[i] & t[i]),
                        0x2A => s[i] | t[i],
                        0x2B => !(s[i] | t[i]),
                        0x2C => s[i] ^ t[i],
                        _ => !(s[i] ^ t[i]),
                    };
                    self.set_acc_lo(i, r);
                    out[i] = r;
                }
            }
            0x30..=0x36 => {
                self.acc.lo = t;
                self.single_lane(op, e, vt, vs, vd);
                return;
            }
            0x37 | 0x3F => return, // VNOP, VNULL
            _ => {
                // The undefined opcodes: VD is cleared and the accumulator's low part takes VS + VT.
                for i in 0..8 {
                    self.set_acc_lo(i, s[i].wrapping_add(t[i]));
                }
            }
        }
        self.vpr[vd] = out;
    }
}
