//! The video interface (VI): scans the frame buffer out as a picture, counts the video lines
//! and raises the vertical interrupt.
//!
//! Specification: n64brew `Video Interface`. Registers at 0x04400000, mirrored every 0x40 bytes.
//! The VI is clocked at 48.681812 MHz (NTSC) or 49.656530 MHz (PAL) against the CPU's 93.75 MHz;
//! a video line is `H_TOTAL + 1` VI clocks. `V_CURRENT` counts half-lines and steps by two per line.
//!
//! The picture (`scan_out`) follows n64brew's active area and ares's reference (parallel-rdp):
//! see its documentation. Not modelled: gamma and gamma dither, the "fetch bug" for a Y scale
//! under 1.0, per-scanline register changes, weaving the previous frame's field into an
//! interlaced picture, the line-buffer test registers, the leap pattern, the hardware errata, and
//! latching of `V_VIDEO` per frame (the picture reads the live register).

use crate::n64::rdram::Rdram;

const CPU_HZ: u64 = 93_750_000;
const NTSC_VI_HZ: u64 = 48_681_812;
const PAL_VI_HZ: u64 = 49_656_530;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Region {
    Ntsc,
    Pal,
}

/// A picture: `rgba` is `width * height` pixels, four bytes each, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

const CTRL: usize = 0;
const ORIGIN: usize = 1;
const WIDTH: usize = 2;
const V_INTR: usize = 3;
const V_CURRENT: usize = 4;
const V_TOTAL: usize = 6;
const H_TOTAL: usize = 7;
const H_VIDEO: usize = 9;
const V_VIDEO: usize = 10;
const X_SCALE: usize = 12;
const Y_SCALE: usize = 13;

