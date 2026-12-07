//! The pixel pipeline of 1-cycle and 2-cycle mode: texture fetch, colour combiner, alpha compare,
//! blender, Z buffer, dither and the colour image write (n64brew `Reality Display Processor`,
//! `/Commands` Set Other Modes and Set Combine Mode).
//!
//! Where a mode needs the hardware's anti-aliasing coverage it sees full coverage, and the Z
//! buffer holds the 16-bit depth the triangle's z gives, not the console's compressed form.

use super::lod;
use super::tmem::Tmem;
use super::triangle::{Interp, Triangle};
use super::{Image, Tile};

/// The LOD fraction of a pixel with no texture, or whose LOD nothing reads: fully on, so a combiner
/// that multiplies by it passes the other input (Krom's texture demos rely on it for their alpha).
const LOD_FRACTION: i32 = 0xFF;
const MAGIC: [u8; 16] = [0, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
const BAYER: [u8; 16] = [0, 4, 1, 5, 4, 0, 5, 1, 3, 7, 2, 6, 7, 3, 6, 2];

/// The registers the pixel pipeline reads.
#[derive(Debug, Clone, Copy, Default)]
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
}

fn bits(v: u64, hi: u32, lo: u32) -> u32 {
    ((v >> lo) & ((1 << (hi - lo + 1)) - 1)) as u32
}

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

/// Everything the combiner can take as an input for one pixel; each colour is r, g, b, a.
struct Inputs {
    combined: [i32; 4],
    tex0: [i32; 4],
    tex1: [i32; 4],
    prim: [i32; 4],
    shade: [i32; 4],
    env: [i32; 4],
    prim_lod_frac: i32,
    lod_frac: i32,
    k4: i32,
    k5: i32,
    key_center: [i32; 3],
    key_scale: [i32; 3],
}

fn combine_cycle(w: u64, second: bool, i: &Inputs) -> [i32; 4] {
    // The field positions of Set Combine Mode, cycle 0 then cycle 1.
    let f = |hi, lo| bits(w, hi, lo) as usize;
    let (ra, rb, rc, rd, aa, ab, ac, ad) = if second {
        (
            f(40, 37),
            f(27, 24),
            f(36, 32),
            f(8, 6),
            f(23, 21),
            f(5, 3),
            f(20, 18),
            f(2, 0),
        )
    } else {
        (
            f(55, 52),
            f(31, 28),
            f(51, 47),
            f(17, 15),
            f(46, 44),
            f(14, 12),
            f(43, 41),
            f(11, 9),
        )
    };
    let rgb = |c: usize| [i.combined, i.tex0, i.tex1, i.prim, i.shade, i.env][c];
    let a_in = |s: usize, c: usize| match s {
        0..=5 => rgb(s)[c],
        6 => 0x100,
        _ => 0,
    };
    let a_rgb = |c| match ra {
        7 => 0x20,
        _ => a_in(ra, c),
    };
    let b_rgb = |c| match rb {
        0..=5 => rgb(rb)[c],
        6 => i.key_center[c],
        7 => i.k4,
        _ => 0,
    };
    let c_rgb = |c| match rc {
        0..=5 => rgb(rc)[c],
        6 => i.key_scale[c],
        7 => i.combined[3],
        8 => i.tex0[3],
        9 => i.tex1[3],
        10 => i.prim[3],
        11 => i.shade[3],
        12 => i.env[3],
        13 => i.lod_frac,
        14 => i.prim_lod_frac,
        15 => i.k5,
        _ => 0,
    };
    let d_rgb = |c| a_in(rd, c);
    let alpha = |s: usize| match s {
        0..=5 => rgb(s)[3],
        6 => 0x100,
        _ => 0,
    };
    let c_alpha = match ac {
        0 => i.lod_frac,
        1 => i.tex0[3],
        2 => i.tex1[3],
        3 => i.prim[3],
        4 => i.shade[3],
        5 => i.env[3],
        6 => i.prim_lod_frac,
        _ => 0,
    };
    let mut out = [0; 4];
    for (c, o) in out.iter_mut().enumerate().take(3) {
        *o = ((abd(a_rgb(c)) - abd(b_rgb(c))) * c_in(c_rgb(c)) + (abd(d_rgb(c)) << 8) + 0x80) >> 8;
    }
    out[3] =
        ((abd(alpha(aa)) - abd(alpha(ab))) * c_in(c_alpha) + (abd(alpha(ad)) << 8) + 0x80) >> 8;
    out.map(|v| v & 0x1FF)
}

