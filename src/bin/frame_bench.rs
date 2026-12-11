//! Runs any console's ROM headless for a number of frames and prints the frame timing, for
//! performance work. Frames are run as autorun and headless capture run them, through
//! `Console::run_one_frame_discarding_audio`, so the platform layer's frame loop is what is timed.

use neser::platform::app_context::{AppContext, IntoSharedAppContext};
use neser::platform::config::Config;
use neser::platform::emulator::Console;
use neser::platform::rom_loader::load_console;
use std::time::{Duration, Instant};

/// Frames run before anything is timed.
const WARMUP_FRAMES: usize = 60;
/// Extra timed runs, to show how steady the number is.
const STABILITY_RUNS: usize = 5;

fn main() {
    let mut args = std::env::args().skip(1);
    let rom_path = args.next().expect("Usage: frame_bench <rom_path> [frames]");
    let num_frames: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(600);

    let mut console = load(&rom_path).unwrap_or_else(|err| panic!("{rom_path}: {err}"));
    run_frames(&mut console, WARMUP_FRAMES);

    let elapsed = run_frames(&mut console, num_frames);
    let total_ms = elapsed.as_secs_f64() * 1000.0;
    let per_frame_ms = total_ms / num_frames as f64;
    let fps = num_frames as f64 / elapsed.as_secs_f64();
    let real_time = real_time_percent(&console, num_frames, elapsed);

    println!("ROM: {rom_path}");
    println!("Console: {:?}", console.system_type());
    println!("Frames: {num_frames}");
    println!("Total: {total_ms:.1}ms");
    println!("Per frame: {per_frame_ms:.3}ms");
    println!("FPS: {fps:.1}");
    println!("Real time: {real_time:.0}%");

    println!("\nStability check ({STABILITY_RUNS} runs of {num_frames} frames):");
    for i in 0..STABILITY_RUNS {
        let run_elapsed = run_frames(&mut console, num_frames);
        let per_frame = run_elapsed.as_secs_f64() * 1000.0 / num_frames as f64;
        let real_time = real_time_percent(&console, num_frames, run_elapsed);
        println!(
            "  Run {}: {per_frame:.3}ms/frame, {real_time:.0}% of real time",
            i + 1
        );
    }
}

/// The console that runs `rom_path`, chosen by its extension, as the desktop loads it.
fn load(rom_path: &str) -> Result<Console, String> {
    let app_context = AppContext::new_with_config(Config::default()).into_shared();
    load_console(&app_context, rom_path)
}

/// Runs `frames` frames and returns how long they took.
fn run_frames(console: &mut Console, frames: usize) -> Duration {
    let start = Instant::now();
    for _ in 0..frames {
        console.run_one_frame_discarding_audio();
    }
    start.elapsed()
}

/// The console time `frames` frames stand for, over the time they took, as a percentage.
fn real_time_percent(console: &Console, frames: usize, elapsed: Duration) -> f64 {
    let console_time = console.target_frame_duration().as_secs_f64() * frames as f64;
    100.0 * console_time / elapsed.as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use neser::platform::emulator::SystemType;

    #[test]
    fn a_game_boy_rom_is_run_by_the_game_boy() {
        let mut console = load("roms/gb/automated_tests/acid/dmg-acid2.gb").expect("loads");
        assert_eq!(console.system_type(), SystemType::GameBoy);
        let blank = console.screen_crc32();
        run_frames(&mut console, 30);
        assert_ne!(console.screen_crc32(), blank, "the frames were run");
    }

    #[test]
    fn an_snes_rom_is_run_by_the_snes() {
        let console = load(
            "roms/snes/automated_tests/snes_test_roms/PeterLemon/SNES-PPU-Mode7/RotZoom/RotZoom.sfc",
        )
        .expect("loads");
        assert_eq!(console.system_type(), SystemType::Snes);
    }

    #[test]
    fn real_time_is_console_time_over_wall_time() {
        let console = load("roms/gb/automated_tests/acid/dmg-acid2.gb").expect("loads");
        let frame = console.target_frame_duration();
        let percent = real_time_percent(&console, 10, frame * 5);
        assert!((percent - 200.0).abs() < 1e-6, "{percent}");
    }
}
