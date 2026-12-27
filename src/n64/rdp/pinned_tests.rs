//! What the RDP draws for thousands of seeded random primitives, pinned bit for bit (nr-99pa.11).
//!
//! The test ROMs' pictures use few of the mode combinations. These primitives take every cycle
//! type with random Other Modes, Combine words, tiles, texture memory, coefficients and scissors,
//! some with images that run past the end of RDRAM, and hash the memory and the hidden coverage
//! bits they leave. The hashes were taken from the pipeline that decoded the modes per pixel, so a
//! change to how the modes are decoded must leave every one of them as it was. A change that is
//! meant to draw differently (an accuracy fix) takes the new hashes from the failure's message.

use super::Rdp;
use crate::n64::rdram::with_be;

const RDRAM: usize = 0x4_0000;
const TEXTURE: u64 = 0x1_0000;
const COLOR: u64 = 0x2_0000;
const Z: u64 = 0x3_0000;
/// Primitives per pinned hash, so a mismatch says where to look.
const BLOCK: u32 = 500;

/// Xorshift: the same stream on every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value in `0..n`.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// A value in `-n..n`.
    fn around(&mut self, n: i64) -> i64 {
        self.below(2 * n as u64) as i64 - n
    }
}

fn set_image(op: u64, size: u64, width: u64, addr: u64) -> u64 {
    op << 56 | size << 51 | (width - 1) << 32 | addr
}

/// The colour image: mostly inside RDRAM, sometimes running past its end.
fn color_image(r: &mut Random) -> u64 {
    let size = [1, 2, 2, 2, 3][r.below(5) as usize];
    let addr = match r.below(8) {
        0 => RDRAM as u64 - 8 * (1 + r.below(64)),
        _ => COLOR + 8 * r.below(64),
    };
    set_image(0x3F, size, 1 + r.below(64), addr)
}

/// Set Tile, Set Tile Size and one load into the tile.
fn tile(r: &mut Random, index: u64) -> Vec<u64> {
    // Mostly a format and size the RDP has texels for; any pair otherwise.
    let (format, size) = match r.below(4) {
        0 => (r.below(5), r.below(4)),
        _ => [
            (0, 2),
            (0, 3),
            (1, 2),
            (2, 0),
            (2, 1),
            (3, 0),
            (3, 1),
            (3, 2),
            (4, 0),
            (4, 1),
        ][r.below(10) as usize],
    };
    let set = 0x35 << 56
        | format << 53
        | size << 51
        | r.below(9) << 41
        | r.below(512) << 32
        | index << 24
        | r.below(16) << 20
        | r.next() & 0x000F_FFFF;
    let corner = |r: &mut Random| (r.below(8) << 44) | (r.below(8) << 32);
    let size = |r: &mut Random| (r.below(128) << 12) | r.below(128);
    let load = match r.below(4) {
        // Load TLUT, Load Block, Load Tile, or only Set Tile Size.
        0 => 0x30 << 56 | corner(r) | (r.below(256) << 14) | r.below(4),
        1 => 0x33 << 56 | corner(r) | (r.below(256) << 12) | r.below(0x1000),
        2 => 0x34 << 56 | corner(r) | size(r),
        _ => 0x32 << 56 | corner(r) | size(r),
    };
    vec![set, load | index << 24]
}

/// Sometimes any word, mostly one whose fields are a few units, as games' coefficients are.
fn coefficients(r: &mut Random, scale: u64) -> u64 {
    if r.below(8) == 0 {
        return r.next();
    }
    (0..4).fold(0, |w, _| w << 16 | (r.below(scale) & 0xFFFF))
}

fn triangle(r: &mut Random) -> Vec<u64> {
    let op = 0x08 + r.below(8);
    let yh = r.below(160);
    let ym = yh + r.below(100);
    let yl = ym + r.below(100);
    let edge = |r: &mut Random| {
        let x = (r.below(64 << 16) as i64 - (4 << 16)) as u64 & 0x0FFF_FFFF;
        let dx = r.around(3 << 16) as u64 & 0x3FFF_FFFF;
        x << 32 | dx
    };
    let mut words = vec![
        op << 56
            | r.below(2) << 55
            | r.below(8) << 51
            | r.below(8) << 48
            | yl << 32
            | ym << 16
            | yh,
        edge(r),
        edge(r),
        edge(r),
    ];
    if op & 4 != 0 {
        // Shade: value, step, their fractions, edge and y steps and their fractions.
        words.push(coefficients(r, 0x100));
        words.push(coefficients(r, 0x10));
        words.push(r.next());
        words.push(r.next());
        words.push(coefficients(r, 0x10));
        words.push(coefficients(r, 0x10));
        words.push(r.next());
        words.push(r.next());
    }
    if op & 2 != 0 {
        // Texture: s, t in s10.5 and w.
        words.push(coefficients(r, 0x800));
        words.push(coefficients(r, 0x80));
        words.push(r.next());
        words.push(r.next());
        words.push(coefficients(r, 0x80));
        words.push(coefficients(r, 0x80));
        words.push(r.next());
        words.push(r.next());
    }
    if op & 1 != 0 {
        let z = r.below(0x8000_0000);
        words.push(z << 32 | (r.around(1 << 24) as u64 & 0xFFFF_FFFF));
        words.push((r.around(1 << 24) as u64) << 32 | (r.around(1 << 24) as u64 & 0xFFFF_FFFF));
    }
    words
}

