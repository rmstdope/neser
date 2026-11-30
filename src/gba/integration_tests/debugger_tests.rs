//! The desktop GBA debugger on a real game ROM: armwrestler, booted through
//! the embedded BIOS, stops at a PC breakpoint on the cartridge entry point
//! and steps from there.

use crate::gba::Gba;
use crate::gba::debugging::GbaDebuggerController;
use crate::gba::debugging::snapshot::{GbaDebuggerViewState, format_code_line};
use crate::platform::app_context::AppContext;
use crate::platform::config::Config;
use crate::platform::debugging::breakpoints::BreakpointKind;
use crate::platform::emulator::Emulator;

const ROM: &str = "roms/gba/automated_tests/armwrestler/armwrestler.gba";
const CART_ENTRY: u32 = 0x0800_0000;

#[test]
fn gba_debugger_stops_armwrestler_at_a_pc_breakpoint() {
    let mut config = Config::default();
    config.gba.bios_path = Some("embedded".to_string());
    config.gba.skip_bios_intro = true;
    let mut gba = Gba::new(AppContext::new_with_config(config));
    let rom = std::fs::read(ROM).expect("armwrestler ROM");
    gba.load_rom(&rom, ROM).expect("valid ROM");

    let mut dbg = GbaDebuggerController::new(false);
    dbg.breakpoints_mut().add(BreakpointKind::Pc(CART_ENTRY));
    for _ in 0..600 {
        dbg.run_frame(&mut gba, &mut |_| {});
        gba.clear_ready_to_render();
        if dbg.is_paused() {
            break;
        }
    }
    assert!(
        dbg.is_paused() && dbg.is_debugger_open(),
        "never reached the cartridge"
    );
    assert_eq!(gba.cpu().regs.r[15], CART_ENTRY);
    assert!(
        dbg.trace().is_empty(),
        "the trace starts when the debugger opens"
    );

    let view = GbaDebuggerViewState::default();
    let snapshot = view.snapshot(&mut gba, dbg.trace());
    let current = snapshot
        .disasm
        .iter()
        .find(|l| l.is_current)
        .expect("current line");
    assert!(
        format_code_line(current).starts_with("A 08000000: "),
        "{}",
        format_code_line(current)
    );

    dbg.step_into(&mut gba);
    assert_ne!(gba.cpu().regs.r[15], CART_ENTRY);
    let snapshot = view.snapshot(&mut gba, dbg.trace());
    assert_eq!(snapshot.trace.len(), 1);
    assert!(format_code_line(&snapshot.trace[0]).starts_with("A 08000000: "));
}

/// The PPU Viewer on armwrestler's menu: the snapshot the desktop takes
/// shows the layer the game draws its text on, and its tiles.
#[test]
fn gba_ppu_viewer_shows_armwrestlers_menu() {
    use crate::gba::debugging::ppu_viewer::{
        GbaPpuViewerSnapshot, format_layer_info, render_layer, render_tiles, shown_layer,
    };
    let mut config = Config::default();
    config.gba.bios_path = Some("embedded".to_string());
    config.gba.skip_bios_intro = true;
    let mut gba = Gba::new(AppContext::new_with_config(config));
    let rom = std::fs::read(ROM).expect("armwrestler ROM");
    gba.load_rom(&rom, ROM).expect("valid ROM");
    for _ in 0..60 {
        while !gba.is_ready_to_render() {
            gba.run_tick();
        }
        gba.clear_ready_to_render();
    }

    let snap = GbaPpuViewerSnapshot::capture(&gba);
    let bg = (0..4)
        .find(|&bg| snap.layer_on(bg))
        .expect("the menu is on a layer");
    assert_eq!(shown_layer(snap.mode(), bg), Some(bg));
    let info = format_layer_info(&snap, bg).expect("the mode has the layer");
    assert!(info.starts_with(&format!("BG{bg}: ")), "{info}");

    let colours = |pixels: &[u8]| {
        let mut seen: Vec<&[u8]> = pixels.chunks(4).collect();
        seen.sort();
        seen.dedup();
        seen.len()
    };
    let map = render_layer(&snap, bg, 0).expect("a picture");
    assert!(
        colours(&map.pixels) > 1,
        "the menu's text is drawn on {info}"
    );
    let [bg_tiles, _] = render_tiles(&snap, false, 0);
    assert!(colours(&bg_tiles.pixels) > 1, "the font's tiles are drawn");
}
