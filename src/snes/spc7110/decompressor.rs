//! The SPC7110's arithmetic-coding decompressor.
//!
//! fullsnes "SNES Cart SPC7110 Decompression Algorithm" gives the three modes as pseudo-code
//! (`decompress_mode0/1/2`, `decompression_core`, the 53-entry evolution tables). This is the
//! equivalent formulation Mesen2 and bsnes use (neviksti's original, talarubi's optimised
//! version): one [`Spc7110Decompressor::decode`] call produces eight pixels, which the chip
//! hands out as bytes in bit-plane order. The fullsnes tables are the same tables (its
//! `EvolutionProb` is this `probability`, `EvolutionNextMps/Lps` are `next`); the example
//! streams in fullsnes "SNES Cart SPC7110 Notes" are pinned in `spc7110::tests`.

use serde::{Deserialize, Serialize};

const MPS: usize = 0;
const LPS: usize = 1;
const HALF: u8 = 0x55;
const MAX: u16 = 0xFF;

/// One model state: the probability of the more probable symbol and the next state after an
/// MPS and after an LPS.
struct ModelState {
    probability: u8,
    next: [u8; 2],
}

const fn m(probability: u8, mps: u8, lps: u8) -> ModelState {
    ModelState {
        probability,
        next: [mps, lps],
    }
}

#[rustfmt::skip]
static EVOLUTION: [ModelState; 53] = [
    m(0x5a, 1, 1), m(0x25, 2, 6), m(0x11, 3, 8),
    m(0x08, 4, 10), m(0x03, 5, 12), m(0x01, 5, 15),

    m(0x5a, 7, 7), m(0x3f, 8, 19), m(0x2c, 9, 21),
    m(0x20, 10, 22), m(0x17, 11, 23), m(0x11, 12, 25),
    m(0x0c, 13, 26), m(0x09, 14, 28), m(0x07, 15, 29),
    m(0x05, 16, 31), m(0x04, 17, 32), m(0x03, 18, 34),
    m(0x02, 5, 35),

    m(0x5a, 20, 20), m(0x48, 21, 39), m(0x3a, 22, 40),
    m(0x2e, 23, 42), m(0x26, 24, 44), m(0x1f, 25, 45),
    m(0x19, 26, 46), m(0x15, 27, 25), m(0x11, 28, 26),
    m(0x0e, 29, 26), m(0x0b, 30, 27), m(0x09, 31, 28),
    m(0x08, 32, 29), m(0x07, 33, 30), m(0x05, 34, 31),
    m(0x04, 35, 33), m(0x04, 36, 33), m(0x03, 37, 34),
    m(0x02, 38, 35), m(0x02, 5, 36),

    m(0x58, 40, 39), m(0x4d, 41, 47), m(0x43, 42, 48),
    m(0x3b, 43, 49), m(0x34, 44, 50), m(0x2e, 45, 51),
    m(0x29, 46, 44), m(0x25, 24, 45),

    m(0x56, 48, 47), m(0x4f, 49, 47), m(0x47, 50, 48),
    m(0x41, 51, 49), m(0x3c, 52, 50), m(0x37, 43, 51),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Context {
    /// Current model state.
    prediction: u8,
    /// 1 exchanges the roles of MPS and LPS.
    swap: u8,
}

/// The decoder, mid-stream. [`Default`] is the idle decoder before the first
/// [`Spc7110Decompressor::init`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spc7110Decompressor {
    /// Not every one of the 5x15 contexts exists; this keeps the indexing simple.
    context: [[Context; 15]; 5],
    /// Bits per pixel: 1, 2 or 4 (compression mode 0, 1 or 2).
    bpp: u32,
    /// Data ROM read offset of the next compressed byte.
    offset: u32,
    /// Bits remaining in the current input byte.
    bits: u32,
    /// Arithmetic range: 8 bits, but `MAX + 1` must fit.
    range: u16,
    input: u16,
    output: u8,
    pixels: u64,
    /// Most-recently-used list of pixel values, one nibble each.
    colormap: u64,
    /// Eight decoded pixels as the chip's bit planes.
    result: u32,
}

impl Default for Spc7110Decompressor {
    fn default() -> Self {
        Self {
            context: [[Context::default(); 15]; 5],
            bpp: 1,
            offset: 0,
            bits: 8,
            range: MAX + 1,
            input: 0,
            output: 0,
            pixels: 0,
            colormap: 0xFEDC_BA98_7654_3210,
            result: 0,
        }
    }
}

/// Inverse Morton transform: unpacks big-endian packed pixels into bit planes.
fn deinterleave(data: u64, bits: u32) -> u32 {
    let mut data = data & ((1u64 << bits) - 1);
    data = 0x5555_5555_5555_5555 & (data << bits | data >> 1);
    data = 0x3333_3333_3333_3333 & (data | data >> 1);
    data = 0x0F0F_0F0F_0F0F_0F0F & (data | data >> 2);
    data = 0x00FF_00FF_00FF_00FF & (data | data >> 4);
    data = 0x0000_FFFF_0000_FFFF & (data | data >> 8);
    (data | data >> 16) as u32
}

