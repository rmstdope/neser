//! The N64 homebrew game the MVP plays, N64brew Game Jam 2024 (release 1.2.1), fetched by
//! `scripts/fetch_n64_homebrew.sh` and never committed: every test here skips when it is absent.

use crate::n64::cartridge::Cartridge;
use crate::n64::system::N64;

fn game() -> Option<Vec<u8>> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("roms/n64/homebrew/gamejam2024.z64");
    let rom = std::fs::read(path).ok();
    if rom.is_none() {
        eprintln!("skipped: run scripts/fetch_n64_homebrew.sh to fetch gamejam2024.z64");
    }
    rom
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
