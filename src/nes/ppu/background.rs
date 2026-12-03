/// Manages background rendering including shift registers, tile fetching, and pixel composition
pub struct Background {
    /// Background pattern shift register - low bit plane (16 bits)
    bg_pattern_shift_lo: u16,
    /// Background pattern shift register - high bit plane (16 bits)
    bg_pattern_shift_hi: u16,
    /// Background attribute shift register - low bit (16 bits)
    bg_attribute_shift_lo: u16,
    /// Background attribute shift register - high bit (16 bits)
    bg_attribute_shift_hi: u16,
    /// Nametable byte latch (tile index)
    nametable_latch: u8,
    /// Attribute table byte latch (palette selection)
    attribute_latch: u8,
    /// The 2-bit palette chosen from `attribute_latch` with the v that fetched it.
    attribute_palette: u8,
    /// Pattern table low byte latch
    pattern_lo_latch: u8,
    /// Pattern table high byte latch
    pattern_hi_latch: u8,
    /// Latched tile address computed at nametable-byte fetch time.
    /// This captures the pattern table base + tile index + fine Y so that
    /// mid-tile $2000 writes do not affect the current tile's pattern fetch.
    tile_addr: u16,
    /// The v a nametable or attribute fetch put on the bus in its first dot, read back in its
    /// second dot; `None` on every other dot.
    fetch_address: Option<u16>,
}

impl Default for Background {
    fn default() -> Self {
        Self::new()
    }
}

impl Background {
    /// Create a new Background instance
    pub fn new() -> Self {
        Self {
            bg_pattern_shift_lo: 0,
            bg_pattern_shift_hi: 0,
            bg_attribute_shift_lo: 0,
            bg_attribute_shift_hi: 0,
            nametable_latch: 0,
            attribute_latch: 0,
            attribute_palette: 0,
            pattern_lo_latch: 0,
            pattern_hi_latch: 0,
            tile_addr: 0,
            fetch_address: None,
        }
    }

    /// Reset background state
    pub fn reset(&mut self) {
        self.bg_pattern_shift_lo = 0;
        self.bg_pattern_shift_hi = 0;
        self.bg_attribute_shift_lo = 0;
        self.bg_attribute_shift_hi = 0;
        self.nametable_latch = 0;
        self.attribute_latch = 0;
        self.attribute_palette = 0;
        self.pattern_lo_latch = 0;
        self.pattern_hi_latch = 0;
        self.tile_addr = 0;
        self.fetch_address = None;
    }

    /// Record the address a fetch puts on the bus in its first dot, or clear it on other dots.
    pub fn latch_fetch_address(&mut self, v: Option<u16>) {
        self.fetch_address = v;
    }

    /// The address latched in the fetch's first dot, or `v` if the first dot did no fetch
    /// (rendering was switched on between the two dots).
    pub fn take_fetch_address(&mut self, v: u16) -> u16 {
        self.fetch_address.take().unwrap_or(v)
    }

    /// The address `take_fetch_address` will hand the fetch, without taking it: what the
    /// fetch puts on the bus (nr-42pa).
    pub fn fetch_address(&self, v: u16) -> u16 {
        self.fetch_address.unwrap_or(v)
    }

    // Debug: Get shift register state
    // pub fn debug_shift_registers(&self) -> (u16, u16) {
    //     (self.bg_pattern_shift_lo, self.bg_pattern_shift_hi)
    // }

    /// Fetch nametable byte from memory and latch the full tile address.
    ///
    /// The tile address is computed here (combining the nametable byte with
    /// the current pattern-table base and fine-Y from `v`) so that a
    /// mid-tile write to $2000 does not change the pattern table for the
    /// tile currently being fetched — matching real hardware and Mesen.
    pub fn fetch_nametable<F>(&mut self, v: u16, pattern_table_base: u16, read_nametable: F)
    where
        F: Fn(u16) -> u8,
    {
        let addr = 0x2000 | (v & 0x0FFF);
        self.nametable_latch = read_nametable(addr);

        // Latch tile address: pattern_table | (tile_index << 4) | fine_y
        let tile_index = self.nametable_latch as u16;
        let fine_y = (v >> 12) & 0x07;
        self.tile_addr = pattern_table_base | (tile_index << 4) | fine_y;
    }

