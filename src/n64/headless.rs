//! Running a cartridge image with no window: load it, boot it, and run it for a while.
//!
//! A headless run reports what the program did (where it stopped, what it printed through ISViewer)
//! and the picture the video interface was showing when it stopped.

use crate::n64::bench::{CPU_HZ, SceneRun, Speed, held_at};
use crate::n64::boot::simulate_boot;
use std::time::Instant;

use crate::n64::cartridge::{Cartridge, CartridgeError};
use crate::n64::rdp::ListCapture;
use crate::n64::si::{ControllerState, button};
use crate::n64::system::N64;
use crate::n64::vi::Frame;

/// How long to run, and when to stop early.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// CPU steps to run at most.
    pub max_steps: u64,
    /// Stop as soon as the program has printed this text.
    pub until: Option<String>,
    /// What the controller in port 1 is doing, and when.
    pub presses: Vec<Press>,
    /// How often [`run_image_watching`] shows the picture, in steps; `None` never.
    pub watch_every: Option<u64>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            max_steps: 400_000_000,
            until: None,
            presses: Vec::new(),
            watch_every: None,
        }
    }
}

/// The controller held in a state from step `from` up to (not including) step `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Press {
    pub from: u64,
    pub to: u64,
    pub state: ControllerState,
}

impl Press {
    /// Reads `BUTTONS@FROM-TO`: BUTTONS are names joined by `+` (A, B, Z, START, L, R, UP, DOWN,
    /// LEFT, RIGHT, C-UP, C-DOWN, C-LEFT, C-RIGHT) and the analog stick as `X=-128..127` and
    /// `Y=-128..127`, e.g. `START@6000000000-6030000000` or `A+X=127@100000-200000`. The controller is
    /// changed every 1024 steps, so a window shorter than that can be missed.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (what, when) = text.split_once('@').ok_or("a press is BUTTONS@FROM-TO")?;
        let (from, to) = when.split_once('-').ok_or("a press is BUTTONS@FROM-TO")?;
        let number = |n: &str| {
            n.parse::<u64>()
                .map_err(|_| format!("{n} is not a step count"))
        };
        let mut state = ControllerState::default();
        for part in what.split('+') {
            let axis = |v: &str| {
                v.parse::<i8>()
                    .map_err(|_| format!("{v} is not a stick position (-128..127)"))
            };
            if let Some(v) = part.strip_prefix("X=") {
                state.x = axis(v)?;
            } else if let Some(v) = part.strip_prefix("Y=") {
                state.y = axis(v)?;
            } else {
                state.buttons |= match part.to_ascii_uppercase().as_str() {
                    "A" => button::A,
                    "B" => button::B,
                    "Z" => button::Z,
                    "START" => button::START,
                    "L" => button::L,
                    "R" => button::R,
                    "UP" => button::UP,
                    "DOWN" => button::DOWN,
                    "LEFT" => button::LEFT,
                    "RIGHT" => button::RIGHT,
                    "C-UP" => button::C_UP,
                    "C-DOWN" => button::C_DOWN,
                    "C-LEFT" => button::C_LEFT,
                    "C-RIGHT" => button::C_RIGHT,
                    other => return Err(format!("{other} is not an N64 button")),
                };
            }
        }
        Ok(Self {
            from: number(from)?,
            to: number(to)?,
            state,
        })
    }
}

/// What a run found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub title: String,
    /// The program counter the boot jumped to.
    pub entry: u64,
    pub steps: u64,
    /// CPU cycles the run took: 93,750,000 are a second of console time.
    pub cycles: u64,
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
    run_image_watching(image, options, |_, _| {})
}

/// [`run_image`], calling `watch` with the step count and the picture every
/// [`RunOptions::watch_every`] steps, so one run shows its whole way.
pub fn run_image_watching(
    image: &[u8],
    options: &RunOptions,
    mut watch: impl FnMut(u64, &Frame),
) -> Result<RunReport, CartridgeError> {
    let cartridge = Cartridge::from_bytes(image)?;
    let title = cartridge.header().title.clone();
    let mut n64 = N64::new(cartridge);
    simulate_boot(&mut n64);
    let entry = n64.cpu.pc();
    // The boot's own work (decompression) is not part of the run.
    let booted_at = n64.cpu.cycles();
    let mut steps = 0;
    let mut stopped_on_text = false;
    let mut held = ControllerState::default();
    while steps < options.max_steps {
        // The controller is set only when the press changes, once per 1024 steps (a poll is far rarer).
        if steps % 1024 == 0 && !options.presses.is_empty() {
            let wanted = held_at(&options.presses, steps);
            if wanted != held {
                held = wanted;
                n64.set_controller(0, Some(held));
            }
        }
        n64.step();
        steps += 1;
        if options.watch_every.is_some_and(|n| n > 0 && steps % n == 0)
            && let Some(frame) = n64.frame()
        {
            watch(steps, &frame);
        }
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
        cycles: n64.cpu.cycles() - booted_at,
        final_pc: n64.cpu.pc(),
        output: n64.bus.isviewer_output().to_string(),
        stopped_on_text,
        frame: n64.frame(),
        hit_step_budget: options.until.is_some() && !stopped_on_text,
    })
}

