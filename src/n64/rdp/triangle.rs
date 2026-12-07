//! Triangles: the command's decoding and the edge walk (n64brew `Reality Display Processor/
//! Commands`, Fill Triangle).
//!
//! A scanline is walked as four sub-scanlines. `span` is the any-sub-scanline pixel range (fill
//! mode); `coverage` is the 8-sample mask the shaded pipeline draws from.

use super::coverage;

/// One interpolated attribute set in s15.16: its value at the major edge's start, its step across
/// a scanline (`dx`) and along the major edge (`de`); `dy` is not needed (texture LOD steps to the next scanline by evaluating it), as every scanline starts
/// on the major edge. Up to four channels
/// (r, g, b, a), (s, t, w) or (z).
#[derive(Debug, Clone, Copy, Default)]
pub struct Interp {
    pub v: [i32; 4],
    pub dx: [i32; 4],
    pub de: [i32; 4],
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
            // Channel 1 of `dx` carries dzdy: the Z words have no other use for it.
            dx: [d[0] as i32, d[1] as i32, 0, 0],
            de: [(d[1] >> 32) as i32, 0, 0, 0],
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

    /// Sub-scanline `sub` (in quarter scanlines): the left and right edge x (s15.16), or None
    /// outside the triangle's y range.
    fn edges(&self, sub: i32) -> Option<(i64, i64)> {
        if sub < self.yh || sub >= self.yl {
            return None;
        }
        let base = (self.yh >> 2) * 4;
        let major = self.xh as i64 + self.dxh as i64 * (sub - base) as i64 / 4;
        let minor = if sub < self.ym {
            self.xm as i64 + self.dxm as i64 * (sub - base) as i64 / 4
        } else {
            self.xl as i64 + self.dxl as i64 * (sub - self.ym) as i64 / 4
        };
        Some(if self.flip {
            (major, minor)
        } else {
            (minor, major)
        })
    }

    /// The pixels `[first, last]` of scanline `y` covered by any of its sub-scanlines, and the
    /// major edge's x (s15.16) at the start of the scanline.
    pub fn span(&self, y: i32) -> Option<(i32, i32, i64)> {
        let mut range: Option<(i32, i32)> = None;
        for sub in y * 4..y * 4 + 4 {
            let Some((left, right)) = self.edges(sub) else {
                continue;
            };
            let first = ((left + 0xFFFF) >> 16) as i32;
            let last = ((right - 1) >> 16) as i32;
            if first <= last {
                range = Some(match range {
                    Some((a, b)) => (a.min(first), b.max(last)),
                    None => (first, last),
                });
            }
        }
        let (a, b) = range?;
        Some((a, b, self.major_start(y)))
    }

    /// The major edge's x (s15.16) at the start of scanline `y`.
    pub fn major_start(&self, y: i32) -> i64 {
        let base = (self.yh >> 2) * 4;
        self.xh as i64 + self.dxh as i64 * (y * 4 - base) as i64 / 4
    }

    /// Scanline `y`'s anti-aliasing coverage: the first pixel, one 8-sample mask per pixel (see
    /// `coverage`) and the major edge's x at the start of the scanline.
    pub fn coverage(&self, y: i32) -> Option<(i32, Vec<u8>, i64)> {
        let subs = [0, 1, 2, 3].map(|i| {
            let (l, r) = self.edges(y * 4 + i)?;
            // A sub-scanline whose edges have crossed (compared at quarter pixels) is invalid.
            (r >> 14 >= l >> 14).then(|| (coverage::edge_eighths(l), coverage::edge_eighths(r)))
        });
        let (first, masks) = coverage::masks(subs)?;
        Some((first, masks, self.major_start(y)))
    }
}

/// The texture words keep s, t and w as 32-bit values whose high half is s10.5: the same layout
/// as the shade words, s15.16 apart from the radix point.
fn interp_texture(w: &[u64]) -> Interp {
    interp(w)
}

impl Interp {
    /// Channel `c` at pixel `x` of scanline `y`, given the major edge's x at that scanline's start.
    pub fn at(&self, c: usize, x: i32, y: i32, yh_row: i32, major_x: i64, per_x: i64) -> i32 {
        let along = self.v[c] as i64 + self.de[c] as i64 * (y - yh_row) as i64;
        let across = ((((x as i64) << 16) - major_x) * self.dx[c] as i64 / per_x) >> 16;
        (along + across) as i32
    }
}