fn rectangle(r: &mut Random) -> Vec<u64> {
    let op = [0x24, 0x24, 0x25, 0x36][r.below(4) as usize];
    let xh = r.below(192);
    let yh = r.below(192);
    let w0 = op << 56
        | (xh + r.below(128)) << 44
        | (yh + r.below(128)) << 32
        | r.below(8) << 24
        | xh << 12
        | yh;
    if op == 0x36 {
        return vec![w0];
    }
    vec![
        w0,
        coefficients(r, 0x400) & 0xFFFF_FFFF_0000_0000 | r.next() & 0x0FFF_0FFF,
    ]
}

/// Set Other Modes' low bits: any, and half the time with the blender passing the pixel on, so
/// that what the combiner made reaches memory.
fn other_modes(r: &mut Random) -> u64 {
    let modes = r.next() & 0x000F_FFFF_FFFF_FFFF;
    match r.below(2) {
        0 => modes & !0xFFFF_0000,
        _ => modes,
    }
}

/// Set Combine Mode whose colour and alpha each pass one input on through one selector, the rest
/// naming nothing: a texel read through that selector alone shows. The second cycle does the
/// same, or passes the first cycle's result on.
fn single_reader(r: &mut Random) -> u64 {
    let pick = |r: &mut Random, of: &[u64]| of[r.below(of.len() as u64) as usize];
    let (a, b, c, d) = match r.below(3) {
        // d; (1 - 0) * c; (a - 0) * env.
        0 => (15, 15, 31, pick(r, &[1, 2])),
        1 => (6, 15, pick(r, &[1, 2, 8, 9, 13]), 7),
        _ => (pick(r, &[1, 2]), 15, 5, 7),
    };
    let (aa, ab, ac, ad) = match r.below(2) {
        0 => (7, 7, 7, pick(r, &[1, 2])),
        _ => (6, 7, pick(r, &[0, 1, 2]), 7),
    };
    let ([e, f, g, h], [ea, eb, ec, ed]) = match r.below(2) {
        0 => ([15, 15, 31, 0], [7, 7, 7, 0]),
        _ => ([a, b, c, d], [aa, ab, ac, ad]),
    };
    0x3C << 56
        | a << 52
        | c << 47
        | aa << 44
        | ac << 41
        | e << 37
        | g << 32
        | b << 28
        | f << 24
        | ea << 21
        | ec << 18
        | d << 15
        | ab << 12
        | ad << 9
        | h << 6
        | eb << 3
        | ed
}

/// Set Combine Mode: a single reader, or each selector half the time one that names a texel.
fn combine_word(r: &mut Random) -> u64 {
    if r.below(3) == 0 {
        return single_reader(r);
    }
    let mut word = r.next() & 0x00FF_FFFF_FFFF_FFFF;
    // Each selector's lowest bit, its width and the values that read TEX0 or TEX1.
    for (lo, width, texels) in [
        (52u32, 4u32, &[1, 2][..]),
        (28, 4, &[1, 2]),
        (47, 5, &[1, 2, 8, 9]),
        (15, 3, &[1, 2]),
        (37, 4, &[1, 2]),
        (24, 4, &[1, 2]),
        (32, 5, &[1, 2, 8, 9]),
        (6, 3, &[1, 2]),
        (44, 3, &[1, 2]),
        (12, 3, &[1, 2]),
        (41, 3, &[1, 2]),
        (9, 3, &[1, 2]),
        (21, 3, &[1, 2]),
        (3, 3, &[1, 2]),
        (18, 3, &[1, 2]),
        (0, 3, &[1, 2]),
    ] {
        if r.below(2) == 0 {
            let value = texels[r.below(texels.len() as u64) as usize];
            word = word & !(((1 << width) - 1) << lo) | value << lo;
        }
    }
    0x3C << 56 | word
}

