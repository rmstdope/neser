use crate::platform::app_context::AppContext;
use crate::platform::config::RamInitMode;
use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::console::config::SnesHardware;
use crate::snes::dsp::{self, DspChip};
use crate::snes::input::{InputPorts, SnesButton, SnesControllerType};
use std::path::Path;
use std::path::PathBuf;

pub(crate) const MARKER_ADDR: u32 = 0x7E_1FF0;
pub(crate) const MARKER_MAGIC: [u8; 4] = *b"NSER";
/// Start of the fixture result block: the WRAM bytes immediately behind the
/// 5-byte marker, always captured into [`RunResult::result_bytes`]. Fixtures
/// that need to hand a *measurement* (rather than a pass/fail verdict) back to
/// the Rust test write it here; fixtures that don't simply leave it zeroed.
pub(crate) const RESULT_ADDR: u32 = MARKER_ADDR + 5;
/// Size of the result block: everything from [`RESULT_ADDR`] up to the end of
/// the `$7E:1FFx` line the marker lives on.
pub(crate) const RESULT_LEN: usize = 11;
pub(crate) const PASS_STATUS: u8 = 0x01;
pub(crate) const FAIL_STATUS: u8 = 0x02;
pub(crate) const PASS_IDLE_PC: u16 = 0x8100;
pub(crate) const FAIL_IDLE_PC: u16 = 0x8110;
pub(crate) const TIMEOUT_IDLE_PC: u16 = 0x8120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunOracle {
    Marker,
    BusByte {
        addr: u32,
        pass_value: u8,
        fail_value: u8,
    },
    /// Run to a fixed frame, then compare the rendered screen CRC32 against a
    /// human-approved golden value. Used for blargg-style ROMs that only report
    /// pass/fail by drawing text to the screen.
    ScreenCrc {
        frames: u32,
        expected_crc: u32,
    },
}

/// A mouse button on a scripted SNES Mouse device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseButton {
    Left,
    Right,
}

/// The device change a scripted [`InputEvent`] applies. `port` is 0 for
/// controller port 1 and 1 for controller port 2, matching the `Snes`
/// input-injection APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputAction {
    /// A standard-pad button edge.
    Button {
        port: u8,
        button: SnesButton,
        pressed: bool,
    },
    /// Relative SNES Mouse motion in host-space units.
    MouseDelta { port: u8, dx: i16, dy: i16 },
    /// An SNES Mouse button edge.
    MouseButton {
        port: u8,
        button: MouseButton,
        pressed: bool,
    },
    /// Super Scope aim position in screen-pixel space.
    SuperScopePosition { port: u8, x: i16, y: i16 },
    /// Super Scope trigger (fire) button edge.
    SuperScopeTrigger { port: u8, pressed: bool },
    /// Super Scope cursor button edge.
    SuperScopeCursor { port: u8, pressed: bool },
    /// Super Scope turbo switch edge.
    SuperScopeTurbo { port: u8, pressed: bool },
    /// Super Scope pause button edge.
    SuperScopePause { port: u8, pressed: bool },
}

/// A scripted input change, applied once the runner's completed-frame
/// counter reaches `frame`: the device state is set before any tick of the
/// following frame executes, so the change is picked up by the auto-joypad
/// read ($4218-$421B) at most one frame later (the frame counter advances at
/// VBlank entry, slightly before the auto-joypad latch dot, so exact pickup
/// depends on where the CPU instruction boundary falls). Events sharing a
/// frame stamp are applied in list order as one atomic update before any
/// tick runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InputEvent {
    pub frame: u32,
    pub action: InputAction,
}

