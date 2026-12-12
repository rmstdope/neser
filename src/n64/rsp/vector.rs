//! The RSP's vector unit (COP2): 32 128-bit registers of eight 16-bit lanes, a 48-bit
//! accumulator per lane, and the VCO/VCC/VCE flag registers.
//!
//! Specification: n64brew `Reality Signal Processor/CPU Core`. Where that page is silent (the
//! clip and compare flag logic, the reciprocal tables, the undefined opcodes) the behaviour is
//! what nemu64-test observes on the console; ares is the implementation reference.
// The eight lanes are parallel arrays (`s`, `t`, `out`, the accumulator): indexing them together by
// lane is the clearest form, and a lane's flag updates sit beside its result.
#![allow(clippy::needless_range_loop, clippy::needless_late_init)]

/// For each broadcast element field value, which lane of VT each of the eight lanes reads.
fn broadcast(e: usize, lane: usize) -> usize {
    match e {
        0 | 1 => lane,
        2 | 3 => (lane & !1) | (e & 1),
        4..=7 => (lane & !3) | (e & 3),
        _ => e & 7,
    }
}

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

/// The eight 16-bit lanes of a vector register, lane 0 first, in the host's byte order: what a
/// host SIMD register holds. LWC2, SWC2 and the transfers see its big-endian bytes
/// ([`Vu::bytes`]).
pub type Lanes = [u16; 8];

/// The eight 48-bit accumulators as three planes of lanes (bits 47..32, 31..16 and 15..0), so
/// each slice is one vector register's worth.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Acc {
    pub hi: Lanes,
    pub md: Lanes,
    pub lo: Lanes,
}

impl Acc {
    /// Lane `i`'s accumulator, sign-extended from 48 bits.
    pub fn get(&self, i: usize) -> i64 {
        (self.hi[i] as i16 as i64) << 32 | (self.md[i] as i64) << 16 | self.lo[i] as i64
    }

    /// Lane `i`'s accumulator becomes the low 48 bits of `v`.
    pub fn set(&mut self, i: usize, v: i64) {
        self.hi[i] = (v >> 32) as u16;
        self.md[i] = (v >> 16) as u16;
        self.lo[i] = v as u16;
    }
}

/// A save state holds the registers as the console's big-endian bytes and the accumulators as
/// sign-extended integers, as it did before the registers were laid out for SIMD.
mod saved {
    use super::{Acc, Lanes};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub mod registers {
        use super::*;

        pub fn serialize<S: Serializer>(vpr: &[Lanes; 32], s: S) -> Result<S::Ok, S::Error> {
            vpr.map(super::super::to_bytes).serialize(s)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[Lanes; 32], D::Error> {
            <[[u8; 16]; 32]>::deserialize(d).map(|r| r.map(super::super::from_bytes))
        }
    }

    pub mod accumulators {
        use super::*;

        pub fn serialize<S: Serializer>(acc: &Acc, s: S) -> Result<S::Ok, S::Error> {
            std::array::from_fn::<i64, 8, _>(|i| acc.get(i)).serialize(s)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Acc, D::Error> {
            let mut acc = Acc::default();
            for (i, v) in <[i64; 8]>::deserialize(d)?.into_iter().enumerate() {
                acc.set(i, v);
            }
            Ok(acc)
        }
    }
}

fn to_bytes(lanes: Lanes) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (pair, lane) in bytes.chunks_exact_mut(2).zip(lanes) {
        pair.copy_from_slice(&lane.to_be_bytes());
    }
    bytes
}

fn from_bytes(bytes: [u8; 16]) -> Lanes {
    std::array::from_fn(|i| u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]]))
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vu {
    #[serde(with = "saved::registers")]
    pub(super) vpr: [Lanes; 32],
    #[serde(with = "saved::accumulators")]
    pub(super) acc: Acc,
    /// Bits 0..7: carry per lane; bits 8..15: not-equal per lane.
    pub vco: u16,
    /// Bits 0..7: the "less/equal" flag per lane; bits 8..15: the "greater/equal" flag.
    pub vcc: u16,
    pub vce: u8,
    div_in: i32,
    div_out: i16,
    div_dp: bool,
    /// The console's ROM tables: constant, so not part of a save state.
    #[serde(skip, default = "rcp_table")]
    rcp: [u16; 512],
    #[serde(skip, default = "rsq_table")]
    rsq: [u16; 512],
}

