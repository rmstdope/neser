//! Headless frame-capture runner.
//!
//! Loads a ROM, runs it for a fixed number of frames with no window or audio,
//! writes the final frame as a PNG, and exits. The point is reproducibility:
//! given the same ROM and frame count the bytes on disk must be identical every
//! time, so this path takes no input, renders no UI, and never sleeps to pace
//! itself against a display.

use crate::platform::app_context::SharedAppContext;
use crate::platform::config::HeadlessCapture;
use crate::platform::emulator::Console;
use crate::platform::png_utils::write_rgb_png;
use crate::platform::rom_loader::{LaunchError, check_firmware, load_console};
use std::path::{Path, PathBuf};

/// Cycles (in each console's `run_tick` units) one frame may run before the
/// emulator is declared stuck.
///
/// A hang guard rather than a tight budget: it only has to sit far above a
/// real frame, so that a ROM which never renders fails instead of spinning
/// forever in an unattended script. The most cycle-hungry system is the N64
/// at about 1.56e6 CPU cycles per frame, about 6x under it; the SNES and GBA
/// are near 3e5–4e5 and the others lower. Re-measure before lowering this,
/// or when adding a system.
const MAX_CYCLES_PER_FRAME: u64 = 10_000_000;

/// The slice of [`crate::platform::emulator::Emulator`] the frame loop needs.
///
/// Narrow on purpose: it lets the loop's stuck-emulator guard be tested with a
/// three-method double rather than a full 22-method `Emulator` stub.
pub(crate) trait FrameStepper {
    /// [`crate::platform::emulator::Emulator::run_cycles`]: until a frame is ready, at least
    /// `cycles` have run, or no progress is made.
    fn run_cycles(&mut self, cycles: u64) -> u64;
    fn is_ready_to_render(&self) -> bool;
    fn clear_ready_to_render(&mut self);
}

// Each body calls `Console`'s *inherent* method of the same name, which wins
// over the trait method in path syntax. Written as `self.run_cycles()` these
// would resolve back to the trait and recurse forever.
impl FrameStepper for Console {
    fn run_cycles(&mut self, cycles: u64) -> u64 {
        Console::run_cycles(self, cycles)
    }

    fn is_ready_to_render(&self) -> bool {
        Console::is_ready_to_render(self)
    }

    fn clear_ready_to_render(&mut self) {
        Console::clear_ready_to_render(self)
    }
}

/// Run a headless capture if the configuration asks for one.
///
/// Returns `Ok(true)` when a capture ran and the caller should exit, and
/// `Ok(false)` when no capture was requested and startup should continue.
///
/// The decision lives here rather than in `main.rs` so it can be tested: the
/// binary's own dispatch is not reachable from the library test suite, so
/// keeping it to a single call keeps the untested surface to a minimum.
pub fn run_if_requested(app_context: &SharedAppContext) -> Result<bool, LaunchError> {
    // Cloned out of the borrow before running, because the capture itself
    // borrows the context mutably to raise its cartridge-load toast.
    let (capture, rom_path) = {
        let context = app_context.borrow();
        let frontend = &context.config().frontend;
        (frontend.headless_capture.clone(), frontend.rom_path.clone())
    };

    let Some(capture) = capture else {
        return Ok(false);
    };

    let rom_path = rom_path
        .ok_or_else(|| LaunchError::Runtime("--headless requires a ROM path".to_string()))?;
    run(app_context, &rom_path, &capture)?;

    Ok(true)
}

/// Run `rom_path` for `capture.frames` frames and write the last one to
/// `capture.output`.
///
/// With `capture.every` set, every frame that is a multiple of it is also
/// written on the way, as `<stem>_<frame>.png` next to `capture.output`
/// (see [`checkpoint_path`]), so a series of checkpoints costs one run
/// instead of one run per checkpoint.
///
/// A game that cannot start is [`LaunchError::Firmware`] or [`LaunchError::Load`], as on the
/// windowed command line; a failure of the capture itself is [`LaunchError::Runtime`].
pub fn run(
    app_context: &SharedAppContext,
    rom_path: &str,
    capture: &HeadlessCapture,
) -> Result<(), LaunchError> {
    check_firmware(app_context, rom_path)?;
    let mut console = loaded_console(app_context, rom_path).map_err(LaunchError::Load)?;
    capture_frames(&mut console, capture).map_err(LaunchError::Runtime)
}

/// Run the loaded `console` and write the frames `capture` asks for.
fn capture_frames(console: &mut Console, capture: &HeadlessCapture) -> Result<(), String> {
    let mut done = 0u32;
    if let Some(every) = capture.every {
        // The CLI rejects this, but `run` is public: a zero interval would
        // otherwise loop forever without advancing.
        if every == 0 {
            return Err("Capture interval must be at least 1".to_string());
        }
        // `frames - done >= every` rather than `done + every <= frames`: it
        // cannot overflow, and an interval beyond `frames` writes no checkpoint
        // instead of panicking.
        while capture.frames - done >= every {
            advance_frames(console, every, done)?;
            done += every;
            let path = checkpoint_path(&capture.output, done, capture.frames);
            write_frame(console, &path)?;
        }
    }
    advance_frames(console, capture.frames - done, done)?;
    write_frame(console, &capture.output)
}