    /// Fetch attribute byte from memory and choose its 2-bit palette.
    ///
    /// The quadrant comes from coarse X bit 1 and coarse Y bit 1 of the same v that addressed
    /// the byte, not the v at the later shift-register reload: a $2006 write can land between
    /// the two (nr-9pn; Mesen2 NesPpu.cpp LoadTileInfo shifts at the fetch).
    pub fn fetch_attribute<F>(&mut self, v: u16, read_nametable: F)
    where
        F: Fn(u16) -> u8,
    {
        let addr = 0x23C0 | (v & 0x0C00) | ((v >> 4) & 0x38) | ((v >> 2) & 0x07);
        self.attribute_latch = read_nametable(addr);
        self.select_attribute_palette(v);
    }

    /// Choose the 2-bit palette of `attribute_latch` from coarse X bit 1 and coarse Y bit 1.
    fn select_attribute_palette(&mut self, v: u16) {
        let shift = ((v >> 4) & 0x04) | (v & 0x02);
        self.attribute_palette = (self.attribute_latch >> shift) & 0x03;
    }

    /// Fetch pattern table low byte from CHR ROM using the latched tile address.
    pub fn fetch_pattern_lo<F>(&mut self, read_chr: F)
    where
        F: Fn(u16) -> u8,
    {
        self.pattern_lo_latch = read_chr(self.tile_addr);
    }

    /// The low-plane pattern address latched by the latest nametable fetch.
    pub fn tile_addr(&self) -> u16 {
        self.tile_addr
    }

    /// Fetch pattern table high byte from CHR ROM using the latched tile address.
    pub fn fetch_pattern_hi<F>(&mut self, read_chr: F)
    where
        F: Fn(u16) -> u8,
    {
        self.pattern_hi_latch = read_chr(self.tile_addr | 0x08);
    }

    /// Load shift registers from latches
    pub fn load_shift_registers(&mut self) {
        // Load pattern data into LOW 8 bits, then shift left to move to HIGH 8 bits
        // The NES hardware loads new data and existing data shifts left
        self.bg_pattern_shift_lo =
            (self.bg_pattern_shift_lo & 0xFF00) | (self.pattern_lo_latch as u16);
        self.bg_pattern_shift_hi =
            (self.bg_pattern_shift_hi & 0xFF00) | (self.pattern_hi_latch as u16);

        let palette = self.attribute_palette;

        // Load attribute data into LOW 8 bits (same as pattern data)
        let palette_lo_bits = if (palette & 0x01) != 0 { 0xFF } else { 0x00 };
        let palette_hi_bits = if (palette & 0x02) != 0 { 0xFF } else { 0x00 };

        self.bg_attribute_shift_lo =
            (self.bg_attribute_shift_lo & 0xFF00) | (palette_lo_bits as u16);
        self.bg_attribute_shift_hi =
            (self.bg_attribute_shift_hi & 0xFF00) | (palette_hi_bits as u16);
    }

    /// Shift all background rendering shift registers left by 1.
    ///
    /// The pattern shifters shift in a constant, logically 0 for the low bitplane and 1 for the
    /// high one; the attribute shifters are fed by 1-bit latches holding the last loaded tile's
    /// palette, which is what bit 0 of each holds after a reload (NESdev "PPU rendering"). Only
    /// more than 8 shifts between reloads show either (nr-e4hz).
    pub fn shift_registers(&mut self) {
        self.bg_pattern_shift_lo <<= 1;
        self.bg_pattern_shift_hi = (self.bg_pattern_shift_hi << 1) | 1;
        self.bg_attribute_shift_lo =
            (self.bg_attribute_shift_lo << 1) | (self.bg_attribute_shift_lo & 1);
        self.bg_attribute_shift_hi =
            (self.bg_attribute_shift_hi << 1) | (self.bg_attribute_shift_hi & 1);
    }

