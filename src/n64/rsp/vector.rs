//! The RSP's vector unit (COP2): 32 128-bit registers of eight 16-bit lanes, a 48-bit
//! accumulator per lane, and the VCO/VCC/VCE flag registers.
//!
//! Specification: n64brew `Reality Signal Processor/CPU Core`. Where that page is silent (the
//! clip and compare flag logic, the reciprocal tables, the undefined opcodes) the behaviour is
//! what nemu64-test observes on the console; ares is the implementation reference.
/// For each broadcast element field value, which lane of VT each of the eight lanes reads.
pub(super) fn broadcast(e: usize, lane: usize) -> usize {
    match e {
        0 | 1 => lane,
        2 | 3 => (lane & !1) | (e & 1),
        4..=7 => (lane & !3) | (e & 3),
        _ => e & 7,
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
    for (pair, lane) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(lanes) {
        *pair = lane.to_be_bytes();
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

    /// One byte of register `r`, as the console numbers them.
    pub fn byte(&self, r: usize, b: usize) -> u8 {
        (self.vpr[r][b >> 1] >> Self::shift(b)) as u8
    }

    /// Writes one byte of register `r`, leaving the other byte of its lane.
    pub fn set_byte(&mut self, r: usize, b: usize, v: u8) {
        let lane = &mut self.vpr[r][b >> 1];
        *lane = *lane & !(0xFF << Self::shift(b)) | (v as u16) << Self::shift(b);
    }

    /// Where byte `b` sits in its lane: the even byte is the high one.
    fn shift(b: usize) -> u32 {
        8 * (!b as u32 & 1)
    }

    #[cfg(test)]
    pub fn set_bytes(&mut self, r: usize, bytes: [u8; 16]) {
        self.vpr[r] = from_bytes(bytes);
    }

    /// Lane `i`'s 48-bit accumulator, sign-extended.
    #[cfg(test)]
    pub fn acc(&self, i: usize) -> i64 {
        self.acc.get(i)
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

    /// Executes a COP2 computational instruction (bit 25 set), on the SIMD route.
    pub fn execute(&mut self, instr: u32) {
        super::simd::execute(self, instr);
    }

    /// VMOV, VRCP*, VRSQ*: one lane in, one lane out. The accumulator's low plane, which takes
    /// the broadcast VT, is the caller's.
    pub(super) fn single_lane(&mut self, op: u32, e: usize, vt: usize, de: usize, vd: usize) {
        let de = de & 7;
        // VMOV picks the lane by the broadcast table; the reciprocals by the element field's low bits.
        let se = if op == 0x33 { broadcast(e, de) } else { e & 7 };
        let input16 = self.lane(vt, se);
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
