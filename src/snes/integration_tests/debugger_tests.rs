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
    let snapshot = view.snapshot(&snes, dbg.trace()).unwrap();
    let current = snapshot.disasm.iter().find(|l| l.is_current).unwrap();
    assert!(
        format_code_line(current).starts_with(&format!("{target:06X}: ")),
        "{}",
        format_code_line(current)
    );

    dbg.step_into(&mut snes);
    let snapshot = view.snapshot(&snes, dbg.trace()).unwrap();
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

#[test]
fn snes_debugger_stops_cputest_at_an_spc700_breakpoint_and_steps_the_spc700() {
    use crate::snes::debugging::spc_snapshot::{SpcDebuggerViewState, format_spc_code_line};
    // The boot ROM waits for the game at FFCF (`cmp $f4,#$cc ; bne $ffcf`) on every console.
    const BOOT_WAIT: u16 = 0xFFCF;
    let mut snes = Snes::new(snes_test_app_context());
    let rom = std::fs::read(ROM).expect("cputest ROM");
    snes.load_rom(&rom, ROM).expect("valid ROM");

    let mut dbg = SnesDebuggerController::new(false);
    dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
    run_until_paused(&mut dbg, &mut snes, 10);
    assert!(
        dbg.is_paused() && dbg.is_debugger_open(),
        "never reached it"
    );
    assert_eq!(
        dbg.spc_hit_breakpoint(),
        Some(BreakpointKind::Pc(BOOT_WAIT))
    );
    assert!(dbg.take_spc_breakpoint_stop());

    let view = SpcDebuggerViewState::default();
    let snapshot = view.snapshot(&snes, dbg.spc_trace()).unwrap();
    let current = snapshot.disasm.iter().find(|l| l.is_current).unwrap();
    assert_eq!(
        format_spc_code_line(current),
        "FFCF: 78 CC F4  cmp $f4,#$cc"
    );
    assert_eq!(
        snapshot.register_lines()[7],
        "Ports out: AA BB 00 00   (to 65816)"
    );

    let clock = snes.debug_probe().unwrap().master_clock;
    dbg.spc_step_into(&mut snes);
    let snapshot = view.snapshot(&snes, dbg.spc_trace()).unwrap();
    assert_eq!(snapshot.trace.len(), 1);
    assert_eq!(
        format_spc_code_line(&snapshot.trace[0]),
        "FFCF: 78 CC F4  cmp $f4,#$cc"
    );
    assert_eq!(snapshot.view.pc, BOOT_WAIT + 3);
    assert!(
        snes.debug_probe().unwrap().master_clock > clock,
        "the console ran alongside"
    );
}

/// The PPU Viewer on PeterLemon's 4bpp BG map demo, settled: the snapshot the
/// desktop takes names the layer the demo draws on and shows its map and
/// tiles, and the Screen tab's main screen is exactly the frame the game
/// shows (a static demo with no colour math, at full brightness).
#[test]
fn snes_ppu_viewer_shows_a_peterlemon_bg_demo() {
    use crate::snes::debugging::ppu_viewer::{
        ScreenSide, TileFormat, capture, format_layer_info, layer_on, render_layer, render_screen,
        render_tiles,
    };
    const DEMO: &str = "roms/snes/automated_tests/snes_test_roms/PeterLemon/\
                        SNES-PPU-BGMAP/8x8/4BPP/8x8BGMap4BPP32x328PAL/8x8BGMap4BPP32x328PAL.sfc";
    let mut snes = Snes::new(snes_test_app_context());
    let rom = std::fs::read(DEMO).expect("PeterLemon demo ROM");
    snes.load_rom(&rom, DEMO).expect("valid ROM");
    let mut dbg = SnesDebuggerController::new(false);
    for _ in 0..80 {
        dbg.run_frame(&mut snes, &mut |_| {});
        snes.clear_ready_to_render();
    }

    let snap = capture(&snes, true).expect("a game is loaded");
    let bg = (0..4)
        .find(|&bg| layer_on(&snap, bg))
        .expect("the demo draws on a layer");
    let info = format_layer_info(&snap, bg).expect("the mode has the layer");
    assert!(info.starts_with(&format!("BG{}: ", bg + 1)), "{info}");
    let colours = |pixels: &[u8]| {
        let mut seen: Vec<&[u8]> = pixels.chunks(4).collect();
        seen.sort();
        seen.dedup();
        seen.len()
    };
    let map = render_layer(&snap, bg).expect("a picture");
    assert!(
        colours(&map.pixels) > 1,
        "the demo's map is drawn on {info}"
    );
    let tiles = render_tiles(&snap, TileFormat::Sixteen, 0);
    assert!(colours(&tiles.pixels) > 1, "the demo's tiles are drawn");

    let main = render_screen(&snap, ScreenSide::Main).expect("screens were asked for");
    let shown = snes.screen_snapshot();
    assert_eq!(shown.len(), main.width * main.height * 3, "a 256×224 frame");
    let main_rgb: Vec<u8> = main
        .pixels
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(
        main_rgb == shown,
        "the main screen is the frame the game shows"
    );
}
