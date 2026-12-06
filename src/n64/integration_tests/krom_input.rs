//! Krom's Input CPU demo (`roms/n64/automated_tests/krom_input`, Unlicense, from
//! <https://github.com/PeterLemon/N64> `Input/CPU`) run headless with scripted input (nr-qwhh.11).
//!
//! The ROM sets up a 320x240 32-bit frame buffer at RDRAM 0x100000, sends a joybus frame that polls
//! the controller on channel 0 (one 64-byte SI DMA to the PIF), then once per video frame reads the
//! answer back with an SI DMA and moves a white pixel, starting at (160, 120), one pixel per frame
//! in each D-pad direction held. There is no video interface yet, so a frame here is the stub's
//! 525 reads of VI_V_CURRENT_LINE, which the ROM's scanline wait spends once per loop.
//! Analog stick and the other buttons are not read by this ROM: `si.rs` and `system.rs` pin them.

use crate::n64::si::{ControllerState, button};
use crate::n64::system::N64;
use crate::n64::test_system::boot_rom;
use std::path::PathBuf;

const FRAMEBUFFER: usize = 0x10_0000;
const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const WHITE: u32 = 0xFFFF_FFFF;
const LINES_PER_FRAME: u64 = 525;

fn boot() -> N64 {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/krom_input/InputCPU.N64");
    boot_rom(&std::fs::read(path).expect("Krom's InputCPU ROM"))
}

fn press(n64: &mut N64, buttons: u16) {
    n64.set_controller(
        0,
        Some(ControllerState {
            buttons,
            x: 0,
            y: 0,
        }),
    );
}

/// Runs the ROM for `frames` more video frames. The stub video interface counts a frame in a few
/// thousand instructions, far faster than the console, which would leave the ROM's second SI DMA
/// overlapping the first; so each SI transfer is let finish (as the real frame wait would) at once.
fn run_frames(n64: &mut N64, frames: u64) {
    let target = n64.bus.vi_line_reads + frames * LINES_PER_FRAME;
    while n64.bus.vi_line_reads < target {
        n64.step();
        if n64.bus.si.busy() {
            n64.bus.tick(10_000);
        }
    }
}

/// Every white pixel the ROM has drawn, (x, y).
fn whites(n64: &N64) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let a = FRAMEBUFFER + (y * WIDTH + x) * 4;
            if u32::from_be_bytes(n64.bus.rdram[a..a + 4].try_into().unwrap()) == WHITE {
                out.push((x, y));
            }
        }
    }
    out
}

#[test]
fn with_no_button_held_the_pixel_stays_where_it_started() {
    let mut n64 = boot();
    run_frames(&mut n64, 6);
    assert_eq!(whites(&n64), vec![(160, 120)]);
}

#[test]
fn each_d_pad_direction_moves_the_pixel_that_way() {
    for (held, step) in [
        (button::RIGHT, (1i32, 0i32)),
        (button::LEFT, (-1, 0)),
        (button::UP, (0, -1)),
        (button::DOWN, (0, 1)),
    ] {
        let mut n64 = boot();
        run_frames(&mut n64, 3);
        press(&mut n64, held);
        run_frames(&mut n64, 6);
        let trail = whites(&n64);
        assert!(trail.len() >= 5, "{held:#06x}: {trail:?}");
        // The trail walks away from (160, 120) one pixel per frame, in the direction held.
        let mut trail = trail;
        trail.sort_by_key(|&(x, y)| x as i32 * step.0 + y as i32 * step.1);
        for (i, &(x, y)) in trail.iter().enumerate() {
            let want = (160 + step.0 * i as i32, 120 + step.1 * i as i32);
            assert_eq!((x as i32, y as i32), want, "{held:#06x}, pixel {i}");
        }
    }
}

#[test]
fn letting_go_stops_the_pixel_and_two_directions_move_it_diagonally() {
    let mut n64 = boot();
    press(&mut n64, button::RIGHT | button::DOWN);
    run_frames(&mut n64, 5);
    let diagonal = whites(&n64);
    assert!(diagonal.len() >= 4);
    assert!(
        diagonal
            .iter()
            .all(|&(x, y)| x as i32 - 160 == y as i32 - 120)
    );
    press(&mut n64, 0);
    run_frames(&mut n64, 2);
    let stopped = whites(&n64);
    run_frames(&mut n64, 4);
    assert_eq!(whites(&n64), stopped, "nothing new is drawn");
}
