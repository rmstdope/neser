//! The pixel pipeline of 1-cycle and 2-cycle mode: texture fetch, colour combiner, alpha compare,
//! blender, Z buffer, dither and the colour image write (n64brew `Reality Display Processor`,
//! `/Commands` Set Other Modes and Set Combine Mode).
//!
//! Anti-aliasing coverage (`coverage.rs`) is drawn from per pixel: triangles carry an 8-sample
//! mask, rectangles full coverage. The coverage is stored with the pixel and read back as the
//! blender's memory alpha. The Z buffer holds the console's format: 18-bit depth compressed to a
//! 3-bit exponent and 11-bit mantissa in bits 15..2, with the high two bits of the pixel's 4-bit
//! dz code in bits 1..0 and the low two in RDRAM's hidden ninth bits (angrylion-rdp-plus
//! `z_store`). The depth test compares with the larger of the pixel's dz and the stored one
//! (angrylion-rdp-plus `z_compare`).
//!
//! The registers are decoded once per primitive (`plan.rs`, nr-99pa.11); the span loops are built
//! once for each of 1-cycle and 2-cycle mode, with and without a texture. A pixel the coverage or
//! the depth test hides is thrown away before its texture and combiner work (nr-99pa.20).

use super::coverage;
use super::lod;
use super::plan::{self, BlendStage, Plan};
use super::tmem::{Axis, Tmem};
use super::triangle::{Line, SpanOrigin, Triangle};
use super::{Image, Tile};
use crate::n64::pixel;
use crate::n64::rdram::Rdram;
use std::cell::{Cell, RefCell};

/// The LOD fraction of a pixel with no texture, or whose LOD nothing reads: fully on, so a combiner
/// that multiplies by it passes the other input (Krom's texture demos rely on it for their alpha).
const LOD_FRACTION: i32 = 0xFF;
const MAGIC: [u8; 16] = [0, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
const BAYER: [u8; 16] = [0, 4, 1, 5, 4, 0, 5, 1, 3, 7, 2, 6, 7, 3, 6, 2];

// How often this thread's pixels ran the combiner: work that leaves no trace in memory when the
// pixel is thrown away.
#[cfg(test)]
thread_local!(pub(super) static COMBINER_RUNS: Cell<u32> = const { Cell::new(0) });

/// The registers the pixel pipeline reads.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Regs {
    pub modes: u64,
    pub combine: u64,
    pub prim: [u8; 4],
    pub prim_lod_frac: u8,
    pub prim_min_level: u8,
    pub env: [u8; 4],
    pub blend: [u8; 4],
    pub fog: [u8; 4],
    pub prim_z: u32,
    pub prim_dz: u32,
    pub z_image: u32,
    /// Set Convert K0..K3, each as the filter uses it: `K * 2 + 1` with K signed 9 bit.
    pub convert: [i32; 4],
    /// Set Convert K4 and K5 as the 9 bit values the combiner reads (B and C inputs).
    pub k4: i32,
    pub k5: i32,
    /// Set Key R and Set Key GB: the centre and scale of each of r, g, b (8 bit). The key's
    /// width is for the chroma key's alpha, which is not modelled.
    pub key_center: [i32; 3],
    pub key_scale: [i32; 3],
}

pub struct Target<'a> {
    pub regs: &'a Regs,
    pub color_image: Image,
    pub tiles: &'a [Tile; 8],
    pub tmem: &'a Tmem,
    pub scissor: [u32; 4],
    /// RDRAM's hidden ninth bits, by halfword: the two low coverage bits of a 16-bit pixel, or
    /// the two low bits of a Z buffer word's dz code.
    pub hidden: &'a RefCell<Vec<u8>>,
    /// The memory colour and coverage the blender read last, which the first cycle of the next
    /// 2-cycle pixel still sees.
    pub last_memory: &'a Cell<([u8; 3], u32)>,
    /// The dz code stored in the Z buffer under the pixel processed before, 0xF without Z compare:
    /// what the first cycle of a 2-cycle pixel shifts its weights by.
    pub last_dz: &'a Cell<u8>,
}

/// The exponent bands of the 14-bit depth code: right shift and the 18-bit value each band starts at.
const Z_BANDS: [(u32, u32); 8] = [
    (6, 0x00000),
    (5, 0x20000),
    (4, 0x30000),
    (3, 0x38000),
    (2, 0x3C000),
    (1, 0x3E000),
    (0, 0x3F000),
    (0, 0x3F800),
];

/// An 18-bit depth as the 14-bit code the Z buffer stores (exponent in bits 13..11).
pub(super) fn z_compress(z: u32) -> u16 {
    let z = z & 0x3FFFF;
    // Each band is half the one before: the exponent is the count of leading ones of the 18 bits.
    let e = (z << 14).leading_ones().min(7) as usize;
    let (shift, add) = Z_BANDS[e];
    ((e as u16) << 11) | (((z - add) >> shift) as u16 & 0x7FF)
}

/// The 18-bit depth a 14-bit code stands for.
pub(super) fn z_decompress(code: u16) -> u32 {
    let (shift, add) = Z_BANDS[(code >> 11 & 7) as usize];
    ((code as u32 & 0x7FF) << shift) + add
}

/// A halfword of hidden bits the RDP never wrote. It reads 3 where only the low two bits are
/// looked at (the colour image and the video interface, as parallel-rdp's hidden RDRAM starts
/// out); the depth test takes the bits from the Z word instead.
const UNWRITTEN: u8 = 7;

/// The hidden bits of the Z word `word` at `at`. Ones the RDP never wrote, a CPU-cleared buffer's,
/// are both the word's lowest bit (angrylion-rdp-plus `rdram_read_pair16`).
fn z_hidden(hidden: &RefCell<Vec<u8>>, at: usize, word: u16) -> u8 {
    match hidden.borrow().get(at >> 1) {
        Some(&bits) if bits != UNWRITTEN => bits,
        _ => bits_of_lowest_bit(word),
    }
}

