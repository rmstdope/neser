//! The simulated boot of an ELF whose segments libdragon's `n64elfcompress` compressed (nr-qwhh.24):
//! one test per compression level, each running libdragon's own decompression function (embedded
//! from `boot_decompressors/`) over a stream made here, and expecting the payload back.

use crate::n64::boot::simulate_boot;
use crate::n64::cartridge::Cartridge;
use crate::n64::system::N64;

const LZ4: &[u8] = include_bytes!("boot_decompressors/lz4.bin");
const APLIB: &[u8] = include_bytes!("boot_decompressors/aplib.bin");
const SHRINKLER: &[u8] = include_bytes!("boot_decompressors/shrinkler.bin");

/// What a payload is made of: a byte, or a copy of earlier output.
#[derive(Clone, Copy)]
enum Op {
    Lit(u8),
    Copy { offset: usize, len: usize },
}

fn expand(ops: &[Op]) -> Vec<u8> {
    let mut out = Vec::new();
    for op in ops {
        match *op {
            Op::Lit(b) => out.push(b),
            Op::Copy { offset, len } => {
                for _ in 0..len {
                    out.push(out[out.len() - offset]);
                }
            }
        }
    }
    out
}

/// A payload with literals, a short copy, a copy overlapping itself and a long copy.
fn payload() -> Vec<Op> {
    let mut ops: Vec<Op> = b"N64brew game jam ".iter().map(|&b| Op::Lit(b)).collect();
    ops.push(Op::Copy { offset: 4, len: 4 });
    ops.extend(b"xyz".iter().map(|&b| Op::Lit(b)));
    ops.push(Op::Copy { offset: 1, len: 9 });
    ops.push(Op::Copy {
        offset: 20,
        len: 33,
    });
    ops.extend(b"the end.".iter().map(|&b| Op::Lit(b)));
    ops
}

/// An lz4 block: sequences of literals then a match, the last one literals only.
fn lz4(ops: &[Op]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut lits: Vec<u8> = Vec::new();
    let length = |out: &mut Vec<u8>, mut n: usize| {
        while n >= 255 {
            out.push(255);
            n -= 255;
        }
        out.push(n as u8);
    };
    for op in ops {
        match *op {
            Op::Lit(b) => lits.push(b),
            Op::Copy { offset, len } => {
                let (l, m) = (lits.len(), len - 4);
                out.push((l.min(15) << 4 | m.min(15)) as u8);
                if l >= 15 {
                    length(&mut out, l - 15);
                }
                out.extend(&lits);
                out.extend((offset as u16).to_le_bytes());
                if m >= 15 {
                    length(&mut out, m - 15);
                }
                lits.clear();
            }
        }
    }
    out.push((lits.len().min(15) << 4) as u8);
    if lits.len() >= 15 {
        length(&mut out, lits.len() - 15);
    }
    out.extend(&lits);
    out
}

/// aPLib: the first byte raw, then tag bits (read most significant first, from a byte placed in the
/// stream where its first bit is needed): 0 and a byte for a literal, 110 and a byte (offset << 1 |
/// one more byte) for a copy of 2 or 3 bytes within 127, 110 and a zero byte to end.
fn aplib(ops: &[Op]) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        tag_at: usize,
        left: u32,
    }
    impl Bits {
        fn bit(&mut self, bit: u8) {
            if self.left == 0 {
                self.tag_at = self.out.len();
                self.out.push(0);
                self.left = 8;
            }
            self.left -= 1;
            self.out[self.tag_at] |= bit << self.left;
        }
    }
    let mut b = Bits {
        out: Vec::new(),
        tag_at: 0,
        left: 0,
    };
    let Some(Op::Lit(first)) = ops.first().copied() else {
        panic!("aPLib starts with a literal");
    };
    b.out.push(first);
    for op in &ops[1..] {
        match *op {
            Op::Lit(byte) => {
                b.bit(0);
                b.out.push(byte);
            }
            Op::Copy { offset, mut len } => {
                assert!(offset < 128 && len >= 2);
                while len > 0 {
                    let n = if len == 4 { 2 } else { len.min(3) };
                    for bit in [1, 1, 0] {
                        b.bit(bit);
                    }
                    b.out.push((offset << 1 | (n == 3) as usize) as u8);
                    len -= n;
                }
            }
        }
    }
    for bit in [1, 1, 0] {
        b.bit(bit);
    }
    b.out.push(0);
    b.out
}

