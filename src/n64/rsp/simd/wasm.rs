//! The candidate on `core::arch::wasm32` (nr-99pa.12): SIMD128 intrinsics, the web build only.
//! Natively the reference runs.

use core::arch::wasm32::*;

use super::{BROADCAST, fields};
use crate::n64::rsp::vector::{Lanes, Vu};

#[inline(always)]
fn load(lanes: &Lanes) -> v128 {
    // SAFETY: eight u16 are the 16 readable bytes of a v128, and the load takes any alignment.
    unsafe { v128_load(lanes.as_ptr().cast()) }
}

#[inline(always)]
fn store(lanes: &mut Lanes, v: v128) {
    // SAFETY: as `load`, writable.
    unsafe { v128_store(lanes.as_mut_ptr().cast(), v) }
}

/// The byte shuffle of each element field.
const SHUFFLES: [[u8; 16]; 16] = {
    let mut table = [[0; 16]; 16];
    let mut e = 0;
    while e < 16 {
        let mut i = 0;
        while i < 16 {
            table[e][i] = BROADCAST[e][i / 2] * 2 + (i & 1) as u8;
            i += 1;
        }
        e += 1;
    }
    table
};

/// The low and high halves of eight 32-bit products held as two vectors of four.
#[inline(always)]
fn halves(low: v128, high: v128) -> (v128, v128) {
    (
        i16x8_shuffle::<0, 2, 4, 6, 8, 10, 12, 14>(low, high),
        i16x8_shuffle::<1, 3, 5, 7, 9, 11, 13, 15>(low, high),
    )
}

/// The high halves of the unsigned products.
#[inline(always)]
fn mulhi_unsigned(s: v128, t: v128) -> v128 {
    halves(u32x4_extmul_low_u16x8(s, t), u32x4_extmul_high_u16x8(s, t)).1
}

/// hi:md as signed 32-bit values, clamped to 16 bits.
#[inline(always)]
fn clamp_signed(hi: v128, md: v128) -> v128 {
    i16x8_narrow_i32x4(
        i16x8_shuffle::<0, 8, 1, 9, 2, 10, 3, 11>(md, hi),
        i16x8_shuffle::<4, 12, 5, 13, 6, 14, 7, 15>(md, hi),
    )
}

/// The low slice, unless hi:md does not fit a signed 16-bit value.
#[inline(always)]
fn clamp_low(hi: v128, md: v128, lo: v128) -> v128 {
    let fits = i16x8_eq(hi, i16x8_shr(md, 15));
    v128_bitselect(lo, v128_not(i16x8_shr(hi, 15)), fits)
}

struct Acc {
    hi: v128,
    md: v128,
    lo: v128,
}

/// Adds the 48-bit value `(hi, md, lo)`, lane by lane. A comparison's mask is -1 where true, so
/// subtracting it adds the carry.
#[inline(always)]
fn add(a: Acc, hi: v128, md: v128, lo: v128) -> Acc {
    let low = i16x8_add(a.lo, lo);
    let carry = u16x8_lt(low, lo);
    let mid = i16x8_add(a.md, md);
    let carry_md = u16x8_lt(mid, md);
    let with = i16x8_sub(mid, carry);
    let carry_with = u16x8_lt(with, mid);
    Acc {
        hi: i16x8_sub(i16x8_sub(i16x8_add(a.hi, hi), carry_md), carry_with),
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
    // SAFETY: a table entry is 16 readable bytes.
    let shuffle = unsafe { v128_load(SHUFFLES[e].as_ptr().cast()) };
    let t = i8x16_swizzle(load(&vu.vpr[vt]), shuffle);
    let acc = Acc {
        hi: load(&vu.acc.hi),
        md: load(&vu.acc.md),
        lo: load(&vu.acc.lo),
    };
    let zero = i16x8_splat(0);
    let (acc, out) = match op {
        0x00 => {
            // VMULF
            let low = i32x4_extmul_low_i16x8(s, t);
            let high = i32x4_extmul_high_i16x8(s, t);
            let round = i32x4_splat(0x8000);
            let (lo, md) = halves(
                i32x4_add(i32x4_shl(low, 1), round),
                i32x4_add(i32x4_shl(high, 1), round),
            );
            // Twice the product plus 0x8000 can be 2^31; it is negative exactly when the
            // product is below -0x4000.
            let limit = i32x4_splat(-0x4000);
            let hi = halves(i32x4_lt(low, limit), i32x4_lt(high, limit)).0;
            (Acc { hi, md, lo }, clamp_signed(hi, md))
        }
        0x04 => {
            // VMUDL
            let lo = mulhi_unsigned(s, t);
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
            let lo = i16x8_mul(s, t);
            let md = i16x8_sub(mulhi_unsigned(s, t), v128_and(i16x8_shr(t, 15), s));
            (
                Acc {
                    hi: i16x8_shr(md, 15),
                    md,
                    lo,
                },
                lo,
            )
        }
        0x0D => {
            // VMADM: signed VS by unsigned VT.
            let lo = i16x8_mul(s, t);
            let md = i16x8_sub(mulhi_unsigned(s, t), v128_and(i16x8_shr(s, 15), t));
            let acc = add(acc, i16x8_shr(md, 15), md, lo);
            let out = clamp_signed(acc.hi, acc.md);
            (acc, out)
        }
        0x0E => {
            // VMADN
            let lo = i16x8_mul(s, t);
            let md = i16x8_sub(mulhi_unsigned(s, t), v128_and(i16x8_shr(t, 15), s));
            let acc = add(acc, i16x8_shr(md, 15), md, lo);
            let out = clamp_low(acc.hi, acc.md, acc.lo);
            (acc, out)
        }
        0x0F => {
            // VMADH: the product sits 16 bits up.
            let (md, hi) = halves(i32x4_extmul_low_i16x8(s, t), i32x4_extmul_high_i16x8(s, t));
            let mid = i16x8_add(acc.md, md);
            let carry = u16x8_lt(mid, md);
            let top = i16x8_sub(i16x8_add(acc.hi, hi), carry);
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
            // VADD, VSUB with carry in: -1 in each lane whose carry is set.
            let bits = i16x8(1, 2, 4, 8, 16, 32, 64, 128);
            let carry = i16x8_ne(v128_and(i16x8_splat(vu.vco as i16), bits), zero);
            vu.vco = 0;
            let (lo, out) = if op == 0x10 {
                let least = i16x8_add_sat(i16x8_min(s, t), v128_and(carry, i16x8_splat(1)));
                (
                    i16x8_sub(i16x8_add(s, t), carry),
                    i16x8_add_sat(least, i16x8_max(s, t)),
                )
            } else {
                let wrapped = i16x8_sub(t, carry);
                let saturated = i16x8_sub_sat(t, carry);
                // -1 where t + 1 did not fit, and one more is still to be taken.
                let short = i16x8_gt(saturated, wrapped);
                (
                    i16x8_sub(s, wrapped),
                    i16x8_add_sat(i16x8_sub_sat(s, saturated), short),
                )
            };
            (Acc { lo, ..acc }, out)
        }
    };
    store(&mut vu.acc.hi, acc.hi);
    store(&mut vu.acc.md, acc.md);
    store(&mut vu.acc.lo, acc.lo);
    store(&mut vu.vpr[vd], out);
    true
}
