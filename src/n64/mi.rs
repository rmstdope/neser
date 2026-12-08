//! The MIPS interface (MI): the RCP's interrupt controller and the VR4300's one interrupt line.
//!
//! Specification: n64brew `MIPS Interface`. Registers at 0x04300000, mirrored every 0x10 bytes.
//! Six sources set bits in MI_INTERRUPT; MI_MASK enables them; any enabled one asserts the CPU's
//! interrupt line 0 (Cause.IP2).

/// The six interrupt sources, as their bit in MI_INTERRUPT and MI_MASK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Sp = 1 << 0,
    Si = 1 << 1,
    Ai = 1 << 2,
    Vi = 1 << 3,
    Pi = 1 << 4,
    Dp = 1 << 5,
}

/// What `MI_VERSION` reads: the value most consoles report (n64brew).
pub const VERSION: u32 = 0x0202_0102;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Mi {
    /// MI_MODE's read-side: bits 0-6 repeat count, 7 repeat, 8 ebus, 9 upper.
    mode: u32,
    interrupt: u32,
    mask: u32,
}

impl Mi {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the source's bit in MI_INTERRUPT.
    pub fn raise(&mut self, source: Source) {
        self.interrupt |= source as u32;
    }

    /// Clears the source's bit in MI_INTERRUPT.
    pub fn clear(&mut self, source: Source) {
        self.interrupt &= !(source as u32);
    }

    /// Whether the CPU's interrupt line is asserted: any pending source that is not masked off.
    pub fn line(&self) -> bool {
        self.interrupt & self.mask != 0
    }

    /// Repeat mode is on: the next write to RDRAM repeats its pattern `repeat_count() + 1` bytes
    /// long, and the mode switches itself off.
    pub fn repeat(&self) -> bool {
        self.mode & (1 << 7) != 0
    }

    pub fn repeat_count(&self) -> u32 {
        self.mode & 0x7F
    }

    /// Repeat mode ends after a single write.
    pub fn end_repeat(&mut self) {
        self.mode &= !(1 << 7);
    }

    pub fn interrupt(&self) -> u32 {
        self.interrupt
    }

    /// Reads the register at `addr` (any address in the window; it is mirrored every 0x10).
    pub fn read(&self, addr: u32) -> u32 {
        match (addr >> 2) & 3 {
            0 => self.mode & 0x3FF,
            1 => VERSION,
            2 => self.interrupt,
            _ => self.mask,
        }
    }

    pub fn write(&mut self, addr: u32, value: u32) {
        match (addr >> 2) & 3 {
            0 => self.write_mode(value),
            // MI_VERSION and MI_INTERRUPT are read only.
            1 | 2 => {}
            _ => self.write_mask(value),
        }
    }

    /// MI_MODE: the low seven bits are the repeat count; the pairs set and clear repeat, ebus and
    /// upper mode, and bit 11 clears the DP interrupt. Writing both of a pair changes nothing.
    fn write_mode(&mut self, value: u32) {
        self.mode = (self.mode & !0x7F) | (value & 0x7F);
        let pair = |set: u32, clear: u32, bit: u32, mode: &mut u32| match (
            value & set != 0,
            value & clear != 0,
        ) {
            (true, false) => *mode |= bit,
            (false, true) => *mode &= !bit,
            _ => {}
        };
        pair(1 << 8, 1 << 7, 1 << 7, &mut self.mode);
        pair(1 << 10, 1 << 9, 1 << 8, &mut self.mode);
        pair(1 << 13, 1 << 12, 1 << 9, &mut self.mode);
        if value & (1 << 11) != 0 {
            self.clear(Source::Dp);
        }
    }

    /// MI_MASK: a Set and a Clear bit per source; both together leave it as it was.
    fn write_mask(&mut self, value: u32) {
        for bit in 0..6 {
            let clear = value & (1 << (2 * bit)) != 0;
            let set = value & (1 << (2 * bit + 1)) != 0;
            match (set, clear) {
                (true, false) => self.mask |= 1 << bit,
                (false, true) => self.mask &= !(1 << bit),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODE: u32 = 0x0430_0000;
    const INTERRUPT: u32 = 0x0430_0008;
    const MASK: u32 = 0x0430_000C;

    #[test]
    fn version_reads_as_most_consoles_report() {
        assert_eq!(Mi::new().read(0x0430_0004), 0x0202_0102);
    }

    #[test]
    fn registers_mirror_every_sixteen_bytes() {
        let mut mi = Mi::new();
        mi.write(MASK + 0x10, 0b10); // set SP mask through a mirror
        assert_eq!(mi.read(MASK), 1);
        assert_eq!(mi.read(MASK + 0x1000), 1);
    }

    #[test]
    fn a_pending_interrupt_is_visible_but_does_not_assert_the_line_while_masked() {
        let mut mi = Mi::new();
        mi.raise(Source::Pi);
        assert_eq!(mi.read(INTERRUPT), 0x10);
        assert!(!mi.line());
    }

    #[test]
    fn mask_write_sets_and_clears_bits_in_pairs() {
        let mut mi = Mi::new();
        // Pair n: bit 2n clears, bit 2n+1 sets. SP, VI and DP on.
        mi.write(MASK, 0b10 | (0b10 << 6) | (0b10 << 10));
        assert_eq!(mi.read(MASK), 0b10_1001);
        mi.write(MASK, 0b01 << 6); // clear VI
        assert_eq!(mi.read(MASK), 0b10_0001);
    }

    #[test]
    fn setting_and_clearing_a_mask_bit_together_changes_nothing() {
        let mut mi = Mi::new();
        mi.write(MASK, 0b11 << 8); // PI set+clear while off
        assert_eq!(mi.read(MASK), 0);
        mi.write(MASK, 0b10 << 8);
        mi.write(MASK, 0b11 << 8); // while on
        assert_eq!(mi.read(MASK), 0b01_0000);
    }

    #[test]
    fn an_unmasked_source_asserts_the_line_and_clearing_it_releases_it() {
        let mut mi = Mi::new();
        mi.write(MASK, 0b10 << 6); // VI on
        mi.raise(Source::Vi);
        assert!(mi.line());
        mi.clear(Source::Vi);
        assert!(!mi.line());
    }

    #[test]
    fn interrupt_register_ignores_writes() {
        let mut mi = Mi::new();
        mi.raise(Source::Sp);
        mi.write(INTERRUPT, 0);
        assert_eq!(mi.read(INTERRUPT), 1);
    }

    #[test]
    fn mode_write_clear_dp_clears_the_dp_interrupt() {
        let mut mi = Mi::new();
        mi.raise(Source::Dp);
        mi.write(MODE, 1 << 11);
        assert_eq!(mi.read(INTERRUPT), 0);
    }

    #[test]
    fn mode_has_set_and_clear_pairs_and_a_repeat_count() {
        let mut mi = Mi::new();
        mi.write(MODE, (1 << 8) | 0x0F); // set repeat, count 15
        assert_eq!(mi.read(MODE), 0x8F);
        mi.write(MODE, (1 << 10) | (1 << 13)); // set ebus, set upper
        assert_eq!(mi.read(MODE) & 0x380, 0x380);
        mi.write(MODE, (1 << 7) | (1 << 9) | (1 << 12));
        assert_eq!(mi.read(MODE) & 0x380, 0);
    }
}
