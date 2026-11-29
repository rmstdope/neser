//! Replay a recording headless on any [`Console`]: the engine behind
//! `--recalculate-autorun` and the NES recording regression tests.
//!
//! Each frame puts the recorded input back with [`Console::apply_autorun_input`]
//! (whose two bytes each core defines), then
//! [`Console::run_one_frame_discarding_audio`], the frame-step desktop headless
//! playback uses, then reads [`Console::screen_crc32`] at each checkpoint frame.
//! So a CRC written here is the CRC playback checks, for every console that
//! implements the generic [`crate::platform::emulator::Emulator`] calls.

use crate::platform::app_context::SharedAppContext;
use crate::platform::autorun::AutorunFile;
use crate::platform::emulator::Console;
use crate::platform::rom_loader::load_console;

/// Replay `file` on `console` from power-on and call `on_checkpoint(index, crc)`
/// with the screen CRC at each checkpoint's frame, in checkpoint order.
///
/// Returns how many checkpoints were reached. The console must be freshly
/// loaded, as [`crate::platform::rom_loader::load_console`] returns it.
pub fn replay_checkpoint_crcs(
    console: &mut Console,
    file: &AutorunFile,
    mut on_checkpoint: impl FnMut(usize, u32),
) -> usize {
    let mut next_checkpoint = 0usize;
    for (frame_index, frame) in file.frames.iter().enumerate() {
        console.apply_autorun_input(frame.player1, frame.player2);
        console.run_one_frame_discarding_audio();

        while file
            .checkpoints
            .get(next_checkpoint)
            .is_some_and(|cp| cp.frame_index as usize == frame_index)
        {
            on_checkpoint(next_checkpoint, console.screen_crc32());
            next_checkpoint += 1;
        }
    }
    next_checkpoint
}

/// Replay `file` on `console` from power-on, overwriting each checkpoint's
/// screen CRC, and report progress as `(done, total)` after each one.
///
/// Returns how many checkpoints were rewritten.
pub fn recalculate_console_checkpoint_crcs(
    console: &mut Console,
    file: &mut AutorunFile,
    mut on_progress: impl FnMut(usize, usize),
) -> usize {
    let total = file.checkpoints.len();
    let mut crcs = Vec::with_capacity(total);
    replay_checkpoint_crcs(console, file, |index, crc| {
        crcs.push(crc);
        on_progress(index + 1, total);
    });
    for (checkpoint, crc) in file.checkpoints.iter_mut().zip(&crcs) {
        checkpoint.screen_crc = *crc;
    }
    crcs.len()
}