/// The hidden bits a write that carries no coverage or dz of its own leaves on a halfword.
fn bits_of_lowest_bit(halfword: u16) -> u8 {
    if halfword & 1 == 1 { 3 } else { 0 }
}

/// A pixel's depth slope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Dz {
    /// What the depth test compares with, in whole depth units; only its highest bit counts,
    /// together with the stored dz's.
    pub pix: u16,
    /// The 4-bit code the Z buffer stores.
    pub code: u8,
}

impl Dz {
    /// Of a primitive with no depth slope: a rectangle, or a triangle with no depth coefficients.
    const FLAT: Self = Self { pix: 1, code: 0 };

    /// Of a triangle whose depth steps by `dzdx` and `dzdy` (s15.16).
    fn of_slopes(dzdx: i32, dzdy: i32) -> Self {
        // The sum is of the whole depth units, a negative slope's complemented rather than
        // negated; the code is its bit length and the compared dz the power of two of that code,
        // the next one above the sum (angrylion-rdp-plus `normalize_dzpix`).
        let whole = |v: i32| (v >> 16 ^ v >> 31) as u32;
        let sum = whole(dzdx) + whole(dzdy);
        let code = (u32::BITS - sum.leading_zeros()).min(15) as u8;
        Self {
            pix: 1 << code,
            code,
        }
    }
}

/// The 4-bit code of a primitive dz: the OR of the positions of its set bits, which is its log2
/// when it is a power of two, as n64brew asks of it (angrylion-rdp-plus `dz_compress`).
pub(super) fn dz_compress(dz: u16) -> u8 {
    [0xFF00, 0xF0F0, 0xCCCC, 0xAAAA]
        .iter()
        .fold(0, |code, mask| code << 1 | u8::from(dz & mask != 0))
}

/// What the Z buffer holds for a pixel.
#[derive(Debug, Clone, Copy)]
struct Stored {
    /// The compressed depth and the high two bits of the dz code.
    word: u16,
    /// The low two bits of the dz code.
    hidden: u8,
}

impl Stored {
    /// The 4-bit dz code.
    fn code(self) -> u8 {
        ((self.word & 3) << 2) as u8 | (self.hidden & 3)
    }
}

/// How far the blender shifts the pixel's and the memory's weight right when the memory alpha is
/// one of them, from the pixel's dz code and the one stored under it, None without Z compare
/// (angrylion-rdp-plus `z_compare`: `blshifta`, `blshiftb`).
fn dz_shifts(pixel: u8, stored: Option<u8>) -> (u32, u32) {
    let apart = |from: u8, to: u8| u32::from(from.saturating_sub(to).min(4));
    match stored {
        Some(stored) => (apart(pixel, stored), apart(stored, pixel)),
        None => (0, apart(0xF, pixel)),
    }
}

/// A pixel the depth test passes.
#[derive(Debug, Clone, Copy)]
struct Passed {
    /// It is not wholly in front of the buffer's surface, so an anti-aliased edge blends with it.
    farther: bool,
    /// The eighths of its coverage an interpenetrating pixel keeps.
    coverage: Option<u32>,
}

/// The depth test of a new 18-bit depth with the compared dz `pix` against `stored`, by z_mode
/// (0 opaque, 1 interpenetrating, 2 transparent, 3 decal); None rejects the pixel. `overflow` says
/// that the pixel's coverage and the memory's add up to more than a full pixel.
///
/// Every pixel that passes with `overflow` also passes without it.
#[inline(always)]
fn z_test(mode: u32, new: i32, pix: u16, stored: Stored, overflow: bool) -> Option<Passed> {
    let old = z_decompress(stored.word >> 2) as i32;
    let code = u32::from(stored.code());
    // The stored dz of a near surface, whose depth the format holds coarsely, is widened. The
    // largest one needs no widening: it already takes every 18-bit depth.
    let mut dzmem = 1u32 << code;
    let exponent = stored.word >> 13;
    if exponent < 3 && dzmem != 0x8000 {
        dzmem = (dzmem << 1).max(16 >> exponent);
    }
    // Never zero, as `dzmem` is not.
    let largest = 1u32 << (u32::from(pix) | dzmem).ilog2();
    let dz = (largest << 3) as i32;
    let farther = new + dz >= old;
    let nearer = new - dz <= old;
    let in_front = new < old;
    let empty = old == 0x3FFFF;
    let mut coverage = None;
    let passes = match mode {
        1 if in_front && farther && overflow => {
            // The two depths in units of the dz: how far in front the surface is.
            let shift = largest.ilog2();
            coverage = Some(((old >> shift) - (new >> shift)) as u32 & 0xF);
            true
        }
        0 | 1 => empty || if overflow { in_front } else { nearer },
        2 => empty || in_front,
        _ => farther && nearer && !empty,
    };
    passes.then_some(Passed { farther, coverage })
}

fn bits(v: u64, hi: u32, lo: u32) -> u32 {
    ((v >> lo) & ((1 << (hi - lo + 1)) - 1)) as u32
}

fn clamp9(v: i32) -> i32 {
    let v = v & 0x1FF;
    if v >= 0x180 {
        0
    } else if v >= 0x100 {
        255
    } else {
        v
    }
}

