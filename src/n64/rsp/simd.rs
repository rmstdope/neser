//! The vector unit's SIMD route (nr-99pa.12), on the `fearless_simd` crate: one source, with the
//! instruction set picked from the crate's level (NEON or SSE/AVX natively, SIMD128 in the web
//! build). [`execute`] runs an instruction it has a SIMD form of and says so;
//! [`Vu::execute_scalar`], the reference, runs the rest. The fuzzer ([`super::fuzz`]) holds the
//! two to the same result, and the choice among four candidates is recorded in
//! `docs/n64/performance-architecture.md`, 8.1.1.

use fearless_simd::prelude::*;
use fearless_simd::{Level, dispatch, i16x8, u8x16, u16x8, u32x4};

use super::vector::{Lanes, Vu};

/// An instruction's fields: function, element (broadcast), VT, VS and VD.
fn fields(instr: u32) -> (u32, usize, usize, usize, usize) {
    (
        instr & 0x3F,
        (instr >> 21 & 0xF) as usize,
        (instr >> 16 & 31) as usize,
        (instr >> 11 & 31) as usize,
        (instr >> 6 & 31) as usize,
    )
}

/// For each element field, which lane of VT each lane reads.
const BROADCAST: [[u8; 8]; 16] = {
    let mut table = [[0; 8]; 16];
    let mut e = 0;
    while e < 16 {
        let mut i = 0;
        while i < 8 {
            table[e][i] = match e {
                0 | 1 => i,
                2 | 3 => (i & !1) | (e & 1),
                4..=7 => (i & !3) | (e & 3),
                _ => e & 7,
            } as u8;
            i += 1;
        }
        e += 1;
    }
    table
};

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

#[inline(always)]
fn load<S: Simd>(simd: S, lanes: &Lanes) -> u16x8<S> {
    u16x8::from_slice(simd, lanes)
}

#[inline(always)]
fn signed<S: Simd>(v: u16x8<S>) -> i16x8<S> {
    v.bitcast()
}

#[inline(always)]
fn unsigned<S: Simd>(v: i16x8<S>) -> u16x8<S> {
    v.bitcast()
}

/// All ones in each lane whose top bit is set.
#[inline(always)]
fn sign<S: Simd>(simd: S, v: u16x8<S>) -> u16x8<S> {
    unsigned(simd.shr_i16x8(signed(v), 15))
}

// `halves` reads the low half of a 32-bit lane as the even 16-bit lane.
const _: () = assert!(cfg!(target_endian = "little"));

/// The low and high halves of eight 32-bit products held as two vectors of four.
#[inline(always)]
fn halves<S: Simd>(simd: S, low: u32x4<S>, high: u32x4<S>) -> (u16x8<S>, u16x8<S>) {
    let (low, high): (u16x8<S>, u16x8<S>) = (low.bitcast(), high.bitcast());
    (
        simd.unzip_low_u16x8(low, high),
        simd.unzip_high_u16x8(low, high),
    )
}

#[inline(always)]
fn unsigned_product<S: Simd>(simd: S, s: u16x8<S>, t: u16x8<S>) -> (u16x8<S>, u16x8<S>) {
    let (low, high) = simd.widening_mul_u16x8(s, t);
    halves(simd, low, high)
}

#[inline(always)]
fn signed_product<S: Simd>(simd: S, s: u16x8<S>, t: u16x8<S>) -> (u16x8<S>, u16x8<S>) {
    let (low, high) = simd.widening_mul_i16x8(signed(s), signed(t));
    halves(simd, low.bitcast(), high.bitcast())
}

/// A mask's all-ones lanes as a vector.
#[inline(always)]
fn ones<S: Simd>(simd: S, mask: fearless_simd::mask16x8<S>) -> u16x8<S> {
    unsigned(simd.to_vector_mask16x8(mask))
}

/// hi:md as signed 32-bit values, clamped to 16 bits.
#[inline(always)]
fn clamp_signed<S: Simd>(simd: S, hi: u16x8<S>, md: u16x8<S>) -> u16x8<S> {
    let fits = simd.simd_eq_u16x8(hi, sign(simd, md));
    let limit = sign(simd, hi) ^ u16x8::splat(simd, 0x7FFF);
    simd.select_u16x8(fits, md, limit)
}

/// The low slice, unless hi:md does not fit a signed 16-bit value.
#[inline(always)]
fn clamp_low<S: Simd>(simd: S, hi: u16x8<S>, md: u16x8<S>, lo: u16x8<S>) -> u16x8<S> {
    let fits = simd.simd_eq_u16x8(hi, sign(simd, md));
    simd.select_u16x8(fits, lo, !sign(simd, hi))
}

#[derive(Clone, Copy)]
struct Acc<S: Simd> {
    hi: u16x8<S>,
    md: u16x8<S>,
    lo: u16x8<S>,
}

/// Adds the 48-bit value `(hi, md, lo)`, lane by lane.
#[inline(always)]
fn add<S: Simd>(simd: S, a: Acc<S>, hi: u16x8<S>, md: u16x8<S>, lo: u16x8<S>) -> Acc<S> {
    let low = a.lo + lo;
    let carry = ones(simd, simd.simd_lt_u16x8(low, lo));
    let mid = a.md + md;
    let carry_md = ones(simd, simd.simd_lt_u16x8(mid, md));
    let with = mid - carry;
    let carry_with = ones(simd, simd.simd_lt_u16x8(with, mid));
    Acc {
        hi: a.hi + hi - carry_md - carry_with,
        md: with,
        lo: low,
    }
}