/// Shrinkler: an adaptive binary range coder over the contexts of `shrinkler_dec.c`, whose
/// literal, copy and end-of-data decisions are coded as that file's `shr_unpack` reads them.
fn shrinkler(ops: &[Op]) -> Vec<u8> {
    struct Coder {
        probs: Vec<u32>,
        /// The low end of the interval as a string of bits, the first the 0 the decoder's 64-bit
        /// window starts with; the interval is `size` units of its last bit.
        low: Vec<u8>,
        size: u32,
    }
    impl Coder {
        /// Adds `n` to the last 16 bits, carrying into the earlier ones.
        fn add(&mut self, n: u32) {
            let (mut carry, last) = (0, self.low.len() - 1);
            for i in 0..=last {
                let bit = if i < 17 { (n >> i & 1) as u8 } else { 0 };
                let sum = self.low[last - i] + bit + carry;
                self.low[last - i] = sum & 1;
                carry = sum >> 1;
                if i >= 17 && carry == 0 {
                    break;
                }
            }
        }
        fn encode(&mut self, context: usize, bit: bool) {
            while self.size < 0x8000 {
                self.size <<= 1;
                self.low.push(0);
            }
            let prob = self.probs[context];
            let threshold = (self.size * prob) >> 16;
            if bit {
                self.size = threshold;
                self.probs[context] = prob + (0xFFFF >> 4) - (prob >> 4);
            } else {
                self.add(threshold);
                self.size -= threshold;
                self.probs[context] = prob - (prob >> 4);
            }
        }
        fn number(&mut self, base: usize, n: usize) {
            let top = usize::BITS as usize - 2 - n.leading_zeros() as usize;
            for i in 0..top {
                self.encode(base + i * 2 + 2, true);
            }
            self.encode(base + top * 2 + 2, false);
            for i in (0..=top).rev() {
                self.encode(base + i * 2 + 1, n >> i & 1 == 1);
            }
        }
        fn literal(&mut self, pos: usize, byte: u8) {
            let mut context = 1;
            for i in (0..8).rev() {
                let bit = byte >> i & 1 == 1;
                self.encode(1 + ((pos & 1) << 8 | context), bit);
                context = context << 1 | bit as usize;
            }
        }
    }
    let mut c = Coder {
        probs: vec![0x8000; 1 + 4 * 256],
        low: vec![0; 16],
        size: 0x8000,
    };
    let (mut pos, mut prev_ref) = (0, false);
    for (n, op) in ops.iter().enumerate() {
        // The decoder reads the kind of each item after the first (which is a literal).
        if n > 0 {
            c.encode(1 + (pos & 1) * 256, matches!(op, Op::Copy { .. }));
        }
        match *op {
            Op::Lit(b) => {
                c.literal(pos, b);
                pos += 1;
                prev_ref = false;
            }
            Op::Copy { offset, len } => {
                if !prev_ref {
                    c.encode(0, false); // not a repeated offset
                }
                c.number(1 + (2 << 8), offset + 2);
                c.number(1 + (3 << 8), len);
                pos += len;
                prev_ref = true;
            }
        }
    }
    // End of data: a copy whose offset is 0.
    c.encode(1 + (pos & 1) * 256, true);
    if !prev_ref {
        c.encode(0, false);
    }
    c.number(1 + (2 << 8), 2);
    // The stream is the middle of the last interval, then zeros: the decoder reads whole words.
    c.add(c.size / 2);
    c.low.extend([0; 64]);
    let mut out: Vec<u8> = c.low[1..]
        .chunks(8)
        .map(|byte| byte.iter().fold(0u8, |v, &b| v << 1 | b) << (8 - byte.len()))
        .collect();
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

const PT_LOAD: u32 = 1;
const PT_N64_DECOMP: u32 = 0x64E3_6341;
const PF_N64_COMPRESSED: u32 = 0x1000;

/// A cartridge with an ELF as `n64elfcompress` writes one: the decompressor, then the stream
/// placed so that it ends 8 bytes after the output would, and its entry at `paddr`.
fn compressed_rom(decomp: &[u8], stream: &[u8], dec_size: usize, paddr: u32) -> Vec<u8> {
    let margin = 8;
    let offset = (dec_size + margin).saturating_sub(stream.len());
    let vaddr = paddr + ((offset as u32 + 7) & !7);
    let mut rom = vec![0u8; 0x2000];
    rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    rom[0x3E] = b'E';
    let e = 0x1000;
    rom[e..e + 4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    rom[e + 4] = 1;
    rom[e + 5] = 2;
    rom[e + 0x18..e + 0x1C].copy_from_slice(&paddr.to_be_bytes());
    rom[e + 0x1C..e + 0x20].copy_from_slice(&0x34u32.to_be_bytes());
    rom[e + 0x2C..e + 0x2E].copy_from_slice(&2u16.to_be_bytes());
    let (decomp_at, stream_at) = (0x200, 0x200 + decomp.len().next_multiple_of(8));
    let mut header =
        |n: usize, kind: u32, at: usize, vaddr: u32, paddr: u32, size: usize, flags| {
            let ph = e + 0x34 + n * 0x20;
            for (k, v) in [
                kind,
                at as u32,
                vaddr,
                paddr,
                size as u32,
                size as u32,
                flags,
                8,
            ]
            .iter()
            .enumerate()
            {
                rom[ph + 4 * k..ph + 4 * k + 4].copy_from_slice(&v.to_be_bytes());
            }
        };
    header(0, PT_N64_DECOMP, decomp_at, 0, 0, decomp.len(), 5);
    header(
        1,
        PT_LOAD,
        stream_at,
        vaddr,
        paddr,
        stream.len(),
        PF_N64_COMPRESSED | 7,
    );
    rom[e + decomp_at..e + decomp_at + decomp.len()].copy_from_slice(decomp);
    rom[e + stream_at..e + stream_at + stream.len()].copy_from_slice(stream);
    rom
}

fn boot(rom: &[u8]) -> N64 {
    let mut n64 = N64::new(Cartridge::from_bytes(rom).unwrap());
    simulate_boot(&mut n64);
    n64
}

fn assert_loads(decomp: &[u8], encode: fn(&[Op]) -> Vec<u8>) {
    let ops = payload();
    let want = expand(&ops);
    let stream = encode(&ops);
    let paddr = 0x8000_1000;
    let n64 = boot(&compressed_rom(decomp, &stream, want.len(), paddr));
    let at = (paddr & 0x1FFF_FFFF) as usize;
    assert_eq!(n64.bus.rdram.be(at..at + want.len()), &want[..]);
    // The compressed bytes the output did not overwrite are cleared, as IPL3 does.
    let tail = at + want.len();
    assert!(n64.bus.rdram.be(tail..tail + 8).iter().all(|&b| b == 0));
    // The program starts at its entry point with the registers IPL3 leaves.
    assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_1000);
    assert_eq!(n64.cpu.gpr(4), 0);
    assert_eq!(n64.cpu.gpr(2), 0);
    assert_eq!(n64.cpu.gpr(29), 0xFFFF_FFFF_807F_FFF0);
}

#[test]
fn an_lz4_segment_is_decompressed_by_the_level_1_function() {
    assert_loads(LZ4, lz4);
}

#[test]
fn an_aplib_segment_is_decompressed_by_the_level_2_function() {
    assert_loads(APLIB, aplib);
}

#[test]
fn a_shrinkler_segment_is_decompressed_by_the_level_3_function() {
    assert_loads(SHRINKLER, shrinkler);
}

#[test]
fn a_compressed_segment_without_a_decompressor_is_left_as_loaded() {
    let ops = payload();
    let stream = lz4(&ops);
    let mut rom = compressed_rom(LZ4, &stream, expand(&ops).len(), 0x8000_1000);
    // Turn the decompressor's header into a segment nobody loads.
    rom[0x1000 + 0x34..0x1000 + 0x38].copy_from_slice(&0x6000_0000u32.to_be_bytes());
    let n64 = boot(&rom);
    assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_1000);
}