/// One texture lookup of a tile at (s, t) in s10.5 with the filter the other modes pick.
#[inline(always)]
fn sample(tg: &Target, p: &Plan, axes: &[[Axis; 2]; 8], tile: usize, s: i32, t: i32) -> [i32; 4] {
    let [across, down] = &axes[tile & 7];
    let tile = &tg.tiles[tile & 7];
    let (s, t) = (across.shifted(s), down.shifted(t));
    // A YUV tile with bi_lerp_0 (bit 43, the first filter cycle, which 1-cycle mode uses) clear goes through the texture filter's colour
    // conversion (Set Convert), one texel, no bilinear mix. The texel is the floored one even with
    // sample_type set: ares and angrylion-rdp-plus take the diagonal texel by the fraction there,
    // Krom's console screenshot does not (nr-no02).
    if tile.format == 1 && p.convert_yuv {
        let [y, u, v] = tg
            .tmem
            .texel_yuv(tile, across.wrap(s >> 5), down.wrap(t >> 5));
        let [k0, k1, k2, k3] = p.convert;
        let f = |v: i32| v & 0x1FF;
        return [
            f(y + ((k0 * v + 0x80) >> 8)),
            f(y + ((k1 * u + k2 * v + 0x80) >> 8)),
            f(y + ((k3 * u + 0x80) >> 8)),
            f(y),
        ];
    }
    let fetch = |si: i32, ti: i32| {
        tg.tmem
            .texel(tile, p.tlut, p.tlut_ia, across.wrap(si), down.wrap(ti))
    };
    if !p.filter {
        return fetch(s >> 5, t >> 5).map(i32::from);
    }
    let (s0, t0) = (s >> 5, t >> 5);
    let (sf, tf) = (s & 31, t & 31);
    // 3-point filter: the triangle the position falls in, from the lower-left texel or from the
    // upper-right one, and the two texels both share. The two terms are summed and rounded once
    // (angrylion-rdp-plus `tex.c`).
    let upper = sf + tf >= 32;
    let (corner, wb, wc) = if upper {
        (fetch(s0 + 1, t0 + 1), 32 - tf, 32 - sf)
    } else {
        (fetch(s0, t0), sf, tf)
    };
    let (b, c) = (fetch(s0 + 1, t0), fetch(s0, t0 + 1));
    let mut out = [0; 4];
    for k in 0..4 {
        let (o, b, c) = (i32::from(corner[k]), i32::from(b[k]), i32::from(c[k]));
        out[k] = o + (((b - o) * wb + (c - o) * wc + 0x10) >> 5);
    }
    out
}

/// The blender's input colour or alpha (n64brew Set Other Modes, Blender Configuration).
struct Blend {
    pixel: [i32; 3],
    memory: [i32; 3],
    /// The memory pixel's stored coverage as an alpha (coverage << 5).
    memory_alpha: i32,
    cc_alpha: i32,
    shade_alpha: i32,
    /// `dz_shifts` of the pixel: its own weight's and the memory's.
    shifts: (u32, u32),
}

/// The blender's P or M colour input `sel` (bits 31..30 / 23..22 of the other modes).
#[inline(always)]
fn pick(sel: u8, cycle: usize, prev: [i32; 3], b: &Blend, p: &Plan) -> [i32; 3] {
    match sel {
        0 if cycle == 0 => b.pixel,
        0 => prev,
        1 => b.memory,
        2 => p.blend_color,
        _ => p.fog_color,
    }
}

/// The blender's divider for a blend without force blend: the hardware's bit-serial division of the
/// weighted sum by the sum of the weights (index = weights << 9 | sum >> 2).
const fn bit_serial_division(i: u32) -> i32 {
    let (d, n) = ((i >> 11) & 0xF, i & 0x7FF);
    let invd = !d & 0xF;
    let mut res = 0u32;
    let mut ps = (invd + (n >> 8) + 1) & 7;
    let mut k = 0;
    while k < 8 {
        let nbit = (n >> (7 - k)) & 1;
        let temp = if res & (0x100 >> k) != 0 {
            invd + (ps << 1) + nbit + 1
        } else {
            d + (ps << 1) + nbit
        };
        ps = temp & 7;
        if temp & 0x10 != 0 {
            res |= 1 << (7 - k);
        }
        k += 1;
    }
    res as i32
}

/// The divider's answers for every index, built once at compile time (angrylion-rdp-plus reads a
/// table too).
static BLDIV: [u8; 0x8000] = {
    let mut table = [0; 0x8000];
    let mut i = 0;
    while i < 0x8000 {
        table[i] = bit_serial_division(i as u32) as u8;
        i += 1;
    }
    table
};

fn blend_cycle(cycle: usize, prev: [i32; 3], b: &Blend, p: &Plan, divide: bool) -> [i32; 3] {
    let stage: BlendStage = p.blend[cycle];
    let alpha1 = match stage.a {
        0 => b.cc_alpha,
        1 => p.fog_alpha,
        2 => b.shade_alpha,
        _ => 0,
    };
    let mut a1 = alpha1 >> 3;
    let mut a2 = match stage.b {
        0 => (!alpha1 & 0xFF) >> 3,
        1 => b.memory_alpha >> 3,
        2 => 0xFF >> 3,
        _ => 0,
    };
    if stage.b == 1 {
        // Memory alpha as the weight: both shift by how far apart the dz codes are, then the
        // pixel's weight keeps its top four bits and the memory's gains the two low ones.
        a1 = (a1 >> b.shifts.0) & 0x3C;
        a2 = (a2 >> b.shifts.1) | 3;
    }
    let (first, second) = (
        pick(stage.p, cycle, prev, b, p),
        pick(stage.m, cycle, prev, b, p),
    );
    let mulb = a2 + 1;
    let mut out = [0; 3];
    for k in 0..3 {
        let sum = first[k] * a1 + second[k] * mulb;
        out[k] = if divide {
            let weights = ((a1 & !3) + (a2 & !3) + 4) << 9;
            i32::from(BLDIV[((weights | ((sum >> 2) & 0x7FF)) & 0x7FFF) as usize])
        } else {
            (sum >> 5) & 0xFF
        };
    }
    out
}

/// Rounds a channel up to the next multiple of 8 (255 at the top) when its low three bits exceed
/// `d`, and leaves it as it is otherwise, low bits and all: only a 32-bit write keeps those.
fn dither(v: i32, d: u8) -> i32 {
    let v = v.clamp(0, 255);
    if v & 7 <= d as i32 {
        v
    } else if v > 247 {
        255
    } else {
        (v & 0xF8) + 8
    }
}