/// Loads and boots `image` and runs it until the RDP has run its first Sync Full, for at most
/// `max_steps`; returns that command list with RDRAM before and after it.
pub fn capture_rdp_list(image: &[u8], max_steps: u64) -> Result<ListCapture, String> {
    let cartridge = Cartridge::from_bytes(image).map_err(|e| e.to_string())?;
    let mut n64 = N64::new(cartridge);
    simulate_boot(&mut n64);
    n64.bus.rdp.capture_first_list();
    for _ in 0..max_steps {
        n64.step();
        if let Some(list) = n64.bus.rdp.take_capture() {
            return Ok(list);
        }
    }
    Err(format!(
        "the RDP ran no Sync Full in {max_steps} steps; raise --steps"
    ))
}

/// How fast the host ran the console.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedReport {
    pub console_seconds: f64,
    pub wall_seconds: f64,
    /// The speed over the slowest whole second of console time, in percent.
    pub slowest_percent: f64,
    /// Fields the video interface drew.
    pub fields: u64,
}

impl SpeedReport {
    /// Console time over host time: 100 is the real console's pace.
    pub fn percent(&self) -> f64 {
        100.0 * self.console_seconds / self.wall_seconds
    }
}

/// Boots `image` and runs `seconds` of console time as the desktop does (one [`crate::platform::emulator::Emulator::run_tick`]
/// per instruction, the picture captured each frame and the audio drained), timing it against the
/// host's clock. The boot is not timed. Presses count run ticks, which are steps.
pub fn measure_speed(image: &[u8], seconds: u64, presses: &[Press]) -> Result<SpeedReport, String> {
    let mut run = SceneRun::new(image, presses.to_vec())?;
    let mut times = Vec::new();
    let start = Instant::now();
    for _ in 0..seconds {
        let began = Instant::now();
        run.run_second();
        times.push(began.elapsed().as_secs_f64());
    }
    let wall_seconds = start.elapsed().as_secs_f64();
    let slowest_percent = Speed::from_second_times(&times).map_or(f64::INFINITY, |s| s.slowest);
    Ok(SpeedReport {
        console_seconds: run.cycles() as f64 / CPU_HZ as f64,
        wall_seconds,
        slowest_percent,
        fields: run.fields(),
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
            ..RunOptions::default()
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
            ..RunOptions::default()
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
            ..RunOptions::default()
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
                ..RunOptions::default()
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

    #[test]
    fn a_speed_measurement_covers_the_console_time_asked_for_and_compares_it_with_the_clock() {
        // Its last loop counts in the delay slot, so every step is run (nr-99pa.16) and a second
        // of console time takes long enough to be timed.
        let mut rom = printing_rom();
        rom[0x101C..0x1020].copy_from_slice(&0x256B_0001u32.to_be_bytes()); // addiu t3,t3,1
        let speed = measure_speed(&rom, 2, &[]).unwrap();
        assert!(speed.console_seconds >= 2.0 && speed.console_seconds < 2.1);
        assert!(speed.wall_seconds > 0.0);
        assert_eq!(
            speed.percent(),
            100.0 * speed.console_seconds / speed.wall_seconds
        );
        assert!(speed.slowest_percent > 0.0 && speed.slowest_percent <= speed.percent() * 1.0001);
        // The video interface is off in this ROM, so it draws no fields.
        assert_eq!(speed.fields, 0);
    }

    #[test]
    fn a_watched_run_is_shown_the_picture_at_every_interval() {
        let mut rom = printing_rom();
        let code: [u32; 5] = [
            0x3C08_A440, // lui t0, 0xA440
            0x2409_0002, // li  t1, 2
            0xAD09_0000, // sw  t1, 0(t0)   (VI_CTRL: 16-bit pixels, the picture is on)
            0x0800_0103, // j   0x8000040C
            0,
        ];
        for (i, word) in code.iter().enumerate() {
            rom[0x1000 + i * 4..0x1004 + i * 4].copy_from_slice(&word.to_be_bytes());
        }
        let options = RunOptions {
            max_steps: 3500,
            watch_every: Some(1000),
            ..RunOptions::default()
        };
        let mut seen = Vec::new();
        run_image_watching(&rom, &options, |steps, _| seen.push(steps)).unwrap();
        assert_eq!(seen, [1000, 2000, 3000]);
    }

    #[test]
    fn a_press_names_buttons_the_stick_and_when() {
        let press = Press::parse("A+start+X=127+Y=-128@100-200").unwrap();
        assert_eq!((press.from, press.to), (100, 200));
        assert_eq!(press.state.buttons, button::A | button::START);
        assert_eq!((press.state.x, press.state.y), (127, -128));
        assert!(Press::parse("JUMP@1-2").is_err());
        assert!(Press::parse("A@1").is_err());
        assert!(Press::parse("X=200@1-2").is_err());
    }

    #[test]
    fn a_rom_that_draws_yields_its_first_list_with_rdram_before_and_after() {
        let rom = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/roms/n64/automated_tests/krom_rdp/FillRectangle16BPP320X240.N64"
        ))
        .unwrap();
        let list = capture_rdp_list(&rom, 40_000_000).unwrap();
        assert_eq!(list.commands.last().map(|c| c >> 56 & 0x3F), Some(0x29));
        assert_ne!(list.rdram_before, list.rdram_after);
    }

    #[test]
    fn a_rom_that_never_syncs_the_rdp_is_an_error_naming_the_budget() {
        let error = capture_rdp_list(&printing_rom(), 1000).unwrap_err();
        assert!(error.contains("1000 steps"), "{error}");
    }
}