/// What each register keeps of a written word (n64brew `Video Interface`).
const MASKS: [u32; 14] = [
    0x0001_FBFF, // CTRL
    0x00FF_FFFF, // ORIGIN
    0x0000_0FFF, // WIDTH
    0x0000_03FF, // V_INTR
    0x0000_03FF, // V_CURRENT (writes only clear the interrupt)
    0x3FFF_FFFF, // BURST
    0x0000_03FF, // V_TOTAL
    0x001F_0FFF, // H_TOTAL
    0x0FFF_0FFF, // H_TOTAL_LEAP
    0x03FF_03FF, // H_VIDEO
    0x03FF_03FF, // V_VIDEO
    0x03FF_03FF, // V_BURST
    0x0FFF_0FFF, // X_SCALE
    0x0FFF_0FFF, // Y_SCALE
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Vi {
    regs: [u32; 14],
    vi_hz: u64,
    /// Time into the current line, in CPU cycles times the VI clock rate.
    acc: u64,
    /// V_CURRENT's value: the half-line, its bit 0 the field.
    current: u32,
    frames: u64,
}

impl Vi {
    pub fn new(region: Region) -> Self {
        let mut regs = [0; 14];
        regs[V_INTR] = 0x3FF;
        regs[5] = 1;
        regs[H_TOTAL] = 0x7FF;
        Self {
            regs,
            vi_hz: match region {
                Region::Ntsc => NTSC_VI_HZ,
                Region::Pal => PAL_VI_HZ,
            },
            acc: 0,
            current: 0,
            frames: 0,
        }
    }

    fn pixel_type(&self) -> u32 {
        self.regs[CTRL] & 3
    }

    /// Whether the video interface is on and its picture starts in the 1 MiB bank of RDRAM that
    /// `address` is in (nr-99pa.10.4).
    pub(crate) fn shows_from_bank(&self, address: u32) -> bool {
        self.regs[CTRL] & 3 != 0 && self.origin() >> 20 == address >> 20
    }

    pub fn origin(&self) -> u32 {
        self.regs[ORIGIN]
    }

    pub fn width(&self) -> u32 {
        self.regs[WIDTH]
    }

    /// The half-line the VI is on, the field in bit 0.
    pub fn v_current(&self) -> u32 {
        self.current
    }

    /// For a serrated picture (CTRL bit 6), which row of each pair on the 480 (576) line raster
    /// [`Self::scan_out`] lights: 1 (the odd rows) while V_CURRENT's field bit is 0, 0 while it is
    /// 1 (parallel-rdp's serrate_select). `None` when the picture is not serrated.
    pub fn serrated_field_row(&self) -> Option<usize> {
        (self.regs[CTRL] & (1 << 6) != 0).then_some(usize::from(self.current & 1 == 0))
    }

    /// For a serrated picture, which row of each pair (0 or 1) this field belongs on when two
    /// fields are joined into one picture (nr-w1pc). Under interlaced timing that is the row the
    /// VI lights ([`Self::serrated_field_row`]). Under progressive timing both fields light the
    /// same rows, so the place is the joined row nearest where the field starts sampling: each
    /// joined row covers half of Y_SCALE's step, and Y_SCALE's offset says how far down the field
    /// starts. `None` when the picture is not serrated.
    pub fn serrated_field_place(&self) -> Option<usize> {
        let lit = self.serrated_field_row()?;
        let y_add = self.regs[Y_SCALE] & 0xFFF;
        if self.interlaced() || y_add == 0 {
            return Some(lit);
        }
        let offset = (self.regs[Y_SCALE] >> 16) & 0xFFF;
        // A field starting exactly between two joined rows (CPUADD's offset 0x200 against a step
        // of 0x800) rounds down the picture, onto the lower row: that is where CPUADD's golden
        // holds that half. Rounding the tie the other way would swap CPUADD's halves.
        Some((((2 * offset + y_add / 2) / y_add) & 1) as usize)
    }

    /// How many distinct columns a line of the picture carries across the 640-column raster
    /// [`Self::scan_out`] fills: 640 when X_SCALE steps more than half a framebuffer pixel per
    /// column (a framebuffer wider than 320, a high-resolution picture), else 320, each pixel then
    /// spanning two raster columns (nr-w1pc).
    pub fn columns_drawn(&self) -> usize {
        if self.regs[X_SCALE] & 0xFFF > 0x200 {
            640
        } else {
            320
        }
    }

    /// How many times the picture has wrapped back to its first line.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Whether the frame is interlaced: an even `V_TOTAL`, one less than an odd count of half-lines.
    fn interlaced(&self) -> bool {
        self.regs[V_TOTAL] & 1 == 0
    }

    pub fn read(&self, addr: u32) -> u32 {
        let reg = ((addr >> 2) & 15) as usize;
        match reg {
            V_CURRENT => self.current,
            0..=13 => self.regs[reg],
            _ => 0,
        }
    }

    /// Writes a register. Returns true for V_CURRENT, whose write clears the VI interrupt.
    pub fn write(&mut self, addr: u32, value: u32) -> bool {
        let reg = ((addr >> 2) & 15) as usize;
        match reg {
            V_CURRENT => return true,
            0..=13 => self.regs[reg] = value & MASKS[reg],
            _ => {}
        }
        false
    }

    /// How many CPU cycles until [`Self::tick`] next starts a line; `u64::MAX` while off.
    pub fn cycles_to_event(&self) -> u64 {
        if self.pixel_type() == 0 {
            return u64::MAX;
        }
        let cost = ((self.regs[H_TOTAL] & 0xFFF) as u64 + 1) * CPU_HZ;
        cost.saturating_sub(self.acc).div_ceil(self.vi_hz)
    }

    /// Runs the video for `cycles` CPU cycles. Returns whether the VI interrupt fired.
    pub fn tick(&mut self, cycles: u64) -> bool {
        if self.pixel_type() == 0 {
            self.current = 0;
            self.acc = 0;
            return false;
        }
        let line = (self.regs[H_TOTAL] & 0xFFF) as u64 + 1;
        let cost = line * CPU_HZ;
        self.acc += cycles * self.vi_hz;
        let mut fired = false;
        while self.acc >= cost {
            self.acc -= cost;
            self.next_line();
            fired |= self.interrupt_matches();
        }
        fired
    }

    fn next_line(&mut self) {
        let total = self.regs[V_TOTAL];
        let field = self.current & 1;
        if self.current + 2 > total {
            self.frames += 1;
            self.current = if self.interlaced() { field ^ 1 } else { field };
        } else {
            self.current += 2;
        }
    }

    /// V_INTR against V_CURRENT. In a progressive mode bit 0 of V_INTR is ignored; in an interlaced
    /// one a clear bit 0 also matches the line before on the odd field (a hardware quirk). n64brew
    /// (`Video Interface`, VI_V_INTR) works the V_INTR=0 case out: it fires at V_CURRENT 524, the
    /// last line of the even field, as well as at 0.
    fn interrupt_matches(&self) -> bool {
        let (cur, intr, total) = (self.current, self.regs[V_INTR], self.regs[V_TOTAL]);
        if cur >> 1 == intr >> 1 && (!self.interlaced() || intr & 1 == 1 || cur & 1 == 0) {
            return true;
        }
        self.interlaced()
            && intr & 1 == 0
            && ((cur & 1 == 1 && cur + 1 == intr) || (intr == 0 && cur == total))
    }

    /// The picture the console's video interface outputs, as one raster (n64brew `Video Interface`):
    /// 640 pixels by 240 lines (NTSC) or 288 (PAL) with the programmed active area inside it and
    /// black elsewhere; when SERRATE is set the raster is 480 (576) lines and only the current
    /// field's rows are lit.
    ///
    /// The filters follow ares's reference (parallel-rdp `video_interface.cpp`, `vi_fetch`,
    /// `vi_divot`, `vi_scale`): anti-alias blend where the coverage is under 7,
    /// the dither filter (CTRL bit 16), divot (bit 4), then bilinear resampling for AA_MODE 0 to 2
    /// and pixel repetition for 3.
    ///
    /// A 16 bpp pixel's coverage is its lowest bit over the two low bits that sit in RDRAM's
    /// hidden ninth bits (n64brew `RDRAM`: the RDP and VI use them for coverage; parallel-rdp
    /// `extract_vram.comp`). `hidden` holds them by halfword; one past its end reads 3, as
    /// parallel-rdp's hidden RDRAM starts out.
    ///
    /// `None` while the VI is off or its active area is empty; a
    /// 1x1 black frame when ORIGIN is 0 (ares's frame for no picture).
    pub fn scan_out(&self, rdram: &Rdram, hidden: &[u8]) -> Option<Frame> {
        let pixel_type = self.pixel_type();
        if pixel_type < 2 {
            return None;
        }
        let pal = (self.regs[V_TOTAL] & 0x3FF) > 525 + 25;
        let (h_off, v_off, v_res, v_end_max) = if pal {
            (128, 44, 576, (44 + 576) | 1)
        } else {
            (108, 34, 480, (34 + 480) | 1)
        };
        let lines = v_res / 2;
        if self.regs[ORIGIN] == 0 {
            return Some(Frame {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            });
        }
        let ctrl = self.regs[CTRL];
        let mut y_start = ((self.regs[Y_SCALE] >> 16) & 0xFFF) as i32;
        let y_add = (self.regs[Y_SCALE] & 0xFFF) as i32;
        let v_end = ((self.regs[V_VIDEO] & 0x3FF) as i32).min(v_end_max);
        let v_start_reg = (((self.regs[V_VIDEO] >> 16) & 0x3FF) as i32).min(v_end_max);
        let mut v_res_active = (v_end - v_start_reg) >> 1;
        let mut v_start = (v_start_reg - v_off) / 2;
        if v_start < 0 {
            y_start -= y_add * v_start;
            v_start = 0;
        }
        v_res_active = v_res_active.min(lines - v_start);

        let mut x_start = ((self.regs[X_SCALE] >> 16) & 0xFFF) as i32;
        let x_add = (self.regs[X_SCALE] & 0xFFF) as i32;
        let mut h_start = ((self.regs[H_VIDEO] >> 16) & 0x3FF) as i32 - h_off;
        let mut h_end = (self.regs[H_VIDEO] & 0x3FF) as i32 - h_off;
        let (mut left_clamp, mut right_clamp) = (false, false);
        if h_start < 0 {
            x_start -= x_add * h_start;
            h_start = 0;
            left_clamp = true;
        }
        if h_end > 640 {
            h_end = 640;
            right_clamp = true;
        }
        let h_start_clamp = h_start + if left_clamp { 0 } else { 8 };
        let h_end_clamp = h_end - if right_clamp { 0 } else { 7 };
        if h_end - h_start <= 0 || h_start >= 640 || v_res_active <= 0 {
            return None;
        }

        let fetch = Fetch {
            rdram,
            hidden,
            wide: pixel_type == 3,
            origin: self.regs[ORIGIN] as i64,
            stride: self.regs[WIDTH] as i64,
            aa: (ctrl >> 8) & 3 < 2,
            dither: ctrl & (1 << 16) != 0,
        };
        let divot = ctrl & (1 << 4) != 0;
        let bilinear = (ctrl >> 8) & 3 < 3;

        // A serrated picture is scanned on the 480 (576) line raster, the current field's rows
        // only; the other rows stay black (ares weaves the previous frame's field into them
        // when the timing is interlaced, which is not modelled).
        let field_row = self.serrated_field_row();
        let serrate = field_row.is_some();
        let raster = if serrate { lines * 2 } else { lines };
        let select = field_row.unwrap_or(0) as i32;
        let mut rgba = vec![0u8; 640 * raster as usize * 4];
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = 255;
        }
        // Each buffer line an output row lies between is decoded and filtered once, as a whole
        // line, and kept while the following rows still read it.
        let source_x = |col: i32| ((col - h_start) * x_add + x_start) >> 10;
        let first = source_x(h_start_clamp);
        let span = (source_x(h_end_clamp) + 2 - first).max(0) as usize;
        let mut lines = Lines::new(&fetch, divot, first, span);
        let mut upper = SampledLine::new(first, span);
        let mut lower = SampledLine::new(first, span);
        for row in 0..raster {
            let line = if serrate { row >> 1 } else { row };
            if line < v_start || line >= v_start + v_res_active || (serrate && row & 1 != select) {
                continue;
            }
            let progressive = if serrate {
                (row - 2 * v_start) >> 1
            } else {
                row - v_start
            };
            let y = progressive * y_add + y_start;
            let (by, y_frac) = (y >> 10, (y >> 5) & 31);
            if lower.y == Some(by) {
                std::mem::swap(&mut upper, &mut lower);
            }
            upper.move_to(by, &mut lines);
            lower.move_to(by + 1, &mut lines);
            for col in h_start_clamp..h_end_clamp {
                let x = (col - h_start) * x_add + x_start;
                let (bx, x_frac) = (x >> 10, (x >> 5) & 31);
                let mut c = upper.get(bx);
                if bilinear {
                    let (c10, c01, c11) = (upper.get(bx + 1), lower.get(bx), lower.get(bx + 1));
                    let (top, bottom) = (lerp(c, c01, y_frac), lerp(c10, c11, y_frac));
                    c = lerp(top, bottom, x_frac);
                }
                let at = (row as usize * 640 + col as usize) * 4;
                rgba[at..at + 3].copy_from_slice(&c);
            }
        }
        Some(Frame {
            width: 640,
            height: raster as usize,
            rgba,
        })
    }
}

