//! The vector unit's SIMD route (nr-99pa.12), on the `fearless_simd` crate: one source, with the
//! instruction set picked from the crate's level (NEON or SSE/AVX natively, SIMD128 in the web
//! build). [`execute`] runs every COP2 computational instruction. The fuzzer ([`super::fuzz`])
//! holds it to the scalar reference ([`super::reference`], tests only), and the choice among four
//! candidates is recorded in `docs/n64/performance-architecture.md`, 8.1.1.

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

/// The unsigned clamp of VMULU and VMACU: hi:md below zero gives 0, above 0x7FFF gives 0xFFFF.
#[inline(always)]
fn clamp_unsigned<S: Simd>(simd: S, hi: u16x8<S>, md: u16x8<S>) -> u16x8<S> {
    let above = !ones(simd, simd.simd_eq_u16x8(hi, u16x8::splat(simd, 0))) | sign(simd, md);
    (md | above) & !sign(simd, hi)
}

/// `a` in the lanes where `when` is all ones, `b` where it is zero.
#[inline(always)]
fn pick<S: Simd>(when: u16x8<S>, a: u16x8<S>, b: u16x8<S>) -> u16x8<S> {
    (when & a) | (!when & b)
}

/// All ones in lane `i` where bit `i` of a flag register is set.
#[inline(always)]
fn flags<S: Simd>(simd: S, bits: u16) -> u16x8<S> {
    let lane = u16x8::from_slice(simd, &[1, 2, 4, 8, 16, 32, 64, 128]);
    let clear = simd.simd_eq_u16x8(u16x8::splat(simd, bits) & lane, u16x8::splat(simd, 0));
    !ones(simd, clear)
}

