//! Triangles: the command's decoding and the edge walk (n64brew `Reality Display Processor/
//! Commands`, Fill Triangle).
//!
//! A scanline is walked as four sub-scanlines. `span` is the any-sub-scanline pixel range (fill
//! and copy mode); `coverage` is the 8-sample mask the shaded pipeline draws from. Edge stepping
//! and where a scanline's attributes start follow angrylion-rdp-plus (`rasterizer.c`) as
//! behaviour, rewritten here: n64brew does not describe them.

use super::coverage;

/// One interpolated attribute set in s15.16: its value at the major edge's start, its step across
/// a scanline (`dx`), along the major edge (`de`) and down a column (`dy`, which corrects the start
/// of a scanline, see `SpanOrigin`, and moves a partly covered pixel's depth and shade down to its
/// first covered sample). Up to four channels (r, g, b, a), (s, t, w) or (z).
#[derive(Debug, Clone, Copy, Default)]
pub struct Interp {
    pub v: [i32; 4],
    pub dx: [i32; 4],
    pub de: [i32; 4],
    pub dy: [i32; 4],
}

/// Where one scanline's attributes are taken.
#[derive(Debug, Clone, Copy)]
pub struct SpanOrigin {
    /// Scanlines below the triangle's first.
    rows: i32,
    /// The major edge's whole pixel and the eight bits of fraction below it.
    x: i32,
    xfrac: i32,
    /// The major edge leans so that the console samples at the fourth sub-scanline instead of the
    /// first, adding 3/4 of `de - dy`.
    late: bool,
}

/// An attribute set along one scanline: each channel's value at column `x` and its step.
#[derive(Debug, Clone, Copy, Default)]
pub struct Line {
    x: i32,
    base: [i32; 4],
    step: [i32; 4],
}