fn rcp_table() -> [u16; 512] {
    std::array::from_fn(|i| {
        // Entry 0 would need 17 bits: the console's ROM holds 0xFFFF (nemu64-test, RCP_DATA).
        if i == 0 {
            0xFFFF
        } else {
            ((((1u64 << 34) / (i as u64 + 512)) + 1) >> 8) as u16
        }
    })
}

fn rsq_table() -> [u16; 512] {
    std::array::from_fn(|i| {
        // The first 256 entries are for an even shift, the last 256 for an odd one.
        let a = if i < 256 {
            i as u64 + 256
        } else {
            (((i - 256) as u64) << 1) + 512
        };
        let mut b: u64 = 1 << 17;
        let mut inc = 512u64;
        while inc != 0 {
            while a * (b + inc) * (b + inc) < (1u64 << 44) {
                b += inc;
            }
            inc >>= 1;
        }
        (b >> 1) as u16
    })
}

impl Default for Vu {
    fn default() -> Self {
        Self::new()
    }
}

impl Vu {
    pub fn new() -> Self {
        Self {
            vpr: [[0; 8]; 32],
            acc: Acc::default(),
            vco: 0,
            vcc: 0,
            vce: 0,
            div_in: 0,
            div_out: 0,
            div_dp: false,
            rcp: rcp_table(),
            rsq: rsq_table(),
        }
    }

    pub fn lane(&self, r: usize, i: usize) -> u16 {
        self.vpr[r][i]
    }

    pub fn set_lane(&mut self, r: usize, i: usize, v: u16) {
        self.vpr[r][i] = v;
    }

    /// Register `r` as the console's bytes: lane `i` is bytes `2i`, `2i + 1`, high byte first.
    pub fn bytes(&self, r: usize) -> [u8; 16] {
        to_bytes(self.vpr[r])
    }

    pub fn set_bytes(&mut self, r: usize, bytes: [u8; 16]) {
        self.vpr[r] = from_bytes(bytes);
    }

    /// Lane `i`'s 48-bit accumulator, sign-extended.
    #[cfg(test)]
    pub fn acc(&self, i: usize) -> i64 {
        self.acc.get(i)
    }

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

    /// VCO, VCC (16 bits) or VCE (8 bits) for CFC2.
    pub fn control(&self, index: usize) -> u16 {
        match index & 3 {
            0 => self.vco,
            1 => self.vcc,
            _ => self.vce as u16,
        }
    }

    pub fn set_control(&mut self, index: usize, v: u16) {
        match index & 3 {
            0 => self.vco = v,
            1 => self.vcc = v,
            _ => self.vce = v as u8,
        }
    }

