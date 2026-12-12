//! The N64 homebrew game the MVP plays, N64brew Game Jam 2024 (release 1.2.1), fetched by
//! `scripts/fetch_n64_homebrew.sh` and never committed: every test here skips when it is absent,
//! except on CI (`CI` set), where a missing ROM fails the run instead of skipping it.

use crate::n64::cartridge::Cartridge;
use crate::n64::console::{N64Console, button_id};
use crate::n64::system::N64;
use crate::platform::app_context::AppContext;
use crate::platform::emulator::Emulator;

/// A missing ROM skips the test locally, and fails it on CI, where a skip would hide a red.
fn rom_or_skip(rom: Option<Vec<u8>>, on_ci: bool) -> Option<Vec<u8>> {
    if rom.is_none() {
        assert!(
            !on_ci,
            "gamejam2024.z64 is missing on CI: the workflow must run scripts/fetch_n64_homebrew.sh"
        );
        eprintln!("skipped: run scripts/fetch_n64_homebrew.sh to fetch gamejam2024.z64");
    }
    rom
}

fn game() -> Option<Vec<u8>> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("roms/n64/homebrew/gamejam2024.z64");
    rom_or_skip(std::fs::read(path).ok(), std::env::var_os("CI").is_some())
}

#[test]
#[should_panic(expected = "missing on CI")]
fn a_missing_game_jam_fails_on_ci() {
    rom_or_skip(None, true);
}

#[test]
fn a_missing_game_jam_skips_off_ci_and_a_present_one_is_returned() {
    assert!(rom_or_skip(None, false).is_none());
    assert_eq!(rom_or_skip(Some(vec![1]), true), Some(vec![1]));
}

#[test]
fn the_game_jam_boots_through_its_lz4_segments_and_draws_its_first_picture() {
    let Some(rom) = game() else { return };
    let mut n64 = N64::new(Cartridge::from_bytes(&rom).unwrap());
    crate::n64::boot::simulate_boot(&mut n64);
    // Before the compressed segments loaded, the program fell into an address error about 70k
    // steps in and drew nothing.
    for _ in 0..40_000_000 {
        n64.step();
    }
    let frame = n64.frame().expect("the video interface shows a picture");
    let first = &frame.rgba[0..4];
    assert!(
        frame.rgba.chunks(4).any(|pixel| pixel != first),
        "the picture is one flat colour"
    );
}

/// A player at the console the desktop frontend runs: holds buttons for a while and listens.
#[derive(Clone)]
struct Player {
    console: N64Console,
    /// The loudest sample heard since it was last asked for.
    peak: f32,
}

impl Player {
    /// Holds `buttons` for `millions` million CPU steps, then lets go.
    fn hold(&mut self, buttons: &[u8], millions: u64) {
        for &button in buttons {
            self.console.set_button(0, button, true);
        }
        for step in 0..millions * 1_000_000 {
            self.console.run_tick();
            if step % 1024 == 0 {
                while let Some((left, right)) = self.console.get_stereo_sample() {
                    self.peak = self.peak.max(left.abs()).max(right.abs());
                }
            }
        }
        for &button in buttons {
            self.console.set_button(0, button, false);
        }
    }

    fn wait(&mut self, millions: u64) {
        self.hold(&[], millions);
    }

    /// The left quarter of the screen: in 64Beats, player one's lane and score.
    fn first_lane(&self) -> Vec<u8> {
        let picture = self.console.screen_snapshot();
        picture
            .chunks(320 * 3)
            .flat_map(|row| row[..80 * 3].to_vec())
            .collect()
    }

    /// The share of the picture that is black.
    fn black(&self) -> f32 {
        let picture = self.console.screen_snapshot();
        let black = picture
            .chunks(3)
            .filter(|p| p.iter().all(|&c| c < 24))
            .count();
        black as f32 / (picture.len() / 3) as f32
    }
}