/// One texture lookup of a tile at (s, t) in s10.5 with the filter the other modes pick.
fn sample(tg: &Target, tile: usize, s: i32, t: i32) -> [i32; 4] {
    let m = tg.regs.modes;
    let tile = &tg.tiles[tile & 7];
    let tlut = bits(m, 47, 47) == 1;
    let tlut_ia = bits(m, 46, 46) == 1;
    let (s, t) = (Tmem::shifted(tile, 0, s), Tmem::shifted(tile, 1, t));
    // A YUV tile with bi_lerp_0 (bit 43, the first filter cycle, which 1-cycle mode uses) clear goes through the texture filter's colour
    // conversion (Set Convert), one texel, no bilinear mix.
    if tile.format == 1 && bits(m, 43, 43) == 0 {
        let [y, u, v] = tg.tmem.texel_yuv(
            tile,
            Tmem::wrap(tile, 0, s >> 5, true),
            Tmem::wrap(tile, 1, t >> 5, true),
        );
        let [k0, k1, k2, k3] = tg.regs.convert;
        let f = |v: i32| v & 0x1FF;
        return [
            f(y + ((k0 * v + 0x80) >> 8)),
            f(y + ((k1 * u + k2 * v + 0x80) >> 8)),
            f(y + ((k3 * u + 0x80) >> 8)),
            f(y),
        ];
    }
    let fetch = |si: i32, ti: i32| {
        tg.tmem.texel(
            tile,
            tlut,
            tlut_ia,
            Tmem::wrap(tile, 0, si, true),
            Tmem::wrap(tile, 1, ti, true),
        )
    };
    if bits(m, 45, 45) == 0 {
        return fetch(s >> 5, t >> 5).map(|v| v as i32);
    }
    let (s0, t0) = (s >> 5, t >> 5);
    let (sf, tf) = (s & 31, t & 31);
    let (a, b, c, d) = (
        fetch(s0, t0),
        fetch(s0 + 1, t0),
        fetch(s0, t0 + 1),
        fetch(s0 + 1, t0 + 1),
    );
    let mut out = [0; 4];
    for k in 0..4 {
        let (a, b, c, d) = (a[k] as i32, b[k] as i32, c[k] as i32, d[k] as i32);
        // 3-point filter: the triangle the position falls in, from the lower-left texel.
        out[k] = if sf + tf >= 32 {
            d + (((b - d) * (32 - tf)) >> 5) + (((c - d) * (32 - sf)) >> 5)
        } else {
            a + (((b - a) * sf) >> 5) + (((c - a) * tf) >> 5)
        };
    }
    out
}

/// The blender's input colour or alpha (n64brew Set Other Modes, Blender Configuration).
struct Blend {
    pixel: [i32; 3],
    memory: [i32; 3],
    cc_alpha: i32,
    shade_alpha: i32,
}

fn blend_cycle(m: u64, cycle: usize, prev: [i32; 3], b: &Blend, tg: &Target) -> [i32; 3] {
    let sh = 2 * cycle as u32;
    let (m1a, m1b, m2a, m2b) = (
        bits(m, 31 - sh, 30 - sh),
        bits(m, 27 - sh, 26 - sh),
        bits(m, 23 - sh, 22 - sh),
        bits(m, 19 - sh, 18 - sh),
    );
    let color = |sel: u32| match sel {
        0 if cycle == 0 => b.pixel,
        0 => prev,
        1 => b.memory,
        2 => [0, 1, 2].map(|i| tg.regs.blend[i] as i32),
        _ => [0, 1, 2].map(|i| tg.regs.fog[i] as i32),
    };
    let a = match m1b {
        0 => b.cc_alpha,
        1 => tg.regs.fog[3] as i32,
        2 => b.shade_alpha,
        _ => 0,
    } >> 3;
    let b5 = match m2b {
        0 => 31 - a,
        1 => 7 << 2,
        2 => 31,
        _ => 0,
    };
    let (p, mm) = (color(m1a), color(m2a));
    let mut out = [0; 3];
    for k in 0..3 {
        out[k] = (p[k] * a + mm[k] * (b5 + 1)) >> 5;
    }
    out
}