impl Line {
    /// Channel `c` at pixel `x`.
    #[inline(always)]
    pub fn at(&self, c: usize, x: i32) -> i32 {
        self.base[c].wrapping_add((x - self.x).wrapping_mul(self.step[c]))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Triangle {
    /// The major edge (xh) is the left one.
    pub flip: bool,
    pub tile: usize,
    /// The mip levels below `tile` (header bits 53:51).
    pub max_level: u32,
    /// s11.2.
    pub yl: i32,
    pub ym: i32,
    pub yh: i32,
    /// s15.16.
    pub xl: i32,
    pub dxl: i32,
    pub xh: i32,
    pub dxh: i32,
    pub xm: i32,
    pub dxm: i32,
    pub shade: Option<Interp>,
    pub texture: Option<Interp>,
    pub depth: Option<Interp>,
}

fn signed(v: u64, bits: u32) -> i32 {
    (((v << (64 - bits)) as i64) >> (64 - bits)) as i32
}

/// Four 16-bit fields (high part, low part) of two words, joined into four s15.16 values.
fn join(hi: u64, lo: u64) -> [i32; 4] {
    let mut out = [0; 4];
    for (i, o) in out.iter_mut().enumerate() {
        let shift = 48 - 16 * i as u32;
        *o = ((((hi >> shift) & 0xFFFF) as u32) << 16 | ((lo >> shift) & 0xFFFF) as u32) as i32;
    }
    out
}

fn interp(w: &[u64]) -> Interp {
    Interp {
        v: join(w[0], w[2]),
        dx: join(w[1], w[3]),
        de: join(w[4], w[6]),
        dy: join(w[5], w[7]),
    }
}

impl Triangle {
    /// Decodes the command's words (`w[0]` carries the opcode and its shade, texture and depth
    /// flags, which say how many follow).
    pub fn decode(w: &[u64]) -> Self {
        let edge = |w: u64| {
            (
                signed(w >> 32 & 0x0FFF_FFFF, 28),
                signed(w & 0x3FFF_FFFF, 30),
            )
        };
        let (xl, dxl) = edge(w[1]);
        let (xh, dxh) = edge(w[2]);
        let (xm, dxm) = edge(w[3]);
        let mut at = 4;
        let mut take = |n: usize, f: bool| {
            f.then(|| {
                let words = &w[at..at + n];
                at += n;
                words
            })
        };
        let op = (w[0] >> 56) as u32;
        let shade = take(8, op & 4 != 0).map(interp);
        let texture = take(8, op & 2 != 0).map(interp_texture);
        let depth = take(2, op & 1 != 0).map(|d| Interp {
            v: [(d[0] >> 32) as i32, 0, 0, 0],
            dx: [d[0] as i32, 0, 0, 0],
            de: [(d[1] >> 32) as i32, 0, 0, 0],
            dy: [d[1] as i32, 0, 0, 0],
        });
        Self {
            flip: w[0] >> 55 & 1 == 1,
            tile: (w[0] >> 48) as usize & 7,
            max_level: (w[0] >> 51) as u32 & 7,
            yl: signed(w[0] >> 32 & 0x3FFF, 14),
            ym: signed(w[0] >> 16 & 0x3FFF, 14),
            yh: signed(w[0] & 0x3FFF, 14),
            xl,
            dxl,
            xh,
            dxh,
            xm,
            dxm,
            shade,
            texture,
            depth,
        }
    }

    /// The scanlines the triangle touches, `[first, last)`.
    pub fn rows(&self) -> (i32, i32) {
        (self.yh >> 2, (self.yl + 3) >> 2)
    }

    /// The major edge's x (s15.16) at sub-scanline `sub`. The edge walker drops the lowest bit
    /// of the start and of the step per sub-scanline.
    fn major_x(&self, sub: i32) -> i64 {
        walk(self.xh, self.dxh, sub - (self.yh >> 2) * 4)
    }

    /// Sub-scanline `sub` (in quarter scanlines): the left and right edge x (s15.16), or None
    /// outside the triangle's y range or where the edges have crossed (compared at quarter pixels).
    fn edges(&self, sub: i32) -> Option<(i64, i64)> {
        if sub < self.yh || sub >= self.yl {
            return None;
        }
        let major = self.major_x(sub);
        let minor = if sub < self.ym {
            walk(self.xm, self.dxm, sub - (self.yh >> 2) * 4)
        } else {
            walk(self.xl, self.dxl, sub - self.ym)
        };
        let (left, right) = if self.flip {
            (major, minor)
        } else {
            (minor, major)
        };
        (right >> 14 >= left >> 14).then_some((left, right))
    }

    /// Fill and copy mode: the pixels `[first, last]` of scanline `y`, every pixel either edge
    /// touches on any sub-scanline, both ends included.
    pub fn span(&self, y: i32) -> Option<(i32, i32)> {
        (y * 4..y * 4 + 4)
            .filter_map(|sub| self.edges(sub))
            .map(|(left, right)| ((left >> 16) as i32, (right >> 16) as i32))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Where scanline `y`'s attributes are taken.
    pub fn origin(&self, y: i32) -> SpanOrigin {
        let late = (self.dxh < 0) == self.flip;
        let x = self.major_x(y * 4 + if late { 3 } else { 0 });
        SpanOrigin {
            rows: y - (self.yh >> 2),
            x: (x >> 16) as i32,
            xfrac: (x >> 8) as i32 & 0xFF,
            late,
        }
    }

    /// Scanline `y`'s anti-aliasing coverage in the columns `clip`: one 8-sample mask per pixel
    /// (see `coverage`) at the start of `buf`, as the first pixel and how many.
    pub fn coverage(&self, y: i32, clip: (i32, i32), buf: &mut [u8]) -> Option<(i32, usize)> {
        let subs = [0, 1, 2, 3].map(|i| {
            let (l, r) = self.edges(y * 4 + i)?;
            Some((coverage::edge_eighths(l), coverage::edge_eighths(r)))
        });
        coverage::masks_into(subs, clip, buf)
    }
}

/// An edge `subs` sub-scanlines after it was at `x`, moving `dx` per scanline.
fn walk(x: i32, dx: i32, subs: i32) -> i64 {
    (x & !1) as i64 + ((dx >> 2) & !1) as i64 * subs as i64
}

/// The texture words keep s, t and w as 32-bit values whose high half is s10.5: the same layout
/// as the shade words, s15.16 apart from the radix point.
fn interp_texture(w: &[u64]) -> Interp {
    interp(w)
}

impl Interp {
    /// Channel `c` at the whole pixel of the major edge on the scanline: `across` is the step
    /// that takes the value from the edge's fraction back to that pixel (0 in copy mode).
    fn start(&self, c: usize, o: &SpanOrigin, across: i32) -> i32 {
        let value = self.v[c].wrapping_add(self.de[c].wrapping_mul(o.rows));
        let late = if o.late {
            let (de, dy) = (self.de[c] & !0x1FF, self.dy[c] & !0x1FF);
            (de.wrapping_sub(de >> 2)).wrapping_sub(dy.wrapping_sub(dy >> 2))
        } else {
            0
        };
        (value & !0x1FF)
            .wrapping_add(late)
            .wrapping_sub(o.xfrac.wrapping_mul(across))
            & !0x3FF
    }

    /// The 18-bit (15.3) depth of a pixel whose depth at its corner is `z` (s15.16), taken
    /// `across` and `down` quarters of a pixel into it, where its first covered sample is
    /// (angrylion-rdp-plus `z_correct`). Out of range, the top two of 19 bits say which way it
    /// left: 10 saturates at the largest depth and 11 is below zero.
    #[inline(always)]
    pub fn depth_of_sample(&self, z: i32, (across, down): (i32, i32)) -> i32 {
        let moved = across * (self.dx[0] >> 10) + down * (self.dy[0] >> 10);
        let z = ((((z >> 10) & 0x3F_FFFF) << 2) + moved) >> 5;
        match z >> 17 & 3 {
            2 => 0x3FFFF,
            3 => 0,
            _ => z & 0x3FFFF,
        }
    }

    /// The shade channels, before the 9-bit clamp, of the pixel at column `x` of `line`, taken
    /// `across` and `down` quarters of a pixel into it, where its first covered sample is
    /// (angrylion-rdp-plus `rgba_correct`, which also keeps only 13 bits of each slope; the 9-bit
    /// clamp drops whatever that would have changed).
    #[inline(always)]
    pub fn shade_of_sample(&self, line: &Line, x: i32, (across, down): (i32, i32)) -> [i32; 4] {
        [0, 1, 2, 3].map(|c| {
            let moved = across * (self.dx[c] >> 14) + down * (self.dy[c] >> 14);
            (((line.at(c, x) >> 14) << 2) + moved) >> 4
        })
    }

    fn line(&self, o: &SpanOrigin, step: [i32; 4]) -> Line {
        Line {
            x: o.x,
            base: [0, 1, 2, 3].map(|c| self.start(c, o, (self.dx[c] >> 8) & !1)),
            step,
        }
    }

    /// The colour or texture channels along the scanline at `o`.
    pub fn line_at(&self, o: &SpanOrigin) -> Line {
        self.line(o, self.dx.map(|d| d & !0x1F))
    }

    /// The depth along the scanline at `o`, as channel 0: its step across keeps every bit.
    pub fn depth_line_at(&self, o: &SpanOrigin) -> Line {
        self.line(o, self.dx)
    }

    /// Channel `c` at pixel `x` in copy mode, which starts at the span's pixel on the major side
    /// (`end`) and steps a quarter of `dx` per pixel, four pixels to a cycle.
    pub fn copy_at(&self, c: usize, x: i32, end: i32, o: &SpanOrigin) -> i32 {
        let across = (x - end) as i64 * (self.dx[c] & !0x1F) as i64 / 4;
        self.start(c, o, 0).wrapping_add(across as i32)
    }
}