    /// Get the current background pixel value
    /// Returns a palette index (0-15) where 0 means transparent
    pub fn get_pixel(&self, fine_x: u8) -> u8 {
        // Read from HIGH 8 bits (bits 15-8), adjusted by fine_x
        // After loading into LOW byte and shifting left, data ends up in HIGH byte for reading

        let bit_position = 15 - fine_x;

        // Extract pattern bits from HIGH 8 bits of shift registers
        let pattern_lo_bit = ((self.bg_pattern_shift_lo >> bit_position) & 0x01) as u8;
        let pattern_hi_bit = ((self.bg_pattern_shift_hi >> bit_position) & 0x01) as u8;
        let pattern = (pattern_hi_bit << 1) | pattern_lo_bit;

        // If pattern is 0, pixel is transparent
        if pattern == 0 {
            return 0;
        }

        // Extract attribute bits
        let attr_lo_bit = ((self.bg_attribute_shift_lo >> bit_position) & 0x01) as u8;
        let attr_hi_bit = ((self.bg_attribute_shift_hi >> bit_position) & 0x01) as u8;
        let palette = (attr_hi_bit << 1) | attr_lo_bit;

        // Combine: palette * 4 + pattern
        palette * 4 + pattern
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundState {
    pub bg_pattern_shift_lo: u16,
    pub bg_pattern_shift_hi: u16,
    pub bg_attribute_shift_lo: u16,
    pub bg_attribute_shift_hi: u16,
    pub nametable_latch: u8,
    pub attribute_latch: u8,
    pub pattern_lo_latch: u8,
    pub pattern_hi_latch: u8,
}

impl Background {
    pub fn capture_state(&self) -> BackgroundState {
        BackgroundState {
            bg_pattern_shift_lo: self.bg_pattern_shift_lo,
            bg_pattern_shift_hi: self.bg_pattern_shift_hi,
            bg_attribute_shift_lo: self.bg_attribute_shift_lo,
            bg_attribute_shift_hi: self.bg_attribute_shift_hi,
            nametable_latch: self.nametable_latch,
            attribute_latch: self.attribute_latch,
            pattern_lo_latch: self.pattern_lo_latch,
            pattern_hi_latch: self.pattern_hi_latch,
        }
    }

    /// Restore the latches; `v` is the restored VRAM address, from which the palette of the
    /// latched attribute byte is chosen again (between a fetch and its reload v is unchanged).
    pub fn restore_state(&mut self, state: &BackgroundState, v: u16) {
        self.bg_pattern_shift_lo = state.bg_pattern_shift_lo;
        self.bg_pattern_shift_hi = state.bg_pattern_shift_hi;
        self.bg_attribute_shift_lo = state.bg_attribute_shift_lo;
        self.bg_attribute_shift_hi = state.bg_attribute_shift_hi;
        self.nametable_latch = state.nametable_latch;
        self.attribute_latch = state.attribute_latch;
        self.pattern_lo_latch = state.pattern_lo_latch;
        self.pattern_hi_latch = state.pattern_hi_latch;
        // Snapshots are taken in vblank, where no fetch is between its two dots.
        self.fetch_address = None;
        self.select_attribute_palette(v);
    }
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundDebugState {
    pub bg_pattern_shift_lo: u16,
    pub bg_pattern_shift_hi: u16,
    pub bg_attribute_shift_lo: u16,
    pub bg_attribute_shift_hi: u16,
    pub nametable_latch: u8,
    pub attribute_latch: u8,
    pub pattern_lo_latch: u8,
    pub pattern_hi_latch: u8,
}

#[cfg(test)]
impl Background {
    pub fn debug_state(&self) -> BackgroundDebugState {
        BackgroundDebugState {
            bg_pattern_shift_lo: self.bg_pattern_shift_lo,
            bg_pattern_shift_hi: self.bg_pattern_shift_hi,
            bg_attribute_shift_lo: self.bg_attribute_shift_lo,
            bg_attribute_shift_hi: self.bg_attribute_shift_hi,
            nametable_latch: self.nametable_latch,
            attribute_latch: self.attribute_latch,
            pattern_lo_latch: self.pattern_lo_latch,
            pattern_hi_latch: self.pattern_hi_latch,
        }
    }

    pub fn set_debug_state(&mut self, state: BackgroundDebugState) {
        self.bg_pattern_shift_lo = state.bg_pattern_shift_lo;
        self.bg_pattern_shift_hi = state.bg_pattern_shift_hi;
        self.bg_attribute_shift_lo = state.bg_attribute_shift_lo;
        self.bg_attribute_shift_hi = state.bg_attribute_shift_hi;
        self.nametable_latch = state.nametable_latch;
        self.attribute_latch = state.attribute_latch;
        self.pattern_lo_latch = state.pattern_lo_latch;
        self.pattern_hi_latch = state.pattern_hi_latch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_background_new() {
        let bg = Background::new();
        assert_eq!(bg.get_pixel(0), 0);
    }

    #[test]
    fn test_background_reset() {
        let mut bg = Background::new();
        bg.nametable_latch = 42;
        bg.reset();
        assert_eq!(bg.nametable_latch, 0);
    }

    #[test]
    fn test_fetch_nametable() {
        let mut bg = Background::new();
        // v=0x2000: fine_y = (0x2000 >> 12) & 7 = 2
        bg.fetch_nametable(0x2000, 0x0000, |_| 0x42);
        assert_eq!(bg.nametable_latch, 0x42);
        // tile_addr = pattern_table(0) | (0x42 << 4) | fine_y(2) = 0x0422
        assert_eq!(bg.tile_addr, 0x0422);
    }

    #[test]
    fn test_shift_registers() {
        let mut bg = Background::new();
        bg.bg_pattern_shift_lo = 0x8000;
        bg.shift_registers();
        assert_eq!(bg.bg_pattern_shift_lo, 0);
    }

    // NESdev "PPU rendering": the pattern shifters shift in a constant, logically 1 for the high
    // bitplane and 0 for the low one, and the attribute shifters are fed by 1-bit latches holding
    // the last loaded tile's palette. More than 8 shifts without a reload (rendering toggled
    // mid-frame) render pattern 2 in that palette (nr-e4hz).
    #[test]
    fn test_shifting_past_the_loaded_data_renders_pattern_2_in_the_latched_palette() {
        let mut bg = Background::new();
        bg.fetch_attribute(0, |_| 0x01); // palette 1
        bg.load_shift_registers(); // pattern latches 0: a blank tile
        for _ in 0..16 {
            bg.shift_registers();
        }
        assert_eq!(bg.get_pixel(0), 4 + 2);
        assert_eq!(bg.get_pixel(7), 4 + 2);
    }

    #[test]
    fn test_load_shift_registers() {
        let mut bg = Background::new();
        bg.pattern_lo_latch = 0xFF;
        bg.pattern_hi_latch = 0xFF;
        bg.fetch_attribute(0, |_| 0x03);
        bg.load_shift_registers();
        assert_eq!(bg.bg_pattern_shift_lo & 0xFF, 0xFF);
        assert_eq!(bg.bg_pattern_shift_hi & 0xFF, 0xFF);
        assert_eq!(bg.bg_attribute_shift_lo & 0xFF, 0xFF);
        assert_eq!(bg.bg_attribute_shift_hi & 0xFF, 0xFF);
    }

    #[test]
    fn test_fetch_attribute_chooses_the_quadrant_of_its_own_v() {
        // Coarse X 2 (bit 1 set), coarse Y 2 (bit 1 set): bottom-right, bits 7-6.
        let v = (2 << 5) | 2;
        let mut bg = Background::new();
        bg.fetch_attribute(v, |_| 0b0100_0000);
        bg.load_shift_registers();
        assert_eq!(bg.bg_attribute_shift_lo & 0xFF, 0xFF);
        assert_eq!(bg.bg_attribute_shift_hi & 0xFF, 0x00);

        // Coarse Y 2 only (bit 1 set): bottom-left, bits 5-4.
        bg.fetch_attribute(2 << 5, |_| 0b0010_0000);
        bg.load_shift_registers();
        assert_eq!(bg.bg_attribute_shift_lo & 0xFF, 0x00);
        assert_eq!(bg.bg_attribute_shift_hi & 0xFF, 0xFF);
    }

    #[test]
    fn test_get_pixel_transparent() {
        let bg = Background::new();
        assert_eq!(bg.get_pixel(0), 0);
    }

    #[test]
    fn test_get_pixel_with_pattern() {
        let mut bg = Background::new();
        bg.bg_pattern_shift_lo = 0x8000;
        bg.bg_pattern_shift_hi = 0x8000;
        let pixel = bg.get_pixel(0);
        assert_eq!(pixel, 3); // Pattern 3, palette 0
    }
}
