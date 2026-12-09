//! A state saved in the middle of a test ROM's work and loaded into a console that only booted the
//! ROM runs on exactly as the one it was saved from: whatever the machine holds is in the state
//! (nr-zbja).

use crate::n64::console::N64Console;
use crate::platform::app_context::AppContext;
use crate::platform::emulator::Emulator;

const AFTER: usize = 4_000_000;

fn booted(rom: &str) -> N64Console {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests")
        .join(rom);
    let image = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut console = N64Console::new(AppContext::new());
    console.load_rom(&image, rom).unwrap();
    console
}

/// Runs on and returns what the player saw and heard, with the state the run ends in.
fn play(console: &mut N64Console) -> (Vec<u8>, Vec<(f32, f32)>, Vec<u8>) {
    let mut heard = Vec::new();
    for _ in 0..AFTER {
        console.run_tick();
        while let Some(sample) = console.get_stereo_sample() {
            heard.push(sample);
        }
    }
    let state = console.save_state_bytes().unwrap();
    (console.screen_snapshot(), heard, state)
}

/// What a ROM puts out after the save, so that comparing it says something.
enum Shows {
    Picture,
    Sound,
}

fn resumes_where_it_was_saved(rom: &str, shows: Shows) {
    let before = 3_000_000;
    let mut original = booted(rom);
    for _ in 0..before {
        original.run_tick();
        while original.get_stereo_sample().is_some() {}
    }
    let state = original.save_state_bytes().unwrap();
    let shown = original.fields();
    let mut resumed = booted(rom);
    resumed.load_state_bytes(&state).unwrap();

    let (picture, heard, end) = play(&mut original);
    let (resumed_picture, resumed_heard, resumed_end) = play(&mut resumed);
    match shows {
        Shows::Picture => {
            assert!(
                original.fields() > shown + 1,
                "{rom}: no frames after the save"
            );
            assert!(picture.iter().any(|&b| b != 0), "{rom}: a blank picture");
        }
        Shows::Sound => assert!(heard.iter().any(|&s| s != (0.0, 0.0)), "{rom}: silence"),
    }
    assert!(resumed_picture == picture, "{rom}: another picture");
    assert!(resumed_heard == heard, "{rom}: other sound");
    assert!(resumed_end == end, "{rom}: another machine");
}

#[test]
fn a_game_drawing_resumes_where_it_was_saved() {
    resumes_where_it_was_saved(
        "krom_rdp/Cycle1TextureTriangle16BPPI4B320X240.N64",
        Shows::Picture,
    );
}

#[test]
fn a_game_playing_sound_resumes_where_it_was_saved() {
    resumes_where_it_was_saved("krom_sound/DoubleShotSTEREO16BIT.N64", Shows::Sound);
}