/// The sampled pixels of one buffer line, from column `first` on.
struct SampledLine {
    y: Option<i32>,
    first: i32,
    pixels: Vec<[u8; 3]>,
}

impl SampledLine {
    fn new(first: i32, span: usize) -> Self {
        Self {
            y: None,
            first,
            pixels: vec![[0; 3]; span],
        }
    }

    fn move_to(&mut self, y: i32, lines: &mut Lines) {
        if self.y != Some(y) {
            self.y = Some(y);
            lines.sample(y, &mut self.pixels);
        }
    }

    fn get(&self, x: i32) -> [u8; 3] {
        self.pixels[(x - self.first) as usize]
    }
}

/// A buffer pixel: colour and coverage.
type Px = ([u8; 3], u8);

/// How far a sampled pixel reaches sideways: one for the divot, two more for the anti-alias blend.
const REACH: i32 = 3;

/// Samples whole buffer lines: each line is decoded once into `decoded`, filtered once into
/// `filtered`, then put through the divot. The arithmetic is `Fetch::filter` and [`divot`]'s; only
/// how often it runs changes (nr-99pa.5).
struct Lines<'a> {
    fetch: &'a Fetch<'a>,
    divot: bool,
    /// The first sampled column.
    first: i32,
    span: usize,
    /// Decoded lines over columns `first - REACH ..`, keyed by buffer line.
    decoded: [(Option<i32>, Vec<Px>); 4],
    /// The filtered line over columns `first - 1 ..= first + span`.
    filtered: Vec<Px>,
}

impl<'a> Lines<'a> {
    fn new(fetch: &'a Fetch<'a>, divot: bool, first: i32, span: usize) -> Self {
        let width = span + 2 * REACH as usize;
        Self {
            fetch,
            divot,
            first,
            span,
            decoded: std::array::from_fn(|_| (None, vec![([0; 3], 0); width])),
            filtered: vec![([0; 3], 0); span + 2],
        }
    }

    /// The slot holding buffer line `y`, decoding it if no slot does. The slot replaced is the
    /// one farthest from `centre`, so the three lines a sampled line reads never replace each other.
    fn decode(&mut self, y: i32, centre: i32) -> usize {
        if let Some(slot) = self.decoded.iter().position(|(at, _)| *at == Some(y)) {
            return slot;
        }
        let slot = (0..self.decoded.len())
            .max_by_key(|&slot| {
                self.decoded[slot]
                    .0
                    .map_or(u32::MAX, |at| at.abs_diff(centre))
            })
            .unwrap_or(0);
        let (at, pixels) = &mut self.decoded[slot];
        *at = Some(y);
        let left = self.first - REACH;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            *pixel = self.fetch.pixel(left + i as i32, y);
        }
        slot
    }

    /// Writes buffer line `y`'s sampled pixels, columns `first ..`, into `out` (`span` long).
    fn sample(&mut self, y: i32, out: &mut [[u8; 3]]) {
        debug_assert_eq!(out.len(), self.span);
        let fetch = self.fetch;
        // Without the anti-alias blend or the dither filter no pixel looks at its neighbours.
        let near = fetch.aa || fetch.dither;
        let mid = self.decode(y, y);
        let (above, below) = if near {
            (self.decode(y - 1, y), self.decode(y + 1, y))
        } else {
            (mid, mid)
        };
        let rows = [
            &self.decoded[above].1,
            &self.decoded[mid].1,
            &self.decoded[below].1,
        ];
        // Column `first - 1 + i` of the filtered line is column `REACH - 1 + i` of a decoded one.
        for (i, filtered) in self.filtered.iter_mut().enumerate() {
            let at = REACH as usize - 1 + i;
            *filtered = fetch.filter(rows[1][at], |dx, dy| {
                rows[(dy + 1) as usize][(at as i32 + dx) as usize]
            });
        }
        for (i, o) in out.iter_mut().enumerate() {
            *o = if self.divot {
                divot(self.filtered[i], self.filtered[i + 1], self.filtered[i + 2])
            } else {
                self.filtered[i + 1].0
            };
        }
    }
}

