//! Shared "ROM path to ready-to-run [`Console`]" loading.
//!
//! Both the native windowed frontend and the headless capture mode need the
//! same startup sequence: detect the system from the file extension, read the
//! ROM, construct the matching [`Console`], hand the ROM to it, and apply any
//! configuration the cartridge header implies. Keeping that in one place stops
//! the paths from drifting — in particular, a duplicated loader that forgot
//! `apply_rom_timing_mode` would silently capture PAL NES ROMs at NTSC timing.
//!
//! The console comes back powered on and ready to run, as the web frontend's
//! `load_rom` leaves it: no caller resets it again (nr-sc7).

use crate::nes::cartridge::{Cartridge, UNREADABLE};
use crate::nes::console::Nes;
use crate::platform::app_context::SharedAppContext;
use crate::platform::emulator::{Console, SystemType};
use crate::platform::frontend_toasts::cartridge_load_toast_message;
use crate::platform::rom_extensions::{Platform, platform_for_path};
use crate::snes::dsp::{self, FirmwareProblem};
use std::path::Path;

/// Why a game launched from a desktop frontend did not run, sorted by what the player is told.
#[derive(Debug)]
pub enum LaunchError {
    /// A DSP-1 game whose firmware is missing or invalid; the game never started.
    Firmware(FirmwareProblem),
    /// Any other failure before the game started (an unreadable file, an unsupported mapper,
    /// an invalid GBA BIOS, no audio device...), carrying the existing error text.
    Load(String),
    /// The game started and then its run ended with an error.
    Runtime(String),
}

impl LaunchError {
    /// The game browser strip's two lines (the first bold) for `game`, or `None` when the game
    /// did start and nothing is shown.
    pub fn strip_lines(&self, game: &str) -> Option<(String, String)> {
        match self {
            Self::Firmware(problem) => Some(problem.strip_lines(game)),
            Self::Load(text) => Some((format!("{game} can't start."), text.clone())),
            Self::Runtime(_) => None,
        }
    }

    /// What the command line prints for `game` when it could not start, or `None` when it did
    /// start.
    pub fn cli_message(&self, game: &str) -> Option<String> {
        match self {
            Self::Firmware(problem) => Some(problem.cli_message(game)),
            Self::Load(_) => self
                .strip_lines(game)
                .map(|(heading, reason)| format!("{heading}\n{reason}")),
            Self::Runtime(_) => None,
        }
    }
}

/// The firmware problem that stops `rom_bytes` from starting, if it is a DSP-1 game whose
/// firmware is not in the `snes-firmware-dir` folder; checked before a desktop launch so the
/// refusal can be worded for where the player is. `Snes::load_rom` enforces the same rule for
/// every other caller.
pub fn firmware_problem(
    app_context: &SharedAppContext,
    rom_path: &str,
    rom_bytes: &[u8],
) -> Option<FirmwareProblem> {
    if detect_system_type(rom_path) != SystemType::Snes {
        return None;
    }
    let model = dsp::identify_rom(rom_bytes)
        .filter(|model| model.chip().is_emulated(dsp::FIRMWARE_FILES))?;
    let dir = app_context.borrow().config().snes.resolved_firmware_dir();
    dsp::load_from_dir(&dir, model, dsp::FIRMWARE_FILES).err()
}

/// Refuse `rom_path` before anything else is set up when [`firmware_problem`] stops it. A file
/// that cannot be read passes: loading it reports why.
pub fn check_firmware(app_context: &SharedAppContext, rom_path: &str) -> Result<(), LaunchError> {
    match std::fs::read(rom_path)
        .ok()
        .and_then(|rom_bytes| firmware_problem(app_context, rom_path, &rom_bytes))
    {
        Some(problem) => Err(LaunchError::Firmware(problem)),
        None => Ok(()),
    }
}

/// The name a message uses for a game: its ROM file name without the extension.
pub fn game_name(rom_path: &str) -> String {
    Path::new(rom_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rom_path)
        .to_string()
}

