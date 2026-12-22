//! TMEM: the 4 KiB texture memory, its load commands and the texel fetch of COPY mode.
//!
//! Layout (n64brew `Reality Display Processor/Commands`, Load Block and Load Tile): rows are
//! `line` 64-bit words long; on odd rows the two 32-bit halves of every word are swapped. A
//! palette (Load TLUT) lives in the upper half, each 16-bit entry quadrupled into 8 bytes.
//! RGBA32 textures use a split layout: red and green in the low half of TMEM, blue and alpha 0x800
//! above, at the same offsets.

use super::{Image, Tile};
use crate::n64::rdram::Rdram;

const SIZE: usize = 0x1000;

#[serde_with::serde_as]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Tmem {
    #[serde_as(as = "[_; SIZE]")]
    pub(super) bytes: [u8; SIZE],
}

/// One axis of a tile as a texture coordinate meets it: its shift, its upper-left corner, and
/// its clamp, mask and mirror.
#[derive(Debug, Clone, Copy, Default)]
pub struct Axis {
    shift_right: u32,
    shift_left: u32,
    origin: i32,
    clamp: bool,
    max: i32,
    /// All ones when the axis has no mask.
    mask: i32,
    /// The bit whose set value mirrors a coordinate, 0 without mirroring.
    mirror: i32,
}

impl Axis {
    /// Axis 0 is s, 1 is t. In the pixel pipeline (`implicit_clamp`) a coordinate with no mask has
    /// nothing to wrap on and clamps to the tile's size; COPY mode reads past it (Krom's palette
    /// demos depend on that).
    pub fn new(tile: &Tile, axis: usize, implicit_clamp: bool) -> Self {
        let (low, high) = if axis == 0 {
            (tile.sl, tile.sh)
        } else {
            (tile.tl, tile.th)
        };
        let (shift_right, shift_left) = match tile.shift[axis] {
            n @ 0..=10 => (n, 0),
            n => (0, 16 - n),
        };
        let mask = tile.mask[axis];
        Self {
            shift_right,
            shift_left,
            origin: (low as i32) << 3,
            clamp: tile.clamp[axis] || (implicit_clamp && mask == 0),
            max: ((high >> 2) as i32 - (low >> 2) as i32).max(0),
            mask: if mask == 0 { -1 } else { (1 << mask) - 1 },
            mirror: if mask != 0 && tile.mirror[axis] {
                1 << mask
            } else {
                0
            },
        }
    }

    /// A texture coordinate (s10.5) after the tile's shift, relative to the tile's upper-left
    /// corner: texel units of 1/32.
    #[inline(always)]
    pub fn shifted(&self, v: i32) -> i32 {
        ((v >> self.shift_right) << self.shift_left) - self.origin
    }

    /// The texel a whole-texel coordinate names after the clamp, mask and mirror.
    #[inline(always)]
    pub fn wrap(&self, mut c: i32) -> usize {
        if self.clamp {
            c = c.clamp(0, self.max);
        } else {
            if c & self.mirror != 0 {
                c = !c;
            }
            c &= self.mask;
        }
        c.max(0) as usize
    }
}

/// Bytes per texel of an image or tile size (0 = 4 bit .. 3 = 32 bit); None for 4 bit.
fn texel_bytes(size: u32) -> Option<usize> {
    (size > 0).then(|| 1 << (size - 1))
}

impl Tmem {
    pub fn new() -> Self {
        Self { bytes: [0; SIZE] }
    }

    /// The TMEM byte address of `offset` bytes into row `row` of a tile: odd rows swap halves.
    fn address(tile: &Tile, row: usize, offset: usize) -> usize {
        let a = tile.tmem as usize * 8 + row * tile.line as usize * 8 + offset;
        (if row & 1 == 1 { a ^ 4 } else { a }) & (SIZE - 1)
    }