    /// Executes a COP2 computational instruction (bit 25 set), on the SIMD route where it has
    /// one.
    pub fn execute(&mut self, instr: u32) {
        if !super::simd::execute(self, instr) {
            self.execute_scalar(instr);
        }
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
                self.single_lane(op, e, vt, vs, vd, &t);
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

    fn set_acc_lo(&mut self, i: usize, v: u16) {
        self.acc.lo[i] = v;
    }

    /// VMOV, VRCP*, VRSQ*: one lane in, one lane out.
    fn single_lane(&mut self, op: u32, e: usize, vt: usize, de: usize, vd: usize, t: &[u16; 8]) {
        let de = de & 7;
        // VMOV picks the lane by the broadcast table; the reciprocals by the element field's low bits.
        let se = if op == 0x33 { broadcast(e, de) } else { e & 7 };
        let input16 = self.lane(vt, se);
        self.acc.lo = *t;
        match op {
            0x33 => self.set_lane(vd, de, input16),
            0x32 | 0x36 => {
                self.div_in = input16 as i16 as i32;
                self.div_dp = true;
                let out = self.div_out as u16;
                self.set_lane(vd, de, out);
            }
            _ => {
                let rsq = op >= 0x34;
                let double = op & 3 == 1 && self.div_dp;
                let input = if double {
                    (self.div_in << 16) | input16 as i32
                } else {
                    input16 as i16 as i32
                };
                let r = self.reciprocal(input, rsq);
                self.div_dp = false;
                self.div_out = (r >> 16) as i16;
                self.set_lane(vd, de, r as u16);
            }
        }
    }

    fn reciprocal(&self, input: i32, rsq: bool) -> i32 {
        let value = input as u32;
        if value == 0 {
            return 0x7FFF_FFFF;
        }
        if value == 0xFFFF_8000 {
            return 0xFFFF_0000u32 as i32;
        }
        // Above -32768 the magnitude is the plain negation; below it, the ones' complement.
        let adjusted = if value > 0xFFFF_8000 {
            value - 1
        } else {
            value
        };
        let negative = (adjusted as i32) < 0;
        let positive = if negative { !adjusted } else { adjusted };
        let shift = positive.leading_zeros() + 1;
        let r = if rsq {
            let index = (positive.wrapping_shl(shift) >> 24 | ((shift & 1) << 8)) as usize;
            (0x4000_0000 | ((self.rsq[index] as u32) << 14)) >> ((32 - shift) >> 1)
        } else {
            let index = (positive.wrapping_shl(shift) >> 23) as usize;
            (0x4000_0000 | ((self.rcp[index] as u32) << 14)) >> (32 - shift)
        };
        (if negative { !r } else { r }) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(op: u32, vt: u32, vs: u32, vd: u32) -> u32 {
        0x4A00_0000 | vt << 16 | vs << 11 | vd << 6 | op
    }

    fn set(vu: &mut Vu, r: usize, v: [u16; 8]) {
        for (i, x) in v.iter().enumerate() {
            vu.set_lane(r, i, *x);
        }
    }

    #[test]
    fn vmadn_adds_to_the_accumulator_and_clamps_to_the_low_slice() {
        let mut vu = Vu::new();
        set(&mut vu, 1, [0xFFFF; 8]);
        set(&mut vu, 2, [0x7FFF; 8]);
        // hi 0, mid 0x7FFF: already past what the low slice can show
        for i in 0..8 {
            vu.acc.set(i, 0x0000_7FFF_0000);
        }
        vu.execute(op(0x0E, 2, 1, 3));
        assert_eq!(vu.lane(3, 0), 0xFFFF, "overflowed: clamps to 0xFFFF");
        assert_eq!(vu.acc(0), 0x0000_7FFF_0000 + 0xFFFF * 0x7FFF);
    }

    #[test]
    fn vch_flags_opposite_signs_and_vcl_uses_them_to_clip() {
        let mut vu = Vu::new();
        set(&mut vu, 1, [5, 5, 0xFFFB, 0, 0, 0, 0, 0]); // vs
        set(&mut vu, 2, [0xFFFB, 5, 5, 0, 0, 0, 0, 0]); // vt
        vu.execute(op(0x25, 2, 1, 3));
        assert_eq!(vu.vco & 1, 1, "lane 0: signs differ -> carry");
        assert_eq!(vu.vco >> 1 & 1, 0, "lane 1: same sign -> no carry");
        assert_eq!(vu.vce & 1, 0);
        assert_eq!(vu.lane(3, 0), 5, "5 + -5 == 0: le set, result is -vt = 5");
        vu.execute(op(0x24, 2, 1, 4));
        assert_eq!((vu.vco, vu.vce), (0, 0), "VCL clears the flags");
    }
}
