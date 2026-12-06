//! Running a cartridge image with no window: load it, boot it, and run it for a while.
//!
//! Until the video interface (nr-qwhh.9) there is no picture to capture, so what a headless run
//! reports is what the program did: where it stopped and what it printed through ISViewer.

use crate::n64::boot::simulate_boot;
use crate::n64::cartridge::{Cartridge, CartridgeError};
use crate::n64::system::N64;

/// How long to run, and when to stop early.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// CPU steps to run at most.
    pub max_steps: u64,
    /// Stop as soon as the program has printed this text.
    pub until: Option<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            max_steps: 100_000_000,
            until: None,
        }
    }
}

/// What a run found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub title: String,
    /// The program counter the boot jumped to.
    pub entry: u64,
    pub steps: u64,
    pub final_pc: u64,
    /// Everything the program printed through ISViewer.
    pub output: String,
    /// Whether `until` was printed (always false without one).
    pub stopped_on_text: bool,
}

/// Loads `image` (any byte order), boots it and runs it.
pub fn run_image(image: &[u8], options: &RunOptions) -> Result<RunReport, CartridgeError> {
    let cartridge = Cartridge::from_bytes(image)?;
    let title = cartridge.header().title.clone();
    let mut n64 = N64::new(cartridge);
    simulate_boot(&mut n64);
    let entry = n64.cpu.pc();
    let mut steps = 0;
    let mut stopped_on_text = false;
    while steps < options.max_steps {
        n64.step();
        steps += 1;
        if let Some(text) = &options.until
            && steps % 1024 == 0
            && n64.bus.isviewer_output().contains(text.as_str())
        {
            stopped_on_text = true;
            break;
        }
    }
    Ok(RunReport {
        title,
        entry,
        steps,
        final_pc: n64.cpu.pc(),
        output: n64.bus.isviewer_output().to_string(),
        stopped_on_text,
    })
}

/// A picture read out of RDRAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// `width * height` pixels, four bytes each: red, green, blue, alpha.
    pub rgba: Vec<u8>,
}

/// The frame buffer the program set up through the VI registers, `height` lines of it, as RGBA.
///
/// Interim until the video interface (nr-qwhh.9) presents frames properly: this reads the raw
/// buffer (VI_ORIGIN, VI_WIDTH, and the pixel size in VI_CONTROL bits 1:0, 2 = 16 bit RGBA5551,
/// 3 = 32 bit RGBA8888) with no scaling, filtering or dithering. A blank screen gives `None`.
pub fn capture_frame(n64: &N64, height: usize) -> Option<Frame> {
    let bytes_per_pixel = match n64.bus.vi_regs[0] & 3 {
        2 => 2,
        3 => 4,
        _ => return None,
    };
    let (origin, width) = n64.bus.frame_buffer();
    if width == 0 || width > 1024 {
        return None;
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for i in 0..width * height {
        let at = origin + i * bytes_per_pixel;
        let px = n64.bus.rdram.get(at..at + bytes_per_pixel)?;
        if bytes_per_pixel == 4 {
            rgba.extend_from_slice(px);
        } else {
            let v = u16::from_be_bytes([px[0], px[1]]);
            let expand = |c: u16| ((c << 3) | (c >> 2)) as u8;
            rgba.extend_from_slice(&[
                expand(v >> 11 & 31),
                expand(v >> 6 & 31),
                expand(v >> 1 & 31),
                if v & 1 == 1 { 255 } else { 0 },
            ]);
        }
    }
    Some(Frame {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM whose boot code prints "ok\n" through ISViewer and then loops.
    fn printing_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        rom[0x20..0x26].copy_from_slice(b"PRINTS");
        let code: [u32; 8] = [
            0x3C08_B3FF, // lui t0, 0xB3FF
            0x3C09_6F6B, // lui t1, 0x6F6B
            0x3529_0A00, // ori t1, t1, 0x0A00
            0xAD09_0020, // sw  t1, 0x20(t0)
            0x240A_0003, // li  t2, 3
            0xAD0A_0014, // sw  t2, 0x14(t0)
            0x0800_0106, // j   0x80000418
            0,           // nop
        ];
        for (i, word) in code.iter().enumerate() {
            rom[0x1000 + i * 4..0x1004 + i * 4].copy_from_slice(&word.to_be_bytes());
        }
        rom
    }

    fn v64(z: &[u8]) -> Vec<u8> {
        z.chunks(2).flat_map(|p| [p[1], p[0]]).collect()
    }

    fn n64_order(z: &[u8]) -> Vec<u8> {
        z.chunks(4).flat_map(|w| w.iter().rev().copied()).collect()
    }

    #[test]
    fn run_image_reports_the_entry_reached_and_the_text_printed_through_isviewer() {
        let report = run_image(&printing_rom(), &RunOptions::default()).unwrap();
        assert_eq!(report.title, "PRINTS");
        assert_eq!(report.entry, 0xFFFF_FFFF_8000_0400);
        assert_eq!(report.output, "ok\n");
        assert_eq!(report.final_pc, 0xFFFF_FFFF_8000_0418);
    }

    #[test]
    fn the_same_game_runs_the_same_from_every_byte_order() {
        let z = printing_rom();
        let options = RunOptions {
            max_steps: 1000,
            until: None,
        };
        let want = run_image(&z, &options).unwrap();
        assert_eq!(run_image(&v64(&z), &options).unwrap(), want);
        assert_eq!(run_image(&n64_order(&z), &options).unwrap(), want);
    }

    #[test]
    fn a_run_stops_when_the_text_it_waits_for_appears() {
        let options = RunOptions {
            max_steps: 1_000_000,
            until: Some("ok".into()),
        };
        let report = run_image(&printing_rom(), &options).unwrap();
        assert!(report.stopped_on_text);
        assert!(report.steps < 10_000);
    }

    #[test]
    fn capture_frame_reads_16_and_32_bit_buffers_and_nothing_when_blank() {
        let mut n64 = N64::new(Cartridge::from_bytes(&printing_rom()).unwrap());
        assert_eq!(capture_frame(&n64, 1), None);
        n64.bus.vi_regs[0] = 2;
        n64.bus.vi_regs[1] = 0x100;
        n64.bus.vi_regs[2] = 2;
        n64.bus.rdram[0x100..0x104].copy_from_slice(&[0xF8, 0x01, 0x07, 0xC0]);
        let f = capture_frame(&n64, 1).unwrap();
        assert_eq!(f.rgba, [255, 0, 0, 255, 0, 255, 0, 0]);
        n64.bus.vi_regs[0] = 3;
        n64.bus.vi_regs[2] = 1;
        n64.bus.rdram[0x100..0x104].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(capture_frame(&n64, 1).unwrap().rgba, [1, 2, 3, 4]);
    }

    #[test]
    fn a_file_that_is_not_an_image_is_an_error() {
        assert!(run_image(&[0; 64], &RunOptions::default()).is_err());
    }
}