/// The alpha dither value 0..=7 at a pixel: the pattern the RGB dither select names (magic for
/// selects 0 and 2, bayer for 1 and 3), then the alpha select: 0 the pattern, 1 its inverse, 3
/// nothing. Select 2 is random on the console; here it adds nothing, as the noise is not modelled.
fn alpha_dither(rgb_sel: u32, alpha_sel: u32, x: i32, y: i32) -> i32 {
    let at = ((y & 3) * 4 + (x & 3)) as usize;
    let pattern = if rgb_sel & 1 == 0 {
        MAGIC[at]
    } else {
        BAYER[at]
    } as i32;
    match alpha_sel {
        0 => pattern,
        1 => !pattern & 7,
        _ => 0,
    }
}

/// What a pixel brings of its own: a triangle's interpolated values or a rectangle's constants.
struct Fragment {
    shade: [i32; 4],
    /// 18-bit (15.3) depth.
    z: i32,
    /// The pixel's coverage: samples covered (0..=8) and the one sample AA_EN off uses.
    cvg: u32,
    cvbit: bool,
}

/// The texture coordinates along one scanline.
trait Coords {
    /// The (s, t) of pixel column `x` in s10.5.
    fn st(&self, x: i32) -> (i32, i32);
}

/// A triangle's: s, t and w interpolated, divided by w when the modes say so.
#[derive(Default)]
struct TriangleCoords {
    line: Line,
    perspective: bool,
}

impl Coords for TriangleCoords {
    #[inline(always)]
    fn st(&self, x: i32) -> (i32, i32) {
        let chan = |c: usize| self.line.at(c, x) >> 16;
        let (mut s, mut t) = (chan(0), chan(1));
        if self.perspective {
            let w = i32::from(chan(2) as i16);
            if w > 0 {
                s = perspective_divide(s, w);
                t = perspective_divide(t, w);
            }
        }
        (s, t)
    }
}

/// `v` over `w` in the perspective divide's units (w = 0x8000 is one), saturated to s10.5.
/// `v` has 16 bits (the high half of a 32-bit word) and `w` is positive, so 32 bits hold it all.
#[inline(always)]
fn perspective_divide(v: i32, w: i32) -> i32 {
    ((v * 0x8000) / w).clamp(-0x8000, 0x7FFF)
}

/// A rectangle's: s steps along the scanline, t is the same all along it.
struct RectCoords {
    s: i32,
    t: i32,
    /// The rectangle's left column, where `s` is taken.
    left: i32,
    dsdx: i32,
}

impl Coords for RectCoords {
    #[inline(always)]
    fn st(&self, x: i32) -> (i32, i32) {
        (self.s + (((x - self.left) * self.dsdx) >> 5), self.t)
    }
}

/// One primitive being drawn: its plan and what its pixels share.
struct Primitive<'a, 'b> {
    tg: &'a Target<'b>,
    plan: Plan,
    tile: usize,
    /// The mip levels below `tile`.
    max_level: u32,
    /// The depth slope of its pixels.
    dz: Dz,
    /// The s and t axes of the eight tiles, filled for a textured primitive.
    axes: [[Axis; 2]; 8],
    /// The combiner's inputs; each pixel writes its own rows.
    inputs: plan::Inputs,
    /// The LOD is computed per pixel: something reads the tiles or the fraction it picks.
    need_lod: bool,
    last_memory: ([u8; 3], u32),
    last_dz: u8,
}

/// Writes `value` as an input and its alpha as that input's alpha row.
#[inline(always)]
fn set_input(inputs: &mut plan::Inputs, colour: u8, alpha: u8, value: [i32; 4]) {
    inputs[usize::from(colour)] = value;
    inputs[usize::from(alpha)] = [value[3]; 4];
}

impl<'a, 'b> Primitive<'a, 'b> {
    fn new(tg: &'a Target<'b>, tile: usize, max_level: u32, dz: Dz, textured: bool) -> Self {
        let plan = Plan::new(tg.regs);
        let axes = if textured {
            std::array::from_fn(|i| [0, 1].map(|axis| Axis::new(&tg.tiles[i], axis, true)))
        } else {
            Default::default()
        };
        let sampled = plan.samples != plan::Samples::default();
        let need_lod = textured && (plan.reads_lod_frac || plan.tex_lod && sampled);
        let mut inputs = plan.inputs;
        inputs[usize::from(plan::LOD_FRAC)] = [LOD_FRACTION; 4];
        Self {
            tg,
            plan,
            tile,
            max_level,
            dz,
            axes,
            inputs,
            need_lod,
            last_memory: tg.last_memory.get(),
            last_dz: tg.last_dz.get(),
        }
    }

    /// The tiles and LOD fraction of the pixel at column `x`: from how far (s, t) moves to the
    /// next pixel and to the next scanline.
    #[inline(always)]
    fn lod<C: Coords>(&self, x: i32, here: &C, next: &C) -> lod::Lod {
        let (at, right, down) = (here.st(x), here.st(x + 1), next.st(x));
        let modes = lod::Modes {
            tex_lod: self.plan.tex_lod,
            sharpen: self.plan.sharpen,
            detail: self.plan.detail,
            max_level: self.max_level,
            min_level: self.plan.min_level,
        };
        lod::compute(
            self.tile & 7,
            &modes,
            [right.0 - at.0, right.1 - at.1],
            [down.0 - at.0, down.1 - at.1],
        )
    }