/// `shr_unpack` of libdragon's `shrinkler_dec.c`, ported: what the test's encoder must satisfy.
fn shrinkler_reference_decode(src: &[u8]) -> Vec<u8> {
    let mut probs = vec![0x8000u32; 1 + 4 * 256];
    let mut at = 0;
    let next_word = |at: &mut usize| {
        let w = u32::from_be_bytes(src[*at..*at + 4].try_into().unwrap());
        *at += 4;
        w
    };
    let mut value = (next_word(&mut at) as u64) << 31;
    let (mut bits_left, mut size) = (1, 0x8000u32);
    let mut bit = |probs: &mut Vec<u32>, ctx: usize, at: &mut usize| -> bool {
        while size < 0x8000 {
            if bits_left == 0 {
                value |= next_word(at) as u64;
                bits_left = 32;
            }
            bits_left -= 1;
            size <<= 1;
            value <<= 1;
        }
        let prob = probs[ctx];
        let threshold = (size * prob) >> 16;
        if (value >> 48) as u32 >= threshold {
            value -= (threshold as u64) << 48;
            size -= threshold;
            probs[ctx] = prob - (prob >> 4);
            false
        } else {
            size = threshold;
            probs[ctx] = prob + (0xFFFF >> 4) - (prob >> 4);
            true
        }
    };
    let number = |probs: &mut Vec<u32>,
                  base: usize,
                  at: &mut usize,
                  bit: &mut dyn FnMut(&mut Vec<u32>, usize, &mut usize) -> bool| {
        let mut i = 0;
        while bit(probs, base + i * 2 + 2, at) {
            i += 1;
        }
        let mut n = 1;
        for j in (0..=i).rev() {
            n = n << 1 | bit(probs, base + j * 2 + 1, at) as usize;
        }
        n
    };
    let mut out: Vec<u8> = Vec::new();
    let (mut is_ref, mut prev_ref, mut offset) = (false, false, 0usize);
    loop {
        if is_ref {
            let mut repeated = false;
            if !prev_ref {
                repeated = bit(&mut probs, 0, &mut at);
            }
            if !repeated {
                offset = number(&mut probs, 1 + (2 << 8), &mut at, &mut bit) - 2;
                if offset == 0 {
                    break;
                }
            }
            let len = number(&mut probs, 1 + (3 << 8), &mut at, &mut bit);
            prev_ref = true;
            for _ in 0..len {
                out.push(out[out.len() - offset]);
            }
        } else {
            let parity = out.len() & 1;
            let mut context = 1;
            for _ in 0..8 {
                let b = bit(&mut probs, 1 + (parity << 8 | context), &mut at);
                context = context << 1 | b as usize;
            }
            out.push(context as u8);
            prev_ref = false;
        }
        is_ref = bit(&mut probs, 1 + (out.len() & 1) * 256, &mut at);
    }
    out
}