    /// Load Tile: texels `[sl, sh] x [tl, th]` (whole texels) of the texture image, each row
    /// starting a new TMEM row.
    pub fn load_tile(
        &mut self,
        image: &Image,
        rdram: &Rdram,
        tile: Tile,
        [sl, tl, sh, th]: [u32; 4],
    ) {
        let Some(bpp) = texel_bytes(image.size) else {
            return;
        };
        for t in tl..=th {
            let src = image.addr as usize + (t * image.width + sl) as usize * bpp;
            let len = (sh + 1).saturating_sub(sl) as usize * bpp;
            // A row that runs past the end of RDRAM is not loaded at all, nor is any after it.
            if src.checked_add(len).is_none_or(|end| end > rdram.len()) {
                return;
            }
            for i in 0..len {
                let b = rdram.get8(src + i).unwrap_or(0);
                if bpp == 4 {
                    // RGBA32 splits: red and green in the low half, blue and alpha 0x800 above.
                    let at = Self::address(&tile, (t - tl) as usize, (i / 4) * 2 + (i & 1));
                    self.bytes[(at + if i & 2 == 0 { 0 } else { 0x800 }) & (SIZE - 1)] = b;
                } else {
                    let at = Self::address(&tile, (t - tl) as usize, i);
                    self.bytes[at] = b;
                }
            }
        }
    }

    /// Load Block: `(sh - sl + 1)` texels in a row from the image, a word at a time, the word's
    /// halves swapped on the odd rows `dxt` (u1.11 per word) counts off.
    pub fn load_block(
        &mut self,
        image: &Image,
        rdram: &Rdram,
        tile: Tile,
        (sl, tl, sh): (u32, u32, u32),
        dxt: u32,
    ) {
        let Some(bpp) = texel_bytes(image.size) else {
            return;
        };
        let texels = (sh + 1).saturating_sub(sl) as usize;
        if texels > 2048 {
            return;
        }
        let src = image.addr as usize + (tl * image.width + sl) as usize * bpp;
        let mut counter = 0u32;
        for word in 0..(texels * bpp).div_ceil(8) {
            let mut w = [0u8; 8];
            // Past the end of RDRAM the word stays zero.
            rdram.copy_to_be(src + word * 8, &mut w);
            let odd = (counter >> 11) & 1 == 1;
            counter += dxt;
            if bpp == 4 {
                // Two RGBA32 texels per word: red and green low, blue and alpha 0x800 above. The
                // odd-row swap exchanges the 32-bit halves of the TMEM word, as `address` does.
                let at = (tile.tmem as usize * 8 + word * 4) ^ if odd { 4 } else { 0 };
                for (i, src) in [0, 1, 4, 5].into_iter().enumerate() {
                    self.bytes[(at + i) & (SIZE - 1)] = w[src];
                    self.bytes[(at + i + 0x800) & (SIZE - 1)] = w[src + 2];
                }
                continue;
            }
            if odd {
                w.rotate_left(4);
            }
            let at = (tile.tmem as usize * 8 + word * 8) & (SIZE - 1);
            for (i, &b) in w.iter().enumerate() {
                self.bytes[(at + i) & (SIZE - 1)] = b;
            }
        }
    }

    /// Load TLUT: 16-bit entries `[sl, sh]` of row `tl`, each stored four times in a row.
    pub fn load_tlut(
        &mut self,
        image: &Image,
        rdram: &Rdram,
        sl: u32,
        tl: u32,
        sh: u32,
        tile: Tile,
    ) {
        let (sl, tl, sh) = (sl >> 2, tl >> 2, sh >> 2);
        for s in sl..=sh {
            let src = image.addr as usize + (tl * image.width + s) as usize * 2;
            let Some(half) = rdram.get16(src) else {
                return;
            };
            let e = half.to_be_bytes();
            let at = tile.tmem as usize * 8 + (s - sl) as usize * 8;
            for i in 0..8 {
                self.bytes[(at + i) & (SIZE - 1)] = e[i & 1];
            }
        }
    }

    /// The 16-bit value COPY mode writes for texel (s, t) (s10.5) of a tile: the TMEM word as it
    /// is, or the palette entry a colour-index texel names when TLUT is on. None where COPY has
    /// no such texel (8 and 32 bit tiles, indexes without a palette).
    pub fn texel16(&self, tile: &Tile, s: i32, t: i32, tlut: bool) -> Option<u16> {
        let wrap = |axis, v| {
            let axis = Axis::new(tile, axis, false);
            axis.wrap(axis.shifted(v) >> 5)
        };
        let (s, t) = (wrap(0, s), wrap(1, t));
        let word = |offset| u16::from_be_bytes([self.bytes[offset], self.bytes[offset + 1]]);
        let indexed = tile.format == 2;
        match (tile.size, indexed) {
            (2, false) => Some(word(Self::address(tile, t, s * 2))),
            (0, true) if tlut => {
                let byte = self.bytes[Self::address(tile, t, s >> 1)];
                let index = (byte >> (4 * (1 - (s & 1)))) as usize & 15;
                Some(word(0x800 + tile.palette as usize * 128 + index * 8))
            }
            (1, true) if tlut => {
                let index = self.bytes[Self::address(tile, t, s)] as usize;
                Some(word(0x800 + index * 8))
            }
            _ => None,
        }
    }