/// `--recalculate-autorun`: load `rom_path` as the desktop plays it back
/// ([`load_console`], with the player's configuration and the zero RAM the flag
/// forces), whatever its console, and rewrite `file`'s checkpoint CRCs on it.
pub fn recalculate_rom_checkpoint_crcs(
    app_context: &SharedAppContext,
    rom_path: &str,
    file: &mut AutorunFile,
    on_progress: impl FnMut(usize, usize),
) -> Result<usize, String> {
    let mut console = load_console(app_context, rom_path)?;
    Ok(recalculate_console_checkpoint_crcs(
        &mut console,
        file,
        on_progress,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::app_context::{AppContext, IntoSharedAppContext};
    use crate::platform::autorun::{AUTORUN_VERSION, AutorunCheckpoint, AutorunFrame};
    use crate::platform::config::Config;

    const NES_ROM: &str = "roms/nes/automated_tests/branch_timing_tests/1.Branch_Basics.nes";
    const GBA_ROM: &str = "roms/gba/automated_tests/armwrestler/armwrestler.gba";
    const SNES_ROM: &str =
        "roms/snes/automated_tests/snes_test_roms/PeterLemon/SNES-PPU-Mode7/RotZoom/RotZoom.sfc";

    fn console_for(rom_path: &str) -> Console {
        console_with_colors(rom_path, false)
    }

    /// A console for `rom_path` with the GBA Colors (LCD colour correction)
    /// setting at `gba_colors`.
    fn console_with_colors(rom_path: &str, gba_colors: bool) -> Console {
        let mut config = Config::default();
        config.gba.color_correction = gba_colors;
        config.gba.bios_path = Some("embedded".to_string());
        config.gba.skip_bios_intro = true;
        let mut console = match rom_path.rsplit('.').next() {
            Some("nes") => Console::new_nes(AppContext::new_with_config(config).into_shared()),
            Some("gba") => Console::new_gba(AppContext::new_with_config(config).into_shared()),
            _ => Console::new_snes(AppContext::new_with_config(config).into_shared()),
        };
        let rom = std::fs::read(rom_path).expect("read ROM");
        console.load_rom(&rom, rom_path).expect("load ROM");
        console
    }

    /// A recording of `frames` frames, Start held on frames 20..24, with a
    /// checkpoint on each frame of `checkpoint_frames` and stale CRCs.
    fn recording(frames: usize, checkpoint_frames: &[u32]) -> AutorunFile {
        AutorunFile {
            version: AUTORUN_VERSION,
            frames: (0..frames)
                .map(|f| AutorunFrame {
                    player1: if (20..24).contains(&f) { 0b1000 } else { 0 },
                    player2: 0,
                })
                .collect(),
            checkpoints: checkpoint_frames
                .iter()
                .map(|&frame_index| AutorunCheckpoint {
                    frame_index,
                    screen_crc: 0xDEAD_BEEF,
                    state_bytes: vec![],
                })
                .collect(),
        }
    }

    /// The CRCs a console shows after each checkpoint frame, stepped by hand.
    fn crcs_stepped_by_hand(rom_path: &str, file: &AutorunFile) -> Vec<u32> {
        let mut console = console_for(rom_path);
        let mut crcs = Vec::new();
        for (frame_index, frame) in file.frames.iter().enumerate() {
            console.apply_autorun_input(frame.player1, frame.player2);
            console.run_one_frame_discarding_audio();
            for cp in &file.checkpoints {
                if cp.frame_index as usize == frame_index {
                    crcs.push(console.screen_crc32());
                }
            }
        }
        crcs
    }

    fn assert_recalculates(rom_path: &str) {
        let mut file = recording(60, &[29, 59]);
        let expected = crcs_stepped_by_hand(rom_path, &file);
        let mut progress = Vec::new();

        let updated = recalculate_console_checkpoint_crcs(
            &mut console_for(rom_path),
            &mut file,
            |done, total| progress.push((done, total)),
        );

        assert_eq!(updated, 2, "{rom_path}");
        assert_eq!(progress, vec![(1, 2), (2, 2)], "{rom_path}");
        let written: Vec<u32> = file.checkpoints.iter().map(|cp| cp.screen_crc).collect();
        assert_eq!(written, expected, "{rom_path}: the CRCs playback checks");
        assert!(written.iter().all(|&crc| crc != 0xDEAD_BEEF));
    }

    #[test]
    fn recalculate_rewrites_a_nes_recordings_crcs() {
        assert_recalculates(NES_ROM);
    }

    #[test]
    fn recalculate_rewrites_a_gba_recordings_crcs() {
        assert_recalculates(GBA_ROM);
    }

    #[test]
    fn recalculate_rewrites_a_snes_recordings_crcs() {
        assert_recalculates(SNES_ROM);
    }

    /// Every console goes through `load_console`: a GBA ROM is recalculated
    /// as a GBA, not loaded as an NES cartridge.
    #[test]
    fn recalculate_rom_loads_a_gba_rom_as_a_gba() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rom = dir.path().join("armwrestler.gba");
        std::fs::copy(GBA_ROM, &rom).expect("copy GBA ROM");
        let mut config = Config::default();
        config.gba.bios_path = Some("embedded".to_string());
        config.gba.skip_bios_intro = true;
        let app_context = AppContext::new_with_config(config).into_shared();
        let mut file = recording(60, &[29, 59]);
        let expected = crcs_stepped_by_hand(GBA_ROM, &file);

        let updated = recalculate_rom_checkpoint_crcs(
            &app_context,
            rom.to_str().expect("utf-8 path"),
            &mut file,
            |_, _| {},
        )
        .expect("a GBA ROM is recalculated");

        assert_eq!(updated, 2);
        let written: Vec<u32> = file.checkpoints.iter().map(|cp| cp.screen_crc).collect();
        assert_eq!(written, expected);
    }

    /// A GBA run recorded under one Colors setting matches every checkpoint
    /// when replayed under the other (nr-thfz).
    #[test]
    fn a_gba_recording_matches_its_checkpoints_under_either_colors_setting() {
        for recorded_with in [false, true] {
            let mut file = recording(60, &[29, 59]);
            recalculate_console_checkpoint_crcs(
                &mut console_with_colors(GBA_ROM, recorded_with),
                &mut file,
                |_, _| {},
            );
            let recorded: Vec<u32> = file.checkpoints.iter().map(|cp| cp.screen_crc).collect();

            let mut replayed = Vec::new();
            let mut console = console_with_colors(GBA_ROM, !recorded_with);
            replay_checkpoint_crcs(&mut console, &file, |_, crc| replayed.push(crc));

            assert_eq!(replayed, recorded, "recorded with Colors {recorded_with}");
        }
    }

    #[test]
    fn replay_reports_every_checkpoint_on_a_frame_in_order() {
        // A trimmed or extended recording can hold two checkpoints on one frame.
        let file = recording(10, &[3, 9, 9]);
        let mut seen = Vec::new();

        let reached = replay_checkpoint_crcs(&mut console_for(NES_ROM), &file, |index, crc| {
            seen.push((index, crc))
        });

        assert_eq!(reached, 3);
        assert_eq!(
            seen.iter().map(|&(index, _)| index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(seen[1].1, seen[2].1, "one frame, one screen");
    }

    #[test]
    fn replay_stops_at_the_last_recorded_frame() {
        // A checkpoint past the recording's end is never reached.
        let file = recording(5, &[4, 7]);
        assert_eq!(
            replay_checkpoint_crcs(&mut console_for(NES_ROM), &file, |_, _| {}),
            1
        );
    }
}
