//! Every console runs the same through the run-until API as one instruction at a time
//! (nr-99pa.7): [`Console::run_until_frame`] and [`Console::run_cycles`] end each frame, or each
//! stretch of cycles, with the save state, the picture and the sound that stepping with
//! [`Console::run_tick`] leaves. A core that overrides them with its own loop is held to its own
//! `run_tick` here.

use crate::platform::app_context::AppContext;
use crate::platform::config::{Config, RamInitMode};
use crate::platform::emulator::{Console, SystemType};

/// The audio output rate a page asks its console for.
const SAMPLE_RATE: f32 = 44_100.0;
/// Steps one frame may take before stepping is declared hung.
const MAX_TICKS_PER_FRAME: u32 = 10_000_000;

fn console(system: SystemType, rom_path: &str) -> Console {
    let rom = std::fs::read(rom_path).unwrap_or_else(|e| panic!("{rom_path}: {e}"));
    // Power-on RAM is random by default; both sides must start from the same.
    let mut config = Config::default();
    config.frontend.ram_init_mode = RamInitMode::SeededRandom(0x5EED_7777);
    let context = AppContext::new_with_config(config);
    let mut console = match system {
        SystemType::Nes => Console::new_nes(context),
        SystemType::GameBoy => Console::new_gameboy(context),
        SystemType::Gba => Console::new_gba(context),
        SystemType::Snes => Console::new_snes(context),
        SystemType::N64 => Console::new_n64(context),
    };
    console
        .load_rom(&rom, rom_path)
        .unwrap_or_else(|e| panic!("{rom_path}: {e}"));
    console.set_audio_sample_rate(SAMPLE_RATE);
    console
}

/// What a stretch of running leaves observable: the whole state, the picture, and the sound as
/// raw bits so the comparison is exact.
#[derive(PartialEq)]
struct Observed {
    state: Vec<u8>,
    screen_crc: u32,
    ready: bool,
    audio: Vec<(u32, u32)>,
}

impl std::fmt::Debug for Observed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "state crc {:08x} ({} bytes), screen {:08x}, ready {}, {} samples",
            crate::platform::crc32::crc32(&[&self.state]),
            self.state.len(),
            self.screen_crc,
            self.ready,
            self.audio.len()
        )
    }
}

fn observe(console: &mut Console) -> Observed {
    let audio = std::iter::from_fn(|| console.get_stereo_sample())
        .map(|(left, right)| (left.to_bits(), right.to_bits()))
        .collect();
    Observed {
        state: console.save_state_bytes().expect("save state"),
        screen_crc: console.screen_crc32(),
        ready: console.is_ready_to_render(),
        audio,
    }
}

fn tick_to_frame(console: &mut Console, name: &str) {
    let mut ticks = 0;
    while !console.is_ready_to_render() {
        console.run_tick();
        ticks += 1;
        assert!(ticks < MAX_TICKS_PER_FRAME, "{name}: a frame never ended");
    }
}

/// Steps whole instructions until a frame is ready or at least `cycles` of `run_tick`'s cycles
/// have run.
fn tick_cycles(console: &mut Console, cycles: u64) {
    let mut ran = 0u64;
    while ran < cycles && !console.is_ready_to_render() {
        ran += u64::from(console.run_tick());
    }
}

/// `frames` frames by `run_until_frame` and by `run_tick` agree after every frame.
fn assert_frames_agree(system: SystemType, rom_path: &str, frames: u32) {
    let mut stepped = console(system, rom_path);
    let mut batched = console(system, rom_path);
    let mut samples = 0;
    for frame in 0..frames {
        tick_to_frame(&mut stepped, rom_path);
        let ran = batched.run_until_frame();
        assert!(ran > 0, "{rom_path}, frame {frame}: nothing ran");
        let seen = observe(&mut batched);
        samples += seen.audio.len();
        assert_eq!(seen, observe(&mut stepped), "{rom_path}, frame {frame}");
        stepped.clear_ready_to_render();
        batched.clear_ready_to_render();
    }
    assert!(samples > 0, "{rom_path}: no sound was compared");
}

/// Stretches of `cycles` by `run_cycles` and by `run_tick`, each ended early by a frame, agree
/// after every stretch.
fn assert_cycles_agree(system: SystemType, rom_path: &str, cycles: u64, stretches: u32) {
    let mut stepped = console(system, rom_path);
    let mut batched = console(system, rom_path);
    let mut frames = 0;
    for stretch in 0..stretches {
        tick_cycles(&mut stepped, cycles);
        let ran = batched.run_cycles(cycles);
        assert!(
            ran >= cycles || batched.is_ready_to_render(),
            "{rom_path}, stretch {stretch}: ran {ran}"
        );
        assert_eq!(
            observe(&mut batched),
            observe(&mut stepped),
            "{rom_path}, stretch {stretch}"
        );
        // A frame that ended the stretch is taken, as a frontend would.
        if stepped.is_ready_to_render() {
            frames += 1;
            stepped.clear_ready_to_render();
            batched.clear_ready_to_render();
        }
    }
    assert!(frames > 0, "{rom_path}: no stretch was ended by a frame");
}

const NES_ROM: &str = "roms/nes/automated_tests/apu_mixer/dmc.nes";
const GB_ROM: &str = "roms/gb/automated_tests/blargg/dmg_sound/dmg_sound.gb";
const CGB_ROM: &str = "roms/gb/automated_tests/acid/cgb-acid2.gbc";
const GBA_ROM: &str = "roms/gba/automated_tests/gba-tests/ppu/stripes.gba";
const SNES_ROM: &str = "roms/snes/automated_tests/blargg_apu/spc_dsp6.sfc";
const N64_ROM: &str = "roms/n64/automated_tests/krom_sound/DoubleShotSTEREO16BIT.N64";

#[test]
fn the_nes_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::Nes, NES_ROM, 30);
}

#[test]
fn the_nes_runs_cycles_the_same_through_run_cycles() {
    assert_cycles_agree(SystemType::Nes, NES_ROM, 10_007, 20);
}

#[test]
fn the_game_boy_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::GameBoy, GB_ROM, 30);
}

#[test]
fn the_game_boy_runs_cycles_the_same_through_run_cycles() {
    assert_cycles_agree(SystemType::GameBoy, GB_ROM, 10_007, 20);
}

#[test]
fn the_game_boy_color_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::GameBoy, CGB_ROM, 30);
}

#[test]
fn the_game_boy_color_runs_cycles_the_same_through_run_cycles() {
    // The Game Boy Color's boot runs about 257,000 cycles before its first frame.
    assert_cycles_agree(SystemType::GameBoy, CGB_ROM, 10_007, 40);
}

#[test]
fn the_gba_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::Gba, GBA_ROM, 30);
}

#[test]
fn the_gba_runs_cycles_the_same_through_run_cycles() {
    assert_cycles_agree(SystemType::Gba, GBA_ROM, 100_003, 20);
}

#[test]
fn the_snes_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::Snes, SNES_ROM, 30);
}

#[test]
fn the_snes_runs_cycles_the_same_through_run_cycles() {
    assert_cycles_agree(SystemType::Snes, SNES_ROM, 100_003, 20);
}

#[test]
fn the_n64_runs_frames_the_same_through_run_until_frame() {
    assert_frames_agree(SystemType::N64, N64_ROM, 20);
}

#[test]
fn the_n64_runs_cycles_the_same_through_run_cycles() {
    assert_cycles_agree(SystemType::N64, N64_ROM, 200_003, 20);
}
