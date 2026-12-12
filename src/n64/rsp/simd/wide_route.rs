//! The candidate on the `wide` crate (nr-99pa.12): one source, SIMD128 in the web build and NEON
//! or SSE natively, chosen when it is compiled.

use wide::{i16x8, u16x8};

use super::{BROADCAST, fields};
use crate::n64::rsp::vector::{Lanes, Vu};

const SHUFFLES: [[u16; 8]; 16] = {
    let mut table = [[0; 8]; 16];
    let mut e = 0;
    while e < 16 {
        let mut i = 0;
        while i < 8 {
            table[e][i] = BROADCAST[e][i] as u16;
            i += 1;
        }
        e += 1;
    }
    table
};

#[inline(always)]
fn load(lanes: &Lanes) -> u16x8 {
    u16x8::new(*lanes)
}

#[inline(always)]
fn signed(v: u16x8) -> i16x8 {
    wide::bytemuck::cast(v)
}

#[inline(always)]
fn unsigned(v: i16x8) -> u16x8 {
    wide::bytemuck::cast(v)
}

/// All ones in each lane whose top bit is set.
#[inline(always)]
fn sign(v: u16x8) -> u16x8 {
    unsigned(signed(v) >> 15)
}

/// hi:md as signed 32-bit values, clamped to 16 bits.
#[inline(always)]
fn clamp_signed(hi: u16x8, md: u16x8) -> u16x8 {
    let fits = hi.simd_eq(sign(md));
    fits.bitselect(md, sign(hi) ^ u16x8::splat(0x7FFF))
}

/// The low slice, unless hi:md does not fit a signed 16-bit value.
#[inline(always)]
fn clamp_low(hi: u16x8, md: u16x8, lo: u16x8) -> u16x8 {
    let fits = hi.simd_eq(sign(md));
    fits.bitselect(lo, !sign(hi))
}

#[derive(Clone, Copy)]
struct Acc {
    hi: u16x8,
    md: u16x8,
    lo: u16x8,
}

/// Adds the 48-bit value `(hi, md, lo)`, lane by lane. A comparison's mask is all ones where
/// true, so subtracting it adds the carry.
#[inline(always)]
fn add(a: Acc, hi: u16x8, md: u16x8, lo: u16x8) -> Acc {
    let low = a.lo + lo;
    let carry = low.simd_lt(lo);
    let mid = a.md + md;
    let carry_md = mid.simd_lt(md);
    let with = mid - carry;
    let carry_with = with.simd_lt(mid);
    Acc {
        hi: a.hi + hi - carry_md - carry_with,
        md: with,
        lo: low,
    }
}

pub(crate) fn execute(vu: &mut Vu, instr: u32) -> bool {
    let (op, e, vt, vs, vd) = fields(instr);
    if !matches!(op, 0x00 | 0x04 | 0x06 | 0x0D | 0x0E | 0x0F | 0x10 | 0x11) {
        return false;
    }
    let s = load(&vu.vpr[vs]);
    let t = load(&vu.vpr[vt]).shuffle(u16x8::new(SHUFFLES[e]));
    let acc = Acc {
        hi: load(&vu.acc.hi),
        md: load(&vu.acc.md),
        lo: load(&vu.acc.lo),
    };
    let zero = u16x8::splat(0);
    let (acc, out) = match op {
        0x00 => {
            // VMULF: twice the product plus 0x8000, held as three lanes.
            let (lo, hi) = signed(s).mul_keep_low_high(signed(t));
            let hi = unsigned(hi);
            let twice_lo = lo + lo;
            let twice_hi = (hi + hi) | (lo >> 15);
            let low = twice_lo + u16x8::splat(0x8000);
            let md = twice_hi - low.simd_lt(twice_lo);
            // Negative exactly when the product is below -0x4000.
            let small = signed(hi).simd_lt(i16x8::splat(-1));
            let edge = hi.simd_eq(u16x8::splat(0xFFFF)) & lo.simd_lt(u16x8::splat(0xC000));
            let negative = unsigned(small) | edge;
            (
                Acc {
                    hi: negative,
                    md,
                    lo: low,
                },
                clamp_signed(negative, md),
            )
        }
        0x04 => {
            // VMUDL
            let lo = s.mul_keep_high(t);
            (
                Acc {
                    hi: zero,
                    md: zero,
                    lo,
                },
                lo,
            )
        }
        0x06 => {
            // VMUDN: unsigned VS by signed VT.
            let (lo, high) = s.mul_keep_low_high(t);
            let md = high - (sign(t) & s);
            (
                Acc {
                    hi: sign(md),
                    md,
                    lo,
                },
                lo,
            )
        }
        0x0D => {
            // VMADM: signed VS by unsigned VT.
            let (lo, high) = s.mul_keep_low_high(t);
            let md = high - (sign(s) & t);
            let acc = add(acc, sign(md), md, lo);
            (acc, clamp_signed(acc.hi, acc.md))
        }
        0x0E => {
            // VMADN
            let (lo, high) = s.mul_keep_low_high(t);
            let md = high - (sign(t) & s);
            let acc = add(acc, sign(md), md, lo);
            (acc, clamp_low(acc.hi, acc.md, acc.lo))
        }
        0x0F => {
            // VMADH: the product sits 16 bits up.
            let (md, hi) = signed(s).mul_keep_low_high(signed(t));
            let mid = acc.md + md;
            let top = acc.hi + unsigned(hi) - mid.simd_lt(md);
            (
                Acc {
                    hi: top,
                    md: mid,
                    lo: acc.lo,
                },
                clamp_signed(top, mid),
            )
        }
        _ => {
            // VADD, VSUB with carry in: all ones in each lane whose carry is set.
            let bits = u16x8::new([1, 2, 4, 8, 16, 32, 64, 128]);
            let carry = signed((u16x8::splat(vu.vco) & bits).simd_ne(zero));
            vu.vco = 0;
            let (s, t) = (signed(s), signed(t));
            let (lo, out) = if op == 0x10 {
                let least = s.min(t).saturating_add(carry & i16x8::splat(1));
                (s + t - carry, least.saturating_add(s.max(t)))
            } else {
                let wrapped = t - carry;
                let saturated = t.saturating_sub(carry);
                // All ones where t + 1 did not fit, and one more is still to be taken.
                let short = saturated.simd_gt(wrapped);
                (
                    s - wrapped,
                    s.saturating_sub(saturated).saturating_add(short),
                )
            };
            (
                Acc {
                    lo: unsigned(lo),
                    ..acc
                },
                unsigned(out),
            )
        }
    };
    vu.acc.hi = acc.hi.to_array();
    vu.acc.md = acc.md.to_array();
    vu.acc.lo = acc.lo.to_array();
    vu.vpr[vd] = out.to_array();
    true
}