/// Detect the emulated system from a ROM path's file extension.
///
/// Matching is case-insensitive. Unknown extensions (and paths with no
/// extension at all) fall back to [`SystemType::Nes`], preserving the
/// historical behaviour of the `neser` CLI.
pub fn detect_system_type(path: &str) -> SystemType {
    platform_for_path(Path::new(path)).map_or(SystemType::Nes, Platform::system_type)
}

/// Read `rom_path` and build the [`Console`] that can run it.
///
/// Adds a cartridge-load toast to `app_context` on both success and failure,
/// and applies the NES ROM's timing mode to the configuration. The returned
/// console is powered on and ready to run; do not reset it.
pub fn load_console(app_context: &SharedAppContext, rom_path: &str) -> Result<Console, String> {
    let result = build_console(app_context, rom_path);

    // Every load path — success or failure, every system — reports the same
    // toast, so it is raised once here rather than at each exit.
    app_context
        .borrow_mut()
        .add_toast(cartridge_load_toast_message(rom_path, result.is_ok()));

    result
}

/// Read the ROM and construct the console, without raising the load toast.
fn build_console(app_context: &SharedAppContext, rom_path: &str) -> Result<Console, String> {
    let system = detect_system_type(rom_path);
    let rom_bytes = std::fs::read(rom_path).map_err(|err| match system {
        SystemType::Nes | SystemType::N64 => UNREADABLE.to_string(),
        _ => format!("Failed to read ROM {rom_path}: {err}"),
    })?;

    match system {
        SystemType::Nes => build_nes_console(app_context, &rom_bytes, rom_path),
        SystemType::GameBoy => insert_rom(
            Console::new_gameboy(app_context.clone()),
            &rom_bytes,
            rom_path,
        ),
        SystemType::Gba => insert_rom(Console::new_gba(app_context.clone()), &rom_bytes, rom_path),
        SystemType::Snes => {
            insert_rom(Console::new_snes(app_context.clone()), &rom_bytes, rom_path)
        }
        SystemType::N64 => insert_rom(Console::new_n64(app_context.clone()), &rom_bytes, rom_path),
    }
}

/// Hand `rom_bytes` to a freshly constructed console.
fn insert_rom(mut console: Console, rom_bytes: &[u8], rom_path: &str) -> Result<Console, String> {
    console.load_rom(rom_bytes, rom_path)?;
    Ok(console)
}

/// The one NES load step, shared by every frontend: parse `rom_bytes` with the console's ROM
/// database, apply the cartridge's timing mode to the configuration, and load it into `nes`,
/// which comes back powered on. Returns whether the timing mode was applied, for the caller's
/// `log_hardware_selection`; any reporting around the call stays with the caller.
///
/// `nes` may have been built before the ROM was known: inserting the cartridge rebuilds its
/// hardware from the configuration, so it then runs at the ROM's timing.
pub fn load_nes_cartridge(
    app_context: &SharedAppContext,
    nes: &mut Nes,
    rom_bytes: &[u8],
    rom_name: &str,
) -> Result<bool, String> {
    let cartridge = Cartridge::load_from_file(rom_bytes, rom_name, Some(nes.rom_db()))
        .map_err(|err| err.player_message(rom_bytes))?;
    let applied = app_context
        .borrow_mut()
        .config_mut()
        .apply_rom_timing_mode(cartridge.rom_timing_mode());

    // The game will start: a release build's CPU trace warning goes out now, before any of
    // its trace lines, and only for the run's first NES game (nr-alq).
    if let Some(warning) = app_context.borrow_mut().take_nes_trace_warning() {
        eprintln!("{warning}");
    }

    nes.load_cartridge(cartridge);
    Ok(applied)
}