    /// The combiner's r, g, b, a for the pixel at column `x`, its texels sampled as the plan says.
    #[inline(always)]
    fn combine<const TWO: bool, const TEX: bool, C: Coords>(
        &mut self,
        x: i32,
        shade: [i32; 4],
        here: &C,
        next: &C,
    ) -> [i32; 4] {
        #[cfg(test)]
        COMBINER_RUNS.set(COMBINER_RUNS.get() + 1);
        set_input(&mut self.inputs, plan::SHADE, plan::SHADE_ALPHA, shade);
        let mut tiles = (self.tile & 7, (self.tile + 1) & 7);
        if TEX && self.need_lod {
            let lod = self.lod(x, here, next);
            tiles = (lod.tile0, lod.tile1);
            self.inputs[usize::from(plan::LOD_FRAC)] = [lod.frac; 4];
        }
        let (tg, plan, axes) = (self.tg, &self.plan, &self.axes);
        let wanted = plan.samples;
        let texel = |wanted: bool, tile: usize, px: i32| {
            if TEX && wanted {
                let (s, t) = here.st(px);
                sample(tg, plan, axes, tile, s, t)
            } else {
                [0; 4]
            }
        };
        let inputs = &mut self.inputs;
        if TWO {
            // Pipeline bug: the second cycle's TEX0 is the first cycle's TEX1 and its TEX1 the
            // next pixel's TEX0.
            let first = texel(wanted.first, tiles.0, x);
            let second = texel(wanted.second, tiles.1, x);
            if TEX {
                set_input(inputs, plan::TEX0, plan::TEX0_ALPHA, first);
                set_input(inputs, plan::TEX1, plan::TEX1_ALPHA, second);
            }
            set_input(inputs, plan::COMBINED, plan::COMBINED_ALPHA, [0; 4]);
            let combined = plan.combine[0].combine(inputs);
            set_input(inputs, plan::COMBINED, plan::COMBINED_ALPHA, combined);
            if TEX {
                set_input(inputs, plan::TEX0, plan::TEX0_ALPHA, second);
                let next_pixel = texel(wanted.next, tiles.0, x + 1);
                set_input(inputs, plan::TEX1, plan::TEX1_ALPHA, next_pixel);
            }
        } else if TEX {
            // 1-cycle: only the second cycle's setup is used, TEX1 is the next pixel's TEX0.
            let first = texel(wanted.first, tiles.0, x);
            set_input(inputs, plan::TEX0, plan::TEX0_ALPHA, first);
            let next_pixel = texel(wanted.next, tiles.0, x + 1);
            set_input(inputs, plan::TEX1, plan::TEX1_ALPHA, next_pixel);
        }
        plan.combine[1].combine(inputs)
    }