#[test]
fn the_test_encoder_for_shrinkler_agrees_with_the_reference_decoder() {
    let ops = payload();
    assert_eq!(shrinkler_reference_decode(&shrinkler(&ops)), expand(&ops));
}

#[test]
fn a_decompressor_that_faults_does_not_stall_the_boot() {
    let ops = payload();
    let stream = lz4(&ops);
    // 0xFFFFFFFF is no instruction: the first fetch raises a reserved-instruction exception.
    let n64 = boot(&compressed_rom(
        &[0xFF; 16],
        &stream,
        expand(&ops).len(),
        0x8000_1000,
    ));
    assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_1000);
}

#[test]
fn sizes_and_addresses_no_rdram_holds_boot_without_panicking() {
    let ops = payload();
    let stream = lz4(&ops);
    let good = compressed_rom(LZ4, &stream, expand(&ops).len(), 0x8000_1000);
    // The decompressor's filesz, then the compressed segment's filesz and vaddr.
    for (at, value) in [
        (0x34 + 0x10, 0x0080_0000u32),
        (0x34 + 0x10, 0xFFFF_FFFF),
        (0x54 + 0x10, 0xFFFF_FFFF),
        (0x54 + 0x08, 0xFFFF_FFFC),
    ] {
        let mut rom = good.clone();
        rom[0x1000 + at..0x1000 + at + 4].copy_from_slice(&value.to_be_bytes());
        assert_eq!(boot(&rom).cpu.pc(), 0xFFFF_FFFF_8000_1000);
    }
}