/// Moves `nibble` to the low four bits of `list`, shifting the entries before it up.
fn move_to_front(list: u64, nibble: u64) -> u64 {
    let mut mask = !15u64;
    for n in (0..64).step_by(4) {
        if (list >> n) & 15 == nibble {
            return (list & mask) + ((list << 4) & !mask) + nibble;
        }
        mask <<= 4;
    }
    list
}

impl Spc7110Decompressor {
    /// Starts a stream: compression `mode` 0-2 (1, 2 or 4 bits per pixel) whose first
    /// compressed byte is at data ROM offset `origin`. Reads the first two bytes.
    pub fn init(&mut self, mode: u32, origin: u32, read: &mut impl FnMut(u32) -> u8) {
        *self = Self {
            bpp: 1 << mode,
            offset: origin,
            ..Self::default()
        };
        self.input = u16::from(self.read_byte(read)) << 8;
        self.input |= u16::from(self.read_byte(read));
    }

    pub fn bpp(&self) -> u32 {
        self.bpp
    }

    /// The eight pixels decoded by the last [`Spc7110Decompressor::decode`], as bit planes.
    pub fn result(&self) -> u32 {
        self.result
    }

    fn read_byte(&mut self, read: &mut impl FnMut(u32) -> u8) -> u8 {
        let byte = read(self.offset);
        self.offset = self.offset.wrapping_add(1);
        byte
    }

    /// Decodes the next eight pixels into [`Spc7110Decompressor::result`].
    pub fn decode(&mut self, read: &mut impl FnMut(u32) -> u8) {
        for pixel in 0..8u32 {
            let mut map = self.colormap;
            let mut diff = 0u32;

            if self.bpp > 1 {
                let (pa, pb, pc) = if self.bpp == 2 {
                    (
                        (self.pixels >> 2) & 3,
                        (self.pixels >> 14) & 3,
                        (self.pixels >> 16) & 3,
                    )
                } else {
                    (
                        self.pixels & 15,
                        (self.pixels >> 28) & 15,
                        (self.pixels >> 32) & 15,
                    )
                };

                if pa != pb || pb != pc {
                    let matching = pa ^ pb ^ pc;
                    diff = 4; // no match; all pixels differ
                    if matching ^ pc == 0 {
                        diff = 3; // a == b; pixel c differs
                    }
                    if matching ^ pb == 0 {
                        diff = 2; // c == a; pixel b differs
                    }
                    if matching ^ pa == 0 {
                        diff = 1; // b == c; pixel a differs
                    }
                }

                self.colormap = move_to_front(self.colormap, pa);

                map = move_to_front(map, pc);
                map = move_to_front(map, pb);
                map = move_to_front(map, pa);
            }

            for plane in 0..self.bpp {
                let bit = if self.bpp > 1 {
                    1 << plane
                } else {
                    1 << (pixel & 3)
                };
                let history = (bit - 1) & u32::from(self.output);
                let mut set = 0;

                if self.bpp == 1 {
                    set = usize::from(pixel >= 4);
                } else if self.bpp == 2 {
                    set = diff as usize;
                }

                if plane >= 2 && history <= 1 {
                    set = diff as usize;
                }

                let index = (bit + history - 1) as usize;
                let ctx = self.context[set][index];
                let model = &EVOLUTION[usize::from(ctx.prediction)];
                let lps_offset = (self.range - u16::from(model.probability)) as u8;
                let symbol = if self.input >= u16::from(lps_offset) << 8 {
                    LPS
                } else {
                    MPS
                };

                self.output = self.output << 1 | (symbol as u8 ^ ctx.swap);

                if symbol == MPS {
                    self.range = u16::from(lps_offset);
                } else {
                    // [range-p+1 ... range]: always rescale
                    self.range -= u16::from(lps_offset);
                    self.input = self.input.wrapping_sub(u16::from(lps_offset) << 8);
                }

                let mut prediction = ctx.prediction;
                while self.range <= MAX / 2 {
                    // scale back into [0.75 ... 1.5]
                    prediction = model.next[symbol];
                    self.range <<= 1;
                    self.input <<= 1;
                    self.bits -= 1;
                    if self.bits == 0 {
                        self.bits = 8;
                        self.input = self.input.wrapping_add(u16::from(self.read_byte(read)));
                    }
                }

                let mut swap = ctx.swap;
                if symbol == LPS && model.probability > HALF {
                    swap ^= 1;
                }
                self.context[set][index] = Context { prediction, swap };
            }

            let mut index = u32::from(self.output) & ((1 << self.bpp) - 1);
            if self.bpp == 1 {
                index ^= ((self.pixels >> 15) & 1) as u32;
            }

            self.pixels = self.pixels << self.bpp | ((map >> (4 * index)) & 15);
        }

        self.result = match self.bpp {
            1 => self.pixels as u32,
            2 => deinterleave(self.pixels, 16),
            _ => deinterleave(u64::from(deinterleave(self.pixels, 32)), 32),
        };
    }
}
