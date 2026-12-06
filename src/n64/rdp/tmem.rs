//! TMEM: the 4 KiB texture memory, its load commands and the texel fetch of COPY mode.
//!
//! Layout (n64brew `Reality Display Processor/Commands`, Load Block and Load Tile): rows are
//! `line` 64-bit words long; on odd rows the two 32-bit halves of every word are swapped. A
//! palette (Load TLUT) lives in the upper half, each 16-bit entry quadrupled into 8 bytes.
//! RGBA32 textures use a split layout that only 1-cycle mode samples (nr-qwhh.8): loading one is
//! left out here.

use super::{Image, Tile};

const SIZE: usize = 0x1000;

#[derive(Debug, Clone)]
pub struct Tmem {
    pub(super) bytes: [u8; SIZE],
}

/// Bytes per texel of an image or tile size (0 = 4 bit .. 3 = 32 bit); None for 4 bit.
fn texel_bytes(size: u32) -> Option<usize> {
    (size > 0).then(|| 1 << (size - 1))
}

fn rdram_slice(rdram: &[u8], addr: usize, len: usize) -> Option<&[u8]> {
    rdram.get(addr..addr.checked_add(len)?)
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
        rdram: &[u8],
        tile: Tile,
        [sl, tl, sh, th]: [u32; 4],
    ) {
        let Some(bpp) = texel_bytes(image.size).filter(|&b| b < 4) else {
            return;
        };
        for t in tl..=th {
            let src = image.addr as usize + (t * image.width + sl) as usize * bpp;
            let Some(row) = rdram_slice(rdram, src, (sh + 1).saturating_sub(sl) as usize * bpp)
            else {
                return;
            };
            for (i, &b) in row.iter().enumerate() {
                let at = Self::address(&tile, (t - tl) as usize, i);
                self.bytes[at] = b;
            }
        }
    }

    /// Load Block: `(sh - sl + 1)` texels in a row from the image, a word at a time, the word's
    /// halves swapped on the odd rows `dxt` (u1.11 per word) counts off.
    pub fn load_block(
        &mut self,
        image: &Image,
        rdram: &[u8],
        tile: Tile,
        (sl, tl, sh): (u32, u32, u32),
        dxt: u32,
    ) {
        let Some(bpp) = texel_bytes(image.size).filter(|&b| b < 4) else {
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
            if let Some(chunk) = rdram.get(src + word * 8..src + word * 8 + 8) {
                w.copy_from_slice(chunk);
            }
            if (counter >> 11) & 1 == 1 {
                w.rotate_left(4);
            }
            counter += dxt;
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
        rdram: &[u8],
        sl: u32,
        tl: u32,
        sh: u32,
        tile: Tile,
    ) {
        let (sl, tl, sh) = (sl >> 2, tl >> 2, sh >> 2);
        for s in sl..=sh {
            let src = image.addr as usize + (tl * image.width + s) as usize * 2;
            let Some(e) = rdram_slice(rdram, src, 2) else {
                return;
            };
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
        let coord = |v: i32, axis: usize, low: u32, high: u32| -> usize {
            let v = match tile.shift[axis] {
                0 => v,
                n @ 1..=10 => v >> n,
                n => v << (16 - n),
            };
            let mut c = (v - ((low as i32) << 3)) >> 5;
            let max = ((high >> 2) as i32 - (low >> 2) as i32).max(0);
            if tile.clamp[axis] {
                c = c.clamp(0, max);
            } else if tile.mask[axis] != 0 {
                let mask = (1i32 << tile.mask[axis]) - 1;
                if tile.mirror[axis] && c & (mask + 1) != 0 {
                    c = !c;
                }
                c &= mask;
            }
            c.max(0) as usize
        };
        let (s, t) = (coord(s, 0, tile.sl, tile.sh), coord(t, 1, tile.tl, tile.th));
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
}
