//! How a frame-buffer pixel is read, for the RDP and the VI alike (n64brew `Video Interface`,
//! `RDRAM`). Where the pixel is in RDRAM, and what an address past its end reads, is each caller's.

/// The colour and coverage (0..=7) of a 16-bit pixel, 5/5/5/1, given the hidden ninth bits of its
/// halfword.
#[inline(always)]
pub(super) fn rgba16(raw: u16, hidden: Option<u8>) -> ([u8; 3], u8) {
    // The 5-bit channels sit in the top bits with the low three clear, not bit-replicated: the
    // RDP's dither then cannot carry an unchanged colour up a step (nr-qwhh.17).
    let colour = [
        (raw >> 8) as u8 & 0xF8,
        (raw >> 3) as u8 & 0xF8,
        (raw << 2) as u8 & 0xF8,
    ];
    // The pixel's lowest bit over the two hidden bits, which read 3 where none is held.
    let coverage = ((raw as u8 & 1) << 2) | hidden.map_or(3, |h| h & 3);
    (colour, coverage)
}

/// The colour and coverage (0..=7) of a 32-bit pixel: the coverage is the top three bits of alpha.
#[inline(always)]
pub(super) fn rgba32(raw: u32) -> ([u8; 3], u8) {
    let [r, g, b, a] = raw.to_be_bytes();
    ([r, g, b], a >> 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_16_bit_pixels_channels_leave_their_low_three_bits_clear() {
        assert_eq!(rgba16(0xF800, None).0, [0xF8, 0, 0]);
        assert_eq!(rgba16(0x07C0, None).0, [0, 0xF8, 0]);
        assert_eq!(rgba16(0x003E, None).0, [0, 0, 0xF8]);
        assert_eq!(rgba16(0x0842, None).0, [8, 8, 8]);
    }

    #[test]
    fn a_16_bit_pixels_coverage_is_its_lowest_bit_over_the_two_hidden_bits() {
        assert_eq!(rgba16(1, Some(2)).1, 6);
        assert_eq!(rgba16(0, Some(1)).1, 1);
        assert_eq!(rgba16(0, Some(0xFD)).1, 1, "only the two low bits");
        assert_eq!(rgba16(0, None).1, 3, "none held");
        assert_eq!(rgba16(1, None).1, 7);
    }

    #[test]
    fn a_32_bit_pixels_coverage_is_the_top_three_bits_of_alpha() {
        assert_eq!(rgba32(0x1234_56BF), ([0x12, 0x34, 0x56], 5));
        assert_eq!(rgba32(0x0000_00FF).1, 7);
        assert_eq!(rgba32(0x0000_001F).1, 0);
    }
}