    #[inline(always)]
    fn pixel<const TWO: bool, const TEX: bool, C: Coords>(
        &mut self,
        x: i32,
        y: i32,
        frag: &Fragment,
        here: &C,
        next: &C,
        rdram: &mut Rdram,
    ) {
        // Whatever can throw the pixel away without reading the combiner is tested before it, so
        // a hidden pixel costs no texture or colour work. A rejected pixel leaves nothing behind
        // but the memory colour register, set here, so the order of the tests draws nothing
        // differently.
        let (tg, p) = (self.tg, &self.plan);
        // The stored coverage of the pixel being drawn over, and its colour for the blender. The
        // console reads them for every pixel of a span, the rejected ones included.
        let bytes = 1usize << (tg.color_image.size - 1);
        let at =
            tg.color_image.addr as usize + (y * tg.color_image.width as i32 + x) as usize * bytes;
        let (memory, memcvg) = if p.image_read {
            read_pixel(rdram, tg.hidden, at, bytes)
        } else {
            ([0; 3], 7)
        };
        // Without image read the register keeps its colour; only the coverage is set to full.
        let (previous, previous_cvg) = self.last_memory;
        self.last_memory = (if p.image_read { memory } else { previous }, memcvg);

        // The Z buffer word is read with the memory colour: its dz code is the next pixel's too.
        let z_at = tg.regs.z_image as usize + (y * tg.color_image.width as i32 + x) as usize * 2;
        let stored = if p.z_compare {
            rdram.get16(z_at).map(|word| Stored {
                word,
                hidden: z_hidden(tg.hidden, z_at, word),
            })
        } else {
            None
        };
        let previous_dz = self.last_dz;
        // A Z buffer past the end of RDRAM reads as 0.
        self.last_dz = if p.z_compare {
            stored.map_or(0, Stored::code)
        } else {
            0xF
        };

        // Without anti-aliasing only one sample of the mask decides; with it any covered sample
        // (CVG_TIMES_ALPHA cannot raise a coverage of none).
        if if p.aa { frag.cvg == 0 } else { !frag.cvbit } {
            return;
        }

        // Z buffer: 18-bit (15.3) depth, stored compressed.
        let (z, dz) = p.prim_depth.unwrap_or((frag.z, self.dz));
        let mut depth = Passed {
            farther: true,
            coverage: None,
        };
        if p.z_compare {
            let Some(old) = stored else {
                return;
            };
            // CVG_TIMES_ALPHA settles the coverage only after the combiner; until then the test
            // that rejects the fewest pixels, the one without overflow, decides.
            let overflow = !p.cvg_times_alpha && (memcvg + frag.cvg) & 8 != 0;
            let Some(passed) = z_test(p.z_mode, z, dz.pix, old, overflow) else {
                return;
            };
            depth = passed;
        }
        let mut cc = self
            .combine::<TWO, TEX, C>(x, frag.shade, here, next)
            .map(clamp9);
        let p = &self.plan;
        let mut cvg = frag.cvg;
        if p.cvg_times_alpha {
            // CVG_TIMES_ALPHA: the coverage is scaled by the combiner alpha.
            let temp = (cc[3] as u32 * cvg + 4) >> 3;
            cvg = (temp >> 5) & 0xF;
            if p.alpha_cvg_select {
                cc[3] = temp.min(255) as i32;
            }
        } else if p.alpha_cvg_select {
            // ALPHA_CVG_SELECT: the coverage is the alpha.
            cc[3] = (cvg << 5).min(255) as i32;
        }

        // The alpha dither value is added to the alpha that the blender and the alpha compare
        // read, unless the coverage is that alpha, and always to the shade alpha the blender can
        // read (n64brew `Reality Display Processor/Pipeline`, Dither Shade Alpha;
        // angrylion-rdp-plus `combiner_1cycle`).
        let alpha_d = alpha_dither(p.rgb_dither, p.alpha_dither, x, y);
        if !p.alpha_cvg_select {
            cc[3] = (cc[3] + alpha_d).min(255);
        }
        let shade_alpha = (frag.shade[3] + alpha_d).min(255);

        // The coverage overflows by what it is before an interpenetrating surface cuts it.
        let overflow = (memcvg + cvg) & 8 != 0;
        if p.cvg_times_alpha
            && let Some(old) = stored
        {
            let Some(passed) = z_test(p.z_mode, z, dz.pix, old, overflow) else {
                return;
            };
            depth = passed;
        }
        if let Some(coverage) = depth.coverage {
            cvg = ((coverage * cvg) >> 3) & 0xF;
        }

        // Alpha compare: an alpha just under the threshold survives in the pixels the dither
        // lifts (Krom's AlphaCompare).
        if p.alpha_compare && cc[3] < p.alpha_threshold {
            return;
        }
        // CVG_TIMES_ALPHA can scale a covered pixel down to no coverage.
        if p.aa && cvg == 0 {
            return;
        }

        if p.z_update && rdram.set16(z_at, (z_compress(z as u32) << 2) | u16::from(dz.code >> 2)) {
            put_hidden(tg.hidden, z_at, dz.code & 3);
        }
        // Only edge pixels blend without force blend: those that do not overflow the stored
        // coverage.
        let blend_en = p.force_blend || (!overflow && p.aa && depth.farther);

        // Blender and write.
        let b = Blend {
            pixel: [cc[0], cc[1], cc[2]],
            memory: memory.map(i32::from),
            memory_alpha: (memcvg << 5) as i32,
            cc_alpha: cc[3],
            shade_alpha,
            shifts: dz_shifts(dz.code, stored.map(Stored::code)),
        };
        let cycle = TWO as usize;
        let mut out = if TWO {
            // The current pixel's memory colour only arrives for the second cycle
            // (angrylion-rdp-plus `pre_memory_color`).
            let first = Blend {
                memory: previous.map(i32::from),
                memory_alpha: (previous_cvg << 5) as i32,
                shifts: dz_shifts(dz.code, stored.map(|_| previous_dz)),
                ..b
            };
            blend_cycle(0, b.pixel, &first, p, false)
        } else {
            b.pixel
        };
        let stage = p.blend[cycle];
        // A pixel that is fully opaque (alpha 255) in the plain pixel-over-memory blend is not
        // blended.
        let opaque = stage.a == 0 && stage.b == 0 && cc[3] >= 0xFF;
        out = if p.color_on_cvg && !overflow {
            pick(stage.m, cycle, out, &b, p)
        } else if !blend_en || opaque {
            pick(stage.p, cycle, out, &b, p)
        } else {
            blend_cycle(cycle, out, &b, p, !p.force_blend)
        };
        let d = match p.rgb_dither {
            0 => Some(MAGIC[((y & 3) * 4 + (x & 3)) as usize]),
            1 => Some(BAYER[((y & 3) * 4 + (x & 3)) as usize]),
            // 2 is noise, which angrylion dithers with random values and NESER does not model;
            // 3 is off.
            _ => None,
        };
        let c = out.map(|v| v.clamp(0, 255));
        // A 32-bit colour image is dithered too (angrylion-rdp-plus `blender_1cycle`). n64brew
        // only speaks of the 16-bit case, so what the console does is not established (nr-16vg).
        let c = match d {
            Some(d) => c.map(|v| dither(v, d)),
            None => c,
        };
        let stored = coverage::finalize(p.cvg_dest, blend_en, cvg, memcvg);
        write_pixel(rdram, tg.hidden, at, bytes, c, stored as u8);
    }

    /// The scanlines of `tri`, clipped to the scissor.
    fn triangle<const TWO: bool, const TEX: bool>(&mut self, tri: &Triangle, rdram: &mut Rdram) {
        let (row0, row1) = tri.rows();
        let (x0c, y0c, x1c, y1c) = scissor(self.tg);
        // A scissored scanline is at most as wide as the scissor's 10 bits of whole pixels.
        let mut masks = [0u8; 0x400];
        let coords = |origin: &SpanOrigin, perspective| {
            tri.texture
                .as_ref()
                .map_or_else(TriangleCoords::default, |t| TriangleCoords {
                    line: t.line_at(origin),
                    perspective,
                })
        };
        for y in row0.max(y0c)..=(row1 - 1).min(y1c) {
            let Some((first, len)) = tri.coverage(y, (x0c, x1c), &mut masks) else {
                continue;
            };
            let origin = tri.origin(y);
            let shade = tri.shade.as_ref().map(|i| (i, i.line_at(&origin)));
            let depth = tri.depth.as_ref().map(|d| (d, d.depth_line_at(&origin)));
            let here = coords(&origin, self.plan.perspective);
            let next = if TEX && self.need_lod {
                coords(&tri.origin(y + 1), self.plan.perspective)
            } else {
                TriangleCoords::default()
            };
            // A span runs away from its major edge, which the order of memory reads depends on.
            for n in 0..len {
                let i = if tri.flip { n } else { len - 1 - n };
                let mask = masks[i];
                let x = first + i as i32;
                let sample = coverage::first_sample(mask);
                let frag = Fragment {
                    shade: shade.as_ref().map_or([0; 4], |(s, line)| {
                        s.shade_of_sample(line, x, sample).map(clamp9)
                    }),
                    z: depth
                        .as_ref()
                        .map_or(0, |(d, line)| d.depth_of_sample(line.at(0, x), sample)),
                    cvg: coverage::count(mask),
                    cvbit: coverage::bit(mask),
                };
                self.pixel::<TWO, TEX, _>(x, y, &frag, &here, &next, rdram);
            }
        }
    }

