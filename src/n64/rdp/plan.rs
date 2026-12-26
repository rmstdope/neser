//! The drawing modes of one primitive, decoded once (nr-99pa.11): what Set Other Modes, Set
//! Combine Mode and the colour registers say, in the form the pixel loop reads.
//!
//! A plan is built for every 1-cycle and 2-cycle primitive and dropped with it, so no register
//! write can leave one stale.

use super::pipeline::{Dz, Regs, dz_compress};

/// The combiner's inputs, as indices into one table per pixel; each holds r, g, b, a.
pub(super) const COMBINED: u8 = 0;
pub(super) const TEX0: u8 = 1;
pub(super) const TEX1: u8 = 2;
pub(super) const PRIM: u8 = 3;
pub(super) const SHADE: u8 = 4;
pub(super) const ENV: u8 = 5;
/// 1.0 (0x100) in every channel.
pub(super) const ONE: u8 = 6;
pub(super) const ZERO: u8 = 7;
pub(super) const KEY_CENTER: u8 = 8;
pub(super) const KEY_SCALE: u8 = 9;
pub(super) const K4: u8 = 10;
pub(super) const K5: u8 = 11;
/// One input's alpha in every channel, as the colour C input reads it.
pub(super) const COMBINED_ALPHA: u8 = 12;
pub(super) const TEX0_ALPHA: u8 = 13;
pub(super) const TEX1_ALPHA: u8 = 14;
pub(super) const PRIM_ALPHA: u8 = 15;
pub(super) const SHADE_ALPHA: u8 = 16;
pub(super) const ENV_ALPHA: u8 = 17;
pub(super) const LOD_FRAC: u8 = 18;
pub(super) const PRIM_LOD_FRAC: u8 = 19;
/// The colour A input's noise, which is not modelled: the constant 0x20.
pub(super) const NOISE: u8 = 20;
/// The size of the table, a power of two so an index needs no bounds check.
pub(super) const INPUTS: usize = 32;

pub(super) type Inputs = [[i32; 4]; INPUTS];

/// A 9-bit combiner value read as the A, B and D inputs do (range -0.5..1.5).
fn abd(v: i32) -> i32 {
    let v = v & 0x1FF;
    if v >= 0x180 { v - 0x200 } else { v }
}

/// A 9-bit combiner value read as the C input does (range -1..1).
fn c_in(v: i32) -> i32 {
    let v = v & 0x1FF;
    if v >= 0x100 { v - 0x200 } else { v }
}

/// One cycle of the combiner, `(a - b) * c + d`: where each of the four comes from, for the
/// colour channels and for alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CombineStage {
    pub rgb: [u8; 4],
    pub alpha: [u8; 4],
}

impl CombineStage {
    /// The selectors of Set Combine Mode's first or second cycle.
    pub fn decode(w: u64, second: bool) -> Self {
        let f = |hi: u32, lo: u32| ((w >> lo) & ((1 << (hi - lo + 1)) - 1)) as u8;
        let (rgb, alpha) = if second {
            (
                [f(40, 37), f(27, 24), f(36, 32), f(8, 6)],
                [f(23, 21), f(5, 3), f(20, 18), f(2, 0)],
            )
        } else {
            (
                [f(55, 52), f(31, 28), f(51, 47), f(17, 15)],
                [f(46, 44), f(14, 12), f(43, 41), f(11, 9)],
            )
        };
        // Selectors 0..=5 are the same six inputs everywhere.
        let shared = |s: u8, more: &[u8]| match s {
            0..=5 => s,
            _ => more.get(usize::from(s - 6)).copied().unwrap_or(ZERO),
        };
        let a = shared(rgb[0], &[ONE, NOISE]);
        let b = shared(rgb[1], &[KEY_CENTER, K4]);
        let c = shared(
            rgb[2],
            &[
                KEY_SCALE,
                COMBINED_ALPHA,
                TEX0_ALPHA,
                TEX1_ALPHA,
                PRIM_ALPHA,
                SHADE_ALPHA,
                ENV_ALPHA,
                LOD_FRAC,
                PRIM_LOD_FRAC,
                K5,
            ],
        );
        let d = shared(rgb[3], &[ONE]);
        let alpha_c = match alpha[2] {
            0 => LOD_FRAC,
            s @ 1..=5 => s,
            6 => PRIM_LOD_FRAC,
            _ => ZERO,
        };
        Self {
            rgb: [a, b, c, d],
            alpha: [
                shared(alpha[0], &[ONE]),
                shared(alpha[1], &[ONE]),
                alpha_c,
                shared(alpha[3], &[ONE]),
            ],
        }
    }

