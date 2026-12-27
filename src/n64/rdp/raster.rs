//! Rectangles in FILL and COPY mode: whole pixels, no blending, no combiner.

use super::{Image, Tile, pipeline::set_hidden, tmem::Tmem};
use crate::n64::rdram::Rdram;
use std::cell::RefCell;

/// The pixel span `[lo, hi]` of a rectangle edge pair in u10.2 coordinates, inclusive on both ends
/// in these modes: the upper-left rounds down and the lower-right up (n64brew `Fill Rectangle`).
fn span(high: u32, low: u32) -> (u32, u32) {
    (high >> 2, (low + 3) >> 2)
}

/// The pixels a rectangle covers inside the scissor: x inclusive on the right, y exclusive at the
/// bottom (n64brew `Set Scissor`, hazards).
fn clipped(scissor: [u32; 4], rect: [u32; 4]) -> (u32, u32, u32, u32) {
    let (x0, x1) = span(rect[0], rect[2]);
    let (y0, y1) = span(rect[1], rect[3]);
    (
        x0.max(scissor[0] >> 2),
        x1.min(scissor[2] >> 2),
        y0.max(scissor[1] >> 2),
        y1.min(((scissor[3] + 3) >> 2).saturating_sub(1)),
    )
}

/// FILL mode: the 32-bit fill colour repeated through memory, as bytes.
pub fn fill_rectangle(
    image: &Image,
    fill: u32,
    scissor: [u32; 4],
    rect: [u32; 4],
    rdram: &mut Rdram,
    hidden: &RefCell<Vec<u8>>,
) {
    // A 4-bit colour image crashes the RDP (n64brew `Set Color Image`): nothing is drawn.
    if image.size == 0 {
        return;
    }
    let bytes = 1 << (image.size - 1);
    let (x0, x1, y0, y1) = clipped(scissor, rect);
    if x1 < x0 {
        return;
    }
    for y in y0..=y1 {
        let at = image.addr as usize + (y * image.width + x0) as usize * bytes;
        fill_row(rdram, hidden, at, (x1 - x0 + 1) as usize, bytes, fill);
    }
}

/// `pixels` pixels of `bytes` bytes from `at`, filled with the fill colour, as far as RDRAM goes.
fn fill_row(
    rdram: &mut Rdram,
    hidden: &RefCell<Vec<u8>>,
    at: usize,
    pixels: usize,
    bytes: usize,
    fill: u32,
) {
    // The fill colour is laid over memory by address: byte `a` takes byte `a & 3` of the
    // big-endian word, so a whole aligned word is the fill colour itself.
    let byte = fill.to_be_bytes();
    let end = (at + pixels * bytes).min(rdram.len());
    let mut a = at;
    while a < end {
        if a & 3 == 0 && a + 4 <= end {
            rdram.write32(a, fill);
            a += 4;
        } else {
            rdram.set8(a, byte[a & 3]);
            a += 1;
        }
    }
    // Every halfword of a 16-bit or 32-bit fill takes its hidden bits from the colour
    // (angrylion-rdp-plus `fbfill_16`, `fbfill_32`).
    if bytes >= 2 {
        for halfword in 0..pixels * bytes / 2 {
            set_hidden(hidden, rdram, at + halfword * 2);
        }
    }
}

pub struct CopyArgs<'a> {
    pub color_image: Image,
    pub tile: Tile,
    pub tmem: &'a Tmem,
    pub tlut: bool,
    pub alpha_compare: bool,
    pub scissor: [u32; 4],
    pub hidden: &'a RefCell<Vec<u8>>,
    /// xh, yh, xl, yl in u10.2.
    pub rect: [u32; 4],
    /// s, t in s10.5.
    pub st: [i16; 2],
    /// dsdx, dtdy in s5.10.
    pub delta: [i16; 2],
}

/// COPY mode: texels are copied to a 16-bit colour image, four to a cycle, so the horizontal step
/// is dsdx / 4 per pixel. A texel whose lowest bit is 0 is left out when alpha compare is on.
pub fn copy_rectangle(a: &CopyArgs, rdram: &mut Rdram) {
    if a.color_image.size != 2 {
        return;
    }
    let (x0, x1, y0, y1) = clipped(a.scissor, a.rect);
    let (xh, yh) = (a.rect[0] >> 2, a.rect[1] >> 2);
    for y in y0..=y1 {
        let down = ((y - yh) as i32 * a.delta[1] as i32) >> 5;
        for x in x0..=x1 {
            let across = ((x - xh) as i32 * a.delta[0] as i32) >> 7;
            let (s, t) = (a.st[0] as i32 + across, a.st[1] as i32 + down);
            let Some(texel) = a.tmem.texel16(&a.tile, s, t, a.tlut) else {
                continue;
            };
            if a.alpha_compare && texel & 1 == 0 {
                continue;
            }
            let at = a.color_image.addr as usize + (y * a.color_image.width + x) as usize * 2;
            rdram.set16(at, texel);
            set_hidden(a.hidden, rdram, at);
        }
    }
}

/// FILL mode triangle: the fill colour over every covered pixel, laid on memory by address as the
/// rectangle does.
pub fn fill_triangle(
    tri: &super::triangle::Triangle,
    image: &Image,
    fill: u32,
    scissor: [u32; 4],
    rdram: &mut Rdram,
    hidden: &RefCell<Vec<u8>>,
) {
    if image.size == 0 {
        return;
    }
    let bytes = 1 << (image.size - 1);
    let (row0, row1) = tri.rows();
    for y in row0.max((scissor[1] >> 2) as i32)..row1.min(((scissor[3] + 3) >> 2) as i32) {
        let Some((x0, x1)) = tri.span(y) else {
            continue;
        };
        // As a fill rectangle's, the scissor's right column is drawn, unless the span starts there.
        let (left, right) = ((scissor[0] >> 2) as i32, (scissor[2] >> 2) as i32);
        if x0 >= right || x1 < left {
            continue;
        }
        let (x0, x1) = (x0.max(left), x1.min(right));
        if x1 >= x0 {
            let at = image.addr as usize + (y * image.width as i32 + x0) as usize * bytes;
            fill_row(rdram, hidden, at, (x1 - x0 + 1) as usize, bytes, fill);
        }
    }
}