    /// The pixels of a rectangle, clipped to the scissor (see `draw_rect`).
    fn rectangle<const TWO: bool, const TEX: bool>(
        &mut self,
        rect: [u32; 4],
        texture: Option<([i32; 2], [i32; 2])>,
        rdram: &mut Rdram,
    ) {
        let (x0c, y0c, x1c, y1c) = scissor(self.tg);
        let (xh, yh) = ((rect[0] >> 2) as i32, (rect[1] >> 2) as i32);
        let ([s, t], [dsdx, dtdy]) = texture.unwrap_or_default();
        let coords = |y: i32| RectCoords {
            s,
            t: t + (((y - yh) * dtdy) >> 5),
            left: xh,
            dsdx,
        };
        let frag = Fragment {
            shade: [0; 4],
            z: 0,
            cvg: 8,
            cvbit: true,
        };
        for y in yh.max(y0c)..=(((rect[3] + 3) >> 2) as i32 - 1).min(y1c) {
            let (here, next) = (coords(y), coords(y + 1));
            for x in xh.max(x0c)..=(((rect[2] + 3) >> 2) as i32 - 1).min(x1c) {
                self.pixel::<TWO, TEX, _>(x, y, &frag, &here, &next, rdram);
            }
        }
    }
}

/// The scissor as inclusive pixel limits `(x0, y0, x1, y1)`.
fn scissor(tg: &Target) -> (i32, i32, i32, i32) {
    (
        (tg.scissor[0] >> 2) as i32,
        (tg.scissor[1] >> 2) as i32,
        (tg.scissor[2] >> 2) as i32 - 1,
        ((tg.scissor[3] + 3) >> 2) as i32 - 1,
    )
}

/// Draws `tri` into the colour image.
pub fn draw(tri: &Triangle, tg: &Target, rdram: &mut Rdram) {
    if tg.color_image.size < 2 {
        return;
    }
    let dz = tri
        .depth
        .as_ref()
        .map_or(Dz::FLAT, |d| Dz::of_slopes(d.dx[0], d.dy[0]));
    let textured = tri.texture.is_some();
    let mut p = Primitive::new(tg, tri.tile, tri.max_level, dz, textured);
    match (p.plan.two_cycle, textured) {
        (false, false) => p.triangle::<false, false>(tri, rdram),
        (false, true) => p.triangle::<false, true>(tri, rdram),
        (true, false) => p.triangle::<true, false>(tri, rdram),
        (true, true) => p.triangle::<true, true>(tri, rdram),
    }
    tg.last_memory.set(p.last_memory);
    tg.last_dz.set(p.last_dz);
}

/// A rectangle in 1-cycle or 2-cycle mode: `rect` is xh, yh, xl, yl in u10.2, `st` the texture
/// coordinate (s10.5) at its upper-left and `delta` the steps per pixel (s5.10); None for a Fill
/// Rectangle, which has no texture.
pub fn draw_rect(
    tg: &Target,
    rect: [u32; 4],
    tile: usize,
    texture: Option<([i32; 2], [i32; 2])>,
    rdram: &mut Rdram,
) {
    if tg.color_image.size < 2 {
        return;
    }
    let textured = texture.is_some();
    let mut p = Primitive::new(tg, tile, 0, Dz::FLAT, textured);
    match (p.plan.two_cycle, textured) {
        (false, false) => p.rectangle::<false, false>(rect, texture, rdram),
        (false, true) => p.rectangle::<false, true>(rect, texture, rdram),
        (true, false) => p.rectangle::<true, false>(rect, texture, rdram),
        (true, true) => p.rectangle::<true, true>(rect, texture, rdram),
    }
    tg.last_memory.set(p.last_memory);
    tg.last_dz.set(p.last_dz);
}

/// The colour and stored coverage (0..=7) of the colour image pixel at `at`; black with full
/// coverage past the end of RDRAM.
#[inline(always)]
fn read_pixel(rdram: &Rdram, hidden: &RefCell<Vec<u8>>, at: usize, bytes: usize) -> ([u8; 3], u32) {
    if bytes == 2 {
        let Some(v) = rdram.get16(at) else {
            return ([0; 3], 7);
        };
        let (colour, coverage) = pixel::rgba16(v, hidden.borrow().get(at >> 1).copied());
        (colour, coverage.into())
    } else {
        let Some(v) = rdram.get32(at) else {
            return ([0; 3], 7);
        };
        let (colour, coverage) = pixel::rgba32(v);
        (colour, coverage.into())
    }
}

/// After a fill or copy wrote the halfword at `at`: its hidden bits are 3 when its lowest bit (in
/// a 16-bit pixel the high coverage bit) is set and 0 otherwise, as the console writes them.
pub(super) fn set_hidden(hidden: &RefCell<Vec<u8>>, rdram: &Rdram, at: usize) {
    let Some(px) = rdram.get16(at) else {
        return;
    };
    put_hidden(hidden, at, bits_of_lowest_bit(px));
}

/// Sets the hidden bits of the halfword at `at`.
#[inline(always)]
fn put_hidden(hidden: &RefCell<Vec<u8>>, at: usize, bits: u8) {
    let mut h = hidden.borrow_mut();
    if h.len() <= at >> 1 {
        h.resize((at >> 1) + 1, UNWRITTEN);
    }
    h[at >> 1] = bits;
}

