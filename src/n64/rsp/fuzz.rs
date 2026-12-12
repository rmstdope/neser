//! Random vector unit states and instructions (nr-99pa.12).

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

    /// A COP2 computational instruction: any opcode, element and registers.
    pub fn instruction(&mut self) -> u32 {
        let x = self.next() as u32;
        0x4A00_0000 | (x & 0x01FF_FFFF)
    }
}
