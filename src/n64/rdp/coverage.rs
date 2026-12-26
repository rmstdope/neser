//! Anti-aliasing coverage: the 8-sample mask the RDP keeps for every triangle pixel, what is
//! written to memory with the pixel, and how the stored count combines with the new one.
//!
//! The specification text is thin (n64brew `Set Other Modes`: AA_EN, COLOR_ON_CVG, CVG_DEST), so
//! the mask follows angrylion-rdp-plus's `coverage.c` as behaviour, rewritten here: a scanline is
//! four sub-scanlines, each sampled at two points of a pixel (a pixel's 8 samples are bits 7..4 for
//! sub-scanlines 0 and 1 and bits 3..0 for 2 and 3). Edge x positions are quarter-pixel values in
//! eighths with a sticky low bit for any finer fraction.

/// An edge x (s15.16) as the coverage unit sees it: eighths of a pixel, the lowest bit only a
/// sticky "something finer than a quarter" flag.
pub fn edge_eighths(x: i64) -> i32 {
    let sticky = ((x >> 1) & 0x1FFF) != 0;
    (((x >> 13) as i32) & !1) | sticky as i32
}

/// The samples of the left pixel of a span a left edge at eighth `x` leaves covered, within
/// `fmask` (0xA for even sub-scanlines, 0x5 for odd).
fn left_samples(x: i32, fmask: u32) -> u32 {
    (0xF >> (((x as u32 & 7) + 1) >> 1)) & fmask
}

/// The same for the right pixel and a right edge.
fn right_samples(x: i32, fmask: u32) -> u32 {
    (0xF0 >> (((x as u32 & 7) + 1) >> 1)) & fmask
}

/// One sub-scanline's span in eighths, `None` when it is outside the triangle's y range or its
/// edges have crossed.
pub type SubSpan = Option<(i32, i32)>;

/// The per-pixel masks of one scanline from its four sub-scanline spans, for the columns
/// `lo..=hi`: written to the start of `buf`, which holds at least that many, and returned as the
/// first pixel and how many. `None` when no sub-scanline is valid or the span misses the columns.
pub fn masks_into(
    subs: [SubSpan; 4],
    (lo, hi): (i32, i32),
    buf: &mut [u8],
) -> Option<(i32, usize)> {
    let first = subs.iter().flatten().map(|s| s.0 >> 3).min()?.max(lo);
    let last = subs.iter().flatten().map(|s| s.1 >> 3).max()?.min(hi);
    if last < first {
        return None;
    }
    let len = (last - first + 1) as usize;
    let buf = &mut buf[..len];
    buf.fill(0xFF);
    let at = |px: i32| (px - first) as usize;
    for (i, sub) in subs.iter().enumerate() {
        let fmask = 0xAu32 >> (i & 1);
        let shift = (i as u32).wrapping_sub(2) & 4;
        let clear = !((fmask << shift) as u8);
        let Some((left, right)) = *sub else {
            buf.iter_mut().for_each(|b| *b &= clear);
            continue;
        };
        let (li, ri) = (left >> 3, right >> 3);
        for px in first..=li.min(last) {
            buf[at(px)] &= clear;
        }
        for px in ri.max(first)..=last {
            buf[at(px)] &= clear;
        }
        let mut set = |px: i32, samples: u32| {
            if (first..=last).contains(&px) {
                buf[at(px)] |= (samples << shift) as u8;
            }
        };
        if ri > li {
            set(li, left_samples(left, fmask));
            set(ri, right_samples(right, fmask));
        } else if ri == li {
            set(li, left_samples(left, fmask) & right_samples(right, fmask));
        }
    }
    Some((first, len))
}

/// How many of a pixel's 8 samples are covered.
pub fn count(mask: u8) -> u32 {
    mask.count_ones()
}

/// The one sample the hardware uses with anti-aliasing off: sub-scanline 0's left sample.
pub fn bit(mask: u8) -> bool {
    mask & 0x80 != 0
}

/// Where a pixel's first covered sample is, in quarters of a pixel (across, down): the first
/// sub-scanline with a sample, and the leftmost sample on it. (0, 0) for a full pixel, whose first
/// sample is its corner, and for an empty one.
#[inline(always)]
pub fn first_sample(mask: u8) -> (i32, i32) {
    // Each sub-scanline's two samples, the higher bit the left one.
    for (down, row) in [0xA0, 0x50, 0x0A, 0x05].into_iter().enumerate() {
        let samples = mask & row;
        if samples != 0 {
            return (((7 - samples.ilog2()) & 3) as i32, down as i32);
        }
    }
    (0, 0)
}