impl InputEvent {
    /// A controller-port-1 standard-pad button edge — the shape every
    /// pre-existing scripted suite uses.
    pub(crate) const fn button(frame: u32, button: SnesButton, pressed: bool) -> Self {
        Self {
            frame,
            action: InputAction::Button {
                port: 0,
                button,
                pressed,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunConfig<'a> {
    pub max_ticks: u64,
    pub max_frames: u32,
    /// If set, a soft CPU reset is triggered every time the PC reaches this address. Some
    /// blargg SPC/APU ROMs (e.g. `timer_at_power_reset.smc`) signal "please reset now" by
    /// jumping into zeroed-out low WRAM ($0000), which the real test rig/hardware answers
    /// with a physical reset button press; this models that handshake for automated runs.
    pub reset_on_pc_trap: Option<u16>,
    /// Scripted input edges, sorted by [`InputEvent::frame`] (ascending;
    /// validated at run start). Used to drive interactive test ROMs (e.g.
    /// byuu's `test_oam` menu) deterministically.
    pub input_script: &'a [InputEvent],
    /// Device connected to controller port 1 (default: standard pad).
    pub controller_port1: SnesControllerType,
    /// Device connected to controller port 2 (default: standard pad).
    pub controller_port2: SnesControllerType,
    /// Video-timing override. `None` (the default) leaves the region to
    /// auto-detection from the cartridge header country, matching what a
    /// frontend does when `snes-hardware` is not configured.
    pub hardware: Option<SnesHardware>,
    /// Power-on RAM pattern. Defaults to [`RamInitMode::Zero`] -- *not* the
    /// platform default, which is [`RamInitMode::Random`] on native. Every
    /// committed screen CRC in this suite was approved against a zero-filled
    /// power-on, and ROMs that display uninitialised WRAM (`test_dmatiming`,
    /// #3128) would otherwise be measuring the RNG rather than the emulator.
    pub ram_init_mode: RamInitMode,
    /// If set to `(frame, hardware)`, the run is carried across a save state:
    /// when `frame` frames have completed, the console's state is saved, a
    /// fresh console configured for `hardware` loads the same ROM and restores
    /// that state, and the run continues on it. Proves a save state survives a
    /// change of the `snes-hardware` setting between save and load.
    pub save_state_restore: Option<(u32, SnesHardware)>,
    /// A DSP firmware image, and its chip, handed to the console before the ROM loads, as the
    /// browser version does; tests use synthetic firmware, never Nintendo's, and the run
    /// treats that image as the chip's genuine dump.
    pub dsp_firmware: Option<(DspChip, &'a [u8])>,
}

impl<'a> RunConfig<'a> {
    pub(crate) const fn new(max_ticks: u64, max_frames: u32) -> Self {
        Self {
            max_ticks,
            max_frames,
            reset_on_pc_trap: None,
            input_script: &[],
            controller_port1: SnesControllerType::Standard,
            controller_port2: SnesControllerType::Standard,
            hardware: None,
            ram_init_mode: RamInitMode::Zero,
            save_state_restore: None,
            dsp_firmware: None,
        }
    }

    /// Supplies a DSP firmware image (see [`RunConfig::dsp_firmware`]).
    pub(crate) const fn with_dsp_firmware(mut self, chip: DspChip, image: &'a [u8]) -> Self {
        self.dsp_firmware = Some((chip, image));
        self
    }

    /// Carries the run across a save state onto a console configured for
    /// `hardware` once `frame` frames have completed (see
    /// [`RunConfig::save_state_restore`]).
    pub(crate) const fn with_save_state_restore(
        mut self,
        frame: u32,
        hardware: SnesHardware,
    ) -> Self {
        self.save_state_restore = Some((frame, hardware));
        self
    }

    /// Overrides the power-on RAM pattern (see [`RunConfig::ram_init_mode`]).
    /// Only for tests that deliberately exercise a non-zero power-on; anything
    /// asserting a screen CRC must keep the default.
    pub(crate) const fn with_ram_init_mode(mut self, mode: RamInitMode) -> Self {
        self.ram_init_mode = mode;
        self
    }

    /// Forces the video-timing region, as `--snes-hardware` / `snes-hardware`
    /// does for a frontend. Overrides the cartridge header's country code.
    pub(crate) const fn with_hardware(mut self, hardware: SnesHardware) -> Self {
        self.hardware = Some(hardware);
        self
    }

    /// Selects the devices connected to controller ports 1 and 2.
    pub(crate) const fn with_controller_ports(
        mut self,
        port1: SnesControllerType,
        port2: SnesControllerType,
    ) -> Self {
        self.controller_port1 = port1;
        self.controller_port2 = port2;
        self
    }

    /// Enables the reset-on-PC-trap handshake (see [`RunConfig::reset_on_pc_trap`]).
    pub(crate) const fn with_reset_on_pc_trap(mut self, trap_pc: u16) -> Self {
        self.reset_on_pc_trap = Some(trap_pc);
        self
    }

    /// Attaches a scripted controller-1 input sequence (see
    /// [`RunConfig::input_script`]).
    pub(crate) const fn with_input_script(mut self, script: &'a [InputEvent]) -> Self {
        self.input_script = script;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunExitReason {
    PassMarker,
    FailMarker,
    TickLimit,
    FrameLimit,
    /// The screen-CRC oracle reached its target frame and compared the screen.
    ScreenCrcFrame,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunResult {
    pub passed: bool,
    pub exit_reason: RunExitReason,
    pub ticks: u64,
    pub frames: u32,
    pub pc: u16,
    pub marker: [u8; 5],
    /// The [`RESULT_LEN`] WRAM bytes at [`RESULT_ADDR`], captured when the run
    /// ends. Lets a fixture return a measurement (e.g. a 16-bit counter) that
    /// the Rust test asserts on, instead of hiding the number behind a
    /// pass/fail marker.
    pub result_bytes: [u8; RESULT_LEN],
    /// Active PPU output dimensions at the end of the run: 512x448 once a fixture
    /// enables hi-res/interlace, 256x224 otherwise. Not a reliable overscan indicator:
    /// `screen_snapshot_rgb` crops to a window of this same size regardless of overscan,
    /// but shifts the window's starting row by `OVERSCAN_CROP_TOP` (7, or 14 in hi-res)
    /// when overscan is on, so the same dimensions can carry different content -- see
    /// `overscan_239_enabled`.
    pub screen_dimensions: (u32, u32),
    pub screen_crc32: u32,
    /// Whether the PPU's SETINI overscan bit (`$2133` bit 2) was set at the end of the
    /// run. `screen_dimensions`/`screen_crc32` are not a reliable substitute: overscan
    /// shifts `screen_snapshot_rgb`'s crop window down without changing its size, so
    /// whether that shift changes the CRC depends on the source content -- content with
    /// no row-to-row variation in the shifted band (e.g. hdrvtest's vertical colorbars)
    /// hashes identically either way. Assert on this field directly when a test needs to
    /// know overscan was actually engaged, independent of content.
    pub overscan_239_enabled: bool,
    /// The frame duration the console the run ended on asks its frontend to
    /// pace at (`Emulator::target_frame_duration`), so a test can check the
    /// pacing follows the region -- including after
    /// [`RunConfig::with_save_state_restore`] moved the run to another console.
    pub frame_duration: std::time::Duration,
    /// Final RGB888 frame (row-major, dimensions matching `screen_dimensions`, the same
    /// layout as `Snes::screen_snapshot`), for tests that need to assert on pixels rather than on a
    /// golden CRC. Populated only when the [`RunOracle::ScreenCrc`] oracle actually reached
    /// its target frame, so the marker/bus-byte suites pay no allocation -- a ScreenCrc run
    /// that instead hits the tick limit carries `None`.
    pub screen_rgb: Option<Vec<u8>>,
    pub capture_path: Option<PathBuf>,
}

pub(crate) fn run_rom(rom: &[u8], name: &str, config: RunConfig) -> RunResult {
    run_rom_with_oracle_and_capture(
        rom,
        name,
        "rom_runner",
        config,
        RunOracle::Marker,
        std::env::var_os("NESER_CAPTURE_SCREEN").is_some(),
        &mut |_, _| {},
    )
}

/// `suite` names the calling integration-test module (e.g. `"blargg_apu_tests"`)
/// and is used only to namespace `NESER_CAPTURE_SCREEN` PNG output under
/// `target/snes_test_captures/<suite>/` so captures from different ROM suites
/// don't collide or land in one flat directory.
pub(crate) fn run_rom_with_oracle(
    rom: &[u8],
    name: &str,
    suite: &str,
    config: RunConfig,
    oracle: RunOracle,
) -> RunResult {
    run_rom_with_oracle_and_capture(
        rom,
        name,
        suite,
        config,
        oracle,
        std::env::var_os("NESER_CAPTURE_SCREEN").is_some(),
        &mut |_, _| {},
    )
}

/// Reads `root/file`, runs it with the screen-CRC oracle, and asserts it
/// passes at `frames` with `expected_crc`. Shared by ROM suites whose ROMs
/// report pass/fail purely by drawing text to the screen and freezing
/// (blargg- and gilyon-style test ROMs). See [`run_rom_with_oracle`] for
/// what `suite` is used for.
pub(crate) fn assert_rom_screen_crc(
    root: &str,
    file: &str,
    suite: &str,
    frames: u32,
    expected_crc: u32,
    config: RunConfig,
) {
    let path = Path::new(root).join(file);
    let rom = std::fs::read(&path)
        .unwrap_or_else(|err| panic!("failed to read ROM {}: {err}", path.display()));
    let result = run_rom_with_oracle(
        &rom,
        file,
        suite,
        config,
        RunOracle::ScreenCrc {
            frames,
            expected_crc,
        },
    );
    assert!(
        result.passed && result.exit_reason == RunExitReason::ScreenCrcFrame,
        "{file}: expected screen-CRC PASS at frame {frames}, \
         got crc=0x{:08X} passed={} exit={:?}",
        result.screen_crc32,
        result.passed,
        result.exit_reason
    );
}

/// Runs `rom` once from power-on and returns `(frame, screen CRC32)` for every
/// frame in `frames` (non-empty, strictly ascending). The CRC at each frame is
/// the one a separate [`RunOracle::ScreenCrc`] run to that frame would report,
/// so a ROM that runs without input can be sampled at several frames for the
/// cost of reaching the last. Under `NESER_CAPTURE_SCREEN` every sampled frame
/// writes its own PNG (the file name carries the CRC). Panics naming the
/// frames a run that ended early never reached.
pub(crate) fn run_rom_screen_crcs(
    rom: &[u8],
    name: &str,
    suite: &str,
    config: RunConfig,
    frames: &[u32],
) -> Vec<(u32, u32)> {
    assert!(
        !frames.is_empty() && frames.windows(2).all(|pair| pair[0] < pair[1]),
        "{name}: sample frames must be non-empty and strictly ascending, got {frames:?}"
    );
    let last = *frames.last().expect("checked non-empty above");
    let capture_screen = std::env::var_os("NESER_CAPTURE_SCREEN").is_some();
    let mut samples = Vec::with_capacity(frames.len());
    run_rom_with_oracle_and_capture(
        rom,
        name,
        suite,
        config,
        RunOracle::ScreenCrc {
            frames: last,
            expected_crc: 0,
        },
        false,
        &mut |snes, frame| {
            if frames.contains(&frame) {
                let rgb = snes.screen_snapshot();
                let crc = crate::platform::crc32::crc32(&[&rgb]);
                maybe_write_capture_png(snes, name, suite, crc, capture_screen, &rgb);
                samples.push((frame, crc));
            }
        },
    );
    let missing: Vec<u32> = frames[samples.len()..].to_vec();
    assert!(
        missing.is_empty(),
        "{name}: sample frame(s) {missing:?} were never reached (the run ended first)"
    );
    samples
}

/// Asserts every `(frame, CRC)` sample in `actual` matches `expected`, and on
/// a mismatch panics once, naming each failing frame with both CRCs.
pub(crate) fn assert_screen_crcs(name: &str, expected: &[(u32, u32)], actual: &[(u32, u32)]) {
    assert_eq!(
        expected.iter().map(|(frame, _)| *frame).collect::<Vec<_>>(),
        actual.iter().map(|(frame, _)| *frame).collect::<Vec<_>>(),
        "{name}: sampled frames differ from the expected ones"
    );
    let failures: Vec<String> = expected
        .iter()
        .zip(actual)
        .filter(|(want, got)| want.1 != got.1)
        .map(|((frame, want), (_, got))| {
            format!("frame {frame}: expected 0x{want:08X}, got 0x{got:08X}")
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{name}: rendered screen no longer matches the approved golden CRC at {}; \
         if this is an intentional rendering change, re-approve the golden per \
         README-SNES.md",
        failures.join("; ")
    );
}

fn run_rom_with_capture(
    rom: &[u8],
    name: &str,
    config: RunConfig,
    capture_screen: bool,
) -> RunResult {
    run_rom_with_oracle_and_capture(
        rom,
        name,
        "rom_runner",
        config,
        RunOracle::Marker,
        capture_screen,
        &mut |_, _| {},
    )
}

/// The loaded game's controller ports, which a scripted input event feeds.
fn ports(snes: &mut Snes) -> &mut InputPorts {
    snes.input_ports_mut()
        .expect("the runner loads a game before scripting input")
}

/// A console configured as `config` asks, with `hardware` as its
/// `snes-hardware` setting, with `rom` loaded.
fn runner_console(
    rom: &[u8],
    name: &str,
    config: &RunConfig,
    hardware: Option<SnesHardware>,
) -> Snes {
    let mut app_config = crate::snes::test_support::snes_test_config();
    app_config.snes.controller_port1 = config.controller_port1;
    app_config.snes.controller_port2 = config.controller_port2;
    app_config.snes.hardware = hardware;
    app_config.frontend.ram_init_mode = config.ram_init_mode;
    let mut snes = Snes::new(AppContext::new_with_config(app_config));
    if let Some((chip, image)) = config.dsp_firmware {
        let name = chip.message_file();
        snes.set_firmware_table_for_test(dsp::test_table(&[(chip, name, image)]));
        snes.set_dsp_firmware(chip, image)
            .unwrap_or_else(|problem| panic!("{} firmware refused: {problem:?}", chip.label()));
    }
    snes.load_rom(rom, name)
        .unwrap_or_else(|err| panic!("failed to load SNES runner ROM {name}: {err}"));
    snes
}

#[allow(clippy::too_many_arguments)]
fn run_rom_with_oracle_and_capture(
    rom: &[u8],
    name: &str,
    suite: &str,
    config: RunConfig,
    oracle: RunOracle,
    capture_screen: bool,
    on_frame: &mut dyn FnMut(&Snes, u32),
) -> RunResult {
    init_tracing_from_env();

    let mut snes = runner_console(rom, name, &config, config.hardware);

    let script = config.input_script;
    assert!(
        script.windows(2).all(|pair| pair[0].frame <= pair[1].frame),
        "input_script must be sorted by frame (ascending) for {name}"
    );
    assert!(
        config.max_frames == 0
            || script
                .last()
                .is_none_or(|event| event.frame < config.max_frames),
        "input_script for {name} has an event at frame {} that can never fire \
         (max_frames is {})",
        script.last().map(|event| event.frame).unwrap_or(0),
        config.max_frames
    );

    let mut ticks = 0u64;
    let mut frames = 0u32;
    let mut resets_triggered = 0u32;
    let mut next_input = 0usize;
    const MAX_AUTO_RESETS: u32 = 16;

    loop {
        while next_input < script.len() && script[next_input].frame <= frames {
            let event = script[next_input];
            match event.action {
                InputAction::Button {
                    port,
                    button,
                    pressed,
                } => {
                    snes.set_button(port, crate::snes::input::button_to_id(button), pressed);
                }
                InputAction::MouseDelta { port, dx, dy } => {
                    ports(&mut snes).add_mouse_delta(port, dx, dy);
                }
                InputAction::MouseButton {
                    port,
                    button,
                    pressed,
                } => match button {
                    MouseButton::Left => ports(&mut snes).set_mouse_left_button(port, pressed),
                    MouseButton::Right => ports(&mut snes).set_mouse_right_button(port, pressed),
                },
                InputAction::SuperScopePosition { port, x, y } => {
                    ports(&mut snes).set_superscope_position(port, x, y);
                }
                InputAction::SuperScopeTrigger { port, pressed } => {
                    ports(&mut snes).set_superscope_trigger(port, pressed);
                }
                InputAction::SuperScopeCursor { port, pressed } => {
                    ports(&mut snes).set_superscope_cursor(port, pressed);
                }
                InputAction::SuperScopeTurbo { port, pressed } => {
                    ports(&mut snes).set_superscope_turbo(port, pressed);
                }
                InputAction::SuperScopePause { port, pressed } => {
                    ports(&mut snes).set_superscope_pause(port, pressed);
                }
            }
            next_input += 1;
        }

        if let Some(trap_pc) = config.reset_on_pc_trap
            && snes.cpu_pc_for_tests() == Some(trap_pc)
            && resets_triggered < MAX_AUTO_RESETS
        {
            snes.reset(true);
            resets_triggered += 1;
            continue;
        }

        let step_ticks = u64::from(snes.run_tick());
        ticks = ticks.saturating_add(step_ticks);

        if snes.is_ready_to_render() {
            frames = frames.saturating_add(1);
            snes.clear_ready_to_render();
            if let Some((restore_frame, hardware)) = config.save_state_restore
                && frames == restore_frame
            {
                let state = snes
                    .save_state_bytes()
                    .unwrap_or_else(|err| panic!("{name}: save state failed: {err}"));
                snes = runner_console(rom, name, &config, Some(hardware));
                snes.load_state_bytes(&state)
                    .unwrap_or_else(|err| panic!("{name}: state restore failed: {err}"));
            }
            on_frame(&snes, frames);
        }

        let pc = snes.cpu_pc_for_tests().unwrap_or(0);
        let marker = read_marker(&snes);
        if let Some((exit_reason, passed)) = evaluate_oracle(&snes, oracle, pc, marker, frames) {
            return finish_result(
                &snes,
                name,
                suite,
                exit_reason,
                passed,
                ticks,
                frames,
                pc,
                marker,
                capture_screen,
            );
        }

        if config.max_frames != 0 && frames >= config.max_frames {
            return finish_result(
                &snes,
                name,
                suite,
                RunExitReason::FrameLimit,
                false,
                ticks,
                frames,
                pc,
                marker,
                capture_screen,
            );
        }

        if config.max_ticks != 0 && ticks >= config.max_ticks {
            return finish_result(
                &snes,
                name,
                suite,
                RunExitReason::TickLimit,
                false,
                ticks,
                frames,
                pc,
                marker,
                capture_screen,
            );
        }
    }
}

fn evaluate_oracle(
    snes: &Snes,
    oracle: RunOracle,
    pc: u16,
    marker: [u8; 5],
    frames: u32,
) -> Option<(RunExitReason, bool)> {
    match oracle {
        RunOracle::Marker if marker[..4] == MARKER_MAGIC => match (marker[4], pc) {
            (PASS_STATUS, PASS_IDLE_PC) => Some((RunExitReason::PassMarker, true)),
            (FAIL_STATUS, FAIL_IDLE_PC) => Some((RunExitReason::FailMarker, false)),
            _ => None,
        },
        RunOracle::BusByte {
            addr,
            pass_value,
            fail_value,
        } => {
            let value = snes.read_bus_for_debugger_for_tests(addr).unwrap_or(0);
            match (value, pc) {
                (v, PASS_IDLE_PC) if v == pass_value => Some((RunExitReason::PassMarker, true)),
                (v, FAIL_IDLE_PC) if v == fail_value => Some((RunExitReason::FailMarker, false)),
                _ => None,
            }
        }
        RunOracle::ScreenCrc {
            frames: target_frames,
            expected_crc,
        } if frames >= target_frames => {
            let actual_crc = snes.screen_crc32();
            Some((RunExitReason::ScreenCrcFrame, actual_crc == expected_crc))
        }
        _ => None,
    }
}

fn read_marker(snes: &Snes) -> [u8; 5] {
    std::array::from_fn(|offset| {
        snes.read_bus_for_debugger_for_tests(MARKER_ADDR + offset as u32)
            .unwrap_or(0)
    })
}

fn read_result_block(snes: &Snes) -> [u8; RESULT_LEN] {
    std::array::from_fn(|offset| {
        snes.read_bus_for_debugger_for_tests(RESULT_ADDR + offset as u32)
            .unwrap_or(0)
    })
}

#[allow(clippy::too_many_arguments)]
fn finish_result(
    snes: &Snes,
    name: &str,
    suite: &str,
    exit_reason: RunExitReason,
    passed: bool,
    ticks: u64,
    frames: u32,
    pc: u16,
    marker: [u8; 5],
    capture_screen: bool,
) -> RunResult {
    // A single snapshot serves all three consumers: the golden CRC, the optional PNG
    // capture, and `screen_rgb`. `Snes::screen_crc32` is defined as crc32 over exactly
    // these bytes -- an invariant pinned by
    // `snes::console::snes::tests::screen_crc32_matches_snapshot_crc` -- so deriving the
    // CRC from them here cannot drift from the golden's definition.
    let rgb = snes.screen_snapshot();
    let screen_crc32 = crate::platform::crc32::crc32(&[&rgb]);
    let capture_path =
        maybe_write_capture_png(snes, name, suite, screen_crc32, capture_screen, &rgb);
    let screen_rgb = (exit_reason == RunExitReason::ScreenCrcFrame).then_some(rgb);

    RunResult {
        passed,
        exit_reason,
        ticks,
        frames,
        pc,
        marker,
        result_bytes: read_result_block(snes),
        screen_dimensions: (snes.screen_width(), snes.screen_height()),
        screen_crc32,
        overscan_239_enabled: snes
            .overscan_239_enabled_for_tests()
            .expect("finish_result is only called after a ROM has been loaded"),
        frame_duration: snes.target_frame_duration(),
        screen_rgb,
        capture_path,
    }
}

fn maybe_write_capture_png(
    snes: &Snes,
    name: &str,
    suite: &str,
    crc: u32,
    capture_screen: bool,
    rgb: &[u8],
) -> Option<PathBuf> {
    if !capture_screen || capture_is_disabled_for_fixture(name) {
        return None;
    }

    let path = capture_output_path(suite, &capture_stem(name), crc);
    crate::platform::png_utils::write_rgb_png(
        &path,
        rgb,
        snes.screen_width(),
        snes.screen_height(),
    )
    .expect("capture PNG should be written");
    Some(path)
}

fn capture_is_disabled_for_fixture(name: &str) -> bool {
    let stem = Path::new(name).file_stem().and_then(|stem| stem.to_str());

    // The Super Scope input fixtures (#2890) render nothing meaningful; disable
    // captures for the whole `super-scope-*` family by prefix.
    if stem.is_some_and(|stem| stem.starts_with("super-scope-")) {
        return true;
    }

    // The multitap input fixtures (#2891) render nothing meaningful either.
    if stem.is_some_and(|stem| stem.starts_with("multitap-")) {
        return true;
    }

    matches!(
        stem,
        Some("bus-byte-pass")
            | Some("fail")
            | Some("input-mouse-delta")
            | Some("input-mouse-id")
            | Some("input-mouse-left")
            | Some("input-mouse-right")
            | Some("input-port2-press")
            | Some("input-script-none")
            | Some("input-script-press")
            | Some("input-script-release")
            | Some("input-script-unsorted")
            | Some("mouse-clamp")
            | Some("mouse-example-sequence")
            | Some("mouse-identify")
            | Some("mouse-port2")
            | Some("mouse-speed-cycle")
            | Some("pad-auto-matches-serial")
            | Some("pad-example-sequence")
            | Some("pad-serial-order")
            | Some("pad-strobe-semantics")
            | Some("pad2-serial-order")
            | Some("pass")
            | Some("screen-crc-match")
            | Some("screen-crc-mismatch")
            | Some("screen-crc-probe")
            | Some("timeout")
    )
}

fn capture_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("snes_rom");

    stem.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Enable tracing for a headless suite run from the environment, so a ROM can be traced
/// without a frontend: `NESER_TRACE_CPU=2 NESER_TRACE_FROM=.. NESER_TRACE_TO=.. cargo test
/// <test> -- --ignored --nocapture`. This is the SNES counterpart of the NES runner's
/// `init_tracing_from_env`, and the mechanism used to diff NESER's bus trace against a
/// reference emulator's over a master-clock window (#3050).
fn init_tracing_from_env() {
    if let Some(tracing) = tracing_from_env_vars(|key| std::env::var(key).ok()) {
        crate::platform::debugging::init_tracing(tracing);
    }
}

/// Build a [`Tracing`] config from `NESER_TRACE_*` variables, or `None` when no subsystem
/// level is requested. Split from [`init_tracing_from_env`] so the parsing is testable
/// without mutating process-wide environment state.
///
/// Each subsystem level is independent: `NESER_TRACE_CPU` alone is enough. The clock bounds
/// only narrow an already-requested trace, so setting them on their own does nothing.
fn tracing_from_env_vars(
    var: impl Fn(&str) -> Option<String>,
) -> Option<crate::platform::debugging::Tracing> {
    use crate::platform::debugging::Tracing;

    let level = |key: &str| var(key).map(|value| value.parse::<u8>().unwrap_or(1));
    let cpu = level("NESER_TRACE_CPU");
    let ppu = level("NESER_TRACE_PPU");
    let apu = level("NESER_TRACE_APU");
    if cpu.is_none() && ppu.is_none() && apu.is_none() {
        return None;
    }

    let clock = |key: &str| var(key).and_then(|value| value.parse::<u64>().ok());
    Some(Tracing {
        enabled: true,
        cpu: cpu.unwrap_or(0),
        ppu: Tracing::clamp_ppu_level(ppu.unwrap_or(0)),
        apu: apu.unwrap_or(0),
        clock_from: clock("NESER_TRACE_FROM"),
        clock_to: clock("NESER_TRACE_TO"),
        ..Tracing::default()
    })
}

pub(crate) fn capture_output_path(suite: &str, stem: &str, crc: u32) -> PathBuf {
    PathBuf::from("target/snes_test_captures")
        .join(suite)
        .join(format!("{stem}_crc_{crc:08X}.png"))
}

#[cfg(test)]
mod env_tracing_tests {
    use super::tracing_from_env_vars;
    use std::collections::HashMap;

    fn from(pairs: &[(&str, &str)]) -> Option<crate::platform::debugging::Tracing> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        tracing_from_env_vars(|key| map.get(key).cloned())
    }

    #[test]
    fn no_trace_env_vars_leaves_tracing_uninitialised() {
        assert_eq!(from(&[]), None);
        assert_eq!(from(&[("NESER_CAPTURE_SCREEN", "1")]), None);
    }

    #[test]
    fn each_subsystem_level_is_honoured_on_its_own() {
        let cpu = from(&[("NESER_TRACE_CPU", "2")]).expect("cpu level alone must enable tracing");
        assert!(cpu.enabled);
        assert_eq!(cpu.cpu, 2);
        assert_eq!(cpu.ppu, 0);

        let ppu = from(&[("NESER_TRACE_PPU", "3")]).expect("ppu level alone must enable tracing");
        assert_eq!(ppu.cpu, 0);
        assert_eq!(ppu.ppu, 3);
    }

    #[test]
    fn a_valueless_level_defaults_to_one_and_ppu_is_capped() {
        assert_eq!(from(&[("NESER_TRACE_CPU", "")]).unwrap().cpu, 1);
        assert_eq!(from(&[("NESER_TRACE_CPU", "nonsense")]).unwrap().cpu, 1);
        assert_eq!(from(&[("NESER_TRACE_PPU", "9")]).unwrap().ppu, 5);
    }

    #[test]
    fn clock_bounds_are_read_from_the_env() {
        let tracing = from(&[
            ("NESER_TRACE_CPU", "2"),
            ("NESER_TRACE_FROM", "1000"),
            ("NESER_TRACE_TO", "2000"),
        ])
        .expect("tracing must be enabled");
        assert_eq!(tracing.clock_from, Some(1000));
        assert_eq!(tracing.clock_to, Some(2000));
    }

    #[test]
    fn clock_bounds_alone_do_not_enable_tracing() {
        assert_eq!(from(&[("NESER_TRACE_FROM", "1000")]), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::integration_tests::fixture_rom::FixtureRom;

    fn pass_marker_rom() -> Vec<u8> {
        fixture_rom(Some(PASS_STATUS), PASS_IDLE_PC)
    }

    fn fail_marker_rom() -> Vec<u8> {
        fixture_rom(Some(FAIL_STATUS), FAIL_IDLE_PC)
    }

    fn timeout_rom() -> Vec<u8> {
        fixture_rom(None, TIMEOUT_IDLE_PC)
    }

    fn pass_bus_byte_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        write_lorom_header(&mut rom);

        let mut cursor = 0usize;
        emit_write_long(&mut rom, &mut cursor, 0x7E_1FE0, PASS_STATUS);
        emit_jmp_abs(&mut rom, &mut cursor, PASS_IDLE_PC);
        write_idle_loop(&mut rom, PASS_IDLE_PC);
        rom
    }

    fn fixture_rom(status: Option<u8>, idle_pc: u16) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        write_lorom_header(&mut rom);

        let mut cursor = 0usize;
        if let Some(status) = status {
            for (offset, byte) in MARKER_MAGIC.iter().copied().enumerate() {
                emit_write_long(&mut rom, &mut cursor, MARKER_ADDR + offset as u32, byte);
            }
            emit_write_long(&mut rom, &mut cursor, MARKER_ADDR + 4, status);
        }
        emit_jmp_abs(&mut rom, &mut cursor, idle_pc);
        write_idle_loop(&mut rom, PASS_IDLE_PC);
        write_idle_loop(&mut rom, FAIL_IDLE_PC);
        write_idle_loop(&mut rom, TIMEOUT_IDLE_PC);
        rom
    }

    fn write_lorom_header(rom: &mut [u8]) {
        let header = 0x7FC0;
        let title = b"SNES RUNNER TEST";
        rom[header..header + 21].fill(b' ');
        rom[header..header + title.len()].copy_from_slice(title);
        rom[header + 0x15] = 0x20;
        rom[header + 0x16] = 0x00;
        rom[header + 0x17] = 0x07;
        rom[header + 0x18] = 0x00;
        rom[header + 0x1C] = 0x34;
        rom[header + 0x1D] = 0x12;
        rom[header + 0x1E] = 0xCB;
        rom[header + 0x1F] = 0xED;
        rom[header + 0x3C] = 0x00;
        rom[header + 0x3D] = 0x80;
    }

    fn emit_write_long(rom: &mut [u8], cursor: &mut usize, addr: u32, value: u8) {
        rom[*cursor] = 0xA9; // LDA #imm
        rom[*cursor + 1] = value;
        rom[*cursor + 2] = 0x8F; // STA long
        rom[*cursor + 3] = (addr & 0xFF) as u8;
        rom[*cursor + 4] = ((addr >> 8) & 0xFF) as u8;
        rom[*cursor + 5] = ((addr >> 16) & 0xFF) as u8;
        *cursor += 6;
    }

    fn emit_jmp_abs(rom: &mut [u8], cursor: &mut usize, addr: u16) {
        rom[*cursor] = 0x4C;
        rom[*cursor + 1] = (addr & 0x00FF) as u8;
        rom[*cursor + 2] = (addr >> 8) as u8;
        *cursor += 3;
    }

    fn emit_lda_abs(rom: &mut [u8], cursor: &mut usize, addr: u16) {
        rom[*cursor] = 0xAD;
        rom[*cursor + 1] = (addr & 0x00FF) as u8;
        rom[*cursor + 2] = (addr >> 8) as u8;
        *cursor += 3;
    }

    fn emit_cmp_imm(rom: &mut [u8], cursor: &mut usize, value: u8) {
        rom[*cursor] = 0xC9;
        rom[*cursor + 1] = value;
        *cursor += 2;
    }

    fn emit_bne(rom: &mut [u8], cursor: &mut usize, rel: i8) {
        rom[*cursor] = 0xD0;
        rom[*cursor + 1] = rel as u8;
        *cursor += 2;
    }

    fn emit_pass_marker_and_idle(rom: &mut [u8], cursor: &mut usize) {
        for (offset, byte) in MARKER_MAGIC.iter().copied().enumerate() {
            emit_write_long(rom, cursor, MARKER_ADDR + offset as u32, byte);
        }
        emit_write_long(rom, cursor, MARKER_ADDR + 4, PASS_STATUS);
        emit_jmp_abs(rom, cursor, PASS_IDLE_PC);
        write_idle_loop(rom, PASS_IDLE_PC);
    }

    /// Start button bit in JOY1H ($4219): B Y Select Start Up Down Left Right
    /// from bit 7 down to bit 0.
    const START_BIT_JOY1H: u8 = 0x10;

    /// A ROM that enables auto-joypad reads, polls JOY1H ($4219) until it
    /// equals `expected_joy1h`, then reports PASS via the WRAM marker.
    fn joypad_press_wait_rom(expected_joy1h: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        write_lorom_header(&mut rom);

        let mut cursor = 0usize;
        emit_write_long(&mut rom, &mut cursor, 0x00_4200, 0x01);
        emit_lda_abs(&mut rom, &mut cursor, 0x4219);
        emit_cmp_imm(&mut rom, &mut cursor, expected_joy1h);
        emit_bne(&mut rom, &mut cursor, -7);
        emit_pass_marker_and_idle(&mut rom, &mut cursor);
        rom
    }

    /// Like [`joypad_press_wait_rom`], but after observing the press it also
    /// waits for JOY1H to return to zero (all buttons released) before
    /// reporting PASS, so it can only pass if a release edge is delivered.
    fn joypad_press_release_wait_rom(expected_joy1h: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        write_lorom_header(&mut rom);

        let mut cursor = 0usize;
        emit_write_long(&mut rom, &mut cursor, 0x00_4200, 0x01);
        emit_lda_abs(&mut rom, &mut cursor, 0x4219);
        emit_cmp_imm(&mut rom, &mut cursor, expected_joy1h);
        emit_bne(&mut rom, &mut cursor, -7);
        emit_lda_abs(&mut rom, &mut cursor, 0x4219);
        emit_bne(&mut rom, &mut cursor, -5);
        emit_pass_marker_and_idle(&mut rom, &mut cursor);
        rom
    }

    fn write_idle_loop(rom: &mut [u8], pc: u16) {
        let mut cursor = usize::from(pc - 0x8000);
        emit_jmp_abs(rom, &mut cursor, pc);
    }

    fn short_config() -> RunConfig<'static> {
        RunConfig::new(10_000, 2)
    }

    // ---- Region selection + result-block plumbing (#2888) ------------------

    /// Runs an idle ROM for two full frames and reports how many master clocks
    /// that took. A PAL frame is 312 scanlines against NTSC's 262, so the tick
    /// count is the region-independent way to observe which timing the runner
    /// actually selected -- it needs no PPU register support of its own.
    fn ticks_for_two_frames(rom: &[u8], hardware: Option<SnesHardware>) -> u64 {
        let mut config = RunConfig::new(0, 2);
        if let Some(hardware) = hardware {
            config = config.with_hardware(hardware);
        }
        let result = run_rom(rom, "region.sfc", config);
        assert_eq!(result.exit_reason, RunExitReason::FrameLimit);
        result.ticks
    }

    fn country_rom(country: u8) -> Vec<u8> {
        let mut fixture = FixtureRom::new(b"PAL REGION");
        fixture.country(country);
        fixture.jmp_abs(TIMEOUT_IDLE_PC);
        fixture.build()
    }

    #[test]
    fn pal_hardware_override_stretches_the_frame_beyond_ntsc() {
        let rom = country_rom(0x01);
        let ntsc = ticks_for_two_frames(&rom, Some(SnesHardware::Ntsc));
        let pal = ticks_for_two_frames(&rom, Some(SnesHardware::Pal));
        // 312/262 scanlines = 1.19; allow slack for where the CPU instruction
        // boundary lands relative to the frame edge.
        assert!(
            pal > ntsc * 11 / 10,
            "PAL two-frame ticks ({pal}) should far exceed NTSC ({ntsc})"
        );
    }

    #[test]
    fn header_country_selects_pal_timing_without_a_config_override() {
        let ntsc = ticks_for_two_frames(&country_rom(0x01), None);
        let pal = ticks_for_two_frames(&country_rom(0x02), None);
        assert!(
            pal > ntsc * 11 / 10,
            "Europe (0x02) header should auto-select PAL: pal={pal} ntsc={ntsc}"
        );
    }

    #[test]
    fn config_hardware_override_beats_a_pal_header_country() {
        let forced = ticks_for_two_frames(&country_rom(0x02), Some(SnesHardware::Ntsc));
        let native = ticks_for_two_frames(&country_rom(0x01), Some(SnesHardware::Ntsc));
        assert_eq!(
            forced, native,
            "an explicit NTSC override must ignore the PAL header country"
        );
    }

    #[test]
    fn result_block_is_captured_from_wram_behind_the_marker() {
        let mut fixture = FixtureRom::new(b"RESULT BLOCK");
        for (offset, value) in [0x11u8, 0x22, 0x33].into_iter().enumerate() {
            fixture.write_long(RESULT_ADDR + offset as u32, value);
        }
        fixture.pass_marker_and_idle();
        let result = run_rom(&fixture.build(), "result.sfc", RunConfig::new(0, 4));

        assert!(result.passed, "fixture should pass: {result:?}");
        assert_eq!(&result.result_bytes[..3], &[0x11, 0x22, 0x33]);
        assert!(
            result.result_bytes[3..].iter().all(|byte| *byte == 0),
            "untouched result bytes should stay zero"
        );
    }

    /// The default [`RunConfig`] must pin a zero-filled power-on.
    ///
    /// Every committed screen CRC in this suite was approved against zero-filled
    /// RAM, and since #3128 the SNES core honours `ram_init_mode` -- which
    /// `Config::default()` resolves to [`RamInitMode::Random`] on native
    /// targets. Without the pin the goldens would be measuring the RNG, and
    /// ROMs that display uninitialised WRAM (`test_dmatiming`) would differ from
    /// run to run. That failure mode is intermittent, so this test makes it
    /// deterministic.
    ///
    /// The seeded run is the control: it uses a mode no default can produce, so
    /// the zero assertion cannot be passing against an inert mechanism.
    /// `result_bytes` is [`RESULT_LEN`] bytes of WRAM the fixture never writes.
    #[test]
    fn default_run_config_pins_a_zero_filled_power_on() {
        let rom = pass_marker_rom();

        let pinned = run_rom(&rom, "ram_init_default.sfc", short_config());
        let seeded = run_rom(
            &rom,
            "ram_init_seeded.sfc",
            short_config().with_ram_init_mode(RamInitMode::SeededRandom(12_345)),
        );

        assert!(
            pinned.result_bytes.iter().all(|byte| *byte == 0),
            "the default RunConfig must power on with zero-filled WRAM, or every \
             screen golden in this suite is measuring the RNG (got {:?})",
            pinned.result_bytes
        );
        assert!(
            seeded.result_bytes.iter().any(|byte| *byte != 0),
            "with_ram_init_mode must actually reach the console, otherwise the \
             assertion above proves nothing"
        );
    }

    #[test]
    fn run_result_reports_the_active_screen_dimensions() {
        let result = run_rom(&pass_marker_rom(), "dimensions.sfc", short_config());
        assert_eq!(result.screen_dimensions, (256, 224));
    }

    #[test]
    fn pass_fixture_exits_with_pass_marker_and_diagnostics() {
        let result = run_rom(&pass_marker_rom(), "pass.sfc", short_config());

        assert!(result.passed);
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
        assert_eq!(result.pc, PASS_IDLE_PC);
        assert_eq!(&result.marker[..4], &MARKER_MAGIC);
        assert_eq!(result.marker[4], PASS_STATUS);
        assert!(result.ticks > 0);
        assert!(result.screen_crc32 != 0);
    }

    #[test]
    fn fail_fixture_exits_with_fail_marker_and_diagnostics() {
        let result = run_rom(&fail_marker_rom(), "fail.sfc", short_config());

        assert!(!result.passed);
        assert_eq!(result.exit_reason, RunExitReason::FailMarker);
        assert_eq!(result.pc, FAIL_IDLE_PC);
        assert_eq!(&result.marker[..4], &MARKER_MAGIC);
        assert_eq!(result.marker[4], FAIL_STATUS);
        assert!(result.ticks > 0);
        assert!(result.screen_crc32 != 0);
    }

    #[test]
    fn timeout_fixture_reports_tick_limit_with_diagnostics() {
        let result = run_rom(&timeout_rom(), "timeout.sfc", RunConfig::new(100, 60));

        assert!(!result.passed);
        assert_eq!(result.exit_reason, RunExitReason::TickLimit);
        assert_eq!(result.pc, TIMEOUT_IDLE_PC);
        assert_eq!(result.marker, [0; 5]);
        assert!(result.ticks >= 100);
        assert!(result.screen_crc32 != 0);
    }

    #[test]
    fn frame_limit_is_reported_before_tick_limit_when_frame_budget_is_lower() {
        let result = run_rom(&timeout_rom(), "timeout.sfc", RunConfig::new(u64::MAX, 1));

        assert!(!result.passed);
        assert_eq!(result.exit_reason, RunExitReason::FrameLimit);
        assert_eq!(result.frames, 1);
    }

    #[test]
    fn zero_tick_limit_is_disabled_like_zero_frame_limit() {
        let result = run_rom(&timeout_rom(), "timeout.sfc", RunConfig::new(0, 1));

        assert!(!result.passed);
        assert_eq!(result.exit_reason, RunExitReason::FrameLimit);
        assert_eq!(result.frames, 1);
        assert!(result.ticks > 0);
    }

    #[test]
    fn screen_crc_oracle_exposes_the_final_frame_pixels() {
        // `screen_rgb` is the substitute oracle for vectors that cannot be cross-checked
        // against a reference emulator (see neser_obj_tests' obj-y-wrap structural test).
        let rom = pass_marker_rom();
        let with_pixels = run_rom_with_oracle(
            &rom,
            "screen-rgb-probe.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 0),
            RunOracle::ScreenCrc {
                frames: 3,
                expected_crc: 0xDEAD_BEEF,
            },
        );
        assert_eq!(with_pixels.exit_reason, RunExitReason::ScreenCrcFrame);
        let rgb = with_pixels
            .screen_rgb
            .expect("a ScreenCrc run that reached its frame captures the pixels");
        assert_eq!(rgb.len(), 256 * 224 * 3, "RGB888 at the SNES screen size");

        // Other oracles must not pay for a snapshot they never look at.
        let marker = run_rom(&rom, "screen-rgb-marker.sfc", RunConfig::new(20_000_000, 0));
        assert!(
            marker.screen_rgb.is_none(),
            "non-ScreenCrc runs carry no frame"
        );
    }

    #[test]
    fn screen_crc_oracle_runs_to_target_frame_and_passes_on_matching_crc() {
        let rom = pass_marker_rom();

        // Probe with a deliberately-wrong expected CRC to discover the actual
        // screen CRC at the target frame without hard-coding it.
        let probe = run_rom_with_oracle(
            &rom,
            "screen-crc-probe.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 0),
            RunOracle::ScreenCrc {
                frames: 3,
                expected_crc: 0xDEAD_BEEF,
            },
        );
        assert_eq!(probe.exit_reason, RunExitReason::ScreenCrcFrame);
        assert_eq!(probe.frames, 3);
        assert!(!probe.passed, "probe with a wrong CRC must not pass");
        let actual_crc = probe.screen_crc32;

        // Replaying with the discovered CRC must pass at the same frame.
        let result = run_rom_with_oracle(
            &rom,
            "screen-crc-match.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 0),
            RunOracle::ScreenCrc {
                frames: 3,
                expected_crc: actual_crc,
            },
        );
        assert!(result.passed, "matching CRC must pass");
        assert_eq!(result.exit_reason, RunExitReason::ScreenCrcFrame);
        assert_eq!(result.frames, 3);
        assert_eq!(result.screen_crc32, actual_crc);
    }

    #[test]
    fn screen_crc_oracle_reports_failure_on_crc_mismatch() {
        let result = run_rom_with_oracle(
            &pass_marker_rom(),
            "screen-crc-mismatch.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 0),
            RunOracle::ScreenCrc {
                frames: 2,
                expected_crc: 0x0000_0001,
            },
        );

        assert!(!result.passed);
        assert_eq!(result.exit_reason, RunExitReason::ScreenCrcFrame);
        assert_eq!(result.frames, 2);
    }

    /// A fixture whose screen differs every frame: once per VBlank (polled
    /// through RDNMI `$4210`) it writes the next red level into backdrop
    /// colour CGRAM 0, so a sample taken a frame early or late shows a
    /// different CRC.
    fn backdrop_counter_rom() -> Vec<u8> {
        let mut fixture = FixtureRom::new(b"BACKDROP COUNTER");
        fixture.force_blank_off();
        fixture.ldx_imm(1); // 0 would repeat the power-on black backdrop
        let wait_vblank = fixture.pos();
        fixture.lda_abs(0x4210);
        fixture.and_imm(0x80);
        fixture.beq_to(wait_vblank);
        fixture.store_imm_abs(0x2121, 0);
        fixture.txa();
        fixture.sta_abs(0x2122);
        fixture.store_imm_abs(0x2122, 0);
        fixture.inx();
        fixture.jmp_abs(0x8000 + wait_vblank as u16);
        fixture.build()
    }

    #[test]
    fn screen_crcs_match_single_frame_runs() {
        // One run sampled at several frames must see exactly what a separate
        // power-on run to each frame sees: the multi-frame tests rely on it.
        let rom = backdrop_counter_rom();
        let samples = run_rom_screen_crcs(
            &rom,
            "screen-crc-probe.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 0),
            &[1, 2, 3],
        );
        let single: Vec<(u32, u32)> = [1, 2, 3]
            .into_iter()
            .map(|frames| {
                let result = run_rom_with_oracle(
                    &rom,
                    "screen-crc-probe.sfc",
                    "rom_runner",
                    RunConfig::new(20_000_000, 0),
                    RunOracle::ScreenCrc {
                        frames,
                        expected_crc: 0,
                    },
                );
                assert_eq!(result.exit_reason, RunExitReason::ScreenCrcFrame);
                (frames, result.screen_crc32)
            })
            .collect();
        assert_eq!(samples, single);
        let crcs: Vec<u32> = samples.iter().map(|(_, crc)| *crc).collect();
        assert!(
            crcs[0] != crcs[1] && crcs[1] != crcs[2] && crcs[0] != crcs[2],
            "the fixture must change its screen every frame, got {crcs:08X?}"
        );
    }

    #[test]
    #[should_panic(expected = "frame 7: expected 0x00000002, got 0x00000009")]
    fn assert_screen_crcs_names_every_failing_frame() {
        assert_screen_crcs(
            "demo.sfc",
            &[(5, 0x1), (7, 0x2), (9, 0x3)],
            &[(5, 0x1), (7, 0x9), (9, 0x3)],
        );
    }

    #[test]
    #[should_panic(expected = "frame(s) [3] were never reached")]
    fn screen_crcs_panic_naming_frames_the_run_never_reached() {
        run_rom_screen_crcs(
            &pass_marker_rom(),
            "screen-crc-probe.sfc",
            "rom_runner",
            RunConfig::new(20_000_000, 2),
            &[1, 3],
        );
    }

    #[test]
    fn bus_byte_oracle_can_mark_pass_without_wram_marker() {
        let result = run_rom_with_oracle(
            &pass_bus_byte_rom(),
            "bus-byte-pass.sfc",
            "rom_runner",
            short_config(),
            RunOracle::BusByte {
                addr: 0x7E_1FE0,
                pass_value: PASS_STATUS,
                fail_value: FAIL_STATUS,
            },
        );

        assert!(result.passed);
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
        assert_eq!(result.pc, PASS_IDLE_PC);
        assert_eq!(result.marker, [0; 5]);
    }

    #[test]
    fn scripted_press_edge_reaches_the_rom_via_auto_joypad() {
        let script = [InputEvent::button(5, SnesButton::Start, true)];
        let result = run_rom(
            &joypad_press_wait_rom(START_BIT_JOY1H),
            "input-script-press.sfc",
            RunConfig::new(400_000_000, 120).with_input_script(&script),
        );

        assert!(
            result.passed,
            "ROM should observe the scripted Start press via $4219 \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn scripted_release_edge_reaches_the_rom_via_auto_joypad() {
        let script = [
            InputEvent::button(5, SnesButton::Start, true),
            InputEvent::button(30, SnesButton::Start, false),
        ];
        let result = run_rom(
            &joypad_press_release_wait_rom(START_BIT_JOY1H),
            "input-script-release.sfc",
            RunConfig::new(400_000_000, 120).with_input_script(&script),
        );

        assert!(
            result.passed,
            "ROM should observe the Start press followed by its release \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn joypad_wait_rom_times_out_without_an_input_script() {
        let result = run_rom(
            &joypad_press_wait_rom(START_BIT_JOY1H),
            "input-script-none.sfc",
            RunConfig::new(400_000_000, 30),
        );

        assert!(
            !result.passed,
            "without scripted input the polling ROM must never see the press"
        );
        assert_eq!(result.exit_reason, RunExitReason::FrameLimit);
    }

    #[test]
    #[should_panic(expected = "input_script must be sorted by frame")]
    fn unsorted_input_script_panics_at_run_start() {
        let script = [
            InputEvent::button(9, SnesButton::Start, true),
            InputEvent::button(5, SnesButton::Start, false),
        ];
        run_rom(
            &joypad_press_wait_rom(START_BIT_JOY1H),
            "input-script-unsorted.sfc",
            RunConfig::new(400_000_000, 120).with_input_script(&script),
        );
    }

    /// Builds a fixture that enables auto-joypad reads and polls the given
    /// JOY register until it equals `expected`, then reports PASS.
    fn autojoy_poll_rom(joy_addr: u16, expected: u8) -> Vec<u8> {
        let mut fx = FixtureRom::new(b"NESER AUTOJOY POLL");
        fx.write_long(0x00_4200, 0x01);
        let poll = fx.pos();
        fx.lda_abs(joy_addr);
        fx.cmp_imm(expected);
        fx.bne_to(poll);
        fx.pass_marker_and_idle();
        fx.build()
    }

    /// Builds a fixture that manually strobes and serially reads a full
    /// 32-bit mouse packet from `$4016`, polling until byte 2 shows an idle
    /// mouse (ID only) and bytes 3/4 match the expected vertical/horizontal
    /// motion bytes, then reports PASS.
    fn mouse_serial_delta_rom(expected_vertical: u8, expected_horizontal: u8) -> Vec<u8> {
        let mut fx = FixtureRom::new(b"NESER MOUSE DELTA");
        let poll = fx.pos();
        fx.strobe_pulse();
        fx.serial_read_bits(0x4016, 32, 0x0010);
        fx.lda_abs(0x0011); // buttons | speed | ID
        fx.cmp_imm(0x01);
        fx.bne_to(poll);
        fx.lda_abs(0x0012); // vertical direction + magnitude
        fx.cmp_imm(expected_vertical);
        fx.bne_to(poll);
        fx.lda_abs(0x0013); // horizontal direction + magnitude
        fx.cmp_imm(expected_horizontal);
        fx.bne_to(poll);
        fx.pass_marker_and_idle();
        fx.build()
    }

    #[test]
    fn scripted_port2_button_press_reaches_the_rom_via_joy2() {
        let script = [InputEvent {
            frame: 5,
            action: InputAction::Button {
                port: 1,
                button: SnesButton::Start,
                pressed: true,
            },
        }];
        let result = run_rom(
            &autojoy_poll_rom(0x421B, START_BIT_JOY1H),
            "input-port2-press.sfc",
            RunConfig::new(400_000_000, 120).with_input_script(&script),
        );

        assert!(
            result.passed,
            "ROM should observe the scripted port-2 Start press via $421B \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn mouse_on_port1_reports_its_id_through_auto_joypad() {
        let result = run_rom(
            &autojoy_poll_rom(0x4218, 0x01),
            "input-mouse-id.sfc",
            RunConfig::new(400_000_000, 120)
                .with_controller_ports(SnesControllerType::Mouse, SnesControllerType::Standard),
        );

        assert!(
            result.passed,
            "with a mouse on port 1, JOY1L should read the mouse ID 0x01 \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn scripted_mouse_left_button_press_reaches_joy1l() {
        let script = [InputEvent {
            frame: 5,
            action: InputAction::MouseButton {
                port: 0,
                button: MouseButton::Left,
                pressed: true,
            },
        }];
        let result = run_rom(
            &autojoy_poll_rom(0x4218, 0x41),
            "input-mouse-left.sfc",
            RunConfig::new(400_000_000, 120)
                .with_controller_ports(SnesControllerType::Mouse, SnesControllerType::Standard)
                .with_input_script(&script),
        );

        assert!(
            result.passed,
            "JOY1L should show the mouse left button (0x40) plus ID (0x01) \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn scripted_mouse_right_button_press_reaches_joy1l() {
        let script = [InputEvent {
            frame: 5,
            action: InputAction::MouseButton {
                port: 0,
                button: MouseButton::Right,
                pressed: true,
            },
        }];
        let result = run_rom(
            &autojoy_poll_rom(0x4218, 0x81),
            "input-mouse-right.sfc",
            RunConfig::new(400_000_000, 120)
                .with_controller_ports(SnesControllerType::Mouse, SnesControllerType::Standard)
                .with_input_script(&script),
        );

        assert!(
            result.passed,
            "JOY1L should show the mouse right button (0x80) plus ID (0x01) \
             (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn scripted_mouse_delta_is_visible_in_the_serial_packet() {
        let script = [InputEvent {
            frame: 5,
            action: InputAction::MouseDelta {
                port: 0,
                dx: 5,
                dy: 0,
            },
        }];
        let result = run_rom(
            &mouse_serial_delta_rom(0x00, 0x05),
            "input-mouse-delta.sfc",
            RunConfig::new(400_000_000, 120)
                .with_controller_ports(SnesControllerType::Mouse, SnesControllerType::Standard)
                .with_input_script(&script),
        );

        assert!(
            result.passed,
            "a +5 horizontal delta should appear as magnitude 5 with the \
             direction bit clear in the serial packet (exit={:?} frames={})",
            result.exit_reason, result.frames
        );
        assert_eq!(result.exit_reason, RunExitReason::PassMarker);
    }

    #[test]
    fn capture_output_path_uses_snes_target_directory_and_crc() {
        assert_eq!(
            capture_output_path("blargg_apu_tests", "pass", 0x8C90_CEE0),
            PathBuf::from("target/snes_test_captures/blargg_apu_tests/pass_crc_8C90CEE0.png")
        );
    }

    #[test]
    fn capture_is_disabled_when_capture_flag_is_false() {
        let result = run_rom_with_capture(&pass_marker_rom(), "pass.sfc", short_config(), false);

        assert!(result.capture_path.is_none());
    }

    #[test]
    fn capture_is_written_when_capture_flag_is_true() {
        let result = run_rom_with_capture(
            &pass_marker_rom(),
            "capture enabled.sfc",
            short_config(),
            true,
        );

        let path = result.capture_path.expect("capture path");
        assert!(
            path.exists(),
            "capture should be written to {}",
            path.display()
        );
        std::fs::remove_file(path).expect("remove test capture");
    }

    #[test]
    fn capture_is_disabled_for_known_fixture_names_even_when_enabled() {
        for name in [
            "bus-byte-pass.sfc",
            "fail.sfc",
            "input-mouse-delta.sfc",
            "input-mouse-id.sfc",
            "input-mouse-left.sfc",
            "input-mouse-right.sfc",
            "input-port2-press.sfc",
            "input-script-none.sfc",
            "input-script-press.sfc",
            "input-script-release.sfc",
            "input-script-unsorted.sfc",
            "mouse-clamp.sfc",
            "mouse-example-sequence.sfc",
            "mouse-identify.sfc",
            "mouse-port2.sfc",
            "mouse-speed-cycle.sfc",
            "pad-auto-matches-serial.sfc",
            "pad-example-sequence.sfc",
            "pad-serial-order.sfc",
            "pad-strobe-semantics.sfc",
            "pad2-serial-order.sfc",
            "pass.sfc",
            "screen-crc-match.sfc",
            "screen-crc-mismatch.sfc",
            "screen-crc-probe.sfc",
            // Super Scope family, disabled by the `super-scope-*` prefix (#2890).
            "super-scope-idle.sfc",
            "super-scope-latch-fire.sfc",
            // Multitap family, disabled by the `multitap-*` prefix (#2891).
            "multitap-detect.sfc",
            "multitap-idle.sfc",
            "multitap-isolate.sfc",
            "multitap-example-sequence.sfc",
            "multitap-auto-joypad.sfc",
            "timeout.sfc",
        ] {
            let result = run_rom_with_capture(&pass_marker_rom(), name, short_config(), true);
            assert!(result.capture_path.is_none(), "{name} should not capture");
        }
    }

    #[test]
    fn capture_is_disabled_for_timeout_fixture_even_when_enabled() {
        let result = run_rom_with_capture(&timeout_rom(), "timeout.sfc", short_config(), true);
        assert!(result.capture_path.is_none());
    }
}