/// Billions of instructions, so only an optimised build runs it:
/// `cargo test --release --lib the_game_jam_plays_a_minigame`.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "needs --release: over 5 billion instructions"
)]
fn the_game_jam_plays_a_minigame_with_picture_sound_and_controls() {
    let Some(rom) = game() else { return };
    let mut console = N64Console::new(AppContext::new());
    console.load_rom(&rom, "gamejam2024.z64").unwrap();
    let mut player = Player { console, peak: 0.0 };

    player.wait(1600); // the logos, to the title
    player.hold(&[button_id::START], 50);
    player.wait(400); // "I want to play": For fun!
    player.hold(&[button_id::A], 30);
    player.wait(500); // "Press START to join"
    player.hold(&[button_id::START], 30);
    player.wait(300);
    player.hold(&[button_id::A], 300); // hold A when everyone is ready
    player.wait(300); // AI difficulty: Medium
    player.hold(&[button_id::A], 30);
    player.wait(500); // Game Setup
    player.hold(&[button_id::START], 300); // hold START to finish
    player.wait(300); // the minigames, 64Beats first
    assert!(player.black() < 0.5, "the list of minigames did not appear");
    player.hold(&[button_id::A], 30);
    player.wait(600);
    assert!(
        player.black() > 0.5,
        "64Beats draws arrows on black, {} is black",
        player.black()
    );

    player.peak = 0.0;
    let mut idle = player.clone();
    for _ in 0..10 {
        for button in [
            button_id::C_LEFT,
            button_id::C_UP,
            button_id::C_DOWN,
            button_id::C_RIGHT,
        ] {
            player.hold(&[button], 8);
            player.wait(5);
        }
    }
    idle.wait(520);
    assert!(player.peak > 0.1, "the minigame's music is heard");
    assert!(
        player.first_lane() != idle.first_lane(),
        "player one's lane answers the C-buttons"
    );
}

/// The fill of the title's "N64brew" letters, which no title character draws in.
const TITLE_LETTERS: [u8; 3] = [240, 208, 152];

/// What of a title no character can cover: the side margins (every character drawn so far stays
/// within x 56..=266) with their colours, and where the title words' letters are, which the game
/// draws on top of the character. The character is drawn at random: libdragon's getentropy mixes in
/// DP_CLOCK (the RDP clock), so two boots that differ in timing show different ones (nr-3n73).
fn title_layout(frame: &[u8], width: usize) -> Vec<(usize, [u8; 3])> {
    frame
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, &pixel)| {
            let (x, y) = (i % width, i / width);
            let margin = x < 40 || x >= width - 40;
            let letter = (40..210).contains(&x) && (30..90).contains(&y) && pixel == TITLE_LETTERS;
            (margin || letter).then_some((i, pixel))
        })
        .collect()
}

/// A title as `title_layout` sees it: a background, and letters where the game draws its name.
fn synthetic_title() -> Vec<u8> {
    let mut frame = [200, 200, 0].repeat(320 * 240);
    paint(&mut frame, 50..200, 45..71, TITLE_LETTERS);
    frame
}

fn paint(frame: &mut [u8], xs: std::ops::Range<usize>, ys: std::ops::Range<usize>, rgb: [u8; 3]) {
    for y in ys {
        for x in xs.clone() {
            frame[(y * 320 + x) * 3..][..3].copy_from_slice(&rgb);
        }
    }
}

#[test]
fn a_title_character_behind_the_words_and_between_the_margins_keeps_the_layout() {
    let title = synthetic_title();
    let mut with_character = title.clone();
    // Behind the words: above and below them, and showing through their box beside the letters.
    paint(&mut with_character, 40..280, 0..45, [240, 0, 0]);
    paint(&mut with_character, 40..50, 45..71, [240, 0, 0]);
    paint(&mut with_character, 200..280, 45..71, [240, 0, 0]);
    paint(&mut with_character, 40..280, 71..240, [240, 0, 0]);
    assert!(title_layout(&title, 320) == title_layout(&with_character, 320));
}

#[test]
fn moved_or_missing_title_words_and_a_changed_margin_change_the_layout() {
    let title = synthetic_title();
    let background = [200, 200, 0];
    let mut moved = title.clone();
    paint(&mut moved, 50..200, 45..71, background);
    paint(&mut moved, 51..201, 45..71, TITLE_LETTERS);
    let mut missing = title.clone();
    paint(&mut missing, 50..200, 45..71, background);
    let mut left = title.clone();
    paint(&mut left, 39..40, 239..240, [0, 0, 0]);
    let mut right = title.clone();
    paint(&mut right, 280..281, 0..1, [0, 0, 0]);
    for changed in [moved, missing, left, right] {
        assert!(title_layout(&title, 320) != title_layout(&changed, 320));
    }
}