#[inline(always)]
fn route<S: Simd>(simd: S, vu: &mut Vu, op: u32, e: usize, vt: usize, vs: usize, vd: usize) {
    let s = load(simd, &vu.vpr[vs]);
    let shuffle = u8x16::from_slice(simd, &SHUFFLES[e]);
    let t = simd.swizzle_dyn_u16x8(load(simd, &vu.vpr[vt]), shuffle);
    let acc = Acc {
        hi: load(simd, &vu.acc.hi),
        md: load(simd, &vu.acc.md),
        lo: load(simd, &vu.acc.lo),
    };
    let zero = u16x8::splat(simd, 0);
    let (acc, out) = match op {
        0x00 => {
            // VMULF: twice the product plus 0x8000, held as three lanes.
            let (lo, hi) = signed_product(simd, s, t);
            let twice_lo = lo + lo;
            let twice_hi = (hi + hi) | simd.shr_u16x8(lo, 15);
            let low = twice_lo + u16x8::splat(simd, 0x8000);
            let md = twice_hi - ones(simd, simd.simd_lt_u16x8(low, twice_lo));
            // Negative exactly when the product is below -0x4000.
            let small = ones(simd, simd.simd_lt_i16x8(signed(hi), i16x8::splat(simd, -1)));
            let edge = ones(simd, simd.simd_eq_u16x8(hi, u16x8::splat(simd, 0xFFFF)))
                & ones(simd, simd.simd_lt_u16x8(lo, u16x8::splat(simd, 0xC000)));
            let negative = small | edge;
            (
                Acc {
                    hi: negative,
                    md,
                    lo: low,
                },
                clamp_signed(simd, negative, md),
            )
        }
        0x04 => {
            // VMUDL
            let lo = unsigned_product(simd, s, t).1;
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
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, t) & s);
            (
                Acc {
                    hi: sign(simd, md),
                    md,
                    lo,
                },
                lo,
            )
        }
        0x0D => {
            // VMADM: signed VS by unsigned VT.
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, s) & t);
            let acc = add(simd, acc, sign(simd, md), md, lo);
            (acc, clamp_signed(simd, acc.hi, acc.md))
        }
        0x0E => {
            // VMADN
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, t) & s);
            let acc = add(simd, acc, sign(simd, md), md, lo);
            (acc, clamp_low(simd, acc.hi, acc.md, acc.lo))
        }
        0x0F => {
            // VMADH: the product sits 16 bits up.
            let (md, hi) = signed_product(simd, s, t);
            let mid = acc.md + md;
            let top = acc.hi + hi - ones(simd, simd.simd_lt_u16x8(mid, md));
            (
                Acc {
                    hi: top,
                    md: mid,
                    lo: acc.lo,
                },
                clamp_signed(simd, top, mid),
            )
        }
        _ => {
            // VADD, VSUB with carry in: all ones in each lane whose carry is set.
            let bits = u16x8::from_slice(simd, &[1, 2, 4, 8, 16, 32, 64, 128]);
            let set = simd.simd_eq_u16x8(u16x8::splat(simd, vu.vco) & bits, zero);
            let carry = signed(!ones(simd, set));
            vu.vco = 0;
            let (s, t) = (signed(s), signed(t));
            let (lo, out) = if op == 0x10 {
                let one = i16x8::splat(simd, 1);
                let least = simd.saturating_add_i16x8(simd.min_i16x8(s, t), carry & one);
                (
                    s + t - carry,
                    simd.saturating_add_i16x8(least, simd.max_i16x8(s, t)),
                )
            } else {
                let wrapped = t - carry;
                let saturated = simd.saturating_sub_i16x8(t, carry);
                // All ones where t + 1 did not fit, and one more is still to be taken.
                let short = simd.to_vector_mask16x8(simd.simd_gt_i16x8(saturated, wrapped));
                (
                    s - wrapped,
                    simd.saturating_add_i16x8(simd.saturating_sub_i16x8(s, saturated), short),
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
    acc.hi.store_slice(&mut vu.acc.hi);
    acc.md.store_slice(&mut vu.acc.md);
    acc.lo.store_slice(&mut vu.acc.lo);
    out.store_slice(&mut vu.vpr[vd]);
}

pub(super) fn execute(vu: &mut Vu, instr: u32) -> bool {
    execute_at(Level::new(), vu, instr)
}

/// [`execute`] on the instruction set of `level`, so the fuzzer can run each one the host has.
#[inline(always)]
pub(super) fn execute_at(level: Level, vu: &mut Vu, instr: u32) -> bool {
    let (op, e, vt, vs, vd) = fields(instr);
    if !matches!(op, 0x00 | 0x04 | 0x06 | 0x0D | 0x0E | 0x0F | 0x10 | 0x11) {
        return false;
    }
    dispatch!(level, simd => route(simd, vu, op, e, vt, vs, vd));
    true
}
