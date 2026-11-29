//! Rewrite a recording's checkpoint CRCs by replaying it on any [`Console`]
//! the desktop can step headless (`--recalculate-autorun`).
//!
//! The replay makes the same three calls as desktop headless playback
//! (`NativeEventLoop`): the recorded joypad bitmasks on ports 1 and 2, one
//! frame with its audio discarded, then [`Console::screen_crc32`]. So a CRC
//! written here is the CRC that playback checks.

use crate::platform::autorun::AutorunFile;
use crate::platform::emulator::Console;

/// Replay `file` on `console` from power-on, overwriting each checkpoint's
/// screen CRC, and report progress as `(done, total)` after each one.
///
/// Returns how many checkpoints were rewritten. A console the desktop cannot
/// step headless (GBA, SNES) is refused before the file is touched. The
/// console must be freshly loaded, as [`crate::platform::rom_loader::load_console`]
/// returns it.
pub fn recalculate_console_checkpoint_crcs<F>(
    console: &mut Console,
    file: &mut AutorunFile,
    mut on_progress: F,
) -> Result<usize, String>
where
    F: FnMut(usize, usize),
{
    if !matches!(console, Console::Nes(_) | Console::GameBoy(_)) {
        return Err(format!(
            "Recalculating autorun checkpoints is not supported for {:?} ROMs",
            console.system_type()
        ));
    }

    let total = file.checkpoints.len();
    let mut next_checkpoint = 0usize;
    for (frame_index, frame) in file.frames.iter().enumerate() {
        console.set_joypad_button_states(1, frame.player1);
        console.set_joypad_button_states(2, frame.player2);
        match console {
            Console::Nes(nes) => nes.run_one_frame_discarding_audio(),
            Console::GameBoy(_) => console.run_one_frame_discarding_audio(),
            Console::GameBoyAdvance(_) | Console::Snes(_) => unreachable!("refused above"),
        }

        while next_checkpoint < total
            && file.checkpoints[next_checkpoint].frame_index as usize == frame_index
        {
            file.checkpoints[next_checkpoint].screen_crc = console.screen_crc32();
            next_checkpoint += 1;
            on_progress(next_checkpoint, total);
        }
    }

    Ok(next_checkpoint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::app_context::{AppContext, IntoSharedAppContext};
    use crate::platform::autorun::{AUTORUN_VERSION, AutorunCheckpoint, AutorunFrame};

    #[test]
    fn recalculate_refuses_a_console_it_cannot_step() {
        let mut console = Console::new_gba(AppContext::default().into_shared());
        let mut file = AutorunFile {
            version: AUTORUN_VERSION,
            frames: vec![AutorunFrame {
                player1: 0,
                player2: 0,
            }],
            checkpoints: vec![AutorunCheckpoint {
                frame_index: 0,
                screen_crc: 0xDEAD_BEEF,
                state_bytes: vec![],
            }],
        };

        let result = recalculate_console_checkpoint_crcs(&mut console, &mut file, |_, _| {
            panic!("no progress for a refused console")
        });

        assert!(result.is_err());
        assert_eq!(file.checkpoints[0].screen_crc, 0xDEAD_BEEF);
    }
}