/// The game keeps its progress in a 4 Kbit EEPROM (`savestate.c`): a "For glory!" round marks it as
/// under way, and a boot that finds that mark asks "A crash was detected. Would you like to restore
/// the save?" on black instead of going to its title. That prompt is the game finding its save, as
/// it does in the browser after a reload (nr-9pbb). Release only: `cargo test --release --lib
/// the_game_jams_eeprom_save`.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "needs --release: over 3 billion instructions"
)]
fn the_game_jams_eeprom_save_is_found_again_on_the_next_boot() {
    let Some(rom) = game() else { return };
    let boot = |save: Option<&[u8]>| {
        let mut console = N64Console::new(AppContext::new());
        // A name in no directory, so no `.sav` beside it is read.
        console
            .load_rom(&rom, "/nonexistent/gamejam2024.z64")
            .unwrap();
        if let Some(save) = save {
            console.restore_cartridge_save(save).unwrap();
        }
        Player { console, peak: 0.0 }
    };

    let mut player = boot(None);
    player.wait(1600); // the logos, to the title
    let title = player.console.screen_snapshot();
    assert!(player.black() < 0.5, "a blank cartridge boots to the title");
    player.hold(&[button_id::START], 50);
    player.wait(400); // "I want to play": For glory!
    player.hold(&[button_id::D_DOWN], 10);
    player.wait(100);
    player.hold(&[button_id::A], 30);
    player.wait(500); // "Press START to join"
    player.hold(&[button_id::START], 30);
    player.wait(300);
    player.hold(&[button_id::A], 300); // hold A when everyone is ready
    player.wait(300); // AI difficulty
    player.hold(&[button_id::A], 30);
    player.wait(500); // Game Setup
    player.hold(&[button_id::START], 300); // hold START to finish
    player.wait(1200); // the roulette: "Game selected, press A to begin"
    let set_up = player.console.cartridge_save().unwrap().to_vec();
    assert_eq!(&set_up[..4], b"NBGJ", "Game Setup wrote the game's save");
    player.hold(&[button_id::A], 30);
    player.wait(300);
    let under_way = player.console.cartridge_save().unwrap().to_vec();
    assert_ne!(under_way, set_up, "the round marked the save as under way");

    // The save from before the round holds no mark: the game goes to its title as with none.
    let mut calm = boot(Some(&set_up));
    calm.wait(1600);
    let width = calm.console.screen_width() as usize;
    let layout = title_layout(&title, width);
    let letters = layout.iter().filter(|(_, p)| *p == TITLE_LETTERS).count();
    assert!(
        letters > 1000,
        "the title words are drawn: {letters} pixels"
    );
    // Not `assert_eq!`, which would print tens of thousands of pixels.
    assert!(
        title_layout(&calm.console.screen_snapshot(), width) == layout,
        "the title is the same but for its character"
    );

    let mut next = boot(Some(&under_way));
    next.wait(1600);
    let prompt = next.console.screen_snapshot();
    let white = prompt
        .chunks(3)
        .filter(|p| p.iter().all(|&c| c > 200))
        .count();
    assert!(
        next.black() > 0.8 && white > 300,
        "the crash prompt is white text on black: {} black, {white} white pixels",
        next.black()
    );
    // It is the prompt waiting for an answer, not a hang: A answers it.
    next.hold(&[button_id::A], 30);
    next.wait(300);
    assert_ne!(
        next.console.screen_snapshot(),
        prompt,
        "A answers the prompt"
    );
}

#[test]
fn the_game_jams_rsp_tasks_replay_as_they_ran() {
    use crate::n64::bench::{CPU_HZ, Scene, SceneRun};
    use crate::n64::rsp::replay::Replay;
    let Some(rom) = game() else { return };
    let mut run = SceneRun::new(&rom, Scene::Beats64.presses()).unwrap();
    run.record_rsp_tasks();
    run.run_cycles(10 * CPU_HZ);
    let recording = run.take_rsp_recording();
    assert!(
        recording.tasks.len() > 100,
        "{} tasks in 10 s",
        recording.tasks.len()
    );
    // Through bytes, as the browser receives them.
    let mut replay = Replay::from_bytes(&Replay::to_bytes(&recording)).unwrap();
    let mut clock = 0.0;
    let checked = replay.time_tasks(0, replay.tasks(), &mut || {
        clock += 1.0;
        clock
    });
    assert_eq!(checked, Ok(1.0), "every task ends as it did");
}