/// `vi_lerp`: `a + ((b - a) * l + 16 >> 5)`, a weight of `l` in 32nds.
fn lerp(a: [u8; 3], b: [u8; 3], l: i32) -> [u8; 3] {
    let mut out = [0; 3];
    for i in 0..3 {
        out[i] = (a[i] as i32 + (((b[i] as i32 - a[i] as i32) * l + 16) >> 5)) as u8;
    }
    out
}

/// The frame buffer as the VI reads it, with the fetch-stage filters (parallel-rdp `vi_fetch`).
struct Fetch<'a> {
    rdram: &'a Rdram,
    hidden: &'a [u8],
    wide: bool,
    origin: i64,
    stride: i64,
    aa: bool,
    dither: bool,
}

impl Fetch<'_> {
    /// Colour and coverage of the buffer pixel at (`x`, `y`); the address wraps over RDRAM.
    fn pixel(&self, x: i32, y: i32) -> ([u8; 3], u8) {
        let size = self.rdram.len().max(1) as i64;
        let (bytes, shift) = if self.wide { (4, 2) } else { (2, 1) };
        let linear = y as i64 * self.stride + x as i64 + (self.origin >> shift);
        // Divide only for an address outside RDRAM: this runs for every pixel read.
        let byte = linear * bytes;
        let at = if (0..size).contains(&byte) {
            byte as usize
        } else {
            byte.rem_euclid(size) as usize
        };
        if self.rdram.is_empty() {
            return ([0; 3], 7);
        }
        let get = |i: usize| match self.rdram.get8(at + i) {
            Some(byte) => byte,
            None => self.rdram.get8((at + i) % self.rdram.len()).unwrap_or(0),
        };
        if self.wide {
            let [r, g, b, a] = match self.rdram.get32(at) {
                Some(pixel) => pixel.to_be_bytes(),
                None => std::array::from_fn(get),
            };
            let coverage = if self.aa { a >> 5 } else { 7 };
            ([r, g, b], coverage)
        } else {
            let w = self
                .rdram
                .get16(at)
                .unwrap_or_else(|| u16::from_be_bytes([get(0), get(1)]));
            let coverage = if self.aa {
                let low = self.hidden.get(at >> 1).map_or(3, |h| h & 3);
                (((w & 1) << 2) as u8) | low
            } else {
                7
            };
            (
                [
                    (w >> 8) as u8 & 0xF8,
                    (w >> 3) as u8 & 0xF8,
                    (w << 2) as u8 & 0xF8,
                ],
                coverage,
            )
        }
    }

    /// The pixel `(mid, coverage)` after the anti-alias blend (coverage under 7) or the dither
    /// filter; `near(dx, dy)` is the buffer pixel that far from it.
    ///
    /// A black border filled with coverage 0 is filtered too, so the row of it beside the picture
    /// is lit from the pixels diagonally inside, and stays black in dashes where either of those
    /// is only partly covered. Not a fault: ares shows Super Mario 64 with the same dash (title
    /// screen, bottom border row, nr-w9lc; no real console checked).
    #[inline]
    fn filter(&self, (mid, coverage): Px, near: impl Fn(i32, i32) -> Px) -> Px {
        if coverage != 7 {
            let (mut lo, mut hi) = (mid, mid);
            let (mut second_lo, mut second_hi) = (mid, mid);
            for (dx, dy) in [(-1, -1), (1, -1), (-2, 0), (2, 0), (-1, 1), (1, 1)] {
                let (c, a) = near(dx, dy);
                if a == 7 {
                    for i in 0..3 {
                        second_lo[i] = second_lo[i].min(c[i].max(lo[i]));
                        second_hi[i] = second_hi[i].max(c[i].min(hi[i]));
                        lo[i] = lo[i].min(c[i]);
                        hi[i] = hi[i].max(c[i]);
                    }
                }
            }
            let mut out = [0; 3];
            for i in 0..3 {
                let offset = second_lo[i] as i32 + second_hi[i] as i32 - 2 * mid[i] as i32;
                let blended = mid[i] as i32 + ((offset * (7 - coverage as i32) + 4) >> 3);
                out[i] = blended as u8;
            }
            (out, coverage)
        } else if self.dither {
            let mut out = [0; 3];
            for (i, o) in out.iter_mut().enumerate() {
                let centre = (mid[i] >> 3) as i32;
                let mut accumulated = 0;
                for (dx, dy) in [
                    (-1, -1),
                    (0, -1),
                    (1, -1),
                    (-1, 0),
                    (0, 0),
                    (1, 0),
                    (-1, 1),
                    (1, 1),
                    (0, 1),
                ] {
                    let nearby = (near(dx, dy).0[i] >> 3) as i32;
                    accumulated += (nearby - centre).clamp(-1, 1);
                }
                *o = ((mid[i] & 0xF8) as i32 + accumulated) as u8;
            }
            (out, coverage)
        } else {
            (mid, coverage)
        }
    }
}