/// What is stored (0..=7) given CVG_DEST (0 clamp, 1 wrap, 2 zap, 3 save), whether the pixel was
/// blended, the new count and the stored count.
pub fn finalize(cvg_dest: u32, blend_en: bool, cvg: u32, mem: u32) -> u32 {
    match cvg_dest {
        0 => {
            let v = if blend_en {
                cvg + mem
            } else {
                cvg.wrapping_sub(1)
            };
            if v & 8 == 0 { v & 7 } else { 7 }
        }
        1 => (cvg + mem) & 7,
        2 => 7,
        _ => mem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole scanline's masks.
    fn masks(subs: [SubSpan; 4]) -> Option<(i32, Vec<u8>)> {
        let mut buf = [0u8; 4096];
        let (first, len) = masks_into(subs, (0, i32::MAX), &mut buf)?;
        Some((first, buf[..len].to_vec()))
    }

    /// Eighths from whole pixels and eighths.
    fn e(px: i32, eighths: i32) -> i32 {
        px * 8 + eighths
    }

    #[test]
    fn a_span_of_whole_pixels_has_full_inner_and_empty_outer_pixels() {
        // Left edge on 2.0, right edge on 5.0 in every sub-scanline: pixels 2, 3, 4 are covered
        // completely (the right edge at an exact boundary covers nothing of pixel 5).
        let (first, m) = masks([Some((e(2, 0), e(5, 0))); 4]).unwrap();
        assert_eq!(first, 2);
        assert_eq!(m, vec![0xFF, 0xFF, 0xFF, 0x00]);
    }

    #[test]
    fn a_half_covered_edge_pixel_has_half_its_samples() {
        // The left edge at 2.5 (eighth 4) leaves the right half of pixel 2: 4 of 8 samples.
        let (_, m) = masks([Some((e(2, 4), e(4, 0))); 4]).unwrap();
        assert_eq!(count(m[0]), 4);
        assert_eq!(count(m[1]), 8);
        assert!(!bit(m[0]), "sub-scanline 0's left sample is outside");
    }

    #[test]
    fn the_right_edge_inside_a_pixel_covers_its_left_samples() {
        // The right edge at 3.5 covers the left half of pixel 3.
        let (_, m) = masks([Some((e(2, 0), e(3, 4))); 4]).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(count(m[1]), 4);
        assert!(bit(m[1]));
    }

    #[test]
    fn an_invalid_sub_scanline_loses_its_samples() {
        // Sub-scanline 3 absent: the low nibble's odd samples (fmask 0x5) go.
        let sub = Some((e(2, 0), e(4, 0)));
        let (_, m) = masks([sub, sub, sub, None]).unwrap();
        assert_eq!(m, vec![0xFA, 0xFA, 0x00]);
        assert_eq!(count(m[0]), 6);
    }

    #[test]
    fn masks_clipped_to_a_column_range_are_those_of_the_whole_scanline() {
        // Edges leaning both ways, an absent sub-scanline and crossed edges, against every range.
        let subs = [
            Some((e(2, 3), e(9, 5))),
            Some((e(4, 1), e(7, 2))),
            None,
            Some((e(6, 6), e(6, 7))),
        ];
        let (first, all) = masks(subs).unwrap();
        for lo in 0..12 {
            for hi in 0..12 {
                let mut buf = [0u8; 32];
                let got =
                    masks_into(subs, (lo, hi), &mut buf).map(|(at, len)| (at, buf[..len].to_vec()));
                let want: Vec<u8> = (first..)
                    .zip(&all)
                    .filter(|&(px, _)| px >= lo && px <= hi)
                    .map(|(_, &m)| m)
                    .collect();
                let want = (!want.is_empty()).then(|| (first.max(lo), want));
                assert_eq!(got, want, "columns {lo}..={hi}");
            }
        }
    }

    #[test]
    fn nothing_valid_has_no_span() {
        assert!(masks([None; 4]).is_none());
    }

    #[test]
    fn a_pixel_inside_one_cell_keeps_only_samples_between_the_edges() {
        // Left at 2.25, right at 2.75: only the middle samples of pixel 2 remain.
        let (_, m) = masks([Some((e(2, 2), e(2, 6))); 4]).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(count(m[0]), 4);
    }

    #[test]
    fn each_sample_has_its_place_in_the_pixel() {
        // Sub-scanlines 0 and 2 sample at the left side and the middle of a pixel, 1 and 3 a
        // quarter further right.
        let places = [
            (0, 0),
            (1, 1),
            (2, 0),
            (3, 1),
            (0, 2),
            (1, 3),
            (2, 2),
            (3, 3),
        ];
        for (n, place) in places.into_iter().enumerate() {
            assert_eq!(first_sample(0x80 >> n), place, "bit {}", 7 - n);
        }
        // The highest sub-scanline wins over a sample further left on a lower one.
        assert_eq!(first_sample(0x20 | 0x08), (2, 0));
        assert_eq!(first_sample(0xFF), (0, 0));
        assert_eq!(first_sample(0), (0, 0));
    }

    #[test]
    fn eighths_keep_quarter_resolution_with_a_sticky_bit() {
        assert_eq!(edge_eighths(0x2_0000), 16); // 2.0
        assert_eq!(edge_eighths(0x2_8000), 20); // 2.5
        assert_eq!(edge_eighths(0x2_2000), 17); // 2.125: finer than a quarter -> sticky
    }

    #[test]
    fn stored_coverage_follows_cvg_dest() {
        // Clamp without blending stores count - 1; with blending the sum, saturating at 7.
        assert_eq!(finalize(0, false, 8, 3), 7);
        assert_eq!(finalize(0, false, 4, 3), 3);
        assert_eq!(finalize(0, true, 4, 3), 7);
        assert_eq!(finalize(0, true, 2, 3), 5);
        assert_eq!(finalize(1, true, 6, 3), 1); // wrap
        assert_eq!(finalize(2, true, 1, 0), 7); // zap
        assert_eq!(finalize(3, true, 1, 5), 5); // save
    }
}
