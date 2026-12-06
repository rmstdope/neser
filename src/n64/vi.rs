//! The video interface (VI): scans the frame buffer out as a picture, counts the video lines
//! and raises the vertical interrupt.
//!
//! Specification: n64brew `Video Interface`. Registers at 0x04400000, mirrored every 0x40 bytes.
//! The VI is clocked at 48.681812 MHz (NTSC) or 49.656530 MHz (PAL) against the CPU's 93.75 MHz;
//! a video line is `H_TOTAL + 1` VI clocks. `V_CURRENT` counts half-lines and steps by two per line.
//!
//! Not modelled: the anti-alias/resample filter (every `AA_MODE` point-samples), dedither, divot,
//! gamma and gamma dither, the line-buffer test registers, the leap pattern, the hardware errata,
//! and latching of `V_VIDEO` per frame (the picture reads the live register).

const CPU_HZ: u64 = 93_750_000;
const NTSC_VI_HZ: u64 = 48_681_812;
const PAL_VI_HZ: u64 = 49_656_530;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Ntsc,
    Pal,
}

/// A picture: `rgba` is `width * height` pixels, four bytes each, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

const CTRL: usize = 0;
const ORIGIN: usize = 1;
const WIDTH: usize = 2;
const V_INTR: usize = 3;
const V_CURRENT: usize = 4;
const V_TOTAL: usize = 6;
const H_TOTAL: usize = 7;
const H_VIDEO: usize = 9;
const V_VIDEO: usize = 10;
const X_SCALE: usize = 12;
const Y_SCALE: usize = 13;

/// What each register keeps of a written word (n64brew `Video Interface`).
const MASKS: [u32; 14] = [
    0x0001_FBFF, // CTRL
    0x00FF_FFFF, // ORIGIN
    0x0000_0FFF, // WIDTH
    0x0000_03FF, // V_INTR
    0x0000_03FF, // V_CURRENT (writes only clear the interrupt)
    0x3FFF_FFFF, // BURST
    0x0000_03FF, // V_TOTAL
    0x001F_0FFF, // H_TOTAL
    0x0FFF_0FFF, // H_TOTAL_LEAP
    0x03FF_03FF, // H_VIDEO
    0x03FF_03FF, // V_VIDEO
    0x03FF_03FF, // V_BURST
    0x0FFF_0FFF, // X_SCALE
    0x0FFF_0FFF, // Y_SCALE
];

#[derive(Debug, Clone)]
pub struct Vi {
    regs: [u32; 14],
    vi_hz: u64,
    /// Time into the current line, in CPU cycles times the VI clock rate.
    acc: u64,
    /// V_CURRENT's value: the half-line, its bit 0 the field.
    current: u32,
    frames: u64,
}

impl Vi {
    pub fn new(region: Region) -> Self {
        let mut regs = [0; 14];
        regs[V_INTR] = 0x3FF;
        regs[5] = 1;
        regs[H_TOTAL] = 0x7FF;
        Self {
            regs,
            vi_hz: match region {
                Region::Ntsc => NTSC_VI_HZ,
                Region::Pal => PAL_VI_HZ,
            },
            acc: 0,
            current: 0,
            frames: 0,
        }
    }

    fn pixel_type(&self) -> u32 {
        self.regs[CTRL] & 3
    }

    pub fn origin(&self) -> u32 {
        self.regs[ORIGIN]
    }

    pub fn width(&self) -> u32 {
        self.regs[WIDTH]
    }

    /// The half-line the VI is on, the field in bit 0.
    pub fn v_current(&self) -> u32 {
        self.current
    }

    /// How many times the picture has wrapped back to its first line.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Whether the frame is interlaced: an even `V_TOTAL`, one less than an odd count of half-lines.
    fn interlaced(&self) -> bool {
        self.regs[V_TOTAL] & 1 == 0
    }

    pub fn read(&self, addr: u32) -> u32 {
        let reg = ((addr >> 2) & 15) as usize;
        match reg {
            V_CURRENT => self.current,
            0..=13 => self.regs[reg],
            _ => 0,
        }
    }

    /// Writes a register. Returns true for V_CURRENT, whose write clears the VI interrupt.
    pub fn write(&mut self, addr: u32, value: u32) -> bool {
        let reg = ((addr >> 2) & 15) as usize;
        match reg {
            V_CURRENT => return true,
            0..=13 => self.regs[reg] = value & MASKS[reg],
            _ => {}
        }
        false
    }