    /// Whether any of the eight selectors names `input`.
    pub fn reads(&self, input: u8) -> bool {
        self.rgb.contains(&input) || self.alpha.contains(&input)
    }

    /// The 9-bit r, g, b, a of this cycle.
    #[inline(always)]
    pub fn combine(&self, inputs: &Inputs) -> [i32; 4] {
        let get = |s: u8| &inputs[usize::from(s) % INPUTS];
        let [a, b, c, d] = self.rgb.map(get);
        let [aa, ab, ac, ad] = self.alpha.map(get);
        let term = |a: i32, b: i32, c: i32, d: i32| {
            (((abd(a) - abd(b)) * c_in(c) + (abd(d) << 8) + 0x80) >> 8) & 0x1FF
        };
        [
            term(a[0], b[0], c[0], d[0]),
            term(a[1], b[1], c[1], d[1]),
            term(a[2], b[2], c[2], d[2]),
            term(aa[3], ab[3], ac[3], ad[3]),
        ]
    }
}

/// One cycle of the blender: its two colour inputs and two weights, by their selectors
/// (n64brew Set Other Modes, Blender Configuration).
#[derive(Debug, Clone, Copy)]
pub(super) struct BlendStage {
    /// The first colour and its weight.
    pub p: u8,
    pub a: u8,
    /// The second colour and its weight.
    pub m: u8,
    pub b: u8,
}

impl BlendStage {
    fn decode(modes: u64, cycle: u32) -> Self {
        let f = |lo: u32| ((modes >> (lo - 2 * cycle)) & 3) as u8;
        Self {
            p: f(30),
            a: f(26),
            m: f(22),
            b: f(18),
        }
    }
}

/// The three texel samples of a pixel: the LOD's first tile and its second at the pixel, and its
/// first at the next pixel. A cycle that reads none of them costs no sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Samples {
    pub first: bool,
    pub second: bool,
    pub next: bool,
}

/// Everything a primitive's pixels read from the registers.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plan {
    pub two_cycle: bool,
    /// The combiner's two cycles; 1-cycle mode uses only the second.
    pub combine: [CombineStage; 2],
    /// The inputs that are the same for every pixel; the rest are zero.
    pub inputs: Inputs,
    pub samples: Samples,
    /// The combiner reads the LOD fraction.
    pub reads_lod_frac: bool,
    pub tex_lod: bool,
    pub sharpen: bool,
    pub detail: bool,
    pub min_level: i32,
    pub perspective: bool,
    pub tlut: bool,
    pub tlut_ia: bool,
    /// The 3-point filter rather than the nearest texel.
    pub filter: bool,
    /// A YUV tile goes through the colour conversion.
    pub convert_yuv: bool,
    pub convert: [i32; 4],
    pub aa: bool,
    pub cvg_times_alpha: bool,
    pub alpha_cvg_select: bool,
    pub rgb_dither: u32,
    pub alpha_dither: u32,
    pub image_read: bool,
    pub alpha_compare: bool,
    pub alpha_threshold: i32,
    pub z_compare: bool,
    pub z_update: bool,
    pub z_mode: u32,
    /// The primitive depth and its slope, in place of the pixel's, when Set Other Modes says so.
    pub prim_depth: Option<(i32, Dz)>,
    pub force_blend: bool,
    pub color_on_cvg: bool,
    pub cvg_dest: u32,
    pub blend: [BlendStage; 2],
    pub blend_color: [i32; 3],
    pub fog_color: [i32; 3],
    pub fog_alpha: i32,
}

