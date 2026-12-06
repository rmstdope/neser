//! Running a cartridge image with no window: load it, boot it, and run it for a while.
//!
//! A headless run reports what the program did (where it stopped, what it printed through ISViewer)
//! and the picture the video interface was showing when it stopped.

use crate::n64::boot::simulate_boot;
use crate::n64::cartridge::{Cartridge, CartridgeError};
use crate::n64::system::N64;
use crate::n64::vi::Frame;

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
            max_steps: 400_000_000,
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
    /// The picture on screen when the run stopped; `None` while the video interface is off.
    pub frame: Option<Frame>,
    /// Whether the run used up `max_steps` while still waiting for `until`.
    pub hit_step_budget: bool,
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
    // The loop only looks every 1024 steps; look once more so text printed in the last
    // steps is not reported as missing.
    if let Some(text) = &options.until {
        stopped_on_text |= n64.bus.isviewer_output().contains(text.as_str());
    }
    Ok(RunReport {
        title,
        entry,
        steps,
        final_pc: n64.cpu.pc(),
        output: n64.bus.isviewer_output().to_string(),
        stopped_on_text,
        frame: n64.frame(),
        hit_step_budget: options.until.is_some() && !stopped_on_text,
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
        let options = RunOptions {
            max_steps: 10_000,
            until: None,
        };
        let report = run_image(&printing_rom(), &options).unwrap();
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
    fn a_run_that_never_sees_its_text_says_it_hit_the_budget() {
        let waiting = |until: Option<&str>, max_steps: u64| {
            let options = RunOptions {
                max_steps,
                until: until.map(str::to_string),
            };
            run_image(&printing_rom(), &options)
                .unwrap()
                .hit_step_budget
        };
        assert!(waiting(Some("never"), 5000));
        assert!(!waiting(Some("ok"), 5000));
        assert!(!waiting(None, 5000));
        // Printed before the budget ended, though no 1024-step check followed it.
        assert!(!waiting(Some("ok"), 1000));
    }

    #[test]
    fn the_default_budget_covers_n64_systemtest() {
        assert!(RunOptions::default().max_steps >= 400_000_000);
    }

    #[test]
    fn a_file_that_is_not_an_image_is_an_error() {
        assert!(run_image(&[0; 64], &RunOptions::default()).is_err());
    }
}