    /// Runs the video for `cycles` CPU cycles. Returns whether the VI interrupt fired.
    pub fn tick(&mut self, cycles: u64) -> bool {
        if self.pixel_type() == 0 {
            self.current = 0;
            self.acc = 0;
            return false;
        }
        let line = (self.regs[H_TOTAL] & 0xFFF) as u64 + 1;
        let cost = line * CPU_HZ;
        self.acc += cycles * self.vi_hz;
        let mut fired = false;
        while self.acc >= cost {
            self.acc -= cost;
            self.next_line();
            fired |= self.interrupt_matches();
        }
        fired
    }

    fn next_line(&mut self) {
        let total = self.regs[V_TOTAL];
        let field = self.current & 1;
        if self.current + 2 > total {
            self.frames += 1;
            self.current = if self.interlaced() { field ^ 1 } else { field };
        } else {
            self.current += 2;
        }
    }

    /// V_INTR against V_CURRENT. In a progressive mode bit 0 of V_INTR is ignored; in an interlaced
    /// one a clear bit 0 also matches the line before on the odd field (a hardware quirk). n64brew
    /// (`Video Interface`, VI_V_INTR) works the V_INTR=0 case out: it fires at V_CURRENT 524, the
    /// last line of the even field, as well as at 0.
    fn interrupt_matches(&self) -> bool {
        let (cur, intr, total) = (self.current, self.regs[V_INTR], self.regs[V_TOTAL]);
        if cur >> 1 == intr >> 1 && (!self.interlaced() || intr & 1 == 1 || cur & 1 == 0) {
            return true;
        }
        self.interlaced()
            && intr & 1 == 0
            && ((cur & 1 == 1 && cur + 1 == intr) || (intr == 0 && cur == total))
    }

    /// The picture the VI is set up to show, read from `rdram`: one field's lines at the programmed
    /// horizontal size. `None` while the VI is off or its active area is empty.
    pub fn scan_out(&self, rdram: &[u8]) -> Option<Frame> {
        let bytes_per_pixel = match self.pixel_type() {
            3 => 4,
            2 => 2,
            _ => return None,
        };
        let (h_start, h_end) = (self.regs[H_VIDEO] >> 16, self.regs[H_VIDEO] & 0x3FF);
        let (v_start, v_end) = (self.regs[V_VIDEO] >> 16, self.regs[V_VIDEO] & 0x3FF);
        if h_end <= h_start || v_end <= v_start {
            return None;
        }
        let (width, height) = ((h_end - h_start) as usize, ((v_end - v_start) / 2) as usize);
        let (x_scale, x_offset) = (
            self.regs[X_SCALE] & 0xFFF,
            (self.regs[X_SCALE] >> 16) & 0xFFF,
        );
        let (y_scale, y_offset) = (
            self.regs[Y_SCALE] & 0xFFF,
            (self.regs[Y_SCALE] >> 16) & 0xFFF,
        );
        let stride = self.regs[WIDTH] as usize;
        let origin = self.regs[ORIGIN] as usize;
        let mut rgba = vec![0u8; width * height * 4];
        for row in 0..height {
            let src_row = ((y_offset + row as u32 * y_scale) >> 10) as usize;
            for col in 0..width {
                let src_col = ((x_offset + col as u32 * x_scale) >> 10) as usize;
                let at = origin + (src_row * stride + src_col) * bytes_per_pixel;
                let pixel = match rdram.get(at..at + bytes_per_pixel) {
                    Some(&[r, g, b, _]) => [r, g, b, 255],
                    Some(&[hi, lo]) => {
                        let v = u16::from_be_bytes([hi, lo]);
                        let expand = |c: u16| ((c << 3) | (c >> 2)) as u8;
                        [
                            expand(v >> 11 & 31),
                            expand(v >> 6 & 31),
                            expand(v >> 1 & 31),
                            255,
                        ]
                    }
                    _ => [0, 0, 0, 255],
                };
                rgba[(row * width + col) * 4..][..4].copy_from_slice(&pixel);
            }
        }
        Some(Frame {
            width,
            height,
            rgba,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x0440_0000;
    const REG_CTRL: u32 = BASE;
    const REG_ORIGIN: u32 = BASE + 0x04;
    const REG_WIDTH: u32 = BASE + 0x08;
    const REG_V_INTR: u32 = BASE + 0x0C;
    const REG_V_CURRENT: u32 = BASE + 0x10;
    const REG_V_TOTAL: u32 = BASE + 0x18;
    const REG_H_TOTAL: u32 = BASE + 0x1C;
    const REG_H_VIDEO: u32 = BASE + 0x24;
    const REG_V_VIDEO: u32 = BASE + 0x28;
    const REG_X_SCALE: u32 = BASE + 0x30;
    const REG_Y_SCALE: u32 = BASE + 0x34;

    /// NTSC progressive timing, 32-bit colour.
    fn ntsc(vi: &mut Vi) {
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 525);
        vi.write(REG_H_TOTAL, 3093);
    }

    /// CPU cycles of one NTSC line (3094 VI clocks), rounded up.
    const NTSC_LINE: u64 = 5_960;

    #[test]
    fn registers_hold_what_was_written_under_their_masks() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_ORIGIN, 0xFFFF_FFFF);
        vi.write(REG_WIDTH, 0xFFFF_FFFF);
        assert_eq!(vi.read(REG_ORIGIN), 0x00FF_FFFF);
        assert_eq!(vi.read(REG_WIDTH), 0xFFF);
        assert_eq!(vi.read(REG_V_INTR), 0x3FF, "power-on V_INTR");
        assert_eq!(vi.read(REG_H_TOTAL), 0x7FF, "power-on H_TOTAL");
    }