impl Plan {
    pub fn new(regs: &Regs) -> Self {
        let m = regs.modes;
        let bit = |n: u32| m >> n & 1 == 1;
        let pair = |n: u32| (m >> n & 3) as u32;
        let two_cycle = (m >> 52 & 3) == 1;
        let combine = [false, true].map(|second| CombineStage::decode(regs.combine, second));
        let [first, second] = combine;
        let reads =
            |stage: &CombineStage, input: u8, alpha: u8| stage.reads(input) || stage.reads(alpha);
        // 2-cycle mode's second cycle sees the first cycle's TEX1 as TEX0 and the next pixel's
        // TEX0 as TEX1 (a pipeline bug); 1-cycle mode's TEX1 is the next pixel's TEX0.
        let samples = if two_cycle {
            Samples {
                first: reads(&first, TEX0, TEX0_ALPHA),
                second: reads(&first, TEX1, TEX1_ALPHA) || reads(&second, TEX0, TEX0_ALPHA),
                next: reads(&second, TEX1, TEX1_ALPHA),
            }
        } else {
            Samples {
                first: reads(&second, TEX0, TEX0_ALPHA),
                second: false,
                next: reads(&second, TEX1, TEX1_ALPHA),
            }
        };
        let reads_lod_frac = second.reads(LOD_FRAC) || two_cycle && first.reads(LOD_FRAC);

        let wide = |c: [u8; 4]| c.map(i32::from);
        let rgb = |c: [u8; 4]| [c[0], c[1], c[2]].map(i32::from);
        let splat = |v: i32| [v; 4];
        let with_zero = |c: [i32; 3]| [c[0], c[1], c[2], 0];
        let mut inputs: Inputs = [[0; 4]; INPUTS];
        for (input, value) in [
            (PRIM, wide(regs.prim)),
            (ENV, wide(regs.env)),
            (ONE, splat(0x100)),
            (KEY_CENTER, with_zero(regs.key_center)),
            (KEY_SCALE, with_zero(regs.key_scale)),
            (K4, splat(regs.k4)),
            (K5, splat(regs.k5)),
            (PRIM_ALPHA, splat(i32::from(regs.prim[3]))),
            (ENV_ALPHA, splat(i32::from(regs.env[3]))),
            (PRIM_LOD_FRAC, splat(i32::from(regs.prim_lod_frac))),
            (NOISE, splat(0x20)),
        ] {
            inputs[usize::from(input)] = value;
        }

        Self {
            two_cycle,
            combine,
            inputs,
            samples,
            reads_lod_frac,
            tex_lod: bit(48),
            sharpen: bit(49),
            detail: bit(50),
            min_level: i32::from(regs.prim_min_level),
            perspective: bit(51),
            tlut: bit(47),
            tlut_ia: bit(46),
            filter: bit(45),
            // bi_lerp_0, the first filter cycle, which 1-cycle mode uses.
            convert_yuv: !bit(43),
            convert: regs.convert,
            aa: bit(3),
            cvg_times_alpha: bit(12),
            alpha_cvg_select: bit(13),
            rgb_dither: pair(38),
            alpha_dither: pair(36),
            image_read: bit(6),
            alpha_compare: bit(0),
            alpha_threshold: i32::from(regs.blend[3]),
            z_compare: bit(4),
            z_update: bit(5),
            z_mode: pair(10),
            prim_depth: bit(2).then(|| {
                (
                    (regs.prim_z as i32 & 0x7FFF) << 3,
                    Dz {
                        step: (1 << regs.prim_dz.max(1).ilog2()) << 3,
                        code: dz_compress(regs.prim_dz as u16),
                    },
                )
            }),
            force_blend: bit(14),
            color_on_cvg: bit(7),
            cvg_dest: pair(8),
            blend: [BlendStage::decode(m, 0), BlendStage::decode(m, 1)],
            blend_color: rgb(regs.blend),
            fog_color: rgb(regs.fog),
            fog_alpha: i32::from(regs.fog[3]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Set Combine Mode word from each cycle's a, b, c, d for colour and alpha.
    fn combine_word(first: [[u64; 4]; 2], second: [[u64; 4]; 2]) -> u64 {
        let [[a, b, c, d], [aa, ab, ac, ad]] = first;
        let [[e, f, g, h], [ea, eb, ec, ed]] = second;
        a << 52
            | c << 47
            | aa << 44
            | ac << 41
            | e << 37
            | g << 32
            | b << 28
            | f << 24
            | ea << 21
            | ec << 18
            | d << 15
            | ab << 12
            | ad << 9
            | h << 6
            | eb << 3
            | ed
    }

    const NONE: [[u64; 4]; 2] = [[15, 15, 31, 7], [7, 7, 7, 7]];

    fn regs(cycle: u64, combine: u64) -> Regs {
        Regs {
            modes: cycle << 52,
            combine,
            ..Regs::default()
        }
    }

    #[test]
    fn every_selector_names_its_input() {
        let w = combine_word([[7, 6, 7, 6], [6, 7, 0, 5]], [[6, 7, 15, 1], [1, 2, 6, 3]]);
        assert_eq!(
            CombineStage::decode(w, false),
            CombineStage {
                rgb: [NOISE, KEY_CENTER, COMBINED_ALPHA, ONE],
                alpha: [ONE, ZERO, LOD_FRAC, ENV],
            }
        );
        assert_eq!(
            CombineStage::decode(w, true),
            CombineStage {
                rgb: [ONE, K4, K5, TEX0],
                alpha: [TEX0, TEX1, PRIM_LOD_FRAC, PRIM],
            }
        );
        let w = combine_word(NONE, [[8, 15, 16, 7], [7, 7, 7, 7]]);
        assert_eq!(CombineStage::decode(w, true).rgb, [ZERO; 4]);
    }

    #[test]
    fn a_one_cycle_primitive_samples_only_what_its_cycle_reads() {
        // TEX0 as the colour: one sample.
        let w = combine_word(NONE, [[15, 15, 31, 1], [7, 7, 7, 7]]);
        let plan = Plan::new(&regs(0, w));
        assert_eq!(
            plan.samples,
            Samples {
                first: true,
                ..Samples::default()
            }
        );
        // TEX0's alpha as the colour C input reads it too.
        let w = combine_word(NONE, [[15, 15, 8, 7], [7, 7, 7, 7]]);
        assert!(Plan::new(&regs(0, w)).samples.first);
        // TEX1's alpha as the colour C input: the next pixel's sample.
        let w = combine_word(NONE, [[15, 15, 9, 7], [7, 7, 7, 7]]);
        assert_eq!(
            Plan::new(&regs(0, w)).samples,
            Samples {
                next: true,
                ..Samples::default()
            }
        );
        // What only the first cycle names is not read in 1-cycle mode.
        let w = combine_word([[1, 2, 13, 7], [7, 7, 7, 7]], NONE);
        let plan = Plan::new(&regs(0, w));
        assert_eq!(plan.samples, Samples::default());
        assert!(!plan.reads_lod_frac);
    }

    #[test]
    fn two_cycle_mode_shares_the_second_sample_between_its_cycles() {
        // The second cycle's TEX0 is the first cycle's TEX1.
        let w = combine_word(NONE, [[15, 15, 31, 1], [7, 7, 7, 7]]);
        let plan = Plan::new(&regs(1, w));
        assert_eq!(
            plan.samples,
            Samples {
                second: true,
                ..Samples::default()
            }
        );
        let w = combine_word(
            [[1, 15, 13, 7], [7, 7, 7, 7]],
            [[15, 15, 31, 2], [7, 7, 7, 7]],
        );
        let plan = Plan::new(&regs(1, w));
        assert_eq!(
            plan.samples,
            Samples {
                first: true,
                second: false,
                next: true,
            }
        );
        assert!(plan.reads_lod_frac);
    }
}
