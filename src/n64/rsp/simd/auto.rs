//! The candidate with no SIMD library (nr-99pa.12): plain eight-lane array loops over the lane
//! layout, without branches, for LLVM to vectorise.

use super::{BROADCAST, fields};
use crate::n64::rsp::vector::{Acc, Lanes, Vu};

/// hi:md as a signed 32-bit value, clamped to 16 bits.
#[inline(always)]
fn clamp_signed(hi: u16, md: u16) -> u16 {
    (((hi as u32) << 16 | md as u32) as i32).clamp(-32768, 32767) as u16
}

/// The low slice, unless hi:md does not fit a signed 16-bit value.
#[inline(always)]
fn clamp_low(hi: u16, md: u16, lo: u16) -> u16 {
    if hi as i16 == (md as i16) >> 15 {
        lo
    } else {
        !(((hi as i16) >> 15) as u16)
    }
}

/// Adds the 48-bit value `(phi, pmd, plo)` to lane `i`'s accumulator.
#[inline(always)]
fn add(acc: &mut Acc, i: usize, phi: u16, pmd: u16, plo: u16) {
    let lo = acc.lo[i] as u32 + plo as u32;
    let md = acc.md[i] as u32 + pmd as u32 + (lo >> 16);
    acc.lo[i] = lo as u16;
    acc.md[i] = md as u16;
    acc.hi[i] = acc.hi[i].wrapping_add(phi).wrapping_add((md >> 16) as u16);
}

#[inline(always)]
fn sign(p: i32) -> u16 {
    (p >> 31) as u16
}

pub(crate) fn execute(vu: &mut Vu, instr: u32) -> bool {
    let (op, e, vt, vs, vd) = fields(instr);
    if !matches!(op, 0x00 | 0x04 | 0x06 | 0x0D | 0x0E | 0x0F | 0x10 | 0x11) {
        return false;
    }
    let s = vu.vpr[vs];
    let from = vu.vpr[vt];
    let t: Lanes = std::array::from_fn(|i| from[BROADCAST[e][i] as usize & 7]);
    let mut acc = vu.acc;
    let mut out = [0u16; 8];
    match op {
        0x00 => {
            // VMULF
            for i in 0..8 {
                let p = (s[i] as i16 as i32) * (t[i] as i16 as i32);
                // Twice the product plus 0x8000 can be 2^31, so bit 31 is not its sign; it is
                // negative exactly when the product is below -0x4000.
                let v = (p as u32).wrapping_mul(2).wrapping_add(0x8000);
                acc.lo[i] = v as u16;
                acc.md[i] = (v >> 16) as u16;
                acc.hi[i] = if p < -0x4000 { 0xFFFF } else { 0 };
                out[i] = clamp_signed(acc.hi[i], acc.md[i]);
            }
        }
        0x04 => {
            // VMUDL
            for i in 0..8 {
                let p = (s[i] as u32 * t[i] as u32) >> 16;
                acc.lo[i] = p as u16;
                acc.md[i] = 0;
                acc.hi[i] = 0;
                out[i] = p as u16;
            }
        }
        0x06 => {
            // VMUDN: the low slice of a 32-bit product always fits.
            for i in 0..8 {
                let p = (s[i] as i32) * (t[i] as i16 as i32);
                acc.lo[i] = p as u16;
                acc.md[i] = (p >> 16) as u16;
                acc.hi[i] = sign(p);
                out[i] = p as u16;
            }
        }
        0x0D => {
            // VMADM
            for i in 0..8 {
                let p = (s[i] as i16 as i32) * (t[i] as i32);
                add(&mut acc, i, sign(p), (p >> 16) as u16, p as u16);
                out[i] = clamp_signed(acc.hi[i], acc.md[i]);
            }
        }
        0x0E => {
            // VMADN
            for i in 0..8 {
                let p = (s[i] as i32) * (t[i] as i16 as i32);
                add(&mut acc, i, sign(p), (p >> 16) as u16, p as u16);
                out[i] = clamp_low(acc.hi[i], acc.md[i], acc.lo[i]);
            }
        }
        0x0F => {
            // VMADH: the product sits 16 bits up.
            for i in 0..8 {
                let p = (s[i] as i16 as i32) * (t[i] as i16 as i32);
                let mid = ((acc.hi[i] as u32) << 16 | acc.md[i] as u32).wrapping_add(p as u32);
                acc.md[i] = mid as u16;
                acc.hi[i] = (mid >> 16) as u16;
                out[i] = clamp_signed(acc.hi[i], acc.md[i]);
            }
        }
        _ => {
            // VADD, VSUB with carry in
            for i in 0..8 {
                let c = (vu.vco >> i & 1) as i32;
                let (a, b) = (s[i] as i16 as i32, t[i] as i16 as i32);
                let r = if op == 0x10 { a + b + c } else { a - b - c };
                acc.lo[i] = r as u16;
                out[i] = r.clamp(-32768, 32767) as u16;
            }
            vu.vco = 0;
        }
    }
    vu.acc = acc;
    vu.vpr[vd] = out;
    true
}