    #[test]
    fn registers_mirror_every_sixty_four_bytes() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_WIDTH + 0x40, 320);
        assert_eq!(vi.read(REG_WIDTH), 320);
        assert_eq!(vi.read(BASE + 0x38), 0, "test registers read zero");
    }

    #[test]
    fn a_line_takes_h_total_plus_one_vi_clocks() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.tick(NTSC_LINE - 10);
        assert_eq!(vi.v_current(), 0);
        vi.tick(20);
        assert_eq!(vi.v_current(), 2);
    }

    #[test]
    fn a_pal_line_of_the_standard_h_total_is_a_little_longer_than_an_ntsc_one() {
        let mut vi = Vi::new(Region::Pal);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 625);
        vi.write(REG_H_TOTAL, 3177);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
        vi.tick(60);
        assert_eq!(vi.v_current(), 2);
    }

    #[test]
    fn progressive_counts_even_half_lines_and_wraps_to_zero() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        for _ in 0..262 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current(), 524);
        assert_eq!(vi.frames(), 0);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
        assert_eq!(vi.frames(), 1);
    }

    #[test]
    fn interlaced_alternates_between_even_and_odd_half_lines() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        let mut seen = vec![];
        for _ in 0..264 {
            vi.tick(NTSC_LINE);
            seen.push(vi.v_current());
        }
        assert_eq!(seen[261], 524, "the even field has 263 lines");
        assert_eq!(seen[262], 1, "then the odd field starts");
        assert_eq!(seen[263], 3);
    }

    #[test]
    fn the_odd_field_ends_at_523_then_the_even_field_returns() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        for _ in 0..263 + 261 {
            vi.tick(NTSC_LINE);
        }
        assert_eq!(vi.v_current(), 523);
        vi.tick(NTSC_LINE);
        assert_eq!(vi.v_current(), 0);
    }

    #[test]
    fn turned_off_the_vi_stays_on_line_zero_and_raises_nothing() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_V_TOTAL, 525);
        vi.write(REG_V_INTR, 2);
        assert!(!vi.tick(NTSC_LINE * 1000));
        assert_eq!(vi.v_current(), 0);
    }

    fn fires_at(vi: &mut Vi, lines: u64) -> Vec<u32> {
        let mut at = vec![];
        for _ in 0..lines {
            if vi.tick(NTSC_LINE) {
                at.push(vi.v_current());
            }
        }
        at
    }

    #[test]
    fn the_interrupt_fires_when_v_current_reaches_v_intr() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.write(REG_V_INTR, 2);
        assert_eq!(fires_at(&mut vi, 270), vec![2, 2]);
    }

    #[test]
    fn a_progressive_mode_ignores_bit_zero_of_v_intr() {
        let mut vi = Vi::new(Region::Ntsc);
        ntsc(&mut vi);
        vi.write(REG_V_INTR, 15);
        assert_eq!(fires_at(&mut vi, 20), vec![14]);
    }

    #[test]
    fn an_interlaced_v_intr_with_bit_zero_set_fires_in_both_fields() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 15);
        assert_eq!(fires_at(&mut vi, 530), vec![14, 15]);
    }

    #[test]
    fn an_interlaced_v_intr_with_bit_zero_clear_fires_a_line_early_on_the_odd_field() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 14);
        assert_eq!(fires_at(&mut vi, 530), vec![14, 13]);
    }

    #[test]
    fn an_interlaced_v_intr_of_zero_also_fires_on_the_last_even_line() {
        let mut vi = Vi::new(Region::Ntsc);
        vi.write(REG_CTRL, 3);
        vi.write(REG_V_TOTAL, 524);
        vi.write(REG_H_TOTAL, 3093);
        vi.write(REG_V_INTR, 0);
        assert_eq!(fires_at(&mut vi, 530), vec![524, 0]);
    }

    #[test]
    fn writing_v_current_asks_for_the_interrupt_to_be_cleared() {
        let mut vi = Vi::new(Region::Ntsc);
        assert!(vi.write(REG_V_CURRENT, 0));
        assert!(!vi.write(REG_WIDTH, 0));
    }

    #[test]
    fn the_offsets_keep_their_integer_bits() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 2);
        vi.write(REG_X_SCALE, (0x400 << 16) | 0x400); // offset 1.0, scale 1.0
        vi.write(REG_Y_SCALE, (0x400 << 16) | 0x400);
        let mut ram = vec![0u8; 1 << 16];
        ram[(2 + 1) * 4] = 77; // line 1, column 1
        assert_eq!(vi.scan_out(&ram).unwrap().rgba[0], 77);
    }

    fn picture_setup(vi: &mut Vi, bits: u32) {
        vi.write(REG_CTRL, bits);
        vi.write(REG_ORIGIN, 0);
        vi.write(REG_H_VIDEO, (108 << 16) | 748);
        vi.write(REG_V_VIDEO, (0x25 << 16) | 0x1FF);
    }

    #[test]
    fn no_picture_while_off_or_with_an_empty_active_area() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 0);
        assert_eq!(vi.scan_out(&[0; 64]), None);
        picture_setup(&mut vi, 3);
        vi.write(REG_H_VIDEO, 0);
        assert_eq!(vi.scan_out(&[0; 64]), None);
    }

    #[test]
    fn the_picture_is_the_active_area_in_size() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        let frame = vi.scan_out(&vec![0; 1 << 20]).unwrap();
        assert_eq!((frame.width, frame.height), (640, 237));
    }

    #[test]
    fn a_32_bit_buffer_scaled_by_a_half_doubles_every_pixel() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 2);
        vi.write(REG_X_SCALE, 0x200);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 16];
        ram[0..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let frame = vi.scan_out(&ram).unwrap();
        assert_eq!(&frame.rgba[0..4], &[1, 2, 3, 255]);
        assert_eq!(&frame.rgba[4..8], &[1, 2, 3, 255]);
        assert_eq!(&frame.rgba[8..12], &[5, 6, 7, 255]);
    }

    #[test]
    fn a_16_bit_buffer_expands_five_bits_to_eight() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 2);
        vi.write(REG_WIDTH, 4);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let mut ram = vec![0u8; 1 << 16];
        ram[0..2].copy_from_slice(&0xF801u16.to_be_bytes()); // red
        ram[2..4].copy_from_slice(&0x07C1u16.to_be_bytes()); // green
        ram[4..6].copy_from_slice(&0x003Fu16.to_be_bytes()); // blue
        let frame = vi.scan_out(&ram).unwrap();
        assert_eq!(&frame.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&frame.rgba[4..8], &[0, 255, 0, 255]);
        assert_eq!(&frame.rgba[8..12], &[0, 0, 255, 255]);
    }

    #[test]
    fn y_scale_and_origin_choose_which_buffer_lines_a_row_shows() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 1);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x800); // every other buffer line
        let mut ram = vec![0u8; 1 << 16];
        for line in 0..4 {
            ram[line * 4] = line as u8 + 10;
        }
        let frame = vi.scan_out(&ram).unwrap();
        assert_eq!(frame.rgba[0], 10);
        assert_eq!(frame.rgba[640 * 4], 12);
        vi.write(REG_ORIGIN, 4);
        assert_eq!(vi.scan_out(&ram).unwrap().rgba[0], 11);
    }

    #[test]
    fn pixels_beyond_the_end_of_ram_are_black() {
        let mut vi = Vi::new(Region::Ntsc);
        picture_setup(&mut vi, 3);
        vi.write(REG_WIDTH, 640);
        vi.write(REG_X_SCALE, 0x400);
        vi.write(REG_Y_SCALE, 0x400);
        let frame = vi.scan_out(&[9; 16]).unwrap();
        assert_eq!(&frame.rgba[100 * 4..100 * 4 + 4], &[0, 0, 0, 255]);
    }
}
