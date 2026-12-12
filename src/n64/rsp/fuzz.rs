//! Random vector unit states and instructions (nr-99pa.12), and the fuzzer that holds the SIMD
//! route to the scalar reference. It runs natively and, from the web build's tests, in the
//! browser.

use fearless_simd::Level;

use super::simd;
use super::vector::Vu;

/// A small generator of its own (SplitMix64), so pinned numbers do not move with a crate.
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Random(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A lane value, one in two at or beside the edges where clamps and carries turn.
    pub fn lane(&mut self) -> u16 {
        const EDGES: [u16; 8] = [0, 1, 2, 0x7FFE, 0x7FFF, 0x8000, 0x8001, 0xFFFF];
        let x = self.next();
        if x & 1 == 0 {
            EDGES[(x >> 1) as usize & 7]
        } else {
            (x >> 16) as u16
        }
    }

    /// A lane for the fuzzer: also the values whose products sit at VMULF's rounding edge
    /// (-0x4000). Apart from [`Random::lane`], whose draws the pinned numbers depend on.
    fn fuzz_lane(&mut self) -> u16 {
        const EDGES: [u16; 4] = [0x3FFF, 0x4000, 0xC000, 0xC001];
        let x = self.next();
        if x & 3 == 0 {
            EDGES[(x >> 2) as usize & 3]
        } else {
            self.lane()
        }
    }

    /// A COP2 computational instruction: any opcode, element and registers.
    pub fn instruction(&mut self) -> u32 {
        let x = self.next() as u32;
        0x4A00_0000 | (x & 0x01FF_FFFF)
    }
}

/// The instructions with a SIMD form: VMULF, VMUDL, VMUDN, VMADM, VMADN, VMADH, VADD, VSUB.
const SIMD_OPS: [u32; 8] = [0x00, 0x04, 0x06, 0x0D, 0x0E, 0x0F, 0x10, 0x11];

/// A vector unit with every register, accumulator and flag drawn at random.
fn random_unit(random: &mut Random) -> Vu {
    let mut vu = Vu::new();
    for r in 0..32 {
        for i in 0..8 {
            vu.set_lane(r, i, random.fuzz_lane());
        }
    }
    for i in 0..8 {
        vu.acc.hi[i] = random.fuzz_lane();
        vu.acc.md[i] = random.fuzz_lane();
        vu.acc.lo[i] = random.fuzz_lane();
    }
    for c in 0..3 {
        vu.set_control(c, random.next() as u16);
    }
    vu
}

/// The level the game runs on, and every lesser one the host has, so no x86-64 player runs a
/// backend the reference was never compared with.
fn levels() -> Vec<Level> {
    #[allow(unused_mut)]
    let mut levels = vec![Level::new()];
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        use fearless_simd::Simd;
        let best = Level::new();
        levels.extend(best.as_sse2().map(|t| t.level()));
        levels.extend(best.as_sse4_2().map(|t| t.level()));
        levels.extend(best.as_avx2().map(|t| t.level()));
    }
    levels
}

/// Runs `cases` random states through the SIMD route and [`Vu::execute_scalar`], a few
/// instructions each, on every level the host has, and requires the whole unit to end the same.
/// Mostly the instructions with a SIMD form, often on registers that are each other.
pub(crate) fn check_against_scalar(cases: u64) {
    for level in levels() {
        check_level(level, cases);
    }
}

fn check_level(level: Level, cases: u64) {
    let mut random = Random::new(0x5151_D000);
    for case in 0..cases {
        let mut route = random_unit(&mut random);
        let mut scalar = route.clone();
        for _ in 0..4 {
            let mut word = random.instruction();
            let x = random.next();
            if !x.is_multiple_of(8) {
                word = word & !0x3F | SIMD_OPS[(x >> 8) as usize % SIMD_OPS.len()];
            }
            if x >> 32 & 3 == 0 {
                word &= !(0x1C << 16 | 0x1C << 11 | 0x1C << 6);
            }
            if !simd::execute_at(level, &mut route, word) {
                route.execute_scalar(word);
            }
            scalar.execute_scalar(word);
            assert_eq!(
                route, scalar,
                "{level:?}, case {case}, instruction {word:#010x}"
            );
        }
    }
}

#[test]
fn the_simd_route_ends_as_the_scalar_reference_does() {
    check_against_scalar(200_000);
}