/// Bit `i` set where lane `i`, all ones or zero, is all ones.
#[inline(always)]
fn bits<S: Simd>(simd: S, v: u16x8<S>) -> u16 {
    simd.to_bitmask_mask16x8(simd.from_vector_mask16x8(signed(v))) as u16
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
    if matches!(op, 0x37 | 0x3F) {
        return; // VNOP, VNULL
    }
    let s = load(simd, &vu.vpr[vs]);
    let shuffle = u8x16::from_slice(simd, &SHUFFLES[e]);
    let t = simd.swizzle_dyn_u16x8(load(simd, &vu.vpr[vt]), shuffle);
    if matches!(op, 0x30..=0x36) {
        // VMOV, VRCP*, VRSQ*: one lane, out of a table for the reciprocals.
        t.store_slice(&mut vu.acc.lo);
        vu.single_lane(op, e, vt, vs, vd);
        return;
    }
    let mut acc = Acc {
        hi: load(simd, &vu.acc.hi),
        md: load(simd, &vu.acc.md),
        lo: load(simd, &vu.acc.lo),
    };
    let zero = u16x8::splat(simd, 0);
    let out = match op {
        0x00 | 0x01 | 0x08 | 0x09 => {
            // VMULF, VMULU, VMACF, VMACU: twice the signed product, rounded or accumulated.
            let (lo, hi) = signed_product(simd, s, t);
            let base = if op < 8 {
                Acc {
                    hi: zero,
                    md: zero,
                    lo: u16x8::splat(simd, 0x8000),
                }
            } else {
                acc
            };
            let md = (hi + hi) | simd.shr_u16x8(lo, 15);
            acc = add(simd, base, sign(simd, hi), md, lo + lo);
            if op & 1 == 0 {
                clamp_signed(simd, acc.hi, acc.md)
            } else {
                clamp_unsigned(simd, acc.hi, acc.md)
            }
        }
        0x02 | 0x0A => {
            // VRNDP, VRNDN: add VT, 16 bits up for an odd VS field, to the accumulators of one
            // sign.
            let negative = sign(simd, acc.hi);
            let take = if op == 0x02 { !negative } else { negative };
            let high = sign(simd, t) & take;
            let t = t & take;
            acc = if vs & 1 != 0 {
                add(simd, acc, high, t, zero)
            } else {
                add(simd, acc, high, high, t)
            };
            clamp_signed(simd, acc.hi, acc.md)
        }
        0x03 => {
            // VMULQ: the product, plus 31 when negative, sits 16 bits up.
            let (lo, hi) = signed_product(simd, s, t);
            let low = lo + (sign(simd, hi) & u16x8::splat(simd, 31));
            let high = hi - ones(simd, simd.simd_lt_u16x8(low, lo));
            acc = Acc {
                hi: high,
                md: low,
                lo: zero,
            };
            // Half of it, clamped, without its low four bits.
            let half = simd.shr_u16x8(low, 1) | simd.shl_u16x8(high, 15);
            clamp_signed(simd, high, half) & u16x8::splat(simd, 0xFFF0)
        }
        0x04 => {
            // VMUDL
            let lo = unsigned_product(simd, s, t).1;
            acc = Acc {
                hi: zero,
                md: zero,
                lo,
            };
            lo
        }
        0x05 => {
            // VMUDM: signed VS by unsigned VT.
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, s) & t);
            acc = Acc {
                hi: sign(simd, md),
                md,
                lo,
            };
            md
        }
        0x06 => {
            // VMUDN: unsigned VS by signed VT.
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, t) & s);
            acc = Acc {
                hi: sign(simd, md),
                md,
                lo,
            };
            lo
        }
        0x07 => {
            // VMUDH: the signed product sits 16 bits up.
            let (md, hi) = signed_product(simd, s, t);
            acc = Acc { hi, md, lo: zero };
            clamp_signed(simd, hi, md)
        }
        0x0B => {
            // VMACQ: nudge the accumulator by 0x20_0000 towards zero when its bit 21 is clear.
            let negative = sign(simd, acc.hi);
            let small = ones(simd, simd.simd_eq_u16x8(acc.hi, zero))
                & ones(simd, simd.simd_lt_u16x8(acc.md, u16x8::splat(simd, 0x40)));
            let bit = acc.md & u16x8::splat(simd, 0x20);
            let clear = ones(simd, simd.simd_eq_u16x8(bit, zero));
            let up = clear & negative;
            let down = clear & !negative & !small;
            let md = (up & u16x8::splat(simd, 0x20)) | (down & u16x8::splat(simd, 0xFFE0));
            acc = add(simd, acc, down, md, zero);
            // Bits 32..17, clamped, without the low four.
            let half = simd.shr_u16x8(acc.md, 1) | simd.shl_u16x8(acc.hi, 15);
            clamp_signed(simd, acc.hi, half) & u16x8::splat(simd, 0xFFF0)
        }
        0x0C => {
            // VMADL
            let product = unsigned_product(simd, s, t).1;
            acc = add(simd, acc, zero, zero, product);
            clamp_low(simd, acc.hi, acc.md, acc.lo)
        }
        0x0D => {
            // VMADM
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, s) & t);
            acc = add(simd, acc, sign(simd, md), md, lo);
            clamp_signed(simd, acc.hi, acc.md)
        }
        0x0E => {
            // VMADN
            let (lo, high) = unsigned_product(simd, s, t);
            let md = high - (sign(simd, t) & s);
            acc = add(simd, acc, sign(simd, md), md, lo);
            clamp_low(simd, acc.hi, acc.md, acc.lo)
        }
        0x0F => {
            // VMADH
            let (md, hi) = signed_product(simd, s, t);
            let mid = acc.md + md;
            acc.hi = acc.hi + hi - ones(simd, simd.simd_lt_u16x8(mid, md));
            acc.md = mid;
            clamp_signed(simd, acc.hi, mid)
        }
        0x10 => {
            // VADD with carry in: all ones in each lane whose carry is set.
            let carry = signed(flags(simd, vu.vco));
            vu.vco = 0;
            let (s, t) = (signed(s), signed(t));
            let one = i16x8::splat(simd, 1);
            let least = simd.saturating_add_i16x8(simd.min_i16x8(s, t), carry & one);
            acc.lo = unsigned(s + t - carry);
            unsigned(simd.saturating_add_i16x8(least, simd.max_i16x8(s, t)))
        }
        0x11 => {
            // VSUB with carry in.
            let carry = signed(flags(simd, vu.vco));
            vu.vco = 0;
            let (s, t) = (signed(s), signed(t));
            let wrapped = t - carry;
            let saturated = simd.saturating_sub_i16x8(t, carry);
            // All ones where t + 1 did not fit, and one more is still to be taken.
            let short = simd.to_vector_mask16x8(simd.simd_gt_i16x8(saturated, wrapped));
            acc.lo = unsigned(s - wrapped);
            unsigned(simd.saturating_add_i16x8(simd.saturating_sub_i16x8(s, saturated), short))
        }
        0x13 => {
            // VABS: VT, negated where VS is negative and cleared where VS is zero.
            let negative = sign(simd, s);
            let kept = !ones(simd, simd.simd_eq_u16x8(s, zero));
            let saturated = unsigned(simd.saturating_sub_i16x8(signed(zero), signed(t)));
            acc.lo = pick(negative, zero - t, t) & kept;
            pick(negative, saturated, t) & kept
        }
        0x14 => {
            // VADDC
            acc.lo = s + t;
            vu.vco = bits(simd, ones(simd, simd.simd_lt_u16x8(acc.lo, s)));
            acc.lo
        }
        0x15 => {
            // VSUBC
            let below = ones(simd, simd.simd_lt_u16x8(s, t));
            let unequal = !ones(simd, simd.simd_eq_u16x8(s, t));
            vu.vco = bits(simd, below) | bits(simd, unequal) << 8;
            acc.lo = s - t;
            acc.lo
        }
        0x1D => {
            // VSAR: a slice of the accumulator selected by the element field.
            match e {
                8 => acc.hi,
                9 => acc.md,
                10 => acc.lo,
                _ => zero,
            }
        }
        0x20..=0x23 => {
            // VLT, VEQ, VNE, VGE
            let (carry, not_equal) = (flags(simd, vu.vco), flags(simd, vu.vco >> 8));
            let equal = ones(simd, simd.simd_eq_u16x8(s, t));
            let flag = match op {
                0x20 => {
                    let less = ones(simd, simd.simd_lt_i16x8(signed(s), signed(t)));
                    less | (equal & not_equal & carry)
                }
                0x21 => equal & !not_equal,
                0x22 => !equal | not_equal,
                _ => {
                    let more = ones(simd, simd.simd_gt_i16x8(signed(s), signed(t)));
                    more | (equal & !(not_equal & carry))
                }
            };
            vu.vcc = bits(simd, flag);
            vu.vco = 0;
            acc.lo = pick(flag, s, t);
            acc.lo
        }
        0x24 => {
            // VCL: each lane updates one of its two VCC flags, or neither.
            let (carry, not_equal) = (flags(simd, vu.vco), flags(simd, vu.vco >> 8));
            let (le, ge) = (flags(simd, vu.vcc), flags(simd, vu.vcc >> 8));
            let extension = flags(simd, vu.vce as u16);
            let sum = s + t;
            let carried = ones(simd, simd.simd_lt_u16x8(sum, s));
            let low_zero = ones(simd, simd.simd_eq_u16x8(sum, zero));
            let computed = pick(extension, low_zero | !carried, low_zero & !carried);
            let le = pick(carry & !not_equal, computed, le);
            let below = ones(simd, simd.simd_lt_u16x8(s, t));
            let ge = pick(!carry & !not_equal, !below, ge);
            vu.vcc = bits(simd, le) | bits(simd, ge) << 8;
            vu.vco = 0;
            vu.vce = 0;
            acc.lo = pick(carry, pick(le, zero - t, s), pick(ge, t, s));
            acc.lo
        }
        0x25 => {
            // VCH: the clip test, by whether the signs differ (then the sum cannot overflow,
            // else the difference cannot).
            let differ = sign(simd, s ^ t);
            let (sum, difference) = (s + t, s - t);
            let minus_one = ones(simd, simd.simd_eq_u16x8(sum, u16x8::splat(simd, 0xFFFF)));
            let positive = ones(simd, simd.simd_gt_i16x8(signed(sum), signed(zero)));
            let sum_zero = ones(simd, simd.simd_eq_u16x8(sum, zero));
            let equal = ones(simd, simd.simd_eq_u16x8(s, t));
            let le = pick(differ, !positive, sign(simd, t));
            let ge = pick(differ, sign(simd, t), !sign(simd, difference));
            let not_equal = pick(differ, !sum_zero & !minus_one, !equal);
            vu.vco = bits(simd, differ) | bits(simd, not_equal) << 8;
            vu.vcc = bits(simd, le) | bits(simd, ge) << 8;
            vu.vce = bits(simd, differ & minus_one) as u8;
            acc.lo = pick(differ, pick(le, zero - t, s), pick(ge, t, s));
            acc.lo
        }
        0x26 => {
            // VCR: as VCH, with ones' complement.
            let differ = sign(simd, s ^ t);
            let (sum, difference) = (s + t, s - t);
            let le = pick(differ, sign(simd, sum), sign(simd, t));
            let ge = pick(differ, sign(simd, t), !sign(simd, difference));
            vu.vcc = bits(simd, le) | bits(simd, ge) << 8;
            vu.vco = 0;
            vu.vce = 0;
            acc.lo = pick(differ, pick(le, !t, s), pick(ge, t, s));
            acc.lo
        }
        0x27 => {
            // VMRG
            acc.lo = pick(flags(simd, vu.vcc), s, t);
            vu.vco = 0;
            acc.lo
        }
        0x28..=0x2D => {
            // VAND, VNAND, VOR, VNOR, VXOR, VNXOR
            let v = match op & !1 {
                0x28 => s & t,
                0x2A => s | t,
                _ => s ^ t,
            };
            acc.lo = if op & 1 == 0 { v } else { !v };
            acc.lo
        }
        _ => {
            // The undefined opcodes: VD is cleared and the accumulator's low part takes VS + VT.
            acc.lo = s + t;
            zero
        }
    };
    acc.hi.store_slice(&mut vu.acc.hi);
    acc.md.store_slice(&mut vu.acc.md);
    acc.lo.store_slice(&mut vu.acc.lo);
    out.store_slice(&mut vu.vpr[vd]);
}

/// Runs a COP2 computational instruction.
pub(super) fn execute(vu: &mut Vu, instr: u32) {
    execute_at(Level::new(), vu, instr);
}

/// [`execute`] on the instruction set of `level`, so the fuzzer can run each one the host has.
#[inline(always)]
pub(super) fn execute_at(level: Level, vu: &mut Vu, instr: u32) {
    let (op, e, vt, vs, vd) = fields(instr);
    dispatch!(level, simd => route(simd, vu, op, e, vt, vs, vd));
}