/// The pixel after the divot filter (`vi_divot`): the median of three filtered neighbours on a row
/// when any of them has partial coverage.
fn divot(left: Px, mid: Px, right: Px) -> [u8; 3] {
    if left.1 & mid.1 & right.1 == 7 {
        return mid.0;
    }
    let mut out = [0; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let mut v = [left.0[i], mid.0[i], right.0[i]];
        v.sort_unstable();
        *o = v[1];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x0440_0000;
    const REG_CTRL: u32 = BASE;
    const REG_ORIGIN: u32 = BASE + 0x04;
    const REG_WIDTH: u32 = BASE + 0x08;
    const REG_V_INTR: u32 = BASE + 0x0C;
    const REG_V_CURRENT: u32 = BASE + 0x10;
    const REG_V_TOTAL: u32 = BASE + 0x18;
    const REG_H_TOTAL: u32 = BASE + 0x1C;
    const REG_H_VIDEO: u32 = BASE + 0x24;
    const REG_V_VIDEO: u32 = BASE + 0x28;
    const REG_X_SCALE: u32 = BASE + 0x30;
    const REG_Y_SCALE: u32 = BASE + 0x34;

    /// NTSC progressive timing, 32-bit colour.
    fn ntsc(vi: &mut Vi) {
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 525);
        vi.write(REG_H_TOTAL, 3093);
    }

    /// CPU cycles of one NTSC line (3094 VI clocks), rounded up.
    const NTSC_LINE: u64 = 5_960;

    #[test]
    fn registers_hold_what_was_written_under_their_masks() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_ORIGIN, 0xFFFF_FFFF);
        vi.write(REG_WIDTH, 0xFFFF_FFFF);
        assert_eq!(vi.read(REG_ORIGIN), 0x00FF_FFFF);
        assert_eq!(vi.read(REG_WIDTH), 0xFFF);
        assert_eq!(vi.read(REG_V_INTR), 0x3FF, "power-on V_INTR");
        assert_eq!(vi.read(REG_H_TOTAL), 0x7FF, "power-on H_TOTAL");
    }

    #[test]
    fn registers_mirror_every_sixty_four_bytes() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_WIDTH + 0x40, 320);
        assert_eq!(vi.read(REG_WIDTH), 320);
        assert_eq!(vi.read(BASE + 0x38), 0, "test registers read zero");
    }

    #[test]
    fn a_line_takes_h_total_plus_one_vi_clocks() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.tick(NTSC_LINE - 10);
        assert_eq!(vi.v_current(), 0);
        vi.tick(20);
        assert_eq!(vi.v_current(), 2);
    }

    #[test]
    fn a_pal_line_of_the_standard_h_total_is_a_little_longer_than_an_ntsc_one() {
        let mut vi = Vi::new(Region::Pal);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 625);
        vi.write(REG_H_TOTAL, 3177);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
        vi.tick(60);
        assert_eq!(vi.v_current(), 2);
    }

    #[test]
    fn progressive_counts_even_half_lines_and_wraps_to_zero() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        for _ in 0..262 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current(), 524);
        assert_eq!(vi.frames(), 0);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
        assert_eq!(vi.frames(), 1);
    }

    #[test]
    fn interlaced_alternates_between_even_and_odd_half_lines() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        let mut seen = vec![];
        for _ in 0..264 {
            vi.tick(NTSC_LINE);
            seen.push(vi.v_current());
        }
        assert_eq!(seen[261], 524, "the even field has 263 lines");
        assert_eq!(seen[262], 1, "then the odd field starts");
        assert_eq!(seen[263], 3);
    }

    #[test]
    fn the_odd_field_ends_at_523_then_the_even_field_returns() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        for _ in 0..263 + 261 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current(), 523);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
    }

    #[test]
    fn turned_off_the_vi_stays_on_line_zero_and_raises_nothing() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_V_TOTAL, 525);
        vi.write(REG_V_INTR, 2);
        assert!(!vi.tick(NTSC_LINE * 1000));
        assert_eq!(vi.v_current(), 0);
    }

    fn fires_at(vi: &mut Vi, lines: u64) -> Vec<u32> {
        let mut at = vec![];
        for _ in 0..lines {
            if vi.tick(NTSC_LINE) {
                at.push(vi.v_current());
            }
        }
        at
    }

    #[test]
    fn the_interrupt_fires_when_v_current_reaches_v_intr() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.write(REG_V_INTR, 2);
        assert_eq!(fires_at(&mut vi, 270), vec![2, 2]);
    }

    #[test]
    fn a_progressive_mode_ignores_bit_zero_of_v_intr() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.write(REG_V_INTR, 15);
        assert_eq!(fires_at(&mut vi, 20), vec![14]);
    }

    #[test]
    fn an_interlaced_v_intr_with_bit_zero_set_fires_in_both_fields() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 15);
        assert_eq!(fires_at(&mut vi, 530), vec![14, 15]);
    }

    #[test]
    fn an_interlaced_v_intr_with_bit_zero_clear_fires_a_line_early_on_the_odd_field() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 14);
        assert_eq!(fires_at(&mut vi, 530), vec![14, 13]);
    }

    #[test]
    fn an_interlaced_v_intr_of_zero_also_fires_on_the_last_even_line() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 0);
        assert_eq!(fires_at(&mut vi, 530), vec![524, 0]);
    }

    #[test]
    fn writing_v_current_asks_for_the_interrupt_to_be_cleared() {
        let mut vi = Vi::new(Region::Ntsc);
        assert!(vi.write(REG_V_CURRENT, 0));
        assert!(!vi.write(REG_WIDTH, 0));
    }

    fn picture_setup(vi: &mut Vi, bits: u32) {
        vi.write(REG_CTRL, bits);
        vi.write(REG_ORIGIN, 0x1000);
        vi.write(REG_H_VIDEO, (108 << 16) | 748);
        vi.write(REG_V_VIDEO, (0x25 << 16) | 0x1FF);
        vi.write(REG_V_TOTAL, 525);
    }

    fn px(frame: &Frame, x: usize, y: usize) -> [u8; 4] {
        frame.rgba[(y * frame.width + x) * 4..][..4]
            .try_into()
            .unwrap()
    }

    const FB: usize = 0x1000;

    #[test]
    fn no_picture_while_off_or_with_an_empty_active_area() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 0);
        assert_eq!(vi.scan_out(&Rdram::new(64), &[]), None);
        picture_setup(&mut vi, 3);
        vi.write(REG_H_VIDEO, 0);
        assert_eq!(vi.scan_out(&Rdram::new(64), &[]), None);
    }

    #[test]
    fn without_an_origin_the_picture_is_one_black_pixel() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 2);
        vi.write(REG_ORIGIN, 0);
        let frame = vi.scan_out(&Rdram::new(64), &[]).unwrap();
        assert_eq!((frame.width, frame.height), (1, 1));
        assert_eq!(frame.rgba, [0, 0, 0, 255]);
    }

    #[test]
    fn the_raster_is_the_whole_640_by_240_ntsc_field_with_the_active_area_inside_it() {
        // n64brew Video Interface: the NTSC raster starts at H_START 108 and V_START 34.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let ram = vec![0xFFu8; 1 << 22];
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!((frame.width, frame.height), (640, 240));
        // V_START 37 is one line below the raster's first; V_END 511 leaves two lines at the bottom.
        assert_eq!(px(&frame, 100, 0), [0, 0, 0, 255], "above the active area");
        assert_eq!(px(&frame, 100, 1)[0], 255);
        assert_eq!(px(&frame, 100, 237)[0], 255);
        assert_eq!(
            px(&frame, 100, 238),
            [0, 0, 0, 255],
            "below the active area"
        );
        // The VI keeps an 8-pixel guard band on the left and 7 on the right (parallel-rdp).
        assert_eq!(px(&frame, 7, 100), [0, 0, 0, 255]);
        assert_eq!(px(&frame, 8, 100)[0], 255);
        assert_eq!(px(&frame, 632, 100)[0], 255);
        assert_eq!(px(&frame, 633, 100), [0, 0, 0, 255]);
    }

    #[test]
    fn a_pal_raster_has_288_lines() {
        let mut vi = Vi::new(Region::Pal);
        picture_setup(&mut vi, 3);
        vi.write(REG_V_TOTAL, 625);
        vi.write(REG_H_VIDEO, (128 << 16) | 768);
        vi.write(REG_V_VIDEO, (0x2F << 16) | 0x26F);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let frame = vi.scan_out(&vec![0xFFu8; 1 << 22].into(), &[]).unwrap();
        assert_eq!((frame.width, frame.height), (640, 288));
        assert_eq!(px(&frame, 100, 100)[0], 255);
    }

    #[test]
    fn a_32_bit_buffer_scaled_by_a_half_is_resampled_between_neighbours() {
        // AA_MODE 2 (resample only): bilinear, lerp weight in 1/32 steps.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 2 << 8);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x200);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        // Source pixels 16 and 17 sit at columns 32 and 34 (the first 8 columns are the guard band).
        ram[FB + 16 * 4..][..8].copy_from_slice(&[0, 0, 0, 0, 200, 100, 50, 0]);
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&frame, 32, 1), [0, 0, 0, 255]);
        assert_eq!(
            px(&frame, 33, 1),
            [100, 50, 25, 255],
            "halfway: 0 + (200 * 16 + 16 >> 5)"
        );
        assert_eq!(px(&frame, 34, 1), [200, 100, 50, 255]);
    }

    #[test]
    fn replicate_mode_repeats_pixels_without_blending() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x200);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        ram[FB + 16 * 4..][..8].copy_from_slice(&[0, 0, 0, 0, 200, 100, 50, 0]);
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&frame, 33, 1), [0, 0, 0, 255]);
        assert_eq!(px(&frame, 34, 1), [200, 100, 50, 255]);
        assert_eq!(px(&frame, 35, 1), [200, 100, 50, 255]);
    }

    #[test]
    fn a_16_bit_buffer_keeps_its_five_bits_in_the_top_of_each_channel() {
        // parallel-rdp extract_vram: r = (w >> 8) & 0xf8, no bit replication.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 2 | 3 << 8);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        ram[FB + 16..][..2].copy_from_slice(&0xF800u16.to_be_bytes());
        ram[FB + 18..][..2].copy_from_slice(&0x07C0u16.to_be_bytes());
        ram[FB + 20..][..2].copy_from_slice(&0x003Eu16.to_be_bytes());
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&frame, 8, 1), [0xF8, 0, 0, 255]);
        assert_eq!(px(&frame, 9, 1), [0, 0xF8, 0, 255]);
        assert_eq!(px(&frame, 10, 1), [0, 0, 0xF8, 255]);
    }

    #[test]
    fn an_uncovered_border_row_is_lit_from_the_picture_beside_it_with_black_dashes() {
        // nr-w9lc, Super Mario 64's border: black pixels of coverage 0 next to a picture row.
        // The border pixel takes 7/8 of the picture's colour when both pixels diagonally inside
        // have full coverage, and stays black where either of them has not.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 2 | 1 << 4);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        let mut hidden = vec![0u8; 1 << 21];
        // Buffer line 0 is the border; line 1 is white, fully covered except columns 100 to 110.
        for x in 0..640 {
            let at = FB + 640 * 2 + x * 2;
            ram[at..][..2].copy_from_slice(&0xFFFFu16.to_be_bytes());
            hidden[at / 2] = if (100..=110).contains(&x) { 0 } else { 3 };
        }
        let frame = vi.scan_out(&ram.into(), &hidden).unwrap();
        // (248 * 7 + 4) >> 3, raster row 1 showing buffer line 0.
        assert_eq!(px(&frame, 20, 1), [217, 217, 217, 255], "lit");
        assert_eq!(px(&frame, 105, 1), [0, 0, 0, 255], "the dash");
        assert_eq!(px(&frame, 98, 1)[0], 217, "diagonals 97 and 99 covered");
        assert_eq!(
            px(&frame, 99, 1)[0],
            0,
            "one covered diagonal is not enough"
        );
    }

    #[test]
    fn a_pixel_with_partial_coverage_is_blended_toward_its_neighbours() {
        // A 32 bit pixel with alpha 0x80 has coverage 4; its full-coverage neighbours are black.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        for x in 0..640 {
            ram[FB + x * 4 + 3] = 0xFF;
        }
        ram[FB + 10 * 4..][..4].copy_from_slice(&[200, 200, 200, 0x80]);
        let blended = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        // second lowest 0, second highest 200: 200 + ((0 + 200 - 400) * (7 - 4) + 4 >> 3)
        assert_eq!(px(&blended, 10, 1), [125, 125, 125, 255]);
        vi.write(REG_CTRL, 3 | 3 << 8); // AA off: the pixel is shown as it is
        assert_eq!(
            px(&vi.scan_out(&ram.clone().into(), &[]).unwrap(), 10, 1),
            [200, 200, 200, 255]
        );
    }

    #[test]
    fn a_16_bit_pixels_coverage_is_its_low_bit_over_the_two_hidden_bits() {
        // Pixel 10 is white among black full-coverage pixels; the AA blend takes it
        // 248 + ((0 + 248 - 496) * (7 - coverage) + 4 >> 3) wide, in 8 bits.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 2);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        for x in 0..640 {
            ram[FB + x * 2 + 1] = 1;
        }
        let at = FB + 10 * 2;
        let shown = |ram: &[u8], hidden: &[u8]| {
            px(&vi.scan_out(&ram.to_vec().into(), hidden).unwrap(), 10, 1)[0]
        };
        let mut hidden = vec![3u8; (FB + 640 * 2) / 2];
        ram[at..at + 2].copy_from_slice(&0xFFFFu16.to_be_bytes());
        assert_eq!(shown(&ram, &hidden), 248, "1 over 3: full coverage");
        assert_eq!(
            shown(&ram, &[]),
            248,
            "never written: the hidden bits are 3"
        );
        hidden[at / 2] = 0;
        assert_eq!(shown(&ram, &hidden), 155, "1 over 0: coverage 4");
        ram[at..at + 2].copy_from_slice(&0xFFFEu16.to_be_bytes());
        assert_eq!(shown(&ram, &hidden), 31, "0 over 0: coverage 0");
        hidden[at / 2] = 3;
        assert_eq!(shown(&ram, &hidden), 124, "0 over 3: coverage 3");
    }

    #[test]
    fn a_serrated_picture_lights_only_the_rows_of_the_current_field() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8 | 1 << 6);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let ram = vec![0xFFu8; 1 << 22];
        // V_TOTAL 525 is progressive timing: the field stays 0 and lights the odd rows
        // (parallel-rdp: serrate_select is 1 while V_CURRENT's field bit is 0).
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!((frame.width, frame.height), (640, 480));
        assert_eq!(px(&frame, 100, 3)[0], 255);
        assert_eq!(px(&frame, 100, 4)[0], 0);
        assert_eq!(px(&frame, 100, 5)[0], 255);
        // The first lit row is the raster's second line pair: V_START 37 is line 1 of 240.
        assert_eq!(px(&frame, 100, 1)[0], 0);
    }

    #[test]
    fn divot_replaces_an_edge_pixel_by_the_median_of_its_row_neighbours() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 1 << 4);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        for x in 0..640 {
            ram[FB + x * 4..][..4].copy_from_slice(&[30, 30, 30, 0xFF]);
        }
        // Partial coverage, but bright with neighbours of equal colour: the AA blend leaves it
        // alone and the median of (30, 250, 30) takes it back to 30.
        ram[FB + 10 * 4..][..4].copy_from_slice(&[250, 250, 250, 0x80]);
        assert_eq!(
            px(&vi.scan_out(&ram.clone().into(), &[]).unwrap(), 10, 1)[0],
            30
        );
        vi.write(REG_CTRL, 3);
        assert_ne!(
            px(&vi.scan_out(&ram.clone().into(), &[]).unwrap(), 10, 1)[0],
            30
        );
    }

    #[test]
    fn the_dither_filter_pulls_a_full_coverage_pixel_toward_its_neighbours_low_bits() {
        // CTRL bit 16, coverage 7: (mid & 0xF8) plus the clamped 5-bit differences to 8 neighbours.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8 | 1 << 16);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        // Three lines of grey: the filter looks one line above and below.
        for x in 0..640 * 3 {
            ram[FB - 640 * 4 + x * 4..][..4].copy_from_slice(&[0x40, 0x40, 0x40, 0xFF]);
        }
        // One brighter neighbour (5-bit 10 against 8) on the row, at x = 11.
        ram[FB + 11 * 4..][..3].copy_from_slice(&[0x50, 0x50, 0x50]);
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        // Pixel 10 sees the bright one once: 0x40 + 1.
        assert_eq!(px(&frame, 10, 1)[0], 0x41);
        // Pixel 11 sees only darker neighbours, eight of them: 0x50 - 8.
        assert_eq!(px(&frame, 11, 1)[0], 0x48);
    }

    #[test]
    fn the_columns_drawn_follow_the_horizontal_scale() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_X_SCALE, 0x200); // a 320-pixel line across the 640 raster
        assert_eq!(vi.columns_drawn(), 320);
        vi.write(REG_X_SCALE, 0x400); // a 640-pixel line
        assert_eq!(vi.columns_drawn(), 640);
        vi.write(REG_X_SCALE, 0x333); // a 512-pixel line
        assert_eq!(vi.columns_drawn(), 640);
        vi.write(REG_X_SCALE, 0x1_0000 | 0x100); // an offset does not count; a 160-pixel line
        assert_eq!(vi.columns_drawn(), 320);
    }

    #[test]
    fn a_serrated_picture_reports_the_row_its_field_lights() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        assert_eq!(vi.serrated_field_row(), None, "not serrated");
        picture_setup(&mut vi, 3 | 1 << 6);
        vi.write(REG_V_TOTAL, 524); // interlaced timing: the field alternates
        vi.write(REG_H_TOTAL, 3093);
        assert_eq!(vi.serrated_field_row(), Some(1), "field 0: odd rows");
        for _ in 0..264 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current() & 1, 1);
        assert_eq!(vi.serrated_field_row(), Some(0), "field 1: even rows");
    }

    #[test]
    fn a_progressive_serrated_field_is_placed_by_its_y_offset() {
        // CPUADD's halves: progressive timing, so both light the odd rows; only Y_SCALE's offset
        // (half a buffer line, or none) tells them apart.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 1 << 6);
        vi.write(REG_V_TOTAL, 525);
        vi.write(REG_Y_SCALE, 0x0200_0800);
        assert_eq!(vi.serrated_field_row(), Some(1));
        assert_eq!(
            vi.serrated_field_place(),
            Some(1),
            "offset 0x200: the lower row"
        );
        vi.write(REG_Y_SCALE, 0x800);
        assert_eq!(vi.serrated_field_row(), Some(1));
        assert_eq!(
            vi.serrated_field_place(),
            Some(0),
            "no offset: the upper row"
        );
    }

    #[test]
    fn an_interlaced_serrated_field_is_placed_on_the_rows_it_lights() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 1 << 6);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_Y_SCALE, 0x0200_0800);
        assert_eq!(vi.serrated_field_place(), Some(1), "field 0");
        for _ in 0..264 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.serrated_field_place(), Some(0), "field 1");
    }

    #[test]
    fn a_picture_that_is_not_serrated_has_no_field_place() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        assert_eq!(vi.serrated_field_place(), None);
    }

    #[test]
    fn an_odd_field_of_a_serrated_picture_lights_the_even_rows() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8 | 1 << 6);
        vi.write(REG_V_TOTAL, 524); // interlaced timing: the field alternates
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let ram = vec![0xFFu8; 1 << 22];
        let even = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&even, 100, 3)[0], 255, "field 0: odd rows");
        for _ in 0..264 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current() & 1, 1);
        let odd = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&odd, 100, 4)[0], 255, "field 1: even rows");
        assert_eq!(px(&odd, 100, 3)[0], 0);
    }

    #[test]
    fn a_fractional_y_offset_blends_the_two_buffer_lines_it_falls_between() {
        // Y_SCALE offset 0x200 is half a line: vi_lerp(line 0, line 1, 16).
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 2 << 8);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x200 << 16 | 0x400);
        let mut ram = vec![0u8; 1 << 22];
        for x in 0..640 {
            ram[FB + x * 4..][..3].copy_from_slice(&[200, 200, 200]);
        }
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&frame, 100, 1)[0], 100, "line 0 (200) and line 1 (0)");
    }

    #[test]
    fn a_picture_starting_left_of_the_raster_is_cropped_and_keeps_the_scale_phase() {
        // H_START 100 is 8 pixels left of the raster at 108: the left clamp adds x_add * 8 to the
        // start and drops the guard band there.
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8);
        vi.write(REG_H_VIDEO, (100 << 16) | 748);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 22];
        ram[FB + 8 * 4..][..4].copy_from_slice(&[9, 9, 9, 0xFF]);
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(
            px(&frame, 0, 1)[0],
            9,
            "raster column 0 shows source pixel 8, no guard band"
        );
    }

    #[test]
    fn a_buffer_running_past_the_end_of_rdram_wraps_to_its_start() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3 | 3 << 8);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 16];
        // Source pixel 8 of the first line is the last word of RDRAM, pixel 9 the first.
        vi.write(REG_ORIGIN, (1 << 16) - 4 - 8 * 4);
        ram[(1 << 16) - 4..].copy_from_slice(&[10, 20, 30, 0]);
        ram[..4].copy_from_slice(&[40, 50, 60, 0]);
        let frame = vi.scan_out(&ram.clone().into(), &[]).unwrap();
        assert_eq!(px(&frame, 8, 1), [10, 20, 30, 255]);
        assert_eq!(px(&frame, 9, 1), [40, 50, 60, 255]);
    }

    /// A small deterministic generator, so the test needs no crate.
    struct Xorshift(u64);

    impl Xorshift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn the_line_pipeline_matches_filtering_each_pixel_on_its_own() {
        // Each buffer line is decoded and filtered once (nr-99pa.5); the picture must be what
        // filtering each pixel from its own neighbours gives, for every filter and pixel size, at
        // the ends of RDRAM and where a row runs on into the next line.
        let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15);
        for case in 0..64 {
            let mut ram = vec![0u8; 1 << 12];
            for byte in ram.iter_mut() {
                // Mostly full coverage, so the filters see both kinds of neighbour.
                *byte = rng.next() as u8
                    | if rng.next().is_multiple_of(4) {
                        0
                    } else {
                        0xE1
                    };
            }
            let hidden: Vec<u8> = (0..ram.len() / 2 - case * 7)
                .map(|_| rng.next() as u8)
                .collect();
            let fetch = Fetch {
                rdram: &ram.clone().into(),
                hidden: &hidden,
                wide: case & 1 == 1,
                origin: (rng.next() % (1 << 12)) as i64,
                stride: (rng.next() % 40) as i64 + 1,
                aa: case & 2 == 2,
                dither: case & 4 == 4,
            };
            let divot_on = case & 8 == 8;
            let first = (rng.next() % 20) as i32 - 5;
            let span = (rng.next() % 50) as usize + 1;
            let mut lines = Lines::new(&fetch, divot_on, first, span);
            let mut got = vec![[0u8; 3]; span];
            for y in [-2, 0, 1, 1, 2, 5, 6, 30, 31, 33, 4, 3, 2] {
                lines.sample(y, &mut got);
                let want: Vec<[u8; 3]> = (first..first + span as i32)
                    .map(|x| {
                        let at = |x: i32| {
                            fetch.filter(fetch.pixel(x, y), |dx, dy| fetch.pixel(x + dx, y + dy))
                        };
                        if divot_on {
                            divot(at(x - 1), at(x), at(x + 1))
                        } else {
                            at(x).0
                        }
                    })
                    .collect();
                assert_eq!(got, want, "case {case}, line {y}");
            }
        }
    }

    #[test]
    fn cycles_to_event_is_the_cycle_the_next_line_starts_on() {
        let mut vi = Vi::new(Region::Ntsc);
        assert_eq!(vi.cycles_to_event(), u64::MAX, "off: no line ever starts");
        vi.write(0x00, 3);
        vi.write(0x18, 525);
        vi.write(0x1C, 3093);
        for _ in 0..5 {
            let due = vi.cycles_to_event();
            let line = vi.read(0x10);
            vi.tick(due - 1);
            assert_eq!(vi.read(0x10), line);
            vi.tick(1);
            assert_ne!(vi.read(0x10), line);
        }
    }
}