/// Build a NES console, applying the cartridge header's timing mode.
///
/// The NES path is separate because the cartridge must be parsed *before* the
/// console exists: its timing mode feeds the configuration that
/// `Console::new_nes` then reads.
fn build_nes_console(
    app_context: &SharedAppContext,
    rom_bytes: &[u8],
    rom_path: &str,
) -> Result<Console, String> {
    let mut console = Console::new_nes(app_context.clone());
    let nes = console
        .as_nes_mut()
        .expect("Console::new_nes always returns the Nes variant");
    load_nes_cartridge(app_context, nes, rom_bytes, rom_path)?;

    Ok(console)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::console::{Config, RamInitMode};
    use crate::platform::app_context::AppContext;
    use crate::platform::config::FrontendConfig;
    use crate::platform::test_roms::{
        minimal_gb_rom, minimal_gba_rom, minimal_nes_rom, minimal_snes_rom,
    };
    use crate::snes::dsp::DspChip;
    use std::cell::RefCell;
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

    fn app_context_with_firmware_dir(dir: &std::path::Path) -> SharedAppContext {
        let context = make_app_context();
        context.borrow_mut().config_mut().snes.firmware_dir =
            Some(dir.to_string_lossy().into_owned());
        context
    }

    #[test]
    fn firmware_problem_preflight_detects_missing_and_non_genuine_dsp1_firmware() {
        let dir = TempDir::new().unwrap();
        let context = app_context_with_firmware_dir(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);
        assert_eq!(
            firmware_problem(&context, "Super Mario Kart (USA).sfc", &rom),
            Some(FirmwareProblem::Missing {
                chip: DspChip::Dsp1,
                folder: dir.path().to_path_buf()
            })
        );

        // Nintendo's firmware cannot be shipped, so the "found" case is covered by the
        // `snes::dsp` lookup tests; here an 8 KB file that is not genuine is refused.
        std::fs::write(
            dir.path().join("dsp1b.rom"),
            vec![0u8; crate::snes::upd77c25::DSP_IMAGE_SIZE],
        )
        .unwrap();
        assert_eq!(
            firmware_problem(&context, "mk.sfc", &rom),
            Some(FirmwareProblem::NotGenuine {
                chip: DspChip::Dsp1,
                path: dir.path().join("dsp1b.rom")
            })
        );
    }

    #[test]
    fn firmware_problem_preflight_detects_missing_dsp2_firmware() {
        let dir = TempDir::new().unwrap();
        let context = app_context_with_firmware_dir(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"DUNGEON MASTER", false);
        assert_eq!(
            firmware_problem(&context, "Dungeon Master (Japan).sfc", &rom),
            Some(FirmwareProblem::Missing {
                chip: DspChip::Dsp2,
                folder: dir.path().to_path_buf()
            })
        );
    }

    #[test]
    fn firmware_problem_preflight_detects_missing_dsp4_firmware() {
        let dir = TempDir::new().unwrap();
        let context = app_context_with_firmware_dir(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"TOP GEAR 3000", false);
        assert_eq!(
            firmware_problem(&context, "Top Gear 3000 (USA).sfc", &rom),
            Some(FirmwareProblem::Missing {
                chip: DspChip::Dsp4,
                folder: dir.path().to_path_buf()
            })
        );
    }

    #[test]
    fn firmware_problem_preflight_detects_missing_dsp3_firmware() {
        let dir = TempDir::new().unwrap();
        let context = app_context_with_firmware_dir(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SD\xB6\xDE\xDD\xC0\xDE\xD1GX", false);
        assert_eq!(
            firmware_problem(&context, "SD Gundam GX (Japan).sfc", &rom),
            Some(FirmwareProblem::Missing {
                chip: DspChip::Dsp3,
                folder: dir.path().to_path_buf()
            })
        );
    }

    #[test]
    fn firmware_problem_ignores_other_games() {
        let dir = TempDir::new().unwrap();
        let context = app_context_with_firmware_dir(dir.path());
        assert_eq!(
            firmware_problem(&context, "plain.sfc", &minimal_snes_rom()),
            None
        );
        let dsp1 = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);
        assert_eq!(firmware_problem(&context, "not-snes.nes", &dsp1), None);
    }

    #[test]
    fn game_name_strips_extension() {
        assert_eq!(
            game_name("/roms/Super Mario Kart (USA).sfc"),
            "Super Mario Kart (USA)"
        );
        assert_eq!(game_name("Pilotwings.smc"), "Pilotwings");
    }

    #[test]
    fn launch_error_strip_lines() {
        let folder = std::path::PathBuf::from("/fw");
        assert_eq!(
            LaunchError::Firmware(FirmwareProblem::Missing {
                chip: DspChip::Dsp1,
                folder: folder.clone()
            })
            .strip_lines("Super Mario Kart (USA)"),
            Some(
                FirmwareProblem::Missing {
                    chip: DspChip::Dsp1,
                    folder
                }
                .strip_lines("Super Mario Kart (USA)")
            )
        );
        assert_eq!(
            LaunchError::Load("Unsupported mapper: 5".to_string())
                .strip_lines("Kirby's Adventure (Hack)"),
            Some((
                "Kirby's Adventure (Hack) can't start.".to_string(),
                "Unsupported mapper: 5".to_string()
            ))
        );
        assert_eq!(
            LaunchError::Runtime("window lost".to_string()).strip_lines("x"),
            None
        );
    }

    /// Write `bytes` to a uniquely named file with `extension` inside `dir`.
    fn write_rom(dir: &TempDir, extension: &str, bytes: &[u8]) -> String {
        let path = dir.path().join(format!("game.{extension}"));
        std::fs::write(&path, bytes).expect("write ROM fixture");
        path.to_string_lossy().into_owned()
    }

    // --- detect_system_type (moved from main.rs) ---

    #[test]
    fn detect_system_type_gb_extension_returns_gameboy() {
        assert_eq!(detect_system_type("tetris.gb"), SystemType::GameBoy);
    }

    #[test]
    fn detect_system_type_cgb_extension_returns_gameboy() {
        assert_eq!(detect_system_type("pocket-camera.cgb"), SystemType::GameBoy);
    }

    #[test]
    fn detect_system_type_gbc_extension_returns_gameboy() {
        assert_eq!(detect_system_type("game.gbc"), SystemType::GameBoy);
    }

    #[test]
    fn detect_system_type_uppercase_gbc_returns_gameboy() {
        assert_eq!(detect_system_type("GAME.GBC"), SystemType::GameBoy);
    }

    #[test]
    fn detect_system_type_uppercase_gb_returns_gameboy() {
        assert_eq!(detect_system_type("TETRIS.GB"), SystemType::GameBoy);
    }

    #[test]
    fn detect_system_type_nes_extension_returns_nes() {
        assert_eq!(detect_system_type("cpu.nes"), SystemType::Nes);
    }

    #[test]
    fn detect_system_type_gba_extension_returns_gba() {
        assert_eq!(detect_system_type("zelda.gba"), SystemType::Gba);
    }

    #[test]
    fn detect_system_type_sfc_extension_returns_snes() {
        assert_eq!(detect_system_type("game.sfc"), SystemType::Snes);
    }

    #[test]
    fn detect_system_type_smc_extension_returns_snes() {
        assert_eq!(detect_system_type("game.smc"), SystemType::Snes);
    }

    #[test]
    fn detect_system_type_uppercase_sfc_returns_snes() {
        assert_eq!(detect_system_type("GAME.SFC"), SystemType::Snes);
    }

    #[test]
    fn detect_system_type_uppercase_smc_returns_snes() {
        assert_eq!(detect_system_type("GAME.SMC"), SystemType::Snes);
    }

    #[test]
    fn detect_system_type_unknown_extension_falls_back_to_nes() {
        assert_eq!(detect_system_type("rom.unknown"), SystemType::Nes);
    }

    #[test]
    fn detect_system_type_no_extension_falls_back_to_nes() {
        assert_eq!(detect_system_type("noext"), SystemType::Nes);
    }

    // --- the release-build NES trace warning (nr-alq) ---

    fn context_with_trace_warning() -> SharedAppContext {
        let context = make_app_context();
        context
            .borrow_mut()
            .set_nes_trace_warning(Some("warning: pending".to_string()));
        context
    }

    #[test]
    fn nes_load_consumes_pending_trace_warning() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(false));
        let context = context_with_trace_warning();

        load_console(&context, &rom_path).expect("NES ROM should load");

        assert_eq!(context.borrow_mut().take_nes_trace_warning(), None);
    }

    #[test]
    fn snes_gb_gba_loads_leave_trace_warning_pending() {
        let dir = TempDir::new().expect("create temp dir");
        let context = context_with_trace_warning();
        for (extension, rom) in [
            ("sfc", minimal_snes_rom()),
            ("gb", minimal_gb_rom()),
            ("gba", minimal_gba_rom()),
        ] {
            let rom_path = write_rom(&dir, extension, &rom);
            load_console(&context, &rom_path).expect("ROM should load");
            assert!(
                context.borrow().nes_trace_warning_pending(),
                "{extension} consumed the NES warning"
            );
        }

        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(false));
        load_console(&context, &rom_path).expect("NES ROM should load");
        assert!(!context.borrow().nes_trace_warning_pending());
    }

    #[test]
    fn failed_nes_load_leaves_trace_warning_pending() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", b"not an iNES image");
        let context = context_with_trace_warning();

        assert!(load_console(&context, &rom_path).is_err());

        assert!(context.borrow().nes_trace_warning_pending());
    }

    // --- load_console ---

    #[test]
    fn load_console_builds_a_nes_console_for_an_ines_rom() {
        // Given an NROM image on disk
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(false));
        let app_context = make_app_context();

        // When it is loaded
        let console = load_console(&app_context, &rom_path).expect("NES ROM should load");

        // Then a NES console is returned
        assert_eq!(console.system_type(), SystemType::Nes);
    }

    #[test]
    fn load_console_leaves_a_nes_console_ready_to_run() {
        // Given an NROM image whose reset vector is $C000
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(false));
        let app_context = make_app_context();

        // When it is loaded
        let console = load_console(&app_context, &rom_path).expect("NES ROM should load");

        // Then it is powered on: no frontend resets what it loaded
        let nes = console.as_nes().expect("a NES console");
        assert_eq!(nes.cpu_ref().pc(), 0xC000);
    }

    #[test]
    fn load_console_builds_a_gameboy_console_for_a_gb_rom() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "gb", &minimal_gb_rom());
        let app_context = make_app_context();

        let console = load_console(&app_context, &rom_path).expect("GB ROM should load");

        assert_eq!(console.system_type(), SystemType::GameBoy);
    }

    #[test]
    fn load_console_builds_a_gba_console_for_a_gba_rom() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "gba", &minimal_gba_rom());
        let app_context = make_app_context();

        let console = load_console(&app_context, &rom_path).expect("GBA ROM should load");

        assert_eq!(console.system_type(), SystemType::Gba);
    }

    #[test]
    fn load_console_builds_a_snes_console_for_an_sfc_rom() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "sfc", &minimal_snes_rom());
        let app_context = make_app_context();

        let console = load_console(&app_context, &rom_path).expect("SNES ROM should load");

        assert_eq!(console.system_type(), SystemType::Snes);
    }

    #[test]
    fn load_console_builds_a_nintendo_64_console_for_each_image_extension() {
        for extension in ["z64", "n64", "v64"] {
            let dir = TempDir::new().expect("create temp dir");
            let rom_path = write_rom(
                &dir,
                extension,
                &crate::platform::test_roms::minimal_n64_rom(),
            );
            let app_context = make_app_context();

            let console = load_console(&app_context, &rom_path)
                .unwrap_or_else(|e| panic!("{extension} should load: {e}"));

            assert_eq!(console.system_type(), SystemType::N64, "{extension}");
        }
    }

    #[test]
    fn a_nintendo_64_file_that_is_not_an_image_does_not_load() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "z64", &[0u8; 64]);
        assert!(load_console(&make_app_context(), &rom_path).is_err());
    }

    #[test]
    fn load_nes_cartridge_runs_a_pal_rom_at_pal_timing_on_a_console_built_beforehand() {
        // Given an NTSC-configured NES built before its ROM is known (as the desktop's
        // cartridge switch, the web and frame_bench build it)
        let app_context = make_app_context();
        let mut nes = crate::nes::console::Nes::new(app_context.clone());

        // When a PAL ROM is loaded through the shared NES load step
        let applied = load_nes_cartridge(&app_context, &mut nes, &minimal_nes_rom(true), "pal.nes")
            .expect("PAL NES ROM should load");

        // Then the timing was applied and the console runs PAL frames
        assert!(applied);
        let model = app_context.borrow().config().nes.hardware_model;
        assert_eq!(model.timing_mode(), crate::nes::cartridge::TimingMode::Pal);
        // ...and the console that was built beforehand itself runs PAL, not just the config.
        assert!(std::ptr::eq(
            nes.ppu().borrow().timing().region(),
            crate::nes::cartridge::TimingMode::Pal.region()
        ));
    }

    #[test]
    fn load_console_applies_the_nes_rom_timing_mode_to_the_configuration() {
        // Given a PAL-flagged NROM image, and a config left at its NTSC default
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(true));
        let app_context = make_app_context();
        let model_before = app_context.borrow().config().nes.hardware_model;

        // When it is loaded
        load_console(&app_context, &rom_path).expect("PAL NES ROM should load");

        // Then the cartridge's timing mode was applied. Without this the
        // headless capture path would run PAL ROMs at NTSC timing while the
        // windowed frontend ran them correctly.
        let model_after = app_context.borrow().config().nes.hardware_model;
        assert_ne!(
            model_after, model_before,
            "expected the PAL header to change the hardware model"
        );
    }

    #[test]
    fn an_unreadable_nes_or_nintendo_64_file_says_so_in_words() {
        let dir = TempDir::new().expect("create temp dir");
        for extension in ["nes", "z64", "v64", "n64"] {
            let missing = dir.path().join(format!("absent.{extension}"));

            let error = load_console(&make_app_context(), &missing.to_string_lossy()).err();

            assert_eq!(
                error.as_deref(),
                Some("The file couldn't be read."),
                ".{extension}"
            );
        }
    }

    #[test]
    fn load_console_reports_a_missing_rom_file() {
        // The other consoles' words still name the path.
        let dir = TempDir::new().expect("create temp dir");
        let missing = dir.path().join("absent.gb");

        let error = load_console(&make_app_context(), &missing.to_string_lossy()).err();

        assert!(
            error.as_deref().is_some_and(|e| e.contains("absent.gb")),
            "expected the path in {error:?}"
        );
    }

    #[test]
    fn load_console_reports_an_invalid_cartridge() {
        // Given a .nes file that is not a valid iNES image
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", b"definitely not a ROM");
        let app_context = make_app_context();

        // When it is loaded
        let result = load_console(&app_context, &rom_path);

        // Then it fails rather than producing an unusable console
        assert!(result.is_err(), "an invalid cartridge should not load");
    }

    fn toasts_of(app_context: &SharedAppContext) -> Vec<String> {
        app_context
            .borrow_mut()
            .visible_toasts(std::time::Instant::now())
    }

    #[test]
    fn load_console_says_when_a_super_scope_is_connected() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(
            &dir,
            "sfc",
            &crate::snes::test_support::minimal_lorom(b"METAL COMBAT"),
        );
        let app_context = make_app_context();

        load_console(&app_context, &rom_path).expect("SNES ROM should load");

        assert_eq!(
            toasts_of(&app_context),
            [
                crate::snes::frontend_toasts::SUPER_SCOPE_CONNECTED.to_string(),
                cartridge_load_toast_message(&rom_path, true),
            ]
        );
    }

    #[test]
    fn load_console_says_when_an_snes_mouse_is_connected() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(
            &dir,
            "sfc",
            &crate::snes::test_support::minimal_lorom(b"MARIOPAINT"),
        );
        let app_context = make_app_context();

        load_console(&app_context, &rom_path).expect("SNES ROM should load");

        assert_eq!(
            toasts_of(&app_context),
            [
                crate::snes::frontend_toasts::SNES_MOUSE_CONNECTED.to_string(),
                cartridge_load_toast_message(&rom_path, true),
            ]
        );
    }

    #[test]
    fn load_console_says_nothing_of_a_scope_or_mouse_for_other_games() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(
            &dir,
            "sfc",
            &crate::snes::test_support::minimal_lorom(b"SNES TEST ROM"),
        );
        let app_context = make_app_context();

        load_console(&app_context, &rom_path).expect("SNES ROM should load");

        assert_eq!(
            toasts_of(&app_context),
            [cartridge_load_toast_message(&rom_path, true)]
        );
    }

    #[test]
    fn a_broken_game_of_every_console_prints_cant_start_and_the_reason_on_the_command_line() {
        for extension in ["nes", "gb", "gbc", "gba", "sfc", "z64"] {
            let dir = TempDir::new().expect("create temp dir");
            let rom_path = write_rom(&dir, extension, b"broken");
            let reason = load_console(&make_app_context(), &rom_path)
                .err()
                .expect("a six byte ROM cannot load");

            let message = LaunchError::Load(reason.clone()).cli_message("Broken Game");

            assert_eq!(
                message,
                Some(format!("Broken Game can't start.\n{reason}")),
                ".{extension}"
            );
        }
    }

    #[test]
    fn a_broken_game_boy_gba_or_snes_game_says_why_in_words() {
        for (extension, reason) in [
            (
                "gb",
                "The file is 6 bytes; a Game Boy game is at least 32 KB.",
            ),
            (
                "gbc",
                "The file is 6 bytes; a Game Boy Color game is at least 32 KB.",
            ),
            (
                "CGB",
                "The file is 6 bytes; a Game Boy Color game is at least 32 KB.",
            ),
            (
                "gba",
                "The file is 6 bytes; a Game Boy Advance game is at least 192 bytes.",
            ),
            (
                "sfc",
                "The file is 6 bytes; a Super Nintendo game is at least 32 KB.",
            ),
        ] {
            let dir = TempDir::new().expect("create temp dir");
            let rom_path = write_rom(&dir, extension, b"broken");

            let error = load_console(&make_app_context(), &rom_path).err();

            assert_eq!(error.as_deref(), Some(reason), ".{extension}");
        }
    }

    #[test]
    fn a_gba_file_with_no_header_does_not_start() {
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "gba", &[0u8; 1000]);

        let error = load_console(&make_app_context(), &rom_path).err();

        assert_eq!(
            error.as_deref(),
            Some(
                "No Game Boy Advance game header was found; \
                 the file may be damaged or not a Game Boy Advance game."
            )
        );
    }

    #[test]
    fn a_broken_nes_or_nintendo_64_game_says_why_in_words() {
        for (extension, bytes, reason) in [
            (
                "nes",
                vec![0u8; 1024],
                "No NES game header was found; the file may be damaged or not an NES game.",
            ),
            (
                "z64",
                vec![0u8; 1000],
                "The file is 1000 bytes; a Nintendo 64 game is at least 4 KB.",
            ),
            (
                "z64",
                vec![0u8; 4096],
                "No Nintendo 64 game header was found; \
                 the file may be damaged or not a Nintendo 64 game.",
            ),
        ] {
            let dir = TempDir::new().expect("create temp dir");
            let rom_path = write_rom(&dir, extension, &bytes);

            let error = load_console(&make_app_context(), &rom_path).err();

            assert_eq!(error.as_deref(), Some(reason), ".{extension}");
        }
    }

    #[test]
    fn a_game_that_started_prints_no_cant_start_message() {
        let error = LaunchError::Runtime("the window closed".to_string());

        assert_eq!(error.cli_message("Broken Game"), None);
    }

    #[test]
    fn load_console_adds_a_cartridge_load_toast() {
        // Given a valid ROM
        let dir = TempDir::new().expect("create temp dir");
        let rom_path = write_rom(&dir, "nes", &minimal_nes_rom(false));
        let app_context = make_app_context();

        // When it is loaded
        load_console(&app_context, &rom_path).expect("NES ROM should load");

        // Then the user-visible load notification was recorded, matching what
        // the windowed frontend shows today.
        let expected = cartridge_load_toast_message(&rom_path, true);
        let toasts = app_context
            .borrow_mut()
            .visible_toasts(std::time::Instant::now());
        assert!(
            toasts.contains(&expected),
            "expected {expected:?} among {toasts:?}"
        );
    }
}