    /// The (Y, U, V) of texel (s, t) of a YUV16 tile, both already wrapped, U and V signed
    /// around 0x80. Texels come in pairs of four bytes, U Y0 V Y1, and share their chroma.
    pub fn texel_yuv(&self, tile: &Tile, s: usize, t: usize) -> [i32; 3] {
        let at = Self::address(tile, t, (s & !1) * 2);
        let byte = |i: usize| self.bytes[(at + i) & (SIZE - 1)] as i32;
        [byte(1 + 2 * (s & 1)), byte(0) - 0x80, byte(2) - 0x80]
    }

    /// The RGBA texel (s, t) of a tile, both already wrapped. `tlut` turns colour indexes into
    /// palette entries (`tlut_ia` says they hold IA16 rather than RGBA16); a texel the formats
    /// leave undefined reads as zero.
    #[inline(always)]
    pub fn texel(&self, tile: &Tile, tlut: bool, tlut_ia: bool, s: usize, t: usize) -> [u8; 4] {
        let byte = |offset: usize| self.bytes[offset & (SIZE - 1)];
        let word = |offset: usize| u16::from_be_bytes([byte(offset), byte(offset + 1)]);
        let c5 = |c: u16| ((c << 3) | (c >> 2)) as u8;
        let rgba16 = |v: u16| {
            [
                c5(v >> 11 & 31),
                c5(v >> 6 & 31),
                c5(v >> 1 & 31),
                if v & 1 == 1 { 255 } else { 0 },
            ]
        };
        let palette = |index: usize, base: usize| {
            let v = word(base + index * 8);
            if tlut_ia {
                [(v >> 8) as u8, (v >> 8) as u8, (v >> 8) as u8, v as u8]
            } else {
                rgba16(v)
            }
        };
        let nibble = |row: usize| {
            let b = byte(Self::address(tile, row, s >> 1));
            (b >> (4 * (1 - (s & 1)))) & 15
        };
        match (tile.format, tile.size) {
            (0, 2) => rgba16(word(Self::address(tile, t, s * 2))),
            (0, 3) => {
                let at = Self::address(tile, t, s * 2);
                [byte(at), byte(at + 1), byte(at + 0x800), byte(at + 0x801)]
            }
            (2, 0) if tlut => palette(nibble(t) as usize, 0x800 + tile.palette as usize * 128),
            (2, 1) if tlut => palette(byte(Self::address(tile, t, s)) as usize, 0x800),
            (2, 0) => {
                let i = nibble(t) * 17;
                [i, i, i, i]
            }
            (2, 1) => {
                let i = byte(Self::address(tile, t, s));
                [i, i, i, i]
            }
            (3, 0) => {
                let v = nibble(t);
                let i = ((v >> 1) << 5) | ((v >> 1) << 2) | (v >> 2);
                [i, i, i, if v & 1 == 1 { 255 } else { 0 }]
            }
            (3, 1) => {
                let v = byte(Self::address(tile, t, s));
                [(v >> 4) * 17, (v >> 4) * 17, (v >> 4) * 17, (v & 15) * 17]
            }
            (3, 2) => {
                let at = Self::address(tile, t, s * 2);
                [byte(at), byte(at), byte(at), byte(at + 1)]
            }
            (4, 0) => {
                let i = nibble(t) * 17;
                [i, i, i, i]
            }
            (4, 1) => {
                let i = byte(Self::address(tile, t, s));
                [i, i, i, i]
            }
            (4, 2) => {
                let at = Self::address(tile, t, s * 2);
                [byte(at), byte(at), byte(at), byte(at + 1)]
            }
            _ => [0; 4],
        }
    }
}