/// The registers one primitive draws with, then the primitive.
fn primitive(r: &mut Random) -> Vec<u64> {
    let cycle = [0, 0, 0, 1, 1, 1, 2, 3][r.below(8) as usize];
    let mut commands = vec![
        0x2F << 56 | cycle << 52 | other_modes(r),
        combine_word(r),
        color_image(r),
    ];
    if r.below(4) == 0 {
        let index = r.below(8);
        commands.push(set_image(0x3D, r.below(4), 1 + r.below(64), TEXTURE));
        commands.extend(tile(r, index));
    }
    if r.below(4) == 0 {
        for op in [0x2A, 0x2B, 0x2C, 0x2E, 0x37, 0x38, 0x39, 0x3A, 0x3B] {
            commands.push(op << 56 | r.next() & 0x00FF_FFFF_FFFF_FFFF);
        }
        commands.push(0x3E << 56 | (Z + 8 * r.below(64)));
    }
    if r.below(4) == 0 {
        let (x, y) = (r.below(32), r.below(32));
        let (xl, yl) = (x + r.below(256), y + r.below(256));
        commands.push(0x2D << 56 | x << 44 | y << 32 | xl << 12 | yl);
    }
    if r.below(2) == 0 {
        commands.extend(triangle(r));
    } else {
        commands.extend(rectangle(r));
    }
    commands
}

/// FNV-1a.
fn hash(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3);
    }
    h
}

/// The hashes of memory and hidden bits after each block of primitives.
fn draw(seed: u64, blocks: u32) -> Vec<u64> {
    let mut r = Random(seed);
    let mut rdp = Rdp::new();
    let mut rdram = vec![0u8; RDRAM];
    for chunk in rdram.chunks_mut(8) {
        chunk.copy_from_slice(&r.next().to_be_bytes());
    }
    // The commands come from DMEM (XBUS), so no drawing can overwrite them.
    let mut dmem = vec![0u8; 0x1000];
    with_be(&mut rdram[..], |m| rdp.write(0x0410_000C, 2, m, &dmem));
    let mut send = |rdp: &mut Rdp, rdram: &mut [u8], commands: &[u64]| {
        for (i, c) in commands.iter().enumerate() {
            dmem[i * 8..i * 8 + 8].copy_from_slice(&c.to_be_bytes());
        }
        with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, 0, m, &dmem));
        with_be(&mut rdram[..], |m| {
            rdp.write(0x0410_0004, commands.len() as u32 * 8, m, &dmem)
        });
    };
    let mut setup = vec![
        set_image(0x3D, 2, 32, TEXTURE),
        0x2D << 56 | (256 << 12) | 256,
        0x3E << 56 | Z,
    ];
    for index in 0..8 {
        setup.extend(tile(&mut r, index));
    }
    send(&mut rdp, &mut rdram, &setup);

    let mut h = 0xCBF2_9CE4_8422_2325;
    let mut hashes = Vec::new();
    for _ in 0..blocks {
        for _ in 0..BLOCK {
            let commands = primitive(&mut r);
            send(&mut rdp, &mut rdram, &commands);
        }
        h = hash(h, &rdram);
        let hidden = rdp.hidden_bits();
        // A halfword never written, inside the store or past its end, hashes as the 3 readers of
        // two bits see.
        let bits: Vec<u8> = (0..RDRAM / 2)
            .map(|i| hidden.get(i).map_or(3, |h| h & 3))
            .collect();
        h = hash(h, &bits);
        hashes.push(h);
    }
    hashes
}

#[test]
fn random_primitives_draw_as_pinned() {
    let drawn: Vec<u64> = (1..=4).flat_map(|seed| draw(seed, 5)).collect();
    assert_eq!(drawn, PINNED, "drawn: {drawn:#018x?}");
}

const PINNED: [u64; 20] = [
    0xbc6c_a9bc_607d_6bb0,
    0x006f_5533_b563_0b47,
    0x5f5e_9471_7ff5_52de,
    0xec6a_ec1a_3722_846d,
    0x3434_29b9_65e2_c993,
    0xce95_4f30_1dee_03c3,
    0x4b62_2997_025e_3576,
    0xc5a1_7e74_cc81_7196,
    0xaa32_c431_8b09_5248,
    0x167d_6a81_3caf_6203,
    0xe377_5330_e9f4_863f,
    0x232f_d1f1_aee6_400b,
    0x0104_1c44_174f_240a,
    0x2ca0_96e2_d355_0a74,
    0x59bd_873c_39d5_6bec,
    0x8a86_a8d2_ad3d_f7f5,
    0xe138_acd4_1cde_4029,
    0x8db3_3ffe_7e83_d6f3,
    0x0ef4_851e_3011_7c19,
    0x2644_3199_cb8d_f235,
];
