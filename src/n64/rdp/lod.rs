//! Texture level of detail: which mip tiles a pixel samples and the LOD fraction the combiner reads
//! (n64brew `Reality Display Processor`, Set Other Modes: Texture LOD, Sharpen, Detail; the
//! formulas follow ares/parallel-rdp's `compute_lod_2cycle` and angrylion's
//! `lodfrac_lodtile_signals`, since no vendored test ROM exercises them).

/// The modes and registers LOD reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Modes {
    pub tex_lod: bool,
    pub sharpen: bool,
    pub detail: bool,
    /// Triangle header: the number of mip levels below the base tile.
    pub max_level: u32,
    /// Set Prim Color: the LOD floor, 0..31.
    pub min_level: i32,
}

/// What LOD decided for one pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lod {
    /// The tile TEX0 and TEX1 sample.
    pub tile0: usize,
    pub tile1: usize,
    /// The 9-bit LOD fraction (negative, as 0x100 + x, with sharpen).
    pub frac: i32,
}

/// `dx` and `dy` are the changes of (s, t), in s10.5 texels, to the next pixel along x and to the
/// same pixel on the next scanline.
pub fn compute(base: usize, m: &Modes, dx: [i32; 2], dy: [i32; 2]) -> Lod {
    // The hardware's "abs" is one short for a negative difference.
    let mag = |v: i32| v ^ (v >> 31);
    let d = dx.into_iter().chain(dy).map(mag).max().unwrap_or(0);
    let (mut magnify, mut offset) = (false, 0usize);
    let distant;
    let frac;
    if d >= 0x4000 {
        distant = true;
        frac = 0xFF;
    } else if d < 32 {
        magnify = true;
        distant = m.max_level == 0;
        frac = if !m.sharpen && !m.detail {
            if distant { 0xFF } else { 0 }
        } else {
            (m.min_level.max(d) << 3) + if m.sharpen { -0x100 } else { 0 }
        };
    } else {
        // The level index is 8 bits of the step, as angrylion's log2 table is.
        let level = ((d >> 5) & 0xFF).checked_ilog2().unwrap_or(0);
        distant = level >= m.max_level;
        if distant && !m.sharpen && !m.detail {
            frac = 0xFF;
        } else {
            frac = ((d << 3) >> level) & 0xFF;
            offset = level as usize;
        }
    }
    if !m.tex_lod {
        return Lod {
            tile0: base,
            tile1: (base + 1) & 7,
            frac: frac & 0x1FF,
        };
    }
    if distant {
        offset = m.max_level as usize;
    }
    let (tile0, tile1) = if !m.detail {
        let t0 = (base + offset) & 7;
        if distant || (!m.sharpen && magnify) {
            (t0, t0)
        } else {
            (t0, (t0 + 1) & 7)
        }
    } else {
        let t1 = base + offset + if distant || magnify { 1 } else { 2 };
        ((base + offset + usize::from(!magnify)) & 7, t1 & 7)
    };
    Lod {
        tile0,
        tile1,
        frac: frac & 0x1FF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Modes {
        Modes {
            tex_lod: true,
            max_level: 5,
            ..Modes::default()
        }
    }

    #[test]
    fn a_minified_pixel_picks_the_mip_level_of_its_step_and_the_fraction_within_it() {
        // 4 texels per pixel (128 in s10.5) is level 2, fraction 0: tiles 2 and 3 above the base.
        let l = compute(0, &on(), [128, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (2, 3, 0));
        // 6 texels per pixel is halfway between level 2 and 3.
        let l = compute(0, &on(), [192, 0], [0, 64]);
        assert_eq!((l.tile0, l.tile1, l.frac), (2, 3, 0x80));
        // The larger of the x and y steps decides.
        let l = compute(1, &on(), [32, 0], [0, 64]);
        assert_eq!((l.tile0, l.tile1), (2, 3));
    }

    #[test]
    fn a_magnified_pixel_stays_on_the_base_tile_with_fraction_zero_unless_max_level_is_zero() {
        let l = compute(2, &on(), [16, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (2, 2, 0));
        let m = Modes {
            max_level: 0,
            ..on()
        };
        let l = compute(2, &m, [16, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (2, 2, 0xFF));
    }

    #[test]
    fn beyond_the_last_level_the_pixel_is_distant_and_samples_the_max_level_tile() {
        let m = Modes {
            max_level: 2,
            ..on()
        };
        let l = compute(0, &m, [32 * 16, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (2, 2, 0xFF));
        // A step of 0x4000 or more (an overflow) is distant too.
        let l = compute(0, &on(), [0x4000, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (5, 5, 0xFF));
    }

    #[test]
    fn a_negative_step_reads_one_less_than_its_magnitude() {
        // -64 is 63 after the hardware's "abs": level 0, where +64 is level 1.
        let l = compute(0, &on(), [-64, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (0, 1, 0xF8));
        let l = compute(0, &on(), [64, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1), (1, 2));
    }

    #[test]
    fn without_tex_lod_the_tiles_are_the_primitives_and_the_next() {
        let m = Modes::default();
        let l = compute(7, &m, [256, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1), (7, 0));
    }

    #[test]
    fn detail_shifts_both_tiles_one_up_unless_magnified_and_sharpen_keeps_the_pair_when_magnified()
    {
        let d = Modes {
            detail: true,
            ..on()
        };
        let l = compute(0, &d, [128, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1), (3, 4));
        let l = compute(0, &d, [16, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1, l.frac), (0, 1, 16 << 3));
        let s = Modes {
            sharpen: true,
            ..on()
        };
        let l = compute(0, &s, [16, 0], [0, 0]);
        assert_eq!((l.tile0, l.tile1), (0, 1));
        // Sharpen makes the fraction negative (9 bit): 0x100 + lod * 8 - 0x100 mod 0x200.
        assert_eq!(l.frac, ((16 << 3) - 0x100) & 0x1FF);
    }

    #[test]
    fn min_level_floors_the_magnified_fraction_under_detail() {
        let d = Modes {
            detail: true,
            min_level: 20,
            ..on()
        };
        let l = compute(0, &d, [4, 0], [0, 0]);
        assert_eq!(l.frac, 20 << 3);
    }
}
