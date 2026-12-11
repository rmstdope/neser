use std::cell::RefCell;

use crate::gb::debugging::control::GbDebuggerController;
use crate::gba::debugging::GbaDebuggerController;
use crate::platform::audio::{EmulatorAudio, normalize_nes_sample};
use crate::platform::debugging::Tracing;
use crate::platform::emulator::{Console, Emulator};
use crate::snes::debugging::controller::SnesDebuggerController;
use crate::{frontends::native::NativeAudio, nes::debugging::control::DebuggerController};

pub(crate) struct NativeFrameRunner;

/// The desktop app's debugger controllers, one per console that has one.
pub(crate) struct DebuggerControllers<'a> {
    pub(crate) nes: &'a DebuggerController,
    pub(crate) gb: &'a GbDebuggerController,
    pub(crate) gba: &'a GbaDebuggerController,
    pub(crate) snes: &'a SnesDebuggerController,
}

/// The same controllers, for running a frame.
pub(crate) struct DebuggerControllersMut<'a> {
    pub(crate) nes: &'a mut DebuggerController,
    pub(crate) gb: &'a mut GbDebuggerController,
    pub(crate) gba: &'a mut GbaDebuggerController,
    pub(crate) snes: &'a mut SnesDebuggerController,
}

impl NativeFrameRunner {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn debugger_paused(
        &self,
        console: &Console,
        controllers: &DebuggerControllers,
    ) -> bool {
        match console {
            Console::Nes(_) => controllers.nes.is_paused(),
            Console::GameBoy(_) => controllers.gb.is_paused(),
            Console::GameBoyAdvance(_) => controllers.gba.is_paused(),
            Console::Snes(_) => controllers.snes.is_paused(),
            // The N64 has no debugger: nothing pauses it.
            Console::N64(_) => false,
        }
    }

    pub(crate) fn debugger_open(
        &self,
        console: &Console,
        controllers: &DebuggerControllers,
    ) -> bool {
        match console {
            Console::Nes(_) => controllers.nes.is_debugger_open(),
            Console::GameBoy(_) => controllers.gb.is_debugger_open(),
            Console::GameBoyAdvance(_) => controllers.gba.is_debugger_open(),
            Console::Snes(_) => controllers.snes.is_debugger_open(),
            Console::N64(_) => false,
        }
    }

    pub(crate) fn run_frame(
        &self,
        console: &mut Console,
        tracing: &Tracing,
        controllers: DebuggerControllersMut<'_>,
        audio_cell: &RefCell<Option<NativeAudio>>,
    ) {
        let DebuggerControllersMut {
            nes: debugger_controller,
            gb: gb_debugger_controller,
            gba: gba_debugger_controller,
            snes: snes_debugger_controller,
        } = controllers;
        if let Some(nes) = console.as_nes_mut() {
            debugger_controller.run_frame(nes, tracing, &mut |nes| {
                if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                    while nes.sample_ready() {
                        if let Some(sample) = nes.get_sample() {
                            audio.queue_sample(normalize_nes_sample(sample));
                        }
                    }
                }
            });
        } else if let Some(gb) = console.as_gameboy_mut() {
            gb.run_frame_with_debugger(gb_debugger_controller, audio_cell);
        } else if let Some(gba) = console.as_gba_mut() {
            gba_debugger_controller.run_frame(gba, &mut |gba| {
                if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                    while gba.sample_ready() {
                        if let Some((left, right)) = gba.get_stereo_sample() {
                            audio.queue_stereo_sample(left, right);
                        }
                    }
                }
            });
        } else if let Some(n64) = console.as_n64_mut() {
            // A batch per call, not an instruction (nr-99pa.6): it stops when there is a frame or
            // sound to take.
            while !n64.is_ready_to_render() {
                if n64.run_batch(u64::MAX).steps == 0 {
                    break;
                }
                if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                    while let Some((left, right)) = n64.get_stereo_sample() {
                        audio.queue_stereo_sample(left, right);
                    }
                }
            }
        } else if let Some(snes) = console.as_snes_mut() {
            snes_debugger_controller.run_frame(snes, &mut |snes| {
                if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                    while snes.sample_ready() {
                        if let Some(sample) = snes.get_sample() {
                            audio.queue_sample(sample);
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::app_context::{AppContext, IntoSharedAppContext};

    fn make_console(system: &str) -> Console {
        let context = AppContext::new().into_shared();
        match system {
            "nes" => Console::new_nes(context),
            "gb" => Console::new_gameboy(context),
            "gba" => Console::new_gba(context),
            "snes" => Console::new_snes(context),
            _ => unreachable!(),
        }
    }

    #[test]
    fn debugger_state_routes_to_supported_console_controllers() {
        let runner = NativeFrameRunner::new();
        let nes = DebuggerController::new(&[], true);
        let gb = GbDebuggerController::new(&[], true);
        let gba = GbaDebuggerController::new(true);
        let snes = SnesDebuggerController::new(true);
        let controllers = DebuggerControllers {
            nes: &nes,
            gb: &gb,
            gba: &gba,
            snes: &snes,
        };
        for system in ["nes", "gb", "gba", "snes"] {
            let console = make_console(system);
            assert!(runner.debugger_paused(&console, &controllers), "{system}");
            assert!(runner.debugger_open(&console, &controllers), "{system}");
        }
    }

    #[test]
    fn a_closed_snes_debugger_leaves_the_game_running() {
        let runner = NativeFrameRunner::new();
        let nes = DebuggerController::new(&[], false);
        let gb = GbDebuggerController::new(&[], false);
        let gba = GbaDebuggerController::new(false);
        let snes = SnesDebuggerController::new(false);
        let controllers = DebuggerControllers {
            nes: &nes,
            gb: &gb,
            gba: &gba,
            snes: &snes,
        };
        let console = make_console("snes");
        assert!(!runner.debugger_paused(&console, &controllers));
        assert!(!runner.debugger_open(&console, &controllers));
    }

    #[test]
    fn a_closed_gba_debugger_leaves_the_game_running() {
        let runner = NativeFrameRunner::new();
        let nes = DebuggerController::new(&[], false);
        let gb = GbDebuggerController::new(&[], false);
        let gba = GbaDebuggerController::new(false);
        let snes = SnesDebuggerController::new(false);
        let controllers = DebuggerControllers {
            nes: &nes,
            gb: &gb,
            gba: &gba,
            snes: &snes,
        };
        let console = make_console("gba");
        assert!(!runner.debugger_paused(&console, &controllers));
        assert!(!runner.debugger_open(&console, &controllers));
    }
}