fn dither(v: i32, d: u8) -> i32 {
    let v = v.clamp(0, 255);
    if v & 7 > d as i32 {
        if v > 247 { 255 } else { (v & 0xF8) + 8 }
    } else {
        v & 0xF8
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

/// What one pixel's inputs come from: a triangle's interpolators or a rectangle's steps.
struct Source<'a> {
    tile: usize,
    /// The mip levels below `tile`.
    max_level: u32,
    shade: [i32; 4],
    z: i32,
    /// The (s, t) of a pixel column in s10.5 on this scanline, None without a texture.
    st: Option<&'a dyn Fn(i32) -> (i32, i32)>,
    /// The same on the next scanline, for the LOD's step down.
    st_next: Option<&'a dyn Fn(i32) -> (i32, i32)>,
}

fn two_cycle(tg: &Target) -> bool {
    bits(tg.regs.modes, 53, 52) == 1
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
pub fn draw(tri: &Triangle, tg: &Target, rdram: &mut [u8]) {
    let m = tg.regs.modes;
    let (row0, row1) = tri.rows();
    let (x0c, y0c, x1c, y1c) = scissor(tg);
    if tg.color_image.size < 2 {
        return;
    }
    for y in row0.max(y0c)..=(row1 - 1).min(y1c) {
        let Some((x0, x1, major)) = tri.span(y) else {
            continue;
        };
        let chan = |i: &Option<Interp>, c: usize, px: i32| {
            i.as_ref().map_or(0, |i| i.at(c, px, y, row0, major, 1))
        };
        let st_at = |px: i32, y: i32, major: i64| {
            let chan = |c: usize| {
                tri.texture
                    .as_ref()
                    .map_or(0, |i| i.at(c, px, y, row0, major, 1))
            };
            let (mut s, mut t) = (chan(0) >> 16, chan(1) >> 16);
            if bits(m, 51, 51) == 1 {
                let w = (chan(2) >> 16) as i16 as i64;
                if w > 0 {
                    s = ((s as i64 * 0x8000) / w).clamp(-0x8000, 0x7FFF) as i32;
                    t = ((t as i64 * 0x8000) / w).clamp(-0x8000, 0x7FFF) as i32;
                }
            }
            (s, t)
        };
        let st = |px: i32| st_at(px, y, major);
        let next_major = tri.major_start(y + 1);
        let st_next = |px: i32| st_at(px, y + 1, next_major);
        for x in x0.max(x0c)..=x1.min(x1c) {
            let src = Source {
                tile: tri.tile,
                max_level: tri.max_level,
                shade: [0, 1, 2, 3].map(|c| (chan(&tri.shade, c, x) >> 16).clamp(0, 255)),
                z: if tri.depth.is_some() {
                    (chan(&tri.depth, 0, x) >> 16).clamp(0, 0xFFFF)
                } else {
                    0
                },
                st: tri.texture.is_some().then_some(&st),
                st_next: tri.texture.is_some().then_some(&st_next),
            };
            pixel(tg, x, y, &src, rdram);
        }
    }
}

/// A rectangle in 1-cycle or 2-cycle mode: `rect` is xh, yh, xl, yl in u10.2, `st` the texture
/// coordinate (s10.5) at its upper-left and `delta` the steps per pixel (s5.10); None for a Fill
/// Rectangle, which has no texture.
pub fn draw_rect(
    tg: &Target,
    rect: [u32; 4],
    tile: usize,
    texture: Option<([i32; 2], [i32; 2])>,
    rdram: &mut [u8],
) {
    if tg.color_image.size < 2 {
        return;
    }
    let (x0c, y0c, x1c, y1c) = scissor(tg);
    let (xh, yh) = ((rect[0] >> 2) as i32, (rect[1] >> 2) as i32);
    for y in yh.max(y0c)..=(((rect[3] + 3) >> 2) as i32 - 1).min(y1c) {
        let st = |px: i32| {
            let ([s, t], [dsdx, dtdy]) = texture.unwrap_or_default();
            (s + (((px - xh) * dsdx) >> 5), t + (((y - yh) * dtdy) >> 5))
        };
        let st_next = |px: i32| {
            let ([s, t], [dsdx, dtdy]) = texture.unwrap_or_default();
            (
                s + (((px - xh) * dsdx) >> 5),
                t + (((y + 1 - yh) * dtdy) >> 5),
            )
        };
        for x in xh.max(x0c)..=(((rect[2] + 3) >> 2) as i32 - 1).min(x1c) {
            let src = Source {
                tile,
                max_level: 0,
                shade: [0; 4],
                z: 0,
                st: texture.is_some().then_some(&st),
                st_next: texture.is_some().then_some(&st_next),
            };
            pixel(tg, x, y, &src, rdram);
        }
    }
}

/// Whether a combine word reads the LOD fraction as the RGB C input (13) or the alpha C input (0).
fn combine_reads_lod(w: u64) -> bool {
    [(51, 47), (36, 32)]
        .iter()
        .any(|&(h, l)| bits(w, h, l) == 13)
        || [(43, 41), (20, 18)]
            .iter()
            .any(|&(h, l)| bits(w, h, l) == 0)
}

/// The tiles and LOD fraction of the pixel at column `x`: from how far (s, t) moves to the next
/// pixel and to the next scanline, when texture LOD is on or the combiner reads the fraction.
fn pixel_lod(tg: &Target, x: i32, src: &Source) -> lod::Lod {
    let m = tg.regs.modes;
    let tex_lod = bits(m, 48, 48) == 1;
    let plain = lod::Lod {
        tile0: src.tile & 7,
        tile1: (src.tile + 1) & 7,
        frac: LOD_FRACTION,
    };
    let (Some(st), Some(st_next)) = (src.st, src.st_next) else {
        return plain;
    };
    if !tex_lod && !combine_reads_lod(tg.regs.combine) {
        return plain;
    }
    let (here, right, down) = (st(x), st(x + 1), st_next(x));
    let modes = lod::Modes {
        tex_lod,
        sharpen: bits(m, 49, 49) == 1,
        detail: bits(m, 50, 50) == 1,
        max_level: src.max_level,
        min_level: tg.regs.prim_min_level as i32,
    };
    lod::compute(
        src.tile & 7,
        &modes,
        [right.0 - here.0, right.1 - here.1],
        [down.0 - here.0, down.1 - here.1],
    )
}

fn pixel(tg: &Target, x: i32, y: i32, src: &Source, rdram: &mut [u8]) {
    let regs = tg.regs;
    let m = regs.modes;
    let two_cycle = two_cycle(tg);
    let shade = src.shade;
    let lod = pixel_lod(tg, x, src);
    let tex = |tile: usize, px: i32| match src.st {
        Some(st) => {
            let (s, t) = st(px);
            sample(tg, tile & 7, s, t)
        }
        None => [0; 4],
    };
    let widen = |c: [u8; 4]| c.map(|v| v as i32);
    let mut inp = Inputs {
        combined: [0; 4],
        tex0: tex(lod.tile0, x),
        tex1: tex(lod.tile1, x),
        prim: widen(regs.prim),
        shade,
        env: widen(regs.env),
        prim_lod_frac: regs.prim_lod_frac as i32,
        lod_frac: lod.frac,
        k4: regs.k4,
        k5: regs.k5,
        key_center: regs.key_center,
        key_scale: regs.key_scale,
    };
    let combined = if two_cycle {
        // Pipeline bug: the second cycle's TEX0 is the first cycle's TEX1 and its TEX1 the next
        // pixel's TEX0.
        let first = combine_cycle(regs.combine, false, &inp);
        inp.combined = first;
        inp.tex0 = tex(lod.tile1, x);
        inp.tex1 = tex(lod.tile0, x + 1);
        combine_cycle(regs.combine, true, &inp)
    } else {
        // 1-cycle: only the second cycle's setup is used, TEX1 is the next pixel's TEX0.
        inp.tex1 = tex(lod.tile0, x + 1);
        combine_cycle(regs.combine, true, &inp)
    };
    let cc = combined.map(clamp9);

    // Alpha compare: on the console the alpha dither value is added to the combined alpha before
    // the comparison, so alpha just under the threshold survives in some pixels (Krom's
    // AlphaCompare; angrylion-rdp-plus `get_dither_noise`).
    if bits(m, 0, 0) == 1 {
        let d = alpha_dither(bits(m, 39, 38), bits(m, 37, 36), x, y);
        if cc[3] + d < regs.blend[3] as i32 {
            return;
        }
    }

    // Z buffer.
    let z = if bits(m, 2, 2) == 1 {
        regs.prim_z as i32
    } else {
        src.z
    };
    let z_at = regs.z_image as usize + (y * tg.color_image.width as i32 + x) as usize * 2;
    if bits(m, 4, 4) == 1 {
        let Some(old) = rdram.get(z_at..z_at + 2) else {
            return;
        };
        if z > u16::from_be_bytes([old[0], old[1]]) as i32 {
            return;
        }
    }
    if bits(m, 5, 5) == 1
        && let Some(slot) = rdram.get_mut(z_at..z_at + 2)
    {
        slot.copy_from_slice(&(z as u16).to_be_bytes());
    }

    // Blender and write.
    let bytes = 1usize << (tg.color_image.size - 1);
    let at = tg.color_image.addr as usize + (y * tg.color_image.width as i32 + x) as usize * bytes;
    let memory = if bits(m, 6, 6) == 1 {
        read_pixel(rdram, at, bytes)
    } else {
        [0; 3]
    };
    let b = Blend {
        pixel: [cc[0], cc[1], cc[2]],
        memory: memory.map(|v| v as i32),
        cc_alpha: cc[3],
        shade_alpha: shade[3],
    };
    let mut out = blend_cycle(m, 0, b.pixel, &b, tg);
    if two_cycle {
        out = blend_cycle(m, 1, out, &b, tg);
    } else if bits(m, 14, 14) == 0 {
        // Without force blend only edge pixels blend; every pixel here has full coverage and
        // passes the P input.
        out = {
            let sel = bits(m, 31, 30);
            match sel {
                0 => b.pixel,
                1 => b.memory,
                2 => [0, 1, 2].map(|i| regs.blend[i] as i32),
                _ => [0, 1, 2].map(|i| regs.fog[i] as i32),
            }
        };
    }
    let rgb_dither = bits(m, 39, 38);
    let d = match rgb_dither {
        0 => Some(MAGIC[((y & 3) * 4 + (x & 3)) as usize]),
        1 => Some(BAYER[((y & 3) * 4 + (x & 3)) as usize]),
        _ => None,
    };
    let c = out.map(|v| v.clamp(0, 255));
    let c = match d {
        Some(d) if bytes == 2 => c.map(|v| dither(v, d)),
        _ => c,
    };
    write_pixel(rdram, at, bytes, c);
}

fn read_pixel(rdram: &[u8], at: usize, bytes: usize) -> [u8; 3] {
    let Some(px) = rdram.get(at..at + bytes) else {
        return [0; 3];
    };
    if bytes == 2 {
        let v = u16::from_be_bytes([px[0], px[1]]);
        // The 5-bit channels sit in the top bits with the low three clear, not bit-replicated:
        // the dither then cannot carry an unchanged colour up a step (nr-qwhh.17).
        let e = |c: u16| (c << 3) as u8;
        [e(v >> 11 & 31), e(v >> 6 & 31), e(v >> 1 & 31)]
    } else {
        [px[0], px[1], px[2]]
    }
}

fn write_pixel(rdram: &mut [u8], at: usize, bytes: usize, c: [i32; 3]) {
    let Some(px) = rdram.get_mut(at..at + bytes) else {
        return;
    };
    if bytes == 2 {
        let v = (c[0] as u16 >> 3) << 11 | (c[1] as u16 >> 3) << 6 | (c[2] as u16 >> 3) << 1 | 1;
        px.copy_from_slice(&v.to_be_bytes());
    } else {
        px.copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 0xE0]);
    }
}

/// A triangle in COPY mode: texels go to a 16-bit colour image as they are, four to a cycle, so the
/// horizontal step is dsdx / 4. A texel whose lowest bit is 0 is left out when alpha compare is on.
pub fn draw_copy(tri: &Triangle, tg: &Target, rdram: &mut [u8]) {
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
        let Some((x0, x1, major)) = tri.span(y) else {
            continue;
        };
        for x in x0.max(x0c)..=x1.min(x1c) {
            let (s, t) = (
                tex.at(0, x, y, row0, major, 4) >> 16,
                tex.at(1, x, y, row0, major, 4) >> 16,
            );
            let Some(texel) = tg.tmem.texel16(tile, s, t, bits(m, 47, 47) == 1) else {
                continue;
            };
            if bits(m, 0, 0) == 1 && texel & 1 == 0 {
                continue;
            }
            let at =
                tg.color_image.addr as usize + (y * tg.color_image.width as i32 + x) as usize * 2;
            if let Some(px) = rdram.get_mut(at..at + 2) {
                px.copy_from_slice(&texel.to_be_bytes());
            }
        }
    }
}
