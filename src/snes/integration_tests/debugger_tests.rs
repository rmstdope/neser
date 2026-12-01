//! The desktop SNES debugger on a real ROM: gilyon's `cputest.sfc` stops at a
//! PC breakpoint just past its reset entry, steps one instruction into the
//! trace, and runs to the next VBlank.

use crate::platform::debugging::breakpoints::BreakpointKind;
use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::debugging::controller::{SnesDebuggerController, SnesDebuggerUiAction};
use crate::snes::debugging::disasm::line_at;
use crate::snes::debugging::snapshot::{SnesDebuggerViewState, format_code_line};
use crate::snes::test_support::snes_test_app_context;

const ROM: &str = "roms/snes/automated_tests/snes_test_roms/gilyon/cputest.sfc";

fn run_until_paused(dbg: &mut SnesDebuggerController, snes: &mut Snes, max_frames: u32) {
    for _ in 0..max_frames {
        dbg.run_frame(snes, &mut |_| {});
        snes.clear_ready_to_render();
        if dbg.is_paused() {
            return;
        }
    }
}

#[test]
fn snes_debugger_stops_cputest_at_a_pc_breakpoint_and_steps() {
    let mut snes = Snes::new(snes_test_app_context());
    let rom = std::fs::read(ROM).expect("cputest ROM");
    snes.load_rom(&rom, ROM).expect("valid ROM");

    // The instruction after the reset entry: past the first step, not the stop F5 makes.
    let reset = snes.debug_probe().unwrap().pc24();
    let first = line_at(&|a| snes.debug_peek(a).unwrap_or(0), reset, true, true);
    let target = reset + first.bytes.len() as u32;

    let mut dbg = SnesDebuggerController::new(false);
    dbg.breakpoints_mut().add(BreakpointKind::Pc(target));
    run_until_paused(&mut dbg, &mut snes, 10);
    assert!(
        dbg.is_paused() && dbg.is_debugger_open(),
        "never reached it"
    );
    assert_eq!(snes.debug_probe().unwrap().pc24(), target);
    assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(target)));
    assert!(
        dbg.trace().is_empty(),
        "the trace starts when the debugger opens"
    );

    let view = SnesDebuggerViewState::default();
    let snapshot = view.snapshot(&mut snes, dbg.trace()).unwrap();
    let current = snapshot.disasm.iter().find(|l| l.is_current).unwrap();
    assert!(
        format_code_line(current).starts_with(&format!("{target:06X}: ")),
        "{}",
        format_code_line(current)
    );

    dbg.step_into(&mut snes);
    let snapshot = view.snapshot(&mut snes, dbg.trace()).unwrap();
    assert_eq!(snapshot.trace.len(), 1);
    assert_eq!(snapshot.trace[0].addr, target);

    dbg.apply_ui_action(
        &mut snes,
        SnesDebuggerUiAction {
            run_to_vblank: true,
            ..Default::default()
        },
    );
    run_until_paused(&mut dbg, &mut snes, 3);
    assert!(dbg.is_paused());
    assert!(snes.debug_probe().unwrap().in_vblank);
}