/// The console a capture runs, as it stands before its first frame: exactly as loaded, since
/// loading is the power-on and a reset on top is not a no-op on every core (nr-phv, nr-sc7).
fn loaded_console(app_context: &SharedAppContext, rom_path: &str) -> Result<Console, String> {
    load_console(app_context, rom_path)
}

/// Where the checkpoint at `frame` goes: `<stem>_<frame>.png` next to
/// `output`, the frame number zero-padded to the width of `frames` so the
/// files sort in capture order.
fn checkpoint_path(output: &Path, frame: u32, frames: u32) -> PathBuf {
    let stem = output
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = output
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    let width = frames.to_string().len();
    output.with_file_name(format!("{stem}_{frame:0width$}{extension}"))
}

/// Write the console's current screen to `path` as a PNG.
fn write_frame(console: &Console, path: &Path) -> Result<(), String> {
    let rgb = console.screen_snapshot();
    write_rgb_png(path, &rgb, console.screen_width(), console.screen_height())
        .map_err(|err| format!("Failed to write capture {}: {err}", path.display()))
}

/// Advance `stepper` by exactly `frames` fully rendered frames, each in one run of the
/// console's own loop.
///
/// Returns an error rather than looping forever if a frame never completes:
/// either the emulator stops making progress (its steps take no cycles) or it
/// runs [`MAX_CYCLES_PER_FRAME`] cycles without signalling a frame. `first_frame`
/// is how many frames the run had already completed before this call, so the
/// error names the frame counting from power-on, not from the current chunk.
fn advance_frames(
    stepper: &mut impl FrameStepper,
    frames: u32,
    first_frame: u32,
) -> Result<(), String> {
    for frame in first_frame..first_frame + frames {
        let ran = stepper.run_cycles(MAX_CYCLES_PER_FRAME);
        if !stepper.is_ready_to_render() {
            return Err(if ran < MAX_CYCLES_PER_FRAME {
                format!(
                    "Emulator stopped making progress during frame {}",
                    frame + 1
                )
            } else {
                format!(
                    "Emulator did not finish frame {} within {MAX_CYCLES_PER_FRAME} cycles",
                    frame + 1
                )
            });
        }
        // Clearing here is what makes the next iteration wait for a *new*
        // frame instead of seeing this one still flagged as ready.
        stepper.clear_ready_to_render();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::console::{Config, RamInitMode};
    use crate::platform::app_context::AppContext;
    use crate::platform::config::{DEFAULT_CAPTURE_FRAMES, FrontendConfig};
    use crate::platform::rom_loader::{LaunchError, game_name};
    use crate::platform::test_roms::{
        minimal_gb_rom, minimal_gba_rom, minimal_nes_rom, minimal_snes_rom,
    };
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use tempfile::TempDir;

    fn make_app_context() -> SharedAppContext {
        let config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                ..Default::default()
            },
            ..Default::default()
        };
        Rc::new(RefCell::new(AppContext::new_with_config(config)))
    }

    fn write_nes_rom(dir: &TempDir) -> String {
        let path = dir.path().join("game.nes");
        std::fs::write(&path, minimal_nes_rom(false)).expect("write ROM fixture");
        path.to_string_lossy().into_owned()
    }

    fn capture_to(path: &Path, frames: u32) -> HeadlessCapture {
        HeadlessCapture {
            frames,
            output: path.to_path_buf(),
            every: None,
        }
    }

    /// Decode a PNG from disk into `(width, height, rgb_bytes)`.
    fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
        let file = std::fs::File::open(path).expect("written PNG should be readable");
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().expect("PNG header should decode");
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut buffer)
            .expect("PNG image data should decode");
        buffer.truncate(info.buffer_size());
        (info.width, info.height, buffer)
    }

    /// A stepper that renders a frame every `ticks_per_frame` ticks.
    ///
    /// Two failure modes can be dialled in: `stall_after_frames` makes it stop
    /// signalling frames once that many have completed, while still consuming
    /// ticks (the tick-budget path), and `tick_return` of 0 makes it report no
    /// progress at all (the zero-tick path).
    struct FakeStepper {
        ticks_per_frame: u64,
        ticks_this_frame: u64,
        frames_completed: u32,
        stall_after_frames: Option<u32>,
        tick_return: u8,
        calls: u32,
    }

    impl FakeStepper {
        fn new(ticks_per_frame: u64) -> Self {
            Self {
                ticks_per_frame,
                ticks_this_frame: 0,
                frames_completed: 0,
                stall_after_frames: None,
                tick_return: 1,
                calls: 0,
            }
        }

        fn stalling_after(frames: u32) -> Self {
            Self {
                stall_after_frames: Some(frames),
                ..Self::new(10)
            }
        }

        fn returning_zero_ticks() -> Self {
            Self {
                tick_return: 0,
                ..Self::new(10)
            }
        }

        fn stalled(&self) -> bool {
            self.stall_after_frames
                .is_some_and(|limit| self.frames_completed >= limit)
        }
    }

    impl FrameStepper for FakeStepper {
        /// One tick a cycle, as `Emulator::run_cycles` runs them: until a frame, the cycles, or
        /// a run of ticks that take none.
        fn run_cycles(&mut self, cycles: u64) -> u64 {
            self.calls += 1;
            let mut ran = 0;
            let mut zero_ticks = 0;
            while ran < cycles && !self.is_ready_to_render() && zero_ticks < 1024 {
                // A console that makes no progress never ends a frame either.
                if !self.stalled() && self.tick_return > 0 {
                    self.ticks_this_frame += 1;
                }
                if self.tick_return == 0 {
                    zero_ticks += 1;
                }
                ran += u64::from(self.tick_return);
            }
            ran
        }

        fn is_ready_to_render(&self) -> bool {
            !self.stalled() && self.ticks_this_frame >= self.ticks_per_frame
        }

        fn clear_ready_to_render(&mut self) {
            self.ticks_this_frame = 0;
            self.frames_completed += 1;
        }
    }

    // --- frame advancing ---

    #[test]
    fn advance_frames_completes_exactly_the_requested_frame_count() {
        // Given a stepper that renders a frame every 10 ticks
        let mut stepper = FakeStepper::new(10);

        // When three frames are requested
        advance_frames(&mut stepper, 3, 0).expect("three frames should complete");

        // Then exactly three frames were finished, not two or four
        assert_eq!(stepper.frames_completed, 3);
    }

    #[test]
    fn advance_frames_runs_each_frame_in_one_call() {
        let mut stepper = FakeStepper::new(10);
        advance_frames(&mut stepper, 3, 0).expect("three frames should complete");
        assert_eq!(
            stepper.calls, 3,
            "one run per frame, not one per instruction"
        );
    }

    #[test]
    fn advance_frames_leaves_no_half_finished_frame() {
        // Given a stepper mid-frame after the requested frames complete
        let mut stepper = FakeStepper::new(10);

        // When two frames are requested
        advance_frames(&mut stepper, 2, 0).expect("two frames should complete");

        // Then the loop stopped on a frame boundary, so the captured image is a
        // fully rendered frame rather than a partially drawn one
        assert_eq!(stepper.ticks_this_frame, 0);
    }

    #[test]
    fn advance_frames_reports_an_emulator_that_stops_rendering() {
        // Given a stepper that renders one frame and then never renders again
        let mut stepper = FakeStepper::stalling_after(1);

        // When more frames are requested than it will ever produce
        let error = advance_frames(&mut stepper, 2, 0).expect_err("stall should be reported");

        // Then it gives up rather than spinning forever, as a frame that ran too long
        assert!(
            error.contains("did not finish frame 2 within"),
            "expected the over-long frame to be named in {error:?}"
        );
    }

    #[test]
    fn advance_frames_names_the_stalled_frame_from_power_on() {
        // Given a stepper that renders one frame and then stalls, reached
        // after 300 frames of an earlier chunk
        let mut stepper = FakeStepper::stalling_after(1);

        // When the next chunk is requested
        let error = advance_frames(&mut stepper, 2, 300).expect_err("stall should be reported");

        // Then the error counts from power-on (frame 302), not from the chunk
        assert!(
            error.contains("frame 302"),
            "expected frame 302 to be named in {error:?}"
        );
    }

    #[test]
    fn advance_frames_reports_an_emulator_that_stops_ticking() {
        // Given a stepper whose ticks consume no cycles at all
        let mut stepper = FakeStepper::returning_zero_ticks();

        // When a frame is requested
        let error = advance_frames(&mut stepper, 1, 0).expect_err("no progress should be reported");

        // Then the lack of progress is reported instead of looping forever
        assert!(
            error.contains("stopped making progress during frame 1"),
            "expected no progress in frame 1 in {error:?}"
        );
    }

    // --- dispatch ---

    /// An app context whose config requests `capture` for `rom_path`.
    fn app_context_requesting(
        rom_path: Option<&str>,
        capture: Option<HeadlessCapture>,
    ) -> SharedAppContext {
        let config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                rom_path: rom_path.map(str::to_string),
                headless_capture: capture,
                ..Default::default()
            },
            ..Default::default()
        };
        Rc::new(RefCell::new(AppContext::new_with_config(config)))
    }

    #[test]
    fn run_if_requested_does_nothing_when_no_capture_is_configured() {
        // Given a configuration with a ROM but no capture
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let context = app_context_requesting(Some(&rom), None);

        // When dispatch runs
        let ran = run_if_requested(&context).expect("no capture should not fail");

        // Then it reports that startup should continue
        assert!(!ran, "no capture was requested");
    }

    #[test]
    fn run_if_requested_runs_the_capture_and_reports_it_ran() {
        // Given a configuration requesting a capture
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let output = temp.path().join("shot.png");
        let context = app_context_requesting(Some(&rom), Some(capture_to(&output, 1)));

        // When dispatch runs
        let ran = run_if_requested(&context).expect("capture should succeed");

        // Then it captured and told the caller to exit rather than open a window
        assert!(ran, "a capture was requested");
        assert!(output.exists(), "expected {} to exist", output.display());
    }

    #[test]
    fn run_if_requested_reports_a_missing_rom_path() {
        // Given a capture configured without a ROM path.
        //
        // Config validation already rejects this, so reaching it means the two
        // have drifted apart; failing loudly beats capturing nothing silently.
        let temp = TempDir::new().expect("create temp dir");
        let output = temp.path().join("shot.png");
        let context = app_context_requesting(None, Some(capture_to(&output, 1)));

        // When dispatch runs
        let error = run_if_requested(&context).expect_err("missing ROM should be reported");

        // Then the failure names what is missing
        assert!(
            text_of(&error).contains("ROM"),
            "expected the ROM named in {error:?}"
        );
    }

    #[test]
    fn run_if_requested_propagates_a_capture_failure() {
        // Given a capture pointing at a ROM that does not exist
        let temp = TempDir::new().expect("create temp dir");
        let missing = temp.path().join("nope.nes");
        let output = temp.path().join("shot.png");
        let context = app_context_requesting(
            Some(&missing.to_string_lossy()),
            Some(capture_to(&output, 1)),
        );

        // When dispatch runs
        let error = run_if_requested(&context).expect_err("failure should propagate");

        // Then the error surfaces instead of being swallowed into Ok(true),
        // which would let the binary exit 0 having captured nothing
        assert_eq!(text_of(&error), "The file couldn't be read.");
    }

    #[test]
    fn run_if_requested_reports_a_game_that_cannot_start_as_the_command_line_does() {
        // Given a Game Boy file too short to be a game
        let temp = TempDir::new().expect("create temp dir");
        let rom = temp.path().join("small.gb");
        std::fs::write(&rom, vec![0u8; 20 * 1024]).expect("write ROM fixture");
        let rom = rom.to_string_lossy().into_owned();
        let output = temp.path().join("shot.png");
        let context = app_context_requesting(Some(&rom), Some(capture_to(&output, 1)));

        // When dispatch runs
        let error = run_if_requested(&context).expect_err("a broken game cannot start");

        // Then it carries the player's two command-line lines
        assert_eq!(
            error.cli_message(&game_name(&rom)).as_deref(),
            Some("small can't start.\nThe file is 20 KB; a Game Boy game is at least 32 KB.")
        );
    }

    #[test]
    fn run_if_requested_refuses_a_dsp_game_without_its_firmware() {
        // Given a DSP-1 game and an empty firmware folder
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_rom(
            &temp,
            "sfc",
            &crate::snes::test_support::dsp_rom(b"SUPER MARIO KART", true),
        );
        let output = temp.path().join("shot.png");
        let context = app_context_requesting(Some(&rom), Some(capture_to(&output, 1)));
        context.borrow_mut().config_mut().snes.firmware_dir =
            Some(temp.path().join("firmware").to_string_lossy().into_owned());

        // When dispatch runs
        let error = run_if_requested(&context).expect_err("the firmware is missing");

        // Then it is the firmware refusal the command line words for a player
        assert!(matches!(error, LaunchError::Firmware(_)), "got {error:?}");
    }

    /// Set for the child process of [`stdout_of_a_headless_run`]: the ROM it captures.
    const CHILD_ROM: &str = "NESER_TEST_HEADLESS_ROM";

    /// What a headless run of `rom_path` prints to stdout. `println!` cannot be read from
    /// inside the process, so this test binary runs [`headless_stdout_child`] as a child.
    fn stdout_of_a_headless_run(rom_path: &str) -> String {
        let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::headless_capture::tests::headless_stdout_child",
                "--nocapture",
            ])
            .env(CHILD_ROM, rom_path)
            .output()
            .expect("run the test binary");
        assert!(child.status.success(), "child failed: {child:?}");
        let stdout = String::from_utf8_lossy(&child.stdout).into_owned();
        assert!(
            stdout.contains("1 passed"),
            "the child did not run: {stdout}"
        );
        stdout
    }

    /// Does nothing unless run by [`stdout_of_a_headless_run`].
    #[test]
    fn headless_stdout_child() {
        let Ok(rom) = std::env::var(CHILD_ROM) else {
            return;
        };
        let output = Path::new(&rom).with_extension("png");
        let context = app_context_requesting(Some(&rom), Some(capture_to(&output, 1)));
        let _ = run_if_requested(&context);
    }

    #[test]
    fn a_refused_file_prints_no_rom_details() {
        // Given an NES 2.0 file for mapper 555, which is not supported
        let temp = TempDir::new().expect("create temp dir");
        let mut bytes = minimal_nes_rom(false);
        bytes[6] = 0xB0; // mapper bits 0-3
        bytes[7] = 0x28; // mapper bits 4-7, NES 2.0
        bytes[8] = 0x02; // mapper bits 8-11
        bytes[9] = 0x00;
        let rom = write_rom(&temp, "nes", &bytes);

        // When it is captured headless
        let stdout = stdout_of_a_headless_run(&rom);

        // Then nothing describes the ROM
        assert!(!stdout.contains("Loaded rom"), "stdout: {stdout}");
    }

    #[test]
    fn a_file_that_loads_still_prints_its_rom_details() {
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);

        let stdout = stdout_of_a_headless_run(&rom);

        assert!(stdout.contains("Loaded rom with CRC32"), "stdout: {stdout}");
    }

    /// The words a load or capture failure carries.
    fn text_of(error: &LaunchError) -> &str {
        match error {
            LaunchError::Load(text) | LaunchError::Runtime(text) => text,
            LaunchError::Firmware(problem) => panic!("unexpected firmware refusal {problem:?}"),
        }
    }

    // --- end-to-end capture ---

    /// Write `rom` to a file named `game.<extension>` in `dir` and return its path.
    fn write_rom(dir: &TempDir, extension: &str, rom: &[u8]) -> String {
        let path = dir.path().join(format!("game.{extension}"));
        std::fs::write(&path, rom).expect("write ROM fixture");
        path.to_string_lossy().into_owned()
    }

    /// A Game Boy Color image: `minimal_gb_rom` with the CGB flag set and its header checksum
    /// recomputed.
    fn minimal_cgb_rom() -> Vec<u8> {
        let mut rom = minimal_gb_rom();
        rom[0x0143] = 0x80;
        rom[0x014D] = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
        rom
    }

    /// The headless path runs the console exactly as loaded: a hard reset on top would run the
    /// SNES CPU's 186-clock startup delay a second time while the PPU keeps counting (nr-phv).
    #[test]
    fn captured_snes_console_starts_at_the_power_on_clock() {
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_rom(&temp, "sfc", &minimal_snes_rom());

        let console = loaded_console(&make_app_context(), &rom).expect("SNES ROM should load");

        let snes = console.as_snes().expect("a SNES console");
        assert_eq!(snes.master_clock_for_tests(), Some(186));
    }

    /// A headless capture and the web frontend (which builds the console and calls
    /// `load_rom`) start every system from the same power-on console. Before nr-sc7 the
    /// capture hard-reset what it loaded, which left NES and CGB consoles in a different
    /// state from the web's.
    #[test]
    fn captured_console_starts_as_the_web_frontend_does() {
        type NewConsole = fn(SharedAppContext) -> Console;
        let systems: [(&str, Vec<u8>, NewConsole); 5] = [
            ("nes", minimal_nes_rom(false), Console::new_nes),
            ("gb", minimal_gb_rom(), Console::new_gameboy),
            ("gbc", minimal_cgb_rom(), Console::new_gameboy),
            ("gba", minimal_gba_rom(), Console::new_gba),
            ("sfc", minimal_snes_rom(), Console::new_snes),
        ];
        for (extension, rom, new_console) in systems {
            let temp = TempDir::new().expect("create temp dir");
            let rom_path = write_rom(&temp, extension, &rom);

            let headless = loaded_console(&make_app_context(), &rom_path).expect("ROM loads");
            let mut web = new_console(make_app_context());
            web.load_rom(&rom, &rom_path).expect("ROM loads");

            assert!(
                headless.save_state_bytes().unwrap() == web.save_state_bytes().unwrap(),
                "{extension}: headless and web consoles differ"
            );
        }
    }

    #[test]
    fn run_writes_a_png_with_the_console_dimensions() {
        // Given a minimal NES ROM
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let output = temp.path().join("shot.png");

        // When a single frame is captured
        run(&make_app_context(), &rom, &capture_to(&output, 1)).expect("capture should succeed");

        // Then the PNG matches the NES resolution
        let (width, height, rgb) = decode_png(&output);
        assert_eq!((width, height), (256, 240));
        assert_eq!(rgb.len(), 256 * 240 * 3);
    }

    #[test]
    fn run_honours_the_requested_frame_count() {
        // Given a ROM that has not drawn yet at frame 2 but has by frame 10.
        //
        // The synthetic ROMs render an identical screen at every frame count,
        // so they cannot tell a honoured `--frames` from an ignored one; this
        // needs a ROM that actually changes. Verified by mutation: hard-coding
        // the `advance_frames` call in `run` to 1 passes every other test in
        // this module and fails only this one.
        let temp = TempDir::new().expect("create temp dir");
        let early = temp.path().join("early.png");
        let late = temp.path().join("late.png");
        let rom = "roms/nes/rainwarrior/color_test.nes";

        // When the same ROM is captured at two different frame counts
        run(&make_app_context(), rom, &capture_to(&early, 2)).expect("early capture");
        run(&make_app_context(), rom, &capture_to(&late, 10)).expect("late capture");

        // Then the images differ, proving the frame count reached the emulator
        assert_ne!(
            std::fs::read(&early).expect("read early"),
            std::fs::read(&late).expect("read late"),
            "captures at 2 and 10 frames should differ",
        );
    }

    #[test]
    fn run_with_an_interval_writes_each_checkpoint_and_the_final_frame() {
        // Given a ROM whose screen changes over its first frames (see
        // run_honours_the_requested_frame_count for why it must)
        let temp = TempDir::new().expect("create temp dir");
        let rom = "roms/nes/rainwarrior/color_test.nes";
        let output = temp.path().join("series").join("shot.png");
        std::fs::create_dir_all(output.parent().unwrap()).expect("create series dir");

        // When 10 frames are captured with a checkpoint every 4
        let capture = HeadlessCapture {
            frames: 10,
            output: output.clone(),
            every: Some(4),
        };
        run(&make_app_context(), rom, &capture).expect("series capture");

        // Then frames 4 and 8 are written as numbered files, padded to the
        // width of the frame count, and the final frame to --output ...
        let at_4 = temp.path().join("series").join("shot_04.png");
        let at_8 = temp.path().join("series").join("shot_08.png");
        assert!(at_4.exists(), "expected {}", at_4.display());
        assert!(at_8.exists(), "expected {}", at_8.display());
        assert!(output.exists(), "expected {}", output.display());
        assert!(
            !temp.path().join("series").join("shot_10.png").exists(),
            "10 is not a multiple of 4, so no numbered file is expected"
        );

        // ... and each one is the same frame a single-frame run would give
        for (frames, path) in [(4, &at_4), (8, &at_8), (10, &output)] {
            let single = temp.path().join(format!("single_{frames}.png"));
            run(&make_app_context(), rom, &capture_to(&single, frames)).expect("single capture");
            assert_eq!(
                std::fs::read(path).expect("read series frame"),
                std::fs::read(&single).expect("read single frame"),
                "series frame {frames} should equal a single capture at {frames}",
            );
        }
    }

    #[test]
    fn run_rejects_a_zero_interval_instead_of_looping() {
        // Given a capture struct built directly with a zero interval, which
        // the CLI would have rejected
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let capture = HeadlessCapture {
            frames: 2,
            output: temp.path().join("shot.png"),
            every: Some(0),
        };

        // When it runs
        let error = run(&make_app_context(), &rom, &capture).expect_err("zero interval");

        // Then it fails with a message rather than spinning forever
        assert!(
            text_of(&error).contains("interval"),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn run_with_an_interval_beyond_the_frame_count_writes_only_the_final_frame() {
        // Given a capture struct built directly with an interval past --frames
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let output = temp.path().join("shot.png");
        let capture = HeadlessCapture {
            frames: 2,
            output: output.clone(),
            every: Some(u32::MAX),
        };

        // When it runs
        run(&make_app_context(), &rom, &capture).expect("capture should succeed");

        // Then --output is written and no numbered file appears
        assert!(output.exists());
        assert_eq!(
            std::fs::read_dir(temp.path())
                .expect("list")
                .filter(|e| e
                    .as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "png"))
                .count(),
            1
        );
    }

    #[test]
    fn run_with_an_interval_equal_to_the_frame_count_writes_both_files() {
        // Given a capture whose only checkpoint is the final frame
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let output = temp.path().join("shot.png");
        let capture = HeadlessCapture {
            frames: 3,
            output: output.clone(),
            every: Some(3),
        };

        // When it runs
        run(&make_app_context(), &rom, &capture).expect("capture should succeed");

        // Then the numbered file and --output both hold frame 3
        let numbered = temp.path().join("shot_3.png");
        assert_eq!(
            std::fs::read(&numbered).expect("read numbered"),
            std::fs::read(&output).expect("read output"),
        );
    }

    /// Capture `rom` at `frames` with `palette` selected, returning the RGB bytes.
    fn capture_with_palette(
        rom: &str,
        frames: u32,
        palette: crate::nes::ppu::NesPalette,
        temp: &TempDir,
    ) -> Vec<u8> {
        let mut config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                ..Default::default()
            },
            ..Default::default()
        };
        config.nes.palette = palette;
        let context = Rc::new(RefCell::new(AppContext::new_with_config(config)));
        let output = temp.path().join(format!("{}.png", palette.config_id()));
        run(&context, rom, &capture_to(&output, frames)).expect("capture should succeed");
        decode_png(&output).2
    }

    #[test]
    fn run_draws_with_the_configured_nes_palette() {
        // Given a ROM that draws many distinct colours, captured once with the
        // Default palette and once with Mesen2's.
        use crate::nes::ppu::NesPalette;
        let temp = TempDir::new().expect("create temp dir");
        let rom = "roms/nes/rainwarrior/color_test.nes";
        let default = capture_with_palette(rom, 10, NesPalette::Default, &temp);
        let mesen = capture_with_palette(rom, 10, NesPalette::Mesen, &temp);

        // Then the captures differ, and every Mesen pixel is the Mesen colour of
        // a colour index whose Default colour is the Default pixel at that spot.
        assert_ne!(default, mesen, "the palette setting must reach the capture");
        for (d, m) in default.chunks(3).zip(mesen.chunks(3)) {
            let d = (d[0], d[1], d[2]);
            let m = (m[0], m[1], m[2]);
            let matches = (0..64)
                .any(|i| NesPalette::Default.table()[i] == d && NesPalette::Mesen.table()[i] == m);
            assert!(
                matches,
                "Default pixel {d:?} and Mesen pixel {m:?} share no colour index"
            );
        }
    }

    #[test]
    fn run_draws_with_the_default_palette_when_none_is_configured() {
        // Given a configuration that never mentions a palette
        use crate::nes::ppu::NesPalette;
        let temp = TempDir::new().expect("create temp dir");
        let output = temp.path().join("untouched.png");
        run(
            &make_app_context(),
            "roms/nes/rainwarrior/color_test.nes",
            &capture_to(&output, 10),
        )
        .expect("capture should succeed");

        // Then it matches an explicit Default capture, the window's starting palette
        let explicit = capture_with_palette(
            "roms/nes/rainwarrior/color_test.nes",
            10,
            NesPalette::Default,
            &temp,
        );
        assert_eq!(decode_png(&output).2, explicit);
    }

    /// Capture dmg-acid2 with `palette` as the configured `gb-palette`.
    fn capture_game_boy_with_palette(
        palette: Option<crate::gb::ppu::GbPalette>,
        temp: &TempDir,
    ) -> Vec<u8> {
        let mut config = Config::default();
        config.gb.palette = palette;
        let context = Rc::new(RefCell::new(AppContext::new_with_config(config)));
        let name = palette.map_or("unset", |p| p.config_id());
        let output = temp.path().join(format!("gb-{name}.png"));
        run(
            &context,
            "roms/gb/automated_tests/acid/dmg-acid2.gb",
            &capture_to(&output, 120),
        )
        .expect("capture should succeed");
        decode_png(&output).2
    }

    fn distinct_colours(rgb: &[u8]) -> std::collections::BTreeSet<(u8, u8, u8)> {
        rgb.chunks(3).map(|c| (c[0], c[1], c[2])).collect()
    }

    #[test]
    fn run_draws_a_dmg_game_in_the_configured_gb_palette() {
        // Given dmg-acid2 captured with gb-palette=pocket
        use crate::gb::ppu::GbPalette;
        let temp = TempDir::new().expect("create temp dir");
        let pocket = capture_game_boy_with_palette(Some(GbPalette::Pocket), &temp);

        // Then every pixel is a Pocket shade, and more than one shade is used
        let colours = distinct_colours(&pocket);
        let shades: std::collections::BTreeSet<_> =
            GbPalette::Pocket.shades().into_iter().collect();
        assert!(colours.len() > 1, "a blank capture proves nothing");
        assert!(
            colours.is_subset(&shades),
            "non-Pocket colours: {colours:?}"
        );
    }

    #[test]
    fn run_draws_a_dmg_game_in_todays_grey_when_no_gb_palette_is_configured() {
        use crate::gb::ppu::GbPalette;
        let temp = TempDir::new().expect("create temp dir");
        let unset = capture_game_boy_with_palette(None, &temp);
        let greys: std::collections::BTreeSet<_> = GbPalette::Grey.shades().into_iter().collect();
        let colours = distinct_colours(&unset);
        assert!(colours.len() > 1, "a blank capture proves nothing");
        assert!(colours.is_subset(&greys), "non-grey colours: {colours:?}");
    }

    /// Capture dmg-acid2 on Game Boy Color hardware with `palette` as the
    /// configured `gbc-palette` (`None`: the key left unset).
    fn capture_dmg_game_on_cgb(
        palette: Option<crate::gb::compat_palettes::GbcPalette>,
        temp: &TempDir,
    ) -> Vec<u8> {
        let mut config = Config::default();
        config.gb.hardware = Some(crate::gb::model::GbHardware::Cgb);
        if let Some(palette) = palette {
            config.gb.gbc_palette = palette;
        }
        let context = Rc::new(RefCell::new(AppContext::new_with_config(config)));
        let name = palette.map_or("unset", |p| p.config_id());
        let output = temp.path().join(format!("gbc-{name}.png"));
        run(
            &context,
            "roms/gb/automated_tests/acid/dmg-acid2.gb",
            &capture_to(&output, 120),
        )
        .expect("capture should succeed");
        decode_png(&output).2
    }

    #[test]
    fn run_colourises_a_dmg_game_on_cgb_in_the_configured_gbc_palette() {
        use crate::gb::compat_palettes::{GbcPalette, get_palette_colors_by_id};
        let temp = TempDir::new().expect("create temp dir");
        let red = capture_dmg_game_on_cgb(Some(GbcPalette::Red), &temp);

        let chosen = get_palette_colors_by_id(GbcPalette::Red.combination_id().unwrap());
        let expand = |c5: u16| -> u8 {
            let c5 = (c5 & 0x1F) as u8;
            (c5 << 3) | (c5 >> 2)
        };
        let red_colours: std::collections::BTreeSet<_> = [chosen.bg0, chosen.obj0, chosen.obj1]
            .into_iter()
            .flatten()
            .map(|c| (expand(c), expand(c >> 5), expand(c >> 10)))
            .collect();
        let colours = distinct_colours(&red);
        assert!(colours.len() > 1, "a blank capture proves nothing");
        assert!(
            colours.is_subset(&red_colours),
            "non-Red colours: {colours:?}"
        );
    }

    #[test]
    fn run_colourises_a_dmg_game_on_cgb_with_auto_when_no_gbc_palette_is_configured() {
        use crate::gb::compat_palettes::GbcPalette;
        let temp = TempDir::new().expect("create temp dir");
        let unset = capture_dmg_game_on_cgb(None, &temp);
        let auto = capture_dmg_game_on_cgb(Some(GbcPalette::Auto), &temp);
        let red = capture_dmg_game_on_cgb(Some(GbcPalette::Red), &temp);
        assert_eq!(unset, auto);
        assert_ne!(unset, red);
    }

    // --- per-system capture ---
    //
    // The runner asks the console for its dimensions, so a capture that assumed
    // one system's resolution would silently produce wrong-sized images for the
    // others. Expected values are the documented hardware resolutions rather
    // than the crate's own constants, which would make the assertion circular.

    /// Capture `rom` for [`DEFAULT_CAPTURE_FRAMES`] frames and return the PNG's
    /// `(width, height)`.
    ///
    /// Also asserts the image is not a single flat colour. Dimensions alone
    /// would pass on an all-black frame, which is what a silently failed load
    /// or a capture that never advanced a frame would produce.
    ///
    /// The frame count matters: dmg-acid2 still renders a blank screen at 30
    /// frames and only draws by 60, so a shorter capture would assert against
    /// nothing. 60 is also the default `--frames`, so these exercise what a
    /// user gets by default.
    fn captured_dimensions(rom: &str, temp: &TempDir) -> (u32, u32) {
        let output = temp.path().join("shot.png");
        run(
            &make_app_context(),
            rom,
            &capture_to(&output, DEFAULT_CAPTURE_FRAMES),
        )
        .unwrap_or_else(|err| panic!("capture of {rom} should succeed: {err:?}"));

        let (width, height, rgb) = decode_png(&output);
        assert_eq!(
            rgb.len() as u32,
            width * height * 3,
            "RGB buffer should match the header dimensions"
        );

        // A linear scan rather than collecting every pixel into a set: this
        // only needs "is any pixel different from the first", which
        // short-circuits on the second pixel for a rendered frame instead of
        // hashing ~60k entries per test.
        let mut pixels = rgb.as_chunks::<3>().0.iter();
        let first = pixels.next().expect("capture should not be empty");
        assert!(
            pixels.any(|pixel| pixel != first),
            "{rom} captured a single flat colour, so nothing was rendered"
        );

        (width, height)
    }

    #[test]
    fn captures_a_nes_rom_at_256x240() {
        let temp = TempDir::new().expect("create temp dir");
        let dimensions = captured_dimensions("roms/nes/rainwarrior/color_test.nes", &temp);
        assert_eq!(dimensions, (256, 240));
    }

    #[test]
    fn captures_a_game_boy_rom_at_160x144() {
        let temp = TempDir::new().expect("create temp dir");
        let dimensions = captured_dimensions("roms/gb/automated_tests/acid/dmg-acid2.gb", &temp);
        assert_eq!(dimensions, (160, 144));
    }

    #[test]
    fn captures_a_gba_rom_at_240x160() {
        let temp = TempDir::new().expect("create temp dir");
        let dimensions = captured_dimensions(
            "roms/gba/automated_tests/armwrestler/armwrestler.gba",
            &temp,
        );
        assert_eq!(dimensions, (240, 160));
    }

    #[test]
    fn captures_an_snes_rom_at_256x224() {
        let temp = TempDir::new().expect("create temp dir");
        let dimensions =
            captured_dimensions("roms/snes/automated_tests/blargg_apu/test_speed.smc", &temp);
        assert_eq!(dimensions, (256, 224));
    }

    #[test]
    fn run_is_deterministic_across_runs() {
        // Given the same ROM and frame count captured twice
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let first = temp.path().join("first.png");
        let second = temp.path().join("second.png");

        // When both captures run
        run(&make_app_context(), &rom, &capture_to(&first, 3)).expect("first capture");
        run(&make_app_context(), &rom, &capture_to(&second, 3)).expect("second capture");

        // Then the bytes are identical -- the whole point of the mode is that a
        // script can diff captures across builds
        assert_eq!(
            std::fs::read(&first).expect("read first"),
            std::fs::read(&second).expect("read second"),
        );
    }

    #[test]
    fn run_creates_missing_output_directories() {
        // Given an output path whose parent directories do not exist
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let output = temp.path().join("nested").join("shot.png");

        // When the capture runs
        run(&make_app_context(), &rom, &capture_to(&output, 1)).expect("capture should succeed");

        // Then the directories were created rather than the run failing
        assert!(output.exists(), "expected {} to exist", output.display());
    }

    #[test]
    fn run_reports_a_missing_rom_file() {
        // Given a ROM path that does not exist
        let temp = TempDir::new().expect("create temp dir");
        let missing = temp.path().join("nope.nes");
        let output = temp.path().join("shot.png");

        // When the capture runs
        let error = run(
            &make_app_context(),
            &missing.to_string_lossy(),
            &capture_to(&output, 1),
        )
        .expect_err("missing ROM should be reported");

        // Then the failure is the player's sentence, and nothing was written
        assert_eq!(text_of(&error), "The file couldn't be read.");
        assert!(!output.exists(), "no PNG should be written on failure");
    }

    #[test]
    fn run_reports_an_unwritable_output_path() {
        // Given an output path whose parent is a regular file
        let temp = TempDir::new().expect("create temp dir");
        let rom = write_nes_rom(&temp);
        let blocker = temp.path().join("blocker");
        std::fs::write(&blocker, b"not a directory").expect("write blocker");
        let output = blocker.join("shot.png");

        // When the capture runs
        let error = run(&make_app_context(), &rom, &capture_to(&output, 1))
            .expect_err("unwritable output should be reported");

        // Then the write failure is surfaced rather than panicking
        assert!(
            text_of(&error).contains("shot.png") || text_of(&error).contains("blocker"),
            "expected the output path in {error:?}"
        );
    }
}