#[inline(always)]
fn write_pixel(
    rdram: &mut Rdram,
    hidden: &RefCell<Vec<u8>>,
    at: usize,
    bytes: usize,
    c: [i32; 3],
    cvg: u8,
) {
    if bytes == 2 {
        let v = (c[0] as u16 >> 3) << 11
            | (c[1] as u16 >> 3) << 6
            | (c[2] as u16 >> 3) << 1
            | (cvg >> 2) as u16;
        if !rdram.set16(at, v) {
            return;
        }
        put_hidden(hidden, at, cvg & 3);
    } else {
        let pixel = [c[0] as u8, c[1] as u8, c[2] as u8, cvg << 5];
        if !rdram.set32(at, u32::from_be_bytes(pixel)) {
            return;
        }
        // The upper halfword ends in green, the lower in the coverage's zeros
        // (angrylion-rdp-plus `fbwrite_32`).
        put_hidden(hidden, at, bits_of_lowest_bit(c[1] as u16));
        put_hidden(hidden, at + 2, 0);
    }
}

/// A triangle in COPY mode: texels go to a 16-bit colour image as they are, four to a cycle, so the
/// horizontal step is dsdx / 4. A texel whose lowest bit is 0 is left out when alpha compare is on.
pub fn draw_copy(tri: &Triangle, tg: &Target, rdram: &mut Rdram) {
    let m = tg.regs.modes;
    let Some(tex) = tri.texture.as_ref() else {
        return;
    };
    if tg.color_image.size != 2 {
        return;
    }
    let (row0, row1) = tri.rows();
    let (x0c, y0c, x1c, y1c) = scissor(tg);
    let tile = &tg.tiles[tri.tile & 7];
    for y in row0.max(y0c)..=(row1 - 1).min(y1c) {
        let Some((first, last)) = tri.span(y) else {
            continue;
        };
        // The scissor's right column is drawn in this mode, unless the span starts on it.
        let right = x1c + 1;
        if first >= right || last < x0c {
            continue;
        }
        let (first, last) = (first.max(x0c), last.min(right));
        // The texture starts at the clipped span's pixel on the major side.
        let (origin, end) = (tri.origin(y), if tri.flip { first } else { last });
        for x in first..=last {
            let (s, t) = (
                tex.copy_at(0, x, end, &origin) >> 16,
                tex.copy_at(1, x, end, &origin) >> 16,
            );
            let Some(texel) = tg.tmem.texel16(tile, s, t, bits(m, 47, 47) == 1) else {
                continue;
            };
            if bits(m, 0, 0) == 1 && texel & 1 == 0 {
                continue;
            }
            let at =
                tg.color_image.addr as usize + (y * tg.color_image.width as i32 + x) as usize * 2;
            rdram.set16(at, texel);
            set_hidden(tg.hidden, rdram, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blenders_table_holds_the_bit_serial_division() {
        // Answers of the division as it ran per pixel, before the table (nr-99pa.21).
        for (i, quotient) in [
            (0x0840, 64),
            (0x1234, 26),
            (0x4321, 100),
            (0x5555, 170),
            (0x7FFF, 170),
        ] {
            assert_eq!(BLDIV[i], quotient, "{i:#x}");
        }
        for i in 0..0x8000 {
            assert_eq!(
                i32::from(BLDIV[i as usize]),
                bit_serial_division(i),
                "{i:#x}"
            );
        }
    }

    /// Every value s or t can take (the high half of a 32-bit word) against the w at the ends of
    /// its range and around the powers of two: the quotient the 64-bit divide gave.
    #[test]
    fn perspective_divides_the_extremes_as_64_bits_do() {
        let ws = (0..15).flat_map(|n| [(1 << n) - 1, 1 << n, (1 << n) + 1]);
        for w in ws.chain([0x7FFF]).filter(|&w| w > 0 && w <= 0x7FFF) {
            for s in -0x8000..0x8000 {
                let wide = ((i64::from(s) * 0x8000) / i64::from(w)).clamp(-0x8000, 0x7FFF);
                assert_eq!(i64::from(perspective_divide(s, w)), wide, "{s} / {w}");
            }
        }
    }

    #[test]
    fn a_16_bit_pixel_round_trips_every_stored_coverage() {
        for cvg in 0..8u8 {
            let mut rdram = Rdram::new(16);
            let hidden = RefCell::new(Vec::new());
            write_pixel(&mut rdram, &hidden, 4, 2, [255, 0, 0], cvg);
            let (rgb, back) = read_pixel(&rdram, &hidden, 4, 2);
            assert_eq!(back, cvg as u32);
            assert_eq!(rgb[0], 248);
        }
    }

    #[test]
    fn a_32_bit_pixel_round_trips_every_stored_coverage() {
        for cvg in 0..8u8 {
            let mut rdram = Rdram::new(16);
            let hidden = RefCell::new(Vec::new());
            write_pixel(&mut rdram, &hidden, 4, 4, [1, 2, 3], cvg);
            assert_eq!(read_pixel(&rdram, &hidden, 4, 4), ([1, 2, 3], cvg as u32));
        }
    }

    #[test]
    fn a_z_word_never_written_reads_its_lowest_bit_and_a_written_one_what_it_holds() {
        // Halfword 0 lies before the written one, inside the store; halfword 8 past its end.
        let hidden = RefCell::new(Vec::new());
        put_hidden(&hidden, 4, 1);
        for at in [0, 16] {
            assert_eq!(z_hidden(&hidden, at, 0x6001), 3, "at {at}");
            assert_eq!(z_hidden(&hidden, at, 0x6000), 0, "at {at}");
        }
        assert_eq!(z_hidden(&hidden, 4, 0x6000), 1);
    }

    #[test]
    fn a_32_bit_pixel_sets_the_hidden_bits_of_both_its_halfwords() {
        // angrylion-rdp-plus `fbwrite_32`: the upper halfword's lowest bit is green's, the lower
        // one's is 0 (coverage in bits 7..5).
        for (green, upper) in [(2, 0), (3, 3)] {
            let mut rdram = Rdram::new(16);
            let hidden = RefCell::new(vec![1; 8]);
            write_pixel(&mut rdram, &hidden, 4, 4, [1, green, 3], 7);
            assert_eq!(hidden.borrow()[2..4], [upper, 0], "green {green}");
        }
    }
}
