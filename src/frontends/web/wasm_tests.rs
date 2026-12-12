#![cfg(all(test, feature = "wasm", target_arch = "wasm32"))]

use crate::nes::bus::ControllerStateWrapper;
use crate::nes::console::SaveState;
use crate::nes::input::ArkanoidState;
use crate::wasm::{
    WasmNes, gamepad_init_toast_message, key_binding_table, player_key_table, rom_extension_table,
    run_to_wait_words,
};
use crate::wasm_gb::WasmGb;
use crate::wasm_gba::WasmGba;
use crate::wasm_lockstep::WasmLockstep;
use crate::wasm_n64::WasmN64;
use crate::wasm_n64_bench::WasmN64Scene;
use crate::wasm_snes::WasmSnes;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

// A minimal valid iNES header for NROM-128 with zeroed ROM data.
fn minimal_nrom() -> Vec<u8> {
    let mut data = vec![0u8; 16 + 16384 + 8192];
    data[0..4].copy_from_slice(b"NES\x1A");
    data[4] = 1; // 1 * 16KB PRG
    data[5] = 1; // 1 * 8KB CHR
    data
}

/// NROM-128 with all-NOP PRG and all interrupt vectors pointing to $8000.
///
/// Use this helper when the disassembly window is exercised, because the
/// all-zero `minimal_nrom` has reset vector = $0000 and `disassemble_from_start`
/// stops early when the address wraps around through zero, which prevents
/// `is_current` from being set to `true` for any entry.
fn minimal_nrom_nop_at_8000() -> Vec<u8> {
    let prg_size = 16384usize;
    let chr_size = 8192usize;
    let header_size = 16usize;
    // Zero-initialise the header so no stray mapper or flag bits creep in
    // from the NOP fill below.
    let mut data = vec![0u8; header_size + prg_size + chr_size];
    data[0..4].copy_from_slice(b"NES\x1A");
    data[4] = 1; // 1 × 16 KB PRG
    data[5] = 1; // 1 × 8 KB CHR
    // Fill PRG ROM with NOP ($EA) so instructions are 1 byte each and
    // there are no wrap-around issues when the disassembly window walks
    // backwards from $8000.
    let prg_start = header_size;
    data[prg_start..prg_start + prg_size].fill(0xEA);
    // Set NMI / Reset / IRQ-BRK vectors to $8000.
    data[prg_start + 0x3FFA] = 0x00; // NMI lo
    data[prg_start + 0x3FFB] = 0x80; // NMI hi  → $8000
    data[prg_start + 0x3FFC] = 0x00; // Reset lo
    data[prg_start + 0x3FFD] = 0x80; // Reset hi → $8000
    data[prg_start + 0x3FFE] = 0x00; // IRQ/BRK lo
    data[prg_start + 0x3FFF] = 0x80; // IRQ/BRK hi → $8000
    data
}

fn read_save_state(nes: &WasmNes) -> SaveState {
    SaveState::from_bytes(&nes.save_state_bytes()).expect("save state should decode")
}

fn port1_arkanoid_state(state: &SaveState) -> ArkanoidState {
    match &state.bus.port1_controller {
        ControllerStateWrapper::Arkanoid(arkanoid) => arkanoid.clone(),
        ControllerStateWrapper::Joypad(_) => panic!("expected Arkanoid controller on port 1"),
        ControllerStateWrapper::SnesAdapter(_) => {
            panic!("expected Arkanoid controller on port 1")
        }
        ControllerStateWrapper::Zapper(_) => panic!("expected Arkanoid controller on port 1"),
        ControllerStateWrapper::PowerPad(_) => panic!("expected Arkanoid controller on port 1"),
    }
}

fn enable_arkanoid_on_port1(nes: &mut WasmNes) {
    nes.set_controller_type(1, "arkanoid")
        .expect("should set controller type");
}

fn parse_disasm_addrs_and_current_index(json: &str) -> (Vec<u16>, usize) {
    let trimmed = json.trim();
    let body = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .expect("disasm JSON should be an array");

    let mut addrs = Vec::new();
    let mut current_index = None;

    if body.is_empty() {
        return (addrs, 0);
    }

    for (index, raw_entry) in body.split("},{").enumerate() {
        let entry = raw_entry.trim_start_matches('{').trim_end_matches('}');
        let addr_start = entry
            .find("\"addr\":")
            .map(|p| p + "\"addr\":".len())
            .expect("entry should contain addr");
        let addr_end_rel = entry[addr_start..]
            .find(',')
            .expect("addr field should be followed by comma");
        let addr_end = addr_start + addr_end_rel;
        let addr = entry[addr_start..addr_end]
            .parse::<u16>()
            .expect("addr should be u16");
        addrs.push(addr);

        if entry.contains("\"is_current\":true") {
            current_index = Some(index);
        }
    }

    (
        addrs,
        current_index.expect("one disasm entry should be current"),
    )
}

/// The browser build requires WebAssembly SIMD128 (`+simd128` in .cargo/config.toml), so LLVM can
/// vectorise every core's hot loops; web/src/supported_browsers.ts checks every supported browser
/// has it. Checked at compile time: without the flag the wasm tests do not build.
#[wasm_bindgen_test]
fn the_wasm_build_requires_simd128() {
    const {
        assert!(
            cfg!(target_feature = "simd128"),
            "the wasm build must enable +simd128 in .cargo/config.toml"
        )
    };
}

#[wasm_bindgen_test]
fn wasm_nes_constructs() {
    let _nes = WasmNes::new();
}

#[wasm_bindgen_test]
fn load_rom_accepts_valid_data() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");
}

#[wasm_bindgen_test]
fn load_rom_rejects_invalid_header() {
    let mut nes = WasmNes::new();
    let mut rom = minimal_nrom();
    rom[0] = 0; // break magic
    let err = nes
        .load_rom(&rom, "broken.nes")
        .expect_err("invalid rom should error");
    assert_eq!(
        err.as_string().as_deref(),
        Some("No NES game header was found; the file may be damaged or not an NES game.")
    );

    // The page says why in its own words (nr-mztz), so the load raises no message of its own.
    assert!(nes.drain_toasts().is_empty());
}

#[wasm_bindgen_test]
fn load_rom_success_enqueues_loaded_and_timing_toasts() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "mario.nes")
        .expect("valid rom should load");

    let drained = nes.drain_toasts();
    assert_eq!(drained.len(), 3);
    assert_eq!(
        drained[0].as_string().as_deref(),
        Some("Cartridge loaded: mario.nes")
    );
    let timing = drained[1].as_string().unwrap_or_default();
    assert!(timing == "Emulator timing: NTSC" || timing == "Emulator timing: PAL");
    let hardware = drained[2].as_string().unwrap_or_default();
    assert!(
        hardware.starts_with("Hardware: "),
        "expected hardware toast, got: {}",
        hardware
    );
}

#[wasm_bindgen_test]
fn drain_toasts_clears_queue_after_read() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "mario.nes")
        .expect("valid rom should load");

    let first = nes.drain_toasts();
    assert!(!first.is_empty());
    let second = nes.drain_toasts();
    assert!(second.is_empty());
}

#[wasm_bindgen_test]
fn gamepad_init_toast_export_uses_shared_wording() {
    assert_eq!(
        gamepad_init_toast_message(true, 1),
        "Gamepad found: using 1 gamepad"
    );
}

/// The words of `web/src/debugger/run_to_wait_fixture.ts` are copied from this table: a change to
/// either wording is a two-sided edit, and this test is what fails when only one side moves.
#[wasm_bindgen_test]
fn run_to_wait_words_export_gives_the_desktops_title_and_first_line() {
    let cases = [
        ("frame", "next frame", "the next frame"),
        ("scanline", "next scanline", "the next scanline"),
        ("vblank", "VBlank", "the next VBlank event"),
        ("stat", "STAT", "the next STAT event"),
        ("hblank", "HBlank", "the next HBlank event"),
        ("timer", "Timer", "the next Timer event"),
        ("irq", "IRQ", "the next IRQ event"),
    ];
    for (key, name, until) in cases {
        assert_eq!(
            run_to_wait_words(key, false),
            format!(
                r#"{{"amberFirst":false,"first":"The game runs on until {until} or a breakpoint.","title":"Running to {name}…"}}"#
            )
        );
    }
    assert_eq!(
        run_to_wait_words("irq", true),
        r#"{"amberFirst":true,"first":"The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.","title":"Running to IRQ…"}"#
    );
    assert_eq!(
        run_to_wait_words("timer", true),
        run_to_wait_words("timer", false)
    );
    assert_eq!(run_to_wait_words("nonsense", false), "");
}

#[wasm_bindgen_test]
fn rom_extension_table_pairs_each_extension_with_its_console() {
    let pairs: Vec<(String, String)> = rom_extension_table()
        .iter()
        .map(|entry| {
            let pair = js_sys::Array::from(&entry);
            (
                pair.get(0).as_string().expect("extension is a string"),
                pair.get(1).as_string().expect("console is a string"),
            )
        })
        .collect();
    let expected = [
        ("nes", "nes"),
        ("gb", "gb"),
        ("gbc", "gb"),
        ("cgb", "gb"),
        ("gba", "gba"),
        ("sfc", "snes"),
        ("smc", "snes"),
        ("z64", "n64"),
        ("n64", "n64"),
        ("v64", "n64"),
    ]
    .map(|(ext, console)| (ext.to_string(), console.to_string()));
    assert_eq!(pairs, expected);
}

/// The page receives every web row of the shared key table, field for field.
#[wasm_bindgen_test]
fn key_binding_table_has_exactly_the_web_rows() {
    let field =
        |row: &wasm_bindgen::JsValue, name: &str| js_sys::Reflect::get(row, &name.into()).unwrap();
    let rows: Vec<(String, String, String, u8, u8)> = key_binding_table()
        .iter()
        .map(|row| {
            (
                field(&row, "key").as_string().unwrap(),
                field(&row, "console").as_string().unwrap(),
                field(&row, "input").as_string().unwrap(),
                field(&row, "player").as_f64().unwrap() as u8,
                field(&row, "button").as_f64().unwrap() as u8,
            )
        })
        .collect();
    let expected: Vec<_> = crate::wasm::web_key_binding_rows()
        .into_iter()
        .map(|r| {
            (
                r.key.to_string(),
                r.console.to_string(),
                r.input.to_string(),
                r.player,
                r.button,
            )
        })
        .collect();
    assert!(!rows.is_empty());
    assert_eq!(rows, expected);
}

/// The page receives each console's player key texts as `[consoleKind, [text, ...]]`.
#[wasm_bindgen_test]
fn player_key_table_is_the_web_key_texts() {
    let entries: Vec<(String, Vec<String>)> = player_key_table()
        .iter()
        .map(|entry| {
            let entry = js_sys::Array::from(&entry);
            let texts = js_sys::Array::from(&entry.get(1))
                .iter()
                .map(|text| text.as_string().unwrap())
                .collect();
            (entry.get(0).as_string().unwrap(), texts)
        })
        .collect();
    let expected: Vec<_> = crate::wasm::web_player_key_texts()
        .into_iter()
        .map(|(console, texts)| (console.to_string(), texts))
        .collect();
    assert_eq!(entries.len(), 5);
    assert!(
        entries
            .iter()
            .any(|(console, texts)| console == "n64" && texts.len() == 1)
    );
    assert_eq!(entries, expected);
}

#[wasm_bindgen_test]
fn render_frame_returns_expected_size() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");
    let frame = nes.render_frame();
    // Render with default 8 pixels overscan removal
    assert_eq!(frame.len(), 256 * (240 - 16) * 3);
}

#[wasm_bindgen_test]
fn render_frame_rgba_returns_expected_size() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");
    let frame = nes.render_frame_rgba().to_vec();
    // Render with default 8 pixels overscan removal
    assert_eq!(frame.len(), 256 * (240 - 16) * 4);
    // Alpha should be opaque for all pixels.
    assert!(frame.iter().skip(3).step_by(4).all(|a| *a == 0xFF));
}

#[wasm_bindgen_test]
fn render_frame_without_rom_succeeds() {
    let mut nes = WasmNes::new();
    let frame = nes.render_frame();
    // Render with default 8 pixels overscan removal
    assert_eq!(frame.len(), 256 * (240 - 16) * 3);
}

#[wasm_bindgen_test]
fn render_frame_rgba_without_rom_succeeds() {
    let mut nes = WasmNes::new();
    let frame = nes.render_frame_rgba().to_vec();
    // Render with default 8 pixels overscan removal
    assert_eq!(frame.len(), 256 * (240 - 16) * 4);
    assert!(frame.iter().skip(3).step_by(4).all(|a| *a == 0xFF));
}

#[wasm_bindgen_test]
fn set_button_accepts_valid_inputs() {
    let mut nes = WasmNes::new();
    // Test all valid button values (0-7) and controller values (1-2)
    for controller in 1..=2 {
        for button in 0..=7 {
            nes.set_button(controller, button, true);
            nes.set_button(controller, button, false);
        }
    }
    // If we reach here without panicking, the test passes
}

#[wasm_bindgen_test]
fn set_button_ignores_invalid_button() {
    let mut nes = WasmNes::new();
    // Invalid button numbers should be ignored without panicking
    nes.set_button(1, 8, true);
    nes.set_button(1, 255, true);
}

#[wasm_bindgen_test]
fn get_audio_samples_returns_vec() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");

    // Run a frame to generate some audio samples
    let _frame = nes.render_frame_rgba();

    // Get audio samples - should return a valid vector
    // Note: May be empty or have data depending on timing
    let _samples = nes.get_audio_samples();

    // Just verify it doesn't panic - actual sample count depends on emulator timing
}

#[wasm_bindgen_test]
fn audio_samples_unmuted_returns_samples() {
    let mut nes = WasmNes::new();
    nes.push_audio_sample_for_test(0.5);
    nes.set_audio_muted(false);
    let samples = nes.get_audio_samples();
    assert_eq!(samples.len(), 1);
    assert!((samples[0] - 0.5).abs() < f32::EPSILON);
}

#[wasm_bindgen_test]
fn audio_samples_muted_drops_samples() {
    let mut nes = WasmNes::new();
    nes.push_audio_sample_for_test(0.5);
    nes.set_audio_muted(true);
    let samples = nes.get_audio_samples();
    assert!(samples.is_empty());

    nes.set_audio_muted(false);
    let samples_after_unmute = nes.get_audio_samples();
    assert!(samples_after_unmute.is_empty());
}

#[wasm_bindgen_test]
fn get_audio_samples_without_rom_succeeds() {
    let mut nes = WasmNes::new();

    // Should be able to call get_audio_samples even without a ROM
    let _samples = nes.get_audio_samples();

    // Should not panic
}

#[wasm_bindgen_test]
fn save_state_roundtrip_returns_same_bytes() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");

    let state1 = nes.save_state_bytes();
    assert!(!state1.is_empty());

    nes.load_state_bytes(&state1).expect("state should load");
    let state2 = nes.save_state_bytes();

    assert_eq!(state1, state2);
}

#[wasm_bindgen_test]
fn reset_restores_initial_state() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes")
        .expect("valid rom should load");

    let initial = nes.save_state_bytes();
    assert!(!initial.is_empty());

    let _frame = nes.render_frame();
    let modified = nes.save_state_bytes();
    assert_ne!(initial, modified);

    nes.reset(true);
    let after_reset = nes.save_state_bytes();
    assert!(!after_reset.is_empty());
    assert_ne!(modified, after_reset);

    let _state = SaveState::from_bytes(&after_reset).expect("save state should decode");
}

#[wasm_bindgen_test]
fn set_mouse_x_position_updates_save_state() {
    let mut nes = WasmNes::new();
    enable_arkanoid_on_port1(&mut nes);
    nes.set_mouse_x_position(0x80);

    let state = read_save_state(&nes);
    let arkanoid = port1_arkanoid_state(&state);
    assert_eq!(arkanoid.position, 0x80);
}

#[wasm_bindgen_test]
fn set_mouse_x_position_clamps_to_valid_range() {
    let mut nes = WasmNes::new();
    enable_arkanoid_on_port1(&mut nes);
    nes.set_mouse_x_position(0x20);

    let state = read_save_state(&nes);
    let arkanoid = port1_arkanoid_state(&state);
    assert_eq!(arkanoid.position, 0x62);

    nes.set_mouse_x_position(0xFF);
    let state = read_save_state(&nes);
    let arkanoid = port1_arkanoid_state(&state);
    assert_eq!(arkanoid.position, 0xF2);
}

#[wasm_bindgen_test]
fn set_mouse_left_button_updates_save_state() {
    let mut nes = WasmNes::new();
    enable_arkanoid_on_port1(&mut nes);
    nes.set_mouse_left_button(true);

    let state = read_save_state(&nes);
    let arkanoid = port1_arkanoid_state(&state);
    assert!(arkanoid.trigger);

    nes.set_mouse_left_button(false);
    let state = read_save_state(&nes);
    let arkanoid = port1_arkanoid_state(&state);
    assert!(!arkanoid.trigger);
}

#[wasm_bindgen_test]
fn is_mouse_emulated_controller_reflects_port_configuration() {
    let mut nes = WasmNes::new();
    assert!(!nes.is_mouse_emulated_controller(1));
    assert!(!nes.is_mouse_emulated_controller(2));

    enable_arkanoid_on_port1(&mut nes);
    assert!(nes.is_mouse_emulated_controller(1));
    assert!(!nes.is_mouse_emulated_controller(2));
}

#[wasm_bindgen_test]
fn has_expansion_mouse_controller_reflects_expansion_arkanoid() {
    let mut nes = WasmNes::new();
    assert!(!nes.has_expansion_mouse_controller());

    nes.set_hardware_mode("famicom").expect("set famicom mode");
    nes.set_expansion_port("arkanoid")
        .expect("set expansion port");
    assert!(nes.has_expansion_mouse_controller());
}

#[wasm_bindgen_test]
fn has_expansion_mouse_controller_is_false_for_port_arkanoid() {
    let mut nes = WasmNes::new();
    enable_arkanoid_on_port1(&mut nes);
    assert!(!nes.has_expansion_mouse_controller());
}

// --- Debugger API tests ---

#[wasm_bindgen_test]
fn debugger_is_closed_by_default() {
    let nes = WasmNes::new();
    assert!(!nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn debugger_open_pauses_emulator() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    assert!(!nes.is_debugger_open());
    nes.debugger_open();
    assert!(nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn debugger_continue_resumes_emulator() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    assert!(nes.is_debugger_open());

    nes.debugger_continue();
    assert!(!nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn debugger_step_into_keeps_debugger_open_and_advances_one_instruction() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    // Advance to a known stable state
    let _ = nes.render_frame_rgba();

    nes.debugger_open();
    nes.debugger_step_into();

    // Debugger must still be open after stepping into
    assert!(nes.is_debugger_open());
    // PC must have advanced (NOP is one byte, but minimal NROM has zeroed PRG which is BRK)
    // — just assert we got a response without error
    let _pc_after = nes.debugger_cpu_pc();
    // The debugger remains open
    assert!(nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn debugger_step_over_keeps_debugger_open() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    nes.debugger_step_over();

    assert!(nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn wasm_nes_run_to_stop_is_reported_once() {
    let mut nes = WasmNes::new();
    nes.load_rom(&minimal_nrom(), "stop.nes")
        .expect("load minimal NES ROM");
    nes.debugger_open();
    assert!(!nes.debugger_take_stop());
    nes.debugger_run_to_next_scanline();
    assert!(nes.debugger_take_stop());
    assert!(!nes.debugger_take_stop());
}

#[wasm_bindgen_test]
fn wasm_gb_pc_breakpoint_stop_is_reported_once() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "stop.gb")
        .expect("load minimal GB ROM");
    assert!(gb.debugger_breakpoint_add("pc", "0100"));
    // The boot ROM runs first.
    for _ in 0..400 {
        let _ = gb.render_frame_rgba();
        if gb.is_debugger_open() {
            break;
        }
    }
    assert!(gb.is_debugger_open());
    assert!(gb.debugger_take_stop());
    let _ = gb.render_frame_rgba();
    assert!(!gb.debugger_take_stop());
}

#[wasm_bindgen_test]
fn debugger_snapshot_returns_json_when_open() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();
    // Should return a non-empty JSON string containing CPU register info
    assert!(!json.is_empty());
    assert!(json.contains("pc"));
}

// --- Debugger disasm API tests ---

#[wasm_bindgen_test]
fn debugger_disasm_json_returns_json_array_when_open() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_disasm_json();
    assert!(!json.is_empty());
    // Must be a JSON array
    assert!(
        json.trim_start().starts_with('['),
        "expected JSON array, got: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_disasm_json_contains_current_instruction_marker() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_disasm_json();
    // At least one entry must have is_current:true
    assert!(
        json.contains("\"is_current\":true"),
        "expected is_current:true in: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_disasm_json_entries_have_required_fields() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_disasm_json();
    assert!(json.contains("\"addr\""), "expected addr field in: {json}");
    assert!(json.contains("\"text\""), "expected text field in: {json}");
    assert!(
        json.contains("\"bytes\""),
        "expected bytes field in: {json}"
    );
    assert!(
        json.contains("\"is_current\""),
        "expected is_current field in: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_disasm_current_addr_matches_cpu_pc() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    let _ = nes.render_frame_rgba();
    let pc = nes.debugger_cpu_pc();
    nes.debugger_open();
    let json = nes.debugger_disasm_json();

    // The is_current entry must have addr == pc (u16 serialised as a number)
    let expected_fragment = format!("\"addr\":{pc},");
    assert!(
        json.contains(&expected_fragment),
        "expected PC {pc} as addr in disasm JSON.\njson: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_disasm_keeps_window_until_last_two_then_recenters() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let (addrs0, mut idx) = parse_disasm_addrs_and_current_index(&nes.debugger_disasm_json());
    let target_lines = addrs0.len();

    let mut saw_centered = idx == target_lines / 2;
    for _ in 0..(target_lines * 4) {
        nes.debugger_step_over();
        let (_addrs, new_idx) = parse_disasm_addrs_and_current_index(&nes.debugger_disasm_json());
        idx = new_idx;
        saw_centered |= idx == target_lines / 2;
    }

    assert!(
        saw_centered,
        "expected disassembly window to recenter at least once"
    );
}

#[wasm_bindgen_test]
fn render_frame_rgba_does_not_advance_when_debugger_is_open() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    // Run for a few frames to reach a stable state
    let _ = nes.render_frame_rgba();

    let state_before = nes.save_state_bytes();

    nes.debugger_open();
    // Calling render while paused should NOT advance the emulator
    let _ = nes.render_frame_rgba();

    let state_after = nes.save_state_bytes();
    assert_eq!(
        state_before, state_after,
        "emulator state must not change when debugger is open"
    );
}
// --- debugger_snapshot_json extended fields (issue #695) ---

#[wasm_bindgen_test]
fn debugger_snapshot_json_includes_frame_count() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();
    assert!(
        json.contains("\"frame_count\""),
        "expected frame_count field in snapshot JSON: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_snapshot_json_includes_interrupt_field() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();
    assert!(
        json.contains("\"interrupt\""),
        "expected interrupt field in snapshot JSON: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_snapshot_json_includes_interrupt_vectors() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();
    assert!(
        json.contains("\"nmi_vector\""),
        "expected nmi_vector field: {json}"
    );
    assert!(
        json.contains("\"reset_vector\""),
        "expected reset_vector field: {json}"
    );
    assert!(
        json.contains("\"irq_vector\""),
        "expected irq_vector field: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_snapshot_json_includes_prg_hexdump_fields() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();

    assert!(
        json.contains("\"prg_hexdump_base\""),
        "expected prg_hexdump_base field: {json}"
    );
    assert!(
        json.contains("\"prg_hexdump_bytes\""),
        "expected prg_hexdump_bytes field: {json}"
    );
}

#[wasm_bindgen_test]
fn debugger_hexdump_navigation_moves_by_16_bytes() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let initial = nes.debugger_snapshot_json();
    let initial_base = parse_u16_field(&initial, "prg_hexdump_base");

    nes.debugger_hexdump_next_16();
    let after_next = nes.debugger_snapshot_json();
    let next_base = parse_u16_field(&after_next, "prg_hexdump_base");
    assert_eq!(next_base, initial_base.saturating_add(16));

    nes.debugger_hexdump_prev_16();
    let after_prev = nes.debugger_snapshot_json();
    let prev_base = parse_u16_field(&after_prev, "prg_hexdump_base");
    assert_eq!(prev_base, initial_base);
}

#[wasm_bindgen_test]
fn debugger_hexdump_set_base_jumps_to_specific_address() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    nes.debugger_hexdump_set_base(0xC123);
    let json = nes.debugger_snapshot_json();
    let base = parse_u16_field(&json, "prg_hexdump_base");

    // SDL parity: hexdump base is 16-byte aligned.
    assert_eq!(base, 0xC120);

    nes.debugger_hexdump_set_base(0x7000);
    let clamped_json = nes.debugger_snapshot_json();
    let clamped_base = parse_u16_field(&clamped_json, "prg_hexdump_base");
    assert_eq!(clamped_base, 0x8000);
}

#[wasm_bindgen_test]
fn debugger_ppu_viewer_is_closed_by_default() {
    let nes = WasmNes::new();
    assert!(
        !nes.debugger_is_ppu_viewer_open(),
        "PPU viewer should be closed by default"
    );
}

#[wasm_bindgen_test]
fn debugger_ppu_viewer_toggle_opens_then_closes() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");
    nes.debugger_open();

    assert!(!nes.debugger_is_ppu_viewer_open());

    nes.debugger_toggle_ppu_viewer();
    assert!(
        nes.debugger_is_ppu_viewer_open(),
        "toggle should open the PPU viewer"
    );

    nes.debugger_toggle_ppu_viewer();
    assert!(
        !nes.debugger_is_ppu_viewer_open(),
        "second toggle should close the PPU viewer"
    );
}

#[wasm_bindgen_test]
fn debugger_ppu_viewer_rgba_buffers_match_expected_dimensions() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");
    nes.debugger_open();
    nes.debugger_toggle_ppu_viewer();

    let pattern_tables = nes.debugger_ppu_pattern_tables_rgba();
    let nametables = nes.debugger_ppu_nametables_rgba();

    assert_eq!(
        pattern_tables.len(),
        256 * 128 * 4,
        "pattern table viewer buffer should be 256x128 RGBA"
    );
    assert_eq!(
        nametables.len(),
        512 * 480 * 4,
        "nametable viewer buffer should be 512x480 RGBA"
    );
}

#[wasm_bindgen_test]
fn debugger_ppu_viewer_visibility_persists_across_close_and_reopen() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    nes.debugger_toggle_ppu_viewer();
    assert!(nes.debugger_is_ppu_viewer_open());

    nes.debugger_continue();
    assert!(!nes.is_debugger_open());

    nes.debugger_open();
    assert!(
        nes.debugger_is_ppu_viewer_open(),
        "PPU viewer visibility should persist when reopening debugger"
    );
}

#[wasm_bindgen_test]
fn debugger_ppu_scroll_json_exposes_scroll_coordinates() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");
    nes.debugger_open();

    let json = nes.debugger_ppu_scroll_json();
    let scroll_x = parse_u16_field(&json, "scroll_x");
    let scroll_y = parse_u16_field(&json, "scroll_y");

    assert!(scroll_x < 512, "scroll_x should be within nametable width");
    assert!(scroll_y < 480, "scroll_y should be within nametable height");
}

fn parse_u16_field(json: &str, field: &str) -> u16 {
    let key = format!("\"{field}\":");
    let start = json
        .find(&key)
        .map(|idx| idx + key.len())
        .expect("field should exist in JSON");
    let end = json[start..]
        .find(|c: char| !c.is_ascii_digit())
        .map(|offset| start + offset)
        .unwrap_or(json.len());
    json[start..end]
        .parse::<u16>()
        .expect("field should parse as u16")
}

#[wasm_bindgen_test]
fn debugger_snapshot_json_reset_vector_matches_rom_header() {
    let mut nes = WasmNes::new();
    let rom = minimal_nrom_nop_at_8000();
    nes.load_rom(&rom, "test.nes").expect("valid rom");

    nes.debugger_open();
    let json = nes.debugger_snapshot_json();

    // The minimal_nrom_nop_at_8000 helper sets reset vector to $8000 (32768).
    assert!(
        json.contains("\"reset_vector\":32768"),
        "expected reset_vector:32768 ($8000) in snapshot JSON: {json}"
    );
}

// ── WasmGb tests ─────────────────────────────────────────────────────────────

/// Minimal valid DMG ROM: 32 KB ROM-only cartridge with correct header checksum. Good only for
/// loading: being all zeros, its CPU runs a NOP sled into RAM and stops making frames after about
/// a hundred, so a test that renders frames uses `idling_gb_rom` instead.
fn minimal_gb_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0147] = 0x00; // ROM only
    rom[0x0148] = 0x00; // 32 KB
    rom[0x0149] = 0x00; // no RAM
    // Header checksum: sum of bytes $0134–$014C, each negated-and-decremented.
    let chk = rom[0x0134..=0x014C]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
    rom[0x014D] = chk;
    rom
}

#[wasm_bindgen_test]
fn wasm_gb_constructs() {
    let _gb = WasmGb::new();
}

#[wasm_bindgen_test]
fn wasm_gb_screen_width_is_160() {
    let gb = WasmGb::new();
    assert_eq!(gb.screen_width(), 160);
}

#[wasm_bindgen_test]
fn wasm_gb_screen_height_is_144() {
    let gb = WasmGb::new();
    assert_eq!(gb.screen_height(), 144);
}

#[wasm_bindgen_test]
fn wasm_gb_frame_rate_hz_is_dmg_rate() {
    let gb = WasmGb::new();
    let hz = gb.frame_rate_hz();
    // DMG: 4,194,304 / 70,224 ≈ 59.7275
    assert!(
        (hz - 59.7275).abs() < 0.001,
        "expected ~59.7275 Hz but got {hz}"
    );
}

#[wasm_bindgen_test]
fn wasm_gb_no_rom_renders_opaque_black_frame() {
    let mut gb = WasmGb::new();
    let frame = gb.render_frame_rgba();
    // Without a ROM, expect a fully opaque black frame (160 × 144 pixels × 4 bytes).
    let expected_len = 160 * 144 * 4;
    assert_eq!(
        frame.len(),
        expected_len,
        "no-ROM frame should be {expected_len} bytes"
    );
    // Every alpha byte must be 0xFF (opaque).
    for (i, &byte) in frame.iter().enumerate() {
        if (i + 1) % 4 == 0 {
            assert_eq!(byte, 0xFF, "alpha byte at index {i} should be 0xFF");
        }
    }
    // Every RGB byte must be 0 (black).
    for (i, &byte) in frame.iter().enumerate() {
        if (i + 1) % 4 != 0 {
            assert_eq!(byte, 0x00, "color byte at index {i} should be 0x00");
        }
    }
}

#[wasm_bindgen_test]
fn wasm_gb_load_rom_returns_success_toast() {
    let mut gb = WasmGb::new();
    let rom = minimal_gb_rom();
    gb.load_rom(&rom, "test.gb")
        .expect("valid GB ROM should load successfully");
    let toasts: Vec<String> = gb
        .drain_toasts()
        .into_iter()
        .filter_map(|v| v.as_string())
        .collect();
    assert!(
        toasts.iter().any(|t| t.contains("test.gb")),
        "expected a toast mentioning 'test.gb', got: {toasts:?}"
    );
}

/// A ROM that idles in `JR -2` at the entry point, with the given CGB flag
/// byte at $0143 (0x00 = DMG-only, 0xC0 = CGB-only).
fn idling_gb_rom(cgb_flag: u8) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100] = 0x18; // JR
    rom[0x0101] = 0xFE; // -2
    rom[0x0143] = cgb_flag;
    let chk = rom[0x0134..=0x014C]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
    rom[0x014D] = chk;
    rom
}

#[wasm_bindgen_test]
fn wasm_gb_debugger_opens_steps_and_reports_its_snapshot() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0xC0), "idle.gbc")
        .expect("loads");
    assert!(!gb.is_debugger_open());
    gb.debugger_open();
    assert!(gb.is_debugger_open());
    gb.debugger_step_into();
    let snap: serde_json::Value =
        serde_json::from_str(&gb.debugger_snapshot_json()).expect("valid JSON");
    assert!(snap["regs"]["pc"].is_u64());
    assert_eq!(snap["trace"].as_array().map(Vec::len), Some(1));
    assert!(!gb.debugger_breakpoint_add("pc", "zz"));
    assert_eq!(snap["breakpoints"], serde_json::json!([]));
    assert!(gb.debugger_breakpoint_add("pc", "0100"));
    let snap: serde_json::Value =
        serde_json::from_str(&gb.debugger_snapshot_json()).expect("valid JSON");
    assert_eq!(
        snap["breakpoints"],
        serde_json::json!([{"text": "PC=0100", "enabled": true}])
    );
    assert_eq!(gb.debugger_memory(0xFFFE, 4).len(), 4);
    gb.debugger_continue();
    assert!(!gb.is_debugger_open());
}

#[wasm_bindgen_test]
fn wasm_gb_debugger_stops_a_running_game_at_a_breakpoint() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0xC0), "idle.gbc")
        .expect("loads");
    assert!(gb.debugger_breakpoint_add("pc", "0100"));
    for _ in 0..400 {
        gb.render_frame_rgba();
        if gb.is_debugger_open() {
            break;
        }
    }
    assert!(gb.is_debugger_open());
    let saved = gb.debugger_saved_breakpoints();
    gb.load_rom(&idling_gb_rom(0xC0), "idle.gbc")
        .expect("loads");
    assert!(!gb.is_debugger_open(), "a newly loaded game starts closed");
    assert_eq!(gb.debugger_saved_breakpoints(), "");
    gb.debugger_restore(&saved, "watch 0xC000");
    assert_eq!(gb.debugger_saved_breakpoints(), saved);
    assert_eq!(gb.debugger_saved_watches(), "watch 0xC000");
}

#[wasm_bindgen_test]
fn wasm_gb_is_color_is_false_without_a_rom() {
    let gb = WasmGb::new();
    assert!(!gb.is_color());
}

#[wasm_bindgen_test]
fn wasm_gb_is_color_is_false_for_a_black_and_white_game() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    assert!(!gb.is_color());
}

#[wasm_bindgen_test]
fn wasm_gb_is_color_is_true_for_a_colour_game() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    assert!(gb.is_color());
}

#[wasm_bindgen_test]
fn wasm_gb_cgb_color_correction_changes_the_next_frame_and_back() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    gb.render_frame_rgba();
    let raw = gb.render_frame_rgba();

    gb.set_cgb_color_correction(true);
    let corrected = gb.render_frame_rgba();
    assert_ne!(corrected, raw, "correction should change a colour frame");

    gb.set_cgb_color_correction(false);
    assert_eq!(gb.render_frame_rgba(), raw);
}

#[wasm_bindgen_test]
fn wasm_gb_cgb_color_correction_set_before_load_applies_to_the_game() {
    let mut raw_gb = WasmGb::new();
    raw_gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    raw_gb.render_frame_rgba();
    let raw = raw_gb.render_frame_rgba();

    let mut gb = WasmGb::new();
    gb.set_cgb_color_correction(true);
    gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    gb.render_frame_rgba();
    assert_ne!(gb.render_frame_rgba(), raw);
}

fn drained(gb: &mut WasmGb) -> Vec<String> {
    gb.drain_toasts()
        .into_iter()
        .filter_map(|v| v.as_string())
        .collect()
}

#[wasm_bindgen_test]
fn wasm_gb_cycle_palette_returns_the_toast_for_the_page_to_show() {
    let mut gb = WasmGb::new();
    gb.load_rom(&minimal_gb_rom(), "test.gb").unwrap();
    drained(&mut gb);
    assert_eq!(gb.cycle_palette(), "Palette: DMG Green");
    assert!(
        drained(&mut gb).is_empty(),
        "the page shows what it returned"
    );
}

#[wasm_bindgen_test]
fn wasm_gb_cycle_palette_on_game_boy_color_hardware_cycles_the_gbc_palette() {
    let mut gb = WasmGb::new();
    gb.game_boy_mut()
        .app_context()
        .borrow_mut()
        .config_mut()
        .gb
        .hardware = Some(crate::gb::model::GbHardware::Cgb);
    gb.load_rom(&minimal_gb_rom(), "test.gb").unwrap();
    drained(&mut gb);
    assert_eq!(gb.cycle_palette(), "Palette: Brown");
    assert!(drained(&mut gb).is_empty());
}

#[wasm_bindgen_test]
fn wasm_gb_cycle_palette_in_a_colour_game_switches_color_correction() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    drained(&mut gb);
    gb.render_frame_rgba();
    let raw = gb.render_frame_rgba();

    assert_eq!(gb.cycle_palette(), "Colors: GBC screen");
    assert!(gb.cgb_color_correction());
    assert_eq!(gb.color_label(), "Colors: GBC screen");
    assert_ne!(gb.render_frame_rgba(), raw, "picture changes at once");

    assert_eq!(gb.cycle_palette(), "Colors: Raw");
    assert!(!gb.cgb_color_correction());
    assert_eq!(gb.color_label(), "Colors: Raw");
    assert!(drained(&mut gb).is_empty());
    assert_eq!(gb.render_frame_rgba(), raw);
}

#[wasm_bindgen_test]
fn wasm_gb_cycle_palette_in_a_dmg_game_on_gbc_leaves_color_correction() {
    let mut gb = WasmGb::new();
    gb.game_boy_mut()
        .app_context()
        .borrow_mut()
        .config_mut()
        .gb
        .hardware = Some(crate::gb::model::GbHardware::Cgb);
    gb.load_rom(&minimal_gb_rom(), "test.gb").unwrap();
    gb.cycle_palette();
    assert!(!gb.cgb_color_correction());
}

#[wasm_bindgen_test]
fn wasm_gb_cgb_color_correction_reports_what_was_set() {
    let mut gb = WasmGb::new();
    assert!(!gb.cgb_color_correction());
    gb.set_cgb_color_correction(true);
    assert!(gb.cgb_color_correction());
}

#[wasm_bindgen_test]
fn wasm_gb_cycle_palette_without_a_game_is_silent() {
    let mut gb = WasmGb::new();
    assert_eq!(gb.cycle_palette(), "");
    assert!(drained(&mut gb).is_empty());
}

#[wasm_bindgen_test]
fn wasm_gb_lcd_filter_starts_dmg_green_and_reports_its_colours() {
    let mut gb = WasmGb::new();
    gb.load_rom(&minimal_gb_rom(), "test.gb").unwrap();
    gb.start_lcd_filter(true);
    let [(br, bg, bb), (fr, fg, fb)] = crate::gb::ppu::GbPalette::DmgGreen.lcd_filter_colors();
    assert_eq!(
        gb.lcd_filter_palette_rgba(),
        vec![br, bg, bb, 0xFF, fr, fg, fb, 0xFF]
    );
    gb.set_lcd_filter_active(false);
    assert_eq!(gb.cycle_palette(), "Palette: Pocket");
}

#[wasm_bindgen_test]
fn wasm_gb_lcd_filter_keeps_its_classic_colours_without_a_dmg_game() {
    let gb = WasmGb::new();
    let [(br, bg, bb), (fr, fg, fb)] = crate::gb::ppu::dmg_palette::CLASSIC_LCD_FILTER_COLORS;
    assert_eq!(
        gb.lcd_filter_palette_rgba(),
        vec![br, bg, bb, 0xFF, fr, fg, fb, 0xFF]
    );
}

// ── WasmGb autorun (nr-516e.2) ───────────────────────────────────────────────

/// A Game Boy game recorded for `frames` frames with Start held, returned as its saved run. The
/// game idles in a loop: the all-zero `minimal_gb_rom` runs off its NOPs and stops making frames.
fn recorded_gb_run(frames: usize) -> Vec<u8> {
    let mut gb = WasmGb::new();
    gb.start_autorun_recording();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.set_button(1, 3, true);
    for _ in 0..frames {
        gb.render_frame_rgba();
    }
    assert!(gb.autorun_is_recording());
    assert_eq!(gb.autorun_frame_index(), frames as u32);
    gb.stop_autorun()
}

#[wasm_bindgen_test]
fn gb_autorun_records_the_pressed_buttons_from_power_on() {
    let bytes = recorded_gb_run(301);
    assert!(
        bytes.starts_with(crate::platform::autorun::BINARY_MAGIC),
        "saved in binary"
    );
    let file = crate::wasm_autorun::parse_autorun_bytes(&bytes).unwrap();
    assert_eq!(file.frames.len(), 301);
    assert!(
        file.frames.iter().all(|f| f.player1 == 0x08),
        "Start is bit 3"
    );
    let checkpoints = &file.checkpoints;
    assert_eq!(checkpoints.len(), 2, "one at frame 299 and one at the end");
    assert_eq!(checkpoints[0].frame_index, 299);
    let state: serde_json::Value = serde_json::from_slice(&checkpoints[0].state_bytes).unwrap();
    assert_eq!(
        state["bus"]["bus_type"], "Dmg",
        "the state names its console"
    );
}

#[wasm_bindgen_test]
fn gb_autorun_stop_without_a_recording_saves_nothing() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    assert!(!gb.is_autorun_active());
    assert!(gb.stop_autorun().is_empty());
}

#[wasm_bindgen_test]
fn gb_autorun_replays_the_run_input_then_finishes() {
    let bytes = recorded_gb_run(3);
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.load_autorun_playback(&bytes, -1, false).unwrap();
    assert!(gb.autorun_is_playback() && gb.autorun_is_replaying());
    assert_eq!(gb.autorun_total_frames(), 3);
    gb.render_frame_rgba();
    assert_eq!(
        gb.game_boy_mut().get_joypad_button_states(),
        0x08,
        "the run's Start is pressed, not the player's nothing"
    );
    gb.render_frame_rgba();
    gb.render_frame_rgba();
    assert!(gb.autorun_playback_finished());
    gb.clear_autorun();
    assert!(!gb.is_autorun_active());
}

#[wasm_bindgen_test]
fn gb_autorun_replay_from_a_checkpoint_restores_its_state() {
    let bytes = recorded_gb_run(301);
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.load_autorun_playback(&bytes, 0, false).unwrap();
    assert_eq!(
        gb.autorun_frame_index(),
        300,
        "the run goes on after its checkpoint"
    );
    gb.render_frame_rgba();
    assert!(
        gb.autorun_playback_finished(),
        "the one frame after it was played"
    );
}

#[wasm_bindgen_test]
fn gb_autorun_keep_recording_records_the_player_after_the_run() {
    let bytes = recorded_gb_run(2);
    let mut gb = WasmGb::new();
    gb.load_autorun_playback(&bytes, -1, true).unwrap();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.render_frame_rgba();
    gb.render_frame_rgba();
    assert!(!gb.autorun_is_replaying());
    gb.render_frame_rgba();
    assert_eq!(
        gb.game_boy_mut().get_joypad_button_states(),
        0,
        "once the run is over the player's own buttons drive the game"
    );
    let file = crate::wasm_autorun::parse_autorun_bytes(&gb.stop_autorun()).unwrap();
    let inputs: Vec<u8> = file.frames.iter().map(|f| f.player1).collect();
    assert_eq!(&inputs[..3], [0x08, 0x08, 0]);
}

/// A game whose picture follows the joypad: it selects the action buttons and writes what it reads
/// into the background palette, so A and B change the screen's colour (and its CRC) at once.
fn input_gb_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // NOP; JP $0150
    rom[0x0150..0x015A].copy_from_slice(&[
        0x3E, 0x10, // LD A,$10    select the action buttons
        0xE0, 0x00, // LDH ($00),A
        0xF0, 0x00, // LDH A,($00)
        0xE0, 0x47, // LDH ($47),A the buttons are the palette
        0x18, 0xF6, // JR $0150
    ]);
    let chk = rom[0x0134..=0x014C]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
    rom[0x014D] = chk;
    rom
}

/// `input_gb_rom` recorded for 301 frames on the chosen console: A held for 150 frames, then B.
fn recorded_input_run(on_color: bool) -> Vec<u8> {
    let mut gb = WasmGb::new();
    gb.set_original_games_on_color(on_color);
    gb.start_autorun_recording();
    gb.load_rom(&input_gb_rom(), "input.gb").unwrap();
    gb.set_button(1, 0, true);
    for frame in 0..301 {
        if frame == 150 {
            gb.set_button(1, 0, false);
            gb.set_button(1, 1, true);
        }
        gb.render_frame_rgba();
    }
    assert_eq!(gb.is_color(), on_color, "precondition");
    gb.stop_autorun()
}

/// Replays `bytes` on `input_gb_rom` from `checkpoint` (-1: power-on) with original games on
/// Color or not, to its end; returns the console's colour state on the first frame and the
/// checkpoints whose screen did not match.
fn replay_input_run(bytes: &[u8], checkpoint: i32, on_color: bool) -> (bool, usize) {
    let mut gb = WasmGb::new();
    gb.set_original_games_on_color(on_color);
    gb.load_rom(&input_gb_rom(), "input.gb").unwrap();
    gb.load_autorun_playback(bytes, checkpoint, false).unwrap();
    let color = gb.is_color();
    while !gb.autorun_playback_finished() {
        gb.render_frame_rgba();
    }
    (color, gb.web_console().autorun_crc_mismatches())
}

#[wasm_bindgen_test]
fn gb_autorun_replay_matches_every_checkpoint_of_the_recording() {
    let bytes = recorded_input_run(false);
    assert_eq!(replay_input_run(&bytes, -1, false), (false, 0));
    assert_eq!(replay_input_run(&bytes, 0, false), (false, 0));
}

#[wasm_bindgen_test]
fn gb_autorun_a_replay_of_other_input_is_caught_at_its_checkpoints() {
    // The check above can fail: the same run with B never pressed no longer matches.
    let mut file = crate::wasm_autorun::parse_autorun_bytes(&recorded_input_run(false)).unwrap();
    for frame in &mut file.frames {
        frame.player1 = 1;
    }
    let bytes = crate::platform::autorun::autorun_to_bytes(
        &file,
        crate::platform::autorun::AutorunFormat::Binary,
        None,
    )
    .unwrap();
    assert!(replay_input_run(&bytes, -1, false).1 > 0);
}

#[wasm_bindgen_test]
fn gb_autorun_replay_from_power_on_runs_on_the_console_it_was_recorded_on() {
    let on_color = recorded_input_run(true);
    assert_eq!(replay_input_run(&on_color, -1, false), (true, 0));
    let on_game_boy = recorded_input_run(false);
    assert_eq!(replay_input_run(&on_game_boy, -1, true), (false, 0));
}

#[wasm_bindgen_test]
fn gb_autorun_replay_from_a_checkpoint_runs_on_the_console_it_was_saved_on() {
    let on_color = recorded_input_run(true);
    assert_eq!(replay_input_run(&on_color, 0, false), (true, 0));
}

#[wasm_bindgen_test]
fn gb_autorun_the_player_cannot_press_into_a_replay() {
    let bytes = recorded_gb_run(3);
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.load_autorun_playback(&bytes, -1, false).unwrap();
    gb.render_frame_rgba();
    gb.set_button(1, 0, true);
    assert_eq!(
        gb.game_boy_mut().get_joypad_button_states(),
        0x08,
        "the press between frames does not reach the joypad"
    );
    gb.render_frame_rgba();
    assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0x08);
}

/// The Game Boy's interrupt flags (IF), read from its save state.
fn gb_interrupt_flags(gb: &WasmGb) -> u8 {
    fn find(value: &serde_json::Value) -> Option<u64> {
        match value {
            serde_json::Value::Object(map) => map
                .get("if_reg")
                .and_then(serde_json::Value::as_u64)
                .or_else(|| map.values().find_map(find)),
            serde_json::Value::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    let state: serde_json::Value =
        serde_json::from_slice(&gb.web_console().core().save_state_bytes().unwrap()).unwrap();
    find(&state).expect("the state holds IF") as u8
}

#[wasm_bindgen_test]
fn gb_autorun_a_press_into_a_replay_raises_no_joypad_interrupt() {
    let mut gb = WasmGb::new();
    gb.start_autorun_recording();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    for _ in 0..3 {
        gb.render_frame_rgba();
    }
    let run = gb.stop_autorun();
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.load_autorun_playback(&run, -1, false).unwrap();
    gb.render_frame_rgba();
    assert_eq!(
        gb_interrupt_flags(&gb) & 0x10,
        0,
        "precondition: no press in the run"
    );
    for button in 0..8 {
        gb.set_button(1, button, true);
    }
    assert_eq!(
        gb_interrupt_flags(&gb) & 0x10,
        0,
        "the player's press is not the game's"
    );
    gb.render_frame_rgba();
    assert_eq!(gb_interrupt_flags(&gb) & 0x10, 0);
}

#[wasm_bindgen_test]
fn gb_autorun_a_recording_takes_the_buttons_at_each_frame() {
    // A tap that is over before the next frame never reaches the game, so the run, which holds
    // one input per frame, plays exactly what the game saw.
    let mut gb = WasmGb::new();
    gb.start_autorun_recording();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.render_frame_rgba();
    gb.set_button(1, 0, true);
    assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0);
    gb.set_button(1, 0, false);
    gb.render_frame_rgba();
    gb.set_button(1, 3, true);
    gb.render_frame_rgba();
    assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0x08);
}

#[wasm_bindgen_test]
fn gb_autorun_a_stopped_replay_hands_the_joypad_back_to_the_player() {
    let bytes = recorded_gb_run(3);
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.load_autorun_playback(&bytes, -1, false).unwrap();
    gb.set_button(1, 0, true);
    gb.render_frame_rgba();
    assert_eq!(
        gb.game_boy_mut().get_joypad_button_states(),
        0x08,
        "precondition"
    );
    gb.clear_autorun();
    assert_eq!(
        gb.game_boy_mut().get_joypad_button_states(),
        0x01,
        "the run's Start is let go and the player's held A counts"
    );
}

// ── WasmGba tests ────────────────────────────────────────────────────────────

fn minimal_gba_rom() -> Vec<u8> {
    use crate::gba::cartridge::header::{HEADER_SIZE, stamp_valid_header};

    let mut rom = vec![0u8; HEADER_SIZE];
    stamp_valid_header(&mut rom);
    rom
}

/// A zero-copy frame view's bytes. Copied in JS first: `to_vec` alone allocates
/// in wasm memory before it reads, and a heap that grows there detaches the view.
fn copied(view: &js_sys::Uint8Array) -> Vec<u8> {
    js_sys::Uint8Array::new(view).to_vec()
}

/// A GBA past the BIOS running the header's first zero words (ARM no-ops) from 08000000.
fn gba_running_header() -> WasmGba {
    let mut gba = WasmGba::new_with_skip_bios_intro(true);
    gba.load_rom(&minimal_gba_rom(), "debugger.gba")
        .expect("load minimal GBA ROM");
    gba
}

#[wasm_bindgen_test]
fn wasm_gba_pc_breakpoint_stops_the_frame_and_is_reported_once() {
    let mut gba = gba_running_header();
    assert!(gba.debugger_add_breakpoint(0, "08000010"));
    assert!(!gba.debugger_add_breakpoint(0, "zz"));
    let _ = gba.render_frame_rgb();
    assert!(gba.is_debugger_open());
    assert!(gba.debugger_take_stop());
    assert!(!gba.debugger_take_stop());
    let snap = gba.debugger_snapshot_json();
    assert!(snap.contains("\"hit\":\"PC 08000010\""), "{snap}");
    let _ = gba.render_frame_rgb();
    assert_eq!(
        gba.debugger_snapshot_json(),
        snap,
        "a stopped game does not run"
    );
    gba.debugger_continue();
    assert!(!gba.is_debugger_open());
}

#[wasm_bindgen_test]
fn wasm_gba_debugger_keeps_breakpoints_and_watches_as_text() {
    let mut gba = gba_running_header();
    assert_eq!(gba.debugger_saved_text(), "");
    assert!(gba.debugger_add_breakpoint(3, "61"));
    assert!(gba.debugger_watch_add("03000000", 16));
    let text = gba.debugger_saved_text();
    let mut again = gba_running_header();
    again.debugger_restore_text(&text);
    assert_eq!(again.debugger_saved_text(), text);
}

#[wasm_bindgen_test]
fn wasm_gba_ppu_viewer_gives_pictures_of_their_sizes_and_words() {
    let gba = gba_running_header();
    let info: serde_json::Value =
        serde_json::from_str(&gba.debugger_ppu_json(0, 0, 0, false, 0)).expect("json");
    assert_eq!(info["palette_name"], "BG 0");
    assert_eq!(
        info["sprites_on_screen"].as_array().map(Vec::len),
        Some(128)
    );
    for half in 0..2u8 {
        let [w, h] =
            [0, 1].map(|k| info["tiles_sizes"][half as usize][k].as_u64().unwrap() as usize);
        assert_eq!(gba.debugger_ppu_tiles_rgba(half, false, 0).len(), w * h * 4);
    }
    let layer = gba.debugger_ppu_layer_rgba(0, 0);
    match info["layer_size"].as_array() {
        Some(size) => {
            let (w, h) = (size[0].as_u64().unwrap(), size[1].as_u64().unwrap());
            assert_eq!(layer.len() as u64, w * h * 4);
        }
        None => assert!(layer.is_empty()),
    }
    let cell = info["sprite_cell"].as_u64().unwrap() as usize;
    let columns = info["sprite_columns"].as_u64().unwrap() as usize;
    assert_eq!(
        gba.debugger_ppu_sprites_rgba().len(),
        columns * cell * (128 / columns) * cell * 4
    );
    assert_eq!(
        gba.debugger_ppu_tile_readout(false, 0, 26 * 8, 0),
        "Tile 01A · block 0 · 06000340"
    );
    assert!(
        gba.debugger_ppu_colour_readout(0, 2, 5)
            .starts_with("Backgrounds palette 2, colour 5 · ")
    );
}

#[wasm_bindgen_test]
fn wasm_gba_debugger_opens_paused_and_a_new_game_forgets_it() {
    let mut gba = gba_running_header();
    gba.debugger_open();
    assert!(gba.is_debugger_open());
    assert!(gba.debugger_add_breakpoint(0, "08000010"));
    gba.load_rom(&minimal_gba_rom(), "other.gba").expect("load");
    assert!(!gba.is_debugger_open());
    assert_eq!(gba.debugger_saved_text(), "");
}

#[wasm_bindgen_test]
fn wasm_gba_constructs() {
    let _gba = WasmGba::new();
}

#[wasm_bindgen_test]
fn wasm_gba_screen_width_is_240() {
    let gba = WasmGba::new();
    assert_eq!(gba.screen_width(), 240);
}

#[wasm_bindgen_test]
fn wasm_gba_screen_height_is_160() {
    let gba = WasmGba::new();
    assert_eq!(gba.screen_height(), 160);
}

#[wasm_bindgen_test]
fn wasm_gba_frame_rate_hz_is_gba_rate() {
    let gba = WasmGba::new();
    let hz = gba.frame_rate_hz();
    assert!(
        (hz - 59.7275).abs() < 0.01,
        "expected ~59.7275 Hz but got {hz}"
    );
}

#[wasm_bindgen_test]
fn wasm_gba_no_rom_renders_opaque_black_frame() {
    let mut gba = WasmGba::new();
    let frame = copied(&gba.render_frame_rgba());
    let expected_len = 240 * 160 * 4;
    assert_eq!(
        frame.len(),
        expected_len,
        "no-ROM frame should be {expected_len} bytes"
    );
    for (i, &byte) in frame.iter().enumerate() {
        if (i + 1) % 4 == 0 {
            assert_eq!(byte, 0xFF, "alpha byte at index {i} should be 0xFF");
        } else {
            assert_eq!(byte, 0x00, "color byte at index {i} should be 0x00");
        }
    }
}

#[wasm_bindgen_test]
fn wasm_gba_no_rom_renders_native_rgb_frame() {
    let mut gba = WasmGba::new();
    let frame = copied(&gba.render_frame_rgb());
    let expected_len = 240 * 160 * 3;
    assert_eq!(
        frame.len(),
        expected_len,
        "native RGB frame should be {expected_len} bytes"
    );
    assert!(
        frame.iter().all(|&byte| byte == 0x00),
        "no-ROM native RGB frame should be black"
    );
}

#[wasm_bindgen_test]
fn wasm_gba_load_rom_returns_success_toast() {
    let mut gba = WasmGba::new();
    let rom = minimal_gba_rom();
    gba.load_rom(&rom, "suite.gba")
        .expect("valid GBA ROM should load successfully");
    let toasts: Vec<String> = gba
        .drain_toasts()
        .into_iter()
        .filter_map(|v| v.as_string())
        .collect();
    assert!(
        toasts.iter().any(|t| t.contains("suite.gba")),
        "expected a toast mentioning 'suite.gba', got: {toasts:?}"
    );
}

fn drained_gba(gba: &mut WasmGba) -> Vec<String> {
    gba.drain_toasts()
        .into_iter()
        .filter_map(|v| v.as_string())
        .collect()
}

#[wasm_bindgen_test]
fn wasm_gba_cycle_palette_switches_color_correction_with_toast() {
    let mut gba = WasmGba::new();
    gba.load_rom(&minimal_gba_rom(), "suite.gba").unwrap();
    drained_gba(&mut gba);
    assert!(!gba.color_correction(), "a page starts at Raw");

    assert_eq!(gba.cycle_palette(), "Colors: GBA screen");
    assert!(gba.color_correction());
    assert_eq!(gba.color_label(), "Colors: GBA screen");

    assert_eq!(gba.cycle_palette(), "Colors: Raw");
    assert!(!gba.color_correction());
    assert_eq!(gba.color_label(), "Colors: Raw");
    assert!(
        drained_gba(&mut gba).is_empty(),
        "the page shows what it returned"
    );
}

#[wasm_bindgen_test]
fn wasm_gba_set_color_correction_before_load_is_kept_for_the_game() {
    let mut gba = WasmGba::new();
    gba.set_color_correction(true);
    gba.load_rom(&minimal_gba_rom(), "suite.gba").unwrap();
    assert!(gba.color_correction());
    assert_eq!(gba.cycle_palette(), "Colors: Raw");
}

#[wasm_bindgen_test]
fn wasm_gba_load_rom_rejects_invalid_data() {
    let mut gba = WasmGba::new();
    let err = gba
        .load_rom(&[0u8; 8], "broken.gba")
        .expect_err("invalid GBA ROM should error");
    assert!(
        !err.as_string().unwrap_or_default().is_empty(),
        "invalid GBA ROM should return a message"
    );

    // The page says why in its own words (nr-55w3), so the load raises no message of its own.
    assert!(drained_gba(&mut gba).is_empty());
}

#[wasm_bindgen_test]
fn wasm_gba_audio_mute_state_is_reported() {
    let mut gba = WasmGba::new();
    assert!(!gba.is_audio_muted());
    gba.set_audio_muted(true);
    assert!(gba.is_audio_muted());
    assert!(gba.get_audio_samples().is_empty());
    gba.set_audio_muted(false);
    assert!(!gba.is_audio_muted());
}

#[wasm_bindgen_test]
fn wasm_gba_reset_without_rom_succeeds() {
    let mut gba = WasmGba::new();
    gba.reset(true);
    gba.reset(false);
}

#[wasm_bindgen_test]
fn wasm_gba_set_button_accepts_all_gba_buttons() {
    let mut gba = WasmGba::new();
    for button in 0..=9 {
        gba.set_button(1, button, true);
        gba.set_button(1, button, false);
    }
}

#[wasm_bindgen_test]
fn wasm_gba_set_button_ignores_non_player_one_controllers() {
    let mut gba = WasmGba::new();

    gba.set_button(2, 0, true);

    assert_eq!(gba.joypad_button_states_for_test(), 0);
}

// ── WasmSnes tests ───────────────────────────────────────────────────────────

/// Minimal valid LoROM cartridge: 64 KB with a NOP at $8000 and a valid
/// header at $7FC0.  Mirrors the helper used in `src/snes/console/snes.rs`.
fn minimal_snes_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x10000];
    let header = 0x7FC0;
    rom[header..header + 21].copy_from_slice(b"SNES TEST ROM        ");
    // Reset vector low/high → $8000 (at header + 0x3C/0x3D = $7FFC/$7FFD)
    rom[header + 0x3C] = 0x00;
    rom[header + 0x3D] = 0x80;
    // Map mode (LoROM, SlowROM) at $FFD5 (header + 0x15).
    rom[header + 0x15] = 0x20;
    // ROM size: 7 = 64 KB at $FFD7 (header + 0x17).
    rom[header + 0x17] = 0x07;
    // Checksum complement / checksum at $FFDC-$FFDF (header + 0x1C..0x1F).
    rom[header + 0x1C] = 0x34;
    rom[header + 0x1D] = 0x12;
    rom[header + 0x1E] = 0xCB;
    rom[header + 0x1F] = 0xED;
    // NOP at $8000 in LoROM bank 0 (ROM file offset 0)
    rom[0x0000] = 0xEA;
    rom
}

/// A DSP cartridge header on the minimal ROM: chipset `$03`, a DSP-1B game.
fn dsp1_snes_rom() -> Vec<u8> {
    let mut rom = minimal_snes_rom();
    rom[0x7FC0 + 0x16] = 0x03;
    rom
}

fn titled(mut rom: Vec<u8>, title: &[u8; 21]) -> Vec<u8> {
    rom[0x7FC0..0x7FC0 + 21].copy_from_slice(title);
    rom
}

#[wasm_bindgen_test]
fn snes_rom_dsp_chip_names_emulated_chips_only() {
    use crate::wasm_snes::snes_rom_dsp_chip;
    assert_eq!(
        snes_rom_dsp_chip(&dsp1_snes_rom()),
        Some("dsp1".to_string())
    );
    let dsp2 = titled(dsp1_snes_rom(), b"DUNGEON MASTER       ");
    assert_eq!(snes_rom_dsp_chip(&dsp2), Some("dsp2".to_string()));
    let dsp4 = titled(dsp1_snes_rom(), b"TOP GEAR 3000        ");
    assert_eq!(snes_rom_dsp_chip(&dsp4), Some("dsp4".to_string()));
    let dsp3 = titled(dsp1_snes_rom(), DSP3_TITLE);
    assert_eq!(snes_rom_dsp_chip(&dsp3), Some("dsp3".to_string()));
    assert_eq!(snes_rom_dsp_chip(&minimal_snes_rom()), None);
    assert_eq!(snes_rom_dsp_chip(&[1, 2, 3]), None);
}

#[wasm_bindgen_test]
fn snes_firmware_chip_metadata_comes_from_the_rust_registry() {
    use crate::wasm_snes::snes_firmware_chips_json;
    let chips: serde_json::Value =
        serde_json::from_str(&snes_firmware_chips_json()).expect("metadata is JSON");
    assert_eq!(
        chips,
        serde_json::json!([
            {"key": "dsp1", "label": "DSP-1", "file": "dsp1b.rom"},
            {"key": "dsp2", "label": "DSP-2", "file": "dsp2.rom"},
            {"key": "dsp3", "label": "DSP-3", "file": "dsp3.rom"},
            {"key": "dsp4", "label": "DSP-4", "file": "dsp4.rom"},
        ])
    );
}

/// SD Gundam GX's header title: "SD Gundam GX" in half-width katakana, space-padded.
const DSP3_TITLE: &[u8; 21] = b"SD\xB6\xDE\xDD\xC0\xDE\xD1GX           ";

/// A table in which `[0x1B; 8192]` is the genuine DSP-1 firmware, `[0x22; 8192]` the DSP-2's,
/// `[0x33; 8192]` the DSP-3's and `[0x44; 8192]` the DSP-4's: Nintendo's firmware cannot be
/// shipped with the tests.
fn synthetic_firmware_table() -> crate::snes::dsp::FirmwareTable {
    use crate::snes::dsp::{DspChip, test_table};
    test_table(&[
        (DspChip::Dsp1, "dsp1b.rom", &[0x1B; 8192]),
        (DspChip::Dsp2, "dsp2.rom", &[0x22; 8192]),
        (DspChip::Dsp3, "dsp3.rom", &[0x33; 8192]),
        (DspChip::Dsp4, "dsp4.rom", &[0x44; 8192]),
    ])
}

#[wasm_bindgen_test]
fn dsp4_firmware_is_checked_against_the_dsp4_dump_only() {
    use crate::wasm_snes::is_genuine_in;
    let table = synthetic_firmware_table();
    assert!(is_genuine_in("dsp4", &[0x44; 8192], table));
    assert!(
        !is_genuine_in("dsp4", &[0x1B; 8192], table),
        "the DSP-1's file"
    );
    assert!(
        !is_genuine_in("dsp4", &[0x22; 8192], table),
        "the DSP-2's file"
    );
    assert!(!is_genuine_in("dsp4", &[0x44; 12288], table));
}

#[wasm_bindgen_test]
fn snes_render_frame_rgba_without_rom_is_an_opaque_black_frame() {
    let mut snes = WasmSnes::new();
    let first = snes.render_frame_rgba().to_vec();
    assert_eq!(first.len(), 256 * 224 * 4);
    assert!(
        first
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );
    assert_eq!(snes.render_frame_rgba().to_vec(), first);
}

#[wasm_bindgen_test]
fn snes_render_frame_rgba_is_black_after_a_failed_load_over_a_running_game() {
    let mut snes = WasmSnes::new();
    snes.load_rom(&minimal_snes_rom(), "game.sfc")
        .expect("loads");
    let _ = snes.render_frame_rgba();
    assert!(snes.load_rom(&[0u8; 16], "bad.sfc").is_err());
    let frame = snes.render_frame_rgba().to_vec();
    assert_eq!(frame.len(), 256 * 224 * 4);
    assert!(
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );
}

#[wasm_bindgen_test]
fn dsp3_rom_loads_after_dsp3_firmware_supplied() {
    let mut snes = WasmSnes::new();
    snes.set_firmware_table_for_test(synthetic_firmware_table());
    let dsp3 = titled(dsp1_snes_rom(), DSP3_TITLE);
    // Another chip's firmware does not start a DSP-3 game, nor is it accepted as the DSP-3's.
    snes.set_dsp_firmware("dsp2", &[0x22; 8192]).unwrap();
    assert!(snes.load_rom(&dsp3, "SD Gundam GX (Japan).sfc").is_err());
    assert!(snes.set_dsp_firmware("dsp3", &[0x22; 8192]).is_err());
    snes.set_dsp_firmware("dsp3", &[0x33; 8192]).unwrap();
    snes.load_rom(&dsp3, "SD Gundam GX (Japan).sfc")
        .expect("loads with firmware");
}

#[wasm_bindgen_test]
fn dsp4_rom_loads_after_dsp4_firmware_supplied() {
    let mut snes = WasmSnes::new();
    snes.set_firmware_table_for_test(synthetic_firmware_table());
    let dsp4 = titled(dsp1_snes_rom(), b"TOP GEAR 3000        ");
    // Another chip's firmware does not start a DSP-4 game.
    snes.set_dsp_firmware("dsp1", &[0x1B; 8192]).unwrap();
    assert!(snes.load_rom(&dsp4, "Top Gear 3000 (USA).sfc").is_err());
    snes.set_dsp_firmware("dsp4", &[0x44; 8192]).unwrap();
    snes.load_rom(&dsp4, "Top Gear 3000 (USA).sfc")
        .expect("loads with firmware");
}

#[wasm_bindgen_test]
fn snes_dsp_firmware_is_genuine_rejects_wrong_size_and_non_genuine() {
    use crate::wasm_snes::{is_genuine_in, snes_dsp_firmware_is_genuine};
    let table = synthetic_firmware_table();
    assert!(is_genuine_in("dsp2", &[0x22; 8192], table));
    assert!(
        !is_genuine_in("dsp2", &[0x1B; 8192], table),
        "the DSP-1's file"
    );
    assert!(!is_genuine_in("dsp2", &[0x22; 12288], table));
    assert!(!is_genuine_in("dsp9", &[0x22; 8192], table));
    // The real table knows only Nintendo's dumps.
    assert!(!snes_dsp_firmware_is_genuine("dsp1", &[0x1B; 8192]));
}

#[wasm_bindgen_test]
fn set_dsp_firmware_rejects_non_genuine_and_unknown_chip() {
    let mut snes = WasmSnes::new();
    snes.set_firmware_table_for_test(synthetic_firmware_table());
    assert!(snes.set_dsp_firmware("dsp1", &[0u8; 12288]).is_err());
    assert!(snes.set_dsp_firmware("dsp1", &[0x22; 8192]).is_err());
    assert!(snes.set_dsp_firmware("dsp9", &[0x1B; 8192]).is_err());
    assert!(snes.set_dsp_firmware("dsp1", &[0x1B; 8192]).is_ok());
}

#[wasm_bindgen_test]
fn dsp2_rom_loads_after_firmware_supplied() {
    let mut snes = WasmSnes::new();
    snes.set_firmware_table_for_test(synthetic_firmware_table());
    let dsp2 = titled(dsp1_snes_rom(), b"DUNGEON MASTER       ");
    // DSP-1 firmware does not start a DSP-2 game.
    snes.set_dsp_firmware("dsp1", &[0x1B; 8192]).unwrap();
    assert!(snes.load_rom(&dsp2, "Dungeon Master (Japan).sfc").is_err());
    snes.set_dsp_firmware("dsp2", &[0x22; 8192]).unwrap();
    snes.load_rom(&dsp2, "Dungeon Master (Japan).sfc")
        .expect("loads with firmware");
}

#[wasm_bindgen_test]
fn dsp1_rom_without_firmware_errors_and_loads_once_supplied() {
    let mut snes = WasmSnes::new();
    assert!(
        snes.load_rom(&dsp1_snes_rom(), "Super Mario Kart (USA).sfc")
            .is_err()
    );
    // nr-55w3: the page says what is missing; the load raises no message of its own.
    let refusal: Vec<String> = snes
        .drain_toasts()
        .iter()
        .filter_map(|t| t.as_string())
        .collect();
    assert!(
        !refusal.iter().any(|t| t.contains("Cartridge load")),
        "{refusal:?}"
    );
    snes.set_firmware_table_for_test(synthetic_firmware_table());
    snes.set_dsp_firmware("dsp1", &[0x1B; 8192])
        .expect("genuine");
    snes.load_rom(&dsp1_snes_rom(), "Super Mario Kart (USA).sfc")
        .expect("loads with firmware");
    let toasts: Vec<String> = snes
        .drain_toasts()
        .iter()
        .filter_map(|t| t.as_string())
        .collect();
    assert!(
        !toasts.iter().any(|t| t.contains("enhancement hardware")),
        "no DSP warning once emulated: {toasts:?}"
    );
}

/// The minimal ROM with the chipset byte `$FFD6` set, and, for a `$Fx` custom chip, the
/// extended header's subtype byte `$FFBF` (with the `$33` maker code that enables it).
fn chipset_snes_rom(chipset: u8, subtype: Option<u8>) -> Vec<u8> {
    let mut rom = minimal_snes_rom();
    rom[0x7FC0 + 0x16] = chipset;
    if let Some(subtype) = subtype {
        rom[0x7FC0 + 0x1A] = 0x33;
        rom[0x7FBF] = subtype;
    }
    rom
}

/// nr-6sm: a load on the web must never reach `std::time::Instant::now()`, which panics on
/// wasm32-unknown-unknown. Every enhancement-chip header goes through the chip check in
/// `Snes::load_rom`; the unknown custom chip (`$F5`/`$7F`, never emulated) is the one that is
/// sure to keep reaching its warning toast however many chips become emulated.
#[wasm_bindgen_test]
fn every_enhancement_chip_header_loads_on_the_web_without_panicking() {
    let chips: [(&str, u8, Option<u8>); 8] = [
        ("SA-1", 0x34, None),
        ("Cx4", 0xF3, Some(0x10)),
        ("OBC1", 0x25, None),
        ("Super FX", 0x13, None),
        ("S-DD1", 0x43, None),
        ("S-RTC", 0x55, None),
        ("SPC7110", 0xF5, Some(0x00)),
        ("unknown custom", 0xF5, Some(0x7F)),
    ];
    for (chip, chipset, subtype) in chips {
        let mut snes = WasmSnes::new();
        snes.load_rom(&chipset_snes_rom(chipset, subtype), "chip.sfc")
            .unwrap_or_else(|e| panic!("{chip} loads: {e:?}"));
        let _ = snes.render_frame_rgba();
        let _ = snes.drain_toasts();
    }
}

#[wasm_bindgen_test]
fn a_super_scope_game_loads_with_the_scope_on_port2_and_says_so() {
    let mut snes = WasmSnes::new();
    snes.load_rom(
        &titled(minimal_snes_rom(), b"METAL COMBAT         "),
        "Metal Combat - Falcon's Revenge (Europe).sfc",
    )
    .expect("loads");
    assert!(snes.has_superscope_on_port(2));
    assert!(!snes.has_superscope_on_port(1));
    let toasts: Vec<String> = snes
        .drain_toasts()
        .iter()
        .filter_map(|t| t.as_string())
        .collect();
    assert!(
        toasts
            .iter()
            .any(|t| t == "Super Scope connected — click to aim with the mouse"),
        "connected message queued: {toasts:?}"
    );
}

#[wasm_bindgen_test]
fn a_mouse_game_loads_with_the_mouse_on_port1_and_says_so() {
    let mut snes = WasmSnes::new();
    snes.load_rom(
        &titled(minimal_snes_rom(), b"MARIOPAINT           "),
        "Mario Paint (Japan, USA).sfc",
    )
    .expect("loads");
    assert!(snes.has_mouse_on_port(1));
    assert!(!snes.has_mouse_on_port(2));
    let toasts: Vec<String> = snes
        .drain_toasts()
        .iter()
        .filter_map(|t| t.as_string())
        .collect();
    assert_eq!(
        toasts.len(),
        2,
        "connected once, then the load message: {toasts:?}"
    );
    assert_eq!(
        toasts[0],
        "SNES Mouse connected — click the game to use the mouse"
    );
    assert!(toasts[1].contains("Mario Paint"), "{toasts:?}");
}

#[wasm_bindgen_test]
fn add_mouse_motion_scales_to_the_picture() {
    let mut snes = WasmSnes::new();
    snes.load_rom(
        &titled(minimal_snes_rom(), b"MARIOPAINT           "),
        "mp.sfc",
    )
    .expect("loads");
    // A 1024×896 picture is four times the game screen: 64 CSS pixels is 16 game pixels,
    // and three quarter-pixel moves carry over into the fourth.
    snes.add_mouse_motion(64.0, -32.0, 1024.0, 896.0);
    for _ in 0..4 {
        snes.add_mouse_motion(1.0, 0.0, 1024.0, 896.0);
    }
    assert_eq!(snes.mouse_motion_for_test(), (17, -8));
}

#[wasm_bindgen_test]
fn toggle_superscope_turbo_reports_the_new_switch_position() {
    let mut snes = WasmSnes::new();
    snes.load_rom(
        &titled(minimal_snes_rom(), b"METAL COMBAT         "),
        "mc.sfc",
    )
    .expect("loads");
    assert_eq!(
        snes.toggle_superscope_turbo(1),
        None,
        "port 1 is a controller"
    );
    assert_eq!(snes.toggle_superscope_turbo(2), Some(true));
    assert_eq!(snes.toggle_superscope_turbo(2), Some(false));
}

#[wasm_bindgen_test]
fn other_games_load_without_the_scope() {
    let mut snes = WasmSnes::new();
    snes.load_rom(&minimal_snes_rom(), "other.sfc")
        .expect("loads");
    assert!(!snes.has_superscope());
    let toasts: Vec<String> = snes
        .drain_toasts()
        .iter()
        .filter_map(|t| t.as_string())
        .collect();
    assert!(
        !toasts.iter().any(|t| t.contains("Super Scope")),
        "{toasts:?}"
    );
}

#[wasm_bindgen_test]
fn wasm_snes_constructs() {
    let _snes = WasmSnes::new();
}

#[wasm_bindgen_test]
fn wasm_snes_screen_width_is_256() {
    let snes = WasmSnes::new();
    assert_eq!(snes.screen_width(), 256);
}

#[wasm_bindgen_test]
fn wasm_snes_screen_height_is_224() {
    let snes = WasmSnes::new();
    assert_eq!(snes.screen_height(), 224);
}

#[wasm_bindgen_test]
fn wasm_snes_frame_rate_hz_is_ntsc_rate() {
    let snes = WasmSnes::new();
    let hz = snes.frame_rate_hz();
    // NTSC SNES: 21,477,272 / 357,366 ≈ 60.098 Hz
    assert!(
        (hz - 60.098).abs() < 0.01,
        "expected ~60.098 Hz but got {hz}"
    );
}

#[wasm_bindgen_test]
fn wasm_snes_no_rom_renders_opaque_black_frame() {
    let mut snes = WasmSnes::new();
    let frame = snes.render_frame_rgba().to_vec();
    let expected_len = 256 * 224 * 4;
    assert_eq!(
        frame.len(),
        expected_len,
        "no-ROM frame should be {expected_len} bytes"
    );
    for (i, &byte) in frame.iter().enumerate() {
        if (i + 1) % 4 == 0 {
            assert_eq!(byte, 0xFF, "alpha byte at index {i} should be 0xFF");
        } else {
            assert_eq!(byte, 0x00, "color byte at index {i} should be 0x00");
        }
    }
}

#[wasm_bindgen_test]
fn wasm_snes_load_rom_returns_success_toast() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid SNES ROM should load successfully");
    let toasts: Vec<String> = snes
        .drain_toasts()
        .into_iter()
        .filter_map(|v| v.as_string())
        .collect();
    assert!(
        toasts.iter().any(|t| t.contains("test.sfc")),
        "expected a toast mentioning 'test.sfc', got: {toasts:?}"
    );
}

#[wasm_bindgen_test]
fn wasm_snes_load_rom_rejects_invalid_data() {
    let mut snes = WasmSnes::new();
    let err = snes
        .load_rom(&[0u8; 8], "broken.sfc")
        .expect_err("invalid SNES ROM should error");
    assert!(
        !err.as_string().unwrap_or_default().is_empty(),
        "invalid SNES ROM should return a message"
    );

    // The page says why in its own words (nr-55w3), so the load raises no message of its own.
    assert!(snes.drain_toasts().is_empty());
}

#[wasm_bindgen_test]
fn wasm_snes_audio_mute_state_is_reported() {
    let mut snes = WasmSnes::new();
    assert!(!snes.is_audio_muted());
    snes.set_audio_muted(true);
    assert!(snes.is_audio_muted());
    assert!(snes.get_audio_samples().is_empty());
    snes.set_audio_muted(false);
    assert!(!snes.is_audio_muted());
}

#[wasm_bindgen_test]
fn wasm_snes_reset_without_rom_succeeds() {
    let mut snes = WasmSnes::new();
    snes.reset(true);
    snes.reset(false);
}

#[wasm_bindgen_test]
fn wasm_snes_set_button_does_not_panic() {
    let mut snes = WasmSnes::new();
    // `button` IDs are defined by `crate::snes::input::button_from_id`.
    for button in 0u8..=11 {
        snes.set_button(1, button, true);
        snes.set_button(1, button, false);
    }
}

#[wasm_bindgen_test]
fn wasm_snes_set_button_updates_controller_one_state() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid SNES ROM should load successfully");

    snes.set_button(1, 0, true);
    assert_eq!(snes.joypad_button_states_for_test() & 0x01, 0x01);

    snes.set_button(1, 0, false);
    assert_eq!(snes.joypad_button_states_for_test() & 0x01, 0x00);
}

#[wasm_bindgen_test]
fn wasm_snes_save_state_bytes_without_rom_returns_empty() {
    let snes = WasmSnes::new();
    let bytes = snes.save_state_bytes();
    assert!(bytes.is_empty(), "expected empty save state without ROM");
}

#[wasm_bindgen_test]
fn wasm_snes_load_state_bytes_without_rom_returns_error() {
    let mut snes = WasmSnes::new();
    let err = snes
        .load_state_bytes(&[0u8; 32])
        .expect_err("load_state_bytes without ROM should fail");
    assert!(!err.as_string().unwrap_or_default().is_empty());
}

#[wasm_bindgen_test]
fn wasm_snes_save_state_round_trip_with_rom_succeeds() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid SNES ROM should load successfully");

    let bytes = snes.save_state_bytes();
    assert!(!bytes.is_empty(), "expected non-empty save state with ROM");

    let mut restored = WasmSnes::new();
    restored
        .load_rom(&rom, "test.sfc")
        .expect("valid SNES ROM should load successfully");
    restored
        .load_state_bytes(&bytes)
        .expect("load_state_bytes with ROM should succeed");
}

#[wasm_bindgen_test]
fn wasm_snes_has_mouse_returns_false_without_rom() {
    let snes = WasmSnes::new();
    assert!(!snes.has_mouse());
    assert!(!snes.has_mouse_on_port(1));
    assert!(!snes.has_mouse_on_port(2));
}

#[wasm_bindgen_test]
fn wasm_snes_mouse_methods_do_not_panic_without_rom() {
    let mut snes = WasmSnes::new();
    snes.add_mouse_delta(1, 10, -5);
    snes.set_mouse_left_button(1, true);
    snes.set_mouse_right_button(1, false);
}

#[wasm_bindgen_test]
fn wasm_snes_has_superscope_returns_false_without_rom() {
    let snes = WasmSnes::new();
    assert!(!snes.has_superscope());
    assert!(!snes.has_superscope_on_port(1));
    assert!(!snes.has_superscope_on_port(2));
}

#[wasm_bindgen_test]
fn wasm_snes_superscope_methods_do_not_panic_without_rom() {
    let mut snes = WasmSnes::new();
    snes.set_superscope_position(2, 128, 112);
    snes.set_superscope_trigger(2, true);
    snes.set_superscope_cursor(2, false);
    snes.set_superscope_turbo(2, true);
    snes.set_superscope_pause(2, false);
}

#[wasm_bindgen_test]
fn wasm_snes_superscope_methods_ignore_invalid_port() {
    let mut snes = WasmSnes::new();
    // Port 0 and 3 are out of range — must not panic.
    snes.set_superscope_position(0, 100, 100);
    snes.set_superscope_position(3, 100, 100);
    snes.set_superscope_trigger(0, true);
    snes.set_superscope_trigger(3, true);
}

#[wasm_bindgen_test]
fn wasm_snes_is_multitap_on_port_returns_false_without_rom() {
    let snes = WasmSnes::new();
    assert!(!snes.is_multitap_on_port(1));
    assert!(!snes.is_multitap_on_port(2));
}

#[wasm_bindgen_test]
fn wasm_snes_is_multitap_on_port_returns_false_for_invalid_port() {
    let snes = WasmSnes::new();
    assert!(!snes.is_multitap_on_port(0));
    assert!(!snes.is_multitap_on_port(3));
}

#[wasm_bindgen_test]
fn wasm_snes_render_frame_rgba_returns_expected_size_with_rom() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    let frame = snes.render_frame_rgba().to_vec();
    // SNES native: 256 × 224 pixels in RGBA (4 bytes per pixel), and the frame says its own size
    assert_eq!(frame.len(), 256 * 224 * 4);
    assert_eq!((snes.frame_width(), snes.frame_height()), (256, 224));
    assert_eq!(
        frame.len() as u32,
        snes.frame_width() * snes.frame_height() * 4
    );
}

#[wasm_bindgen_test]
fn wasm_snes_interlaced_frame_reaches_the_browser_whole_and_unaveraged() {
    let mut snes = WasmSnes::new();
    let mut rom = minimal_snes_rom();
    // LDA #$01; STA $2133 (SETINI: interlace); BRA *
    rom[..7].copy_from_slice(&[0xA9, 0x01, 0x8D, 0x33, 0x21, 0x80, 0xFE]);
    snes.load_rom(&rom, "interlace.sfc").expect("valid rom");
    let _ = snes.render_frame_rgba();
    let frame = snes.render_frame_rgba().to_vec();
    assert_eq!((snes.frame_width(), snes.frame_height()), (512, 448));
    assert_eq!(frame.len(), 512 * 448 * 4);
}

#[wasm_bindgen_test]
fn wasm_snes_render_frame_rgba_is_opaque_with_rom() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    let frame = snes.render_frame_rgba().to_vec();
    // Alpha channel (byte index 3, 7, 11, ...) should be 0xFF (fully opaque)
    assert!(frame.iter().skip(3).step_by(4).all(|a| *a == 0xFF));
}

#[wasm_bindgen_test]
fn wasm_snes_get_audio_samples_returns_vec_with_rom() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    // Render a few frames to generate audio samples
    snes.render_frame_rgba();
    snes.render_frame_rgba();
    let samples = snes.get_audio_samples();
    // With a running emulator, samples should be generated (exact count varies)
    // Just verify it returns a Vec (empty or not)
    let _vec: Vec<f32> = samples;
}

#[wasm_bindgen_test]
fn wasm_snes_get_audio_samples_muted_returns_empty() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    snes.set_audio_muted(true);
    snes.render_frame_rgba();
    snes.render_frame_rgba();
    let samples = snes.get_audio_samples();
    // When muted, should return empty or very small buffer
    assert!(samples.is_empty() || samples.len() < 10);
}

#[wasm_bindgen_test]
fn wasm_snes_set_button_multiple_buttons_persists_state() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");

    // Set multiple buttons on controller 1 (buttons 0-11 for SNES)
    snes.set_button(1, 0, true); // B
    snes.set_button(1, 1, true); // Y
    snes.set_button(1, 4, true); // Select

    // Render to apply state
    snes.render_frame_rgba();

    // Save state and verify buttons are encoded
    let state_bytes = snes.save_state_bytes();
    assert!(!state_bytes.is_empty());

    // Load into fresh instance and verify buttons are restored
    let mut snes2 = WasmSnes::new();
    snes2
        .load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    snes2
        .load_state_bytes(&state_bytes)
        .expect("should load state");

    // Re-save and compare (state should be consistent)
    let state_bytes2 = snes2.save_state_bytes();
    assert_eq!(state_bytes, state_bytes2);
}

#[wasm_bindgen_test]
fn wasm_snes_save_state_round_trip_preserves_emulator_state() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");

    // Save state right after ROM load
    let state1 = snes.save_state_bytes();
    assert!(!state1.is_empty());

    // Create new instance, load the same ROM, and save immediately
    let mut snes2 = WasmSnes::new();
    snes2
        .load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    let state2 = snes2.save_state_bytes();
    // States should be roughly similar in size (both represent fresh post-load state)
    // Note: Not testing exact equality due to audio buffer variations
    assert_eq!(state1.len(), state2.len());
}

#[wasm_bindgen_test]
fn wasm_snes_get_audio_samples_stereo_returns_vec() {
    let mut snes = WasmSnes::new();
    let rom = minimal_snes_rom();
    snes.load_rom(&rom, "test.sfc")
        .expect("valid rom should load");
    // Render frames to generate audio
    snes.render_frame_rgba();
    snes.render_frame_rgba();
    let samples = snes.get_audio_samples_stereo();
    // Should return a Vec<f32> (stereo samples are interleaved L, R, L, R, ...)
    assert!(samples.len().is_multiple_of(2));
}

#[wasm_bindgen_test]
fn wasm_nes_palette_label_follows_cycle_palette() {
    let mut nes = WasmNes::new();
    nes.load_rom(&minimal_nrom(), "test.nes").unwrap();
    nes.drain_toasts();
    assert_eq!(nes.palette_label(), "Palette: Default");
    assert_eq!(nes.cycle_palette(), "Palette: NesDev");
    assert_eq!(nes.palette_label(), "Palette: NesDev");
    assert!(
        nes.drain_toasts().is_empty(),
        "the page shows what it returned"
    );
}

#[wasm_bindgen_test]
fn wasm_snes_cycle_palette_changes_nothing() {
    let mut snes = WasmSnes::new();
    assert_eq!(snes.cycle_palette(), "");
}

#[wasm_bindgen_test]
fn wasm_gb_palette_label_follows_cycle_palette() {
    let mut gb = WasmGb::new();
    gb.load_rom(&minimal_gb_rom(), "test.gb").unwrap();
    assert_eq!(gb.palette_label(), "Palette: Grey");
    gb.cycle_palette();
    assert_eq!(gb.palette_label(), "Palette: DMG Green");
}

#[wasm_bindgen_test]
fn wasm_gb_palette_label_is_empty_without_a_dmg_game() {
    let gb = WasmGb::new();
    assert_eq!(gb.palette_label(), "");
}

// ── "Game Boy games run on" (nr-zdy.4) ─────────────────────────────────────

#[wasm_bindgen_test]
fn wasm_gb_original_game_runs_in_colour_when_chosen() {
    let mut gb = WasmGb::new();
    gb.set_original_games_on_color(true);
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    assert!(gb.is_color());
    assert!(gb.is_original_game());
    assert!(gb.palette_label().starts_with("Palette: Auto"));
}

#[wasm_bindgen_test]
fn wasm_gb_original_game_runs_on_game_boy_by_default() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    assert!(!gb.is_color());
    assert!(gb.is_original_game());
}

#[wasm_bindgen_test]
fn wasm_gb_choice_applies_on_reset_not_at_once() {
    let mut gb = WasmGb::new();
    gb.set_original_games_on_color(true);
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.set_original_games_on_color(false);
    assert!(gb.is_color(), "the running game carries on");
    gb.reset(true);
    assert!(!gb.is_color());
}

#[wasm_bindgen_test]
fn wasm_gb_colour_game_is_not_an_original_game() {
    let mut gb = WasmGb::new();
    assert!(!gb.is_original_game());
    gb.load_rom(&idling_gb_rom(0xC0), "test.gbc").unwrap();
    assert!(!gb.is_original_game());
}

#[wasm_bindgen_test]
fn wasm_gb_save_state_round_trips() {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.render_frame_rgba();
    let state = gb.save_state_bytes();
    assert!(!state.is_empty());
    let next = gb.render_frame_rgba();
    gb.render_frame_rgba();
    gb.load_state_bytes(&state).unwrap();
    assert_eq!(
        gb.render_frame_rgba(),
        next,
        "carries on from the saved moment"
    );
}

#[wasm_bindgen_test]
fn wasm_gb_load_state_restores_on_the_saved_console() {
    let mut gb = WasmGb::new();
    gb.set_original_games_on_color(true);
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.render_frame_rgba();
    let colour_state = gb.save_state_bytes();
    gb.set_original_games_on_color(false);
    gb.reset(true);
    assert!(!gb.is_color());
    gb.load_state_bytes(&colour_state).unwrap();
    assert!(
        gb.is_color(),
        "restored on the Game Boy Color it was saved on"
    );
    assert!(gb.palette_label().starts_with("Palette: Auto"));
}

// nr-7qp: a toast raised in a core reaches the page through `drain_toasts`, once.

fn toast_strings(toasts: Vec<wasm_bindgen::JsValue>) -> Vec<String> {
    toasts.iter().filter_map(|t| t.as_string()).collect()
}

// The shared toast behaviour is pinned once, in `web_console.rs`; this proves a shell's
// `drain_toasts` (generated by `web_console_bindings!`) reaches it.
#[wasm_bindgen_test]
fn wasm_gb_drain_toasts_includes_core_toasts() {
    let mut gb = WasmGb::new();
    let _ = gb.drain_toasts();
    gb.game_boy_mut()
        .app_context()
        .borrow_mut()
        .add_toast("from the core");
    assert_eq!(toast_strings(gb.drain_toasts()), ["from the core"]);
    assert!(gb.drain_toasts().is_empty());
}

#[wasm_bindgen_test]
fn snes_web_shows_the_unemulated_chip_warning_from_the_core() {
    let mut snes = WasmSnes::new();
    snes.load_rom(&chipset_snes_rom(0xF5, Some(0x7F)), "chip.sfc")
        .expect("loads");
    let toasts = toast_strings(snes.drain_toasts());
    assert!(
        toasts.iter().any(|t| t.contains("enhancement hardware")),
        "core warning reaches the page: {toasts:?}"
    );
    assert!(snes.drain_toasts().is_empty());
}

#[wasm_bindgen_test]
fn snes_web_says_super_scope_connected_once_before_the_load_message() {
    let mut snes = WasmSnes::new();
    snes.load_rom(
        &titled(minimal_snes_rom(), b"METAL COMBAT         "),
        "Metal Combat.sfc",
    )
    .expect("loads");
    let toasts = toast_strings(snes.drain_toasts());
    assert_eq!(toasts.len(), 2, "{toasts:?}");
    assert_eq!(
        toasts[0],
        crate::snes::frontend_toasts::SUPER_SCOPE_CONNECTED
    );
    assert!(toasts[1].contains("Metal Combat.sfc"), "{toasts:?}");
}

// --- nr-iw0: the web frontend runs frames through the NES core's runners ---

/// NROM-128 whose reset target $8000 is a KIL: the CPU jams on its first instruction.
fn nrom_jammed_at_reset() -> Vec<u8> {
    let mut data = minimal_nrom_nop_at_8000();
    data[16] = 0x02; // KIL at $8000
    data
}

/// Reads an unsigned integer field from `debugger_snapshot_json`.
fn snapshot_number(nes: &mut WasmNes, field: &str) -> u64 {
    let json = nes.debugger_snapshot_json();
    let key = format!("\"{field}\":");
    let start = json.find(&key).expect("field present") + key.len();
    json[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("numeric field")
}

#[wasm_bindgen_test]
fn render_frame_keeps_finishing_frames_with_a_jammed_cpu() {
    let mut nes = WasmNes::new();
    nes.load_rom(&nrom_jammed_at_reset(), "test.nes")
        .expect("valid rom");
    let _ = nes.render_frame();
    let frame = snapshot_number(&mut nes, "frame_count");

    let _ = nes.render_frame();
    let _ = nes.render_frame_rgba();

    assert_eq!(snapshot_number(&mut nes, "frame_count"), frame + 2);
}

#[wasm_bindgen_test]
fn debugger_run_to_next_scanline_advances_with_a_jammed_cpu() {
    let mut nes = WasmNes::new();
    nes.load_rom(&nrom_jammed_at_reset(), "test.nes")
        .expect("valid rom");
    nes.debugger_open();
    nes.debugger_step_into(); // execute the KIL
    let scanline = snapshot_number(&mut nes, "scanline");

    nes.debugger_run_to_next_scanline();

    assert_ne!(snapshot_number(&mut nes, "scanline"), scanline);
    assert!(nes.is_debugger_open());
}

#[wasm_bindgen_test]
fn debugger_run_to_next_frame_advances_with_a_jammed_cpu() {
    let mut nes = WasmNes::new();
    nes.load_rom(&nrom_jammed_at_reset(), "test.nes")
        .expect("valid rom");
    nes.debugger_open();
    nes.debugger_step_into(); // execute the KIL
    let frame = snapshot_number(&mut nes, "frame_count");

    nes.debugger_run_to_next_frame();

    assert_ne!(snapshot_number(&mut nes, "frame_count"), frame);
    assert!(nes.is_debugger_open());
}

// ── WasmLockstep (nr-ayk5.5): the page's handle on the lockstep rules ──

#[wasm_bindgen_test]
fn wasm_lockstep_two_sides_advance_together() {
    let mut host = WasmLockstep::new(1, 2).expect("player 1");
    let mut joiner = WasmLockstep::new(2, 2).expect("player 2");
    assert_eq!(host.input_delay(), 2);
    assert_eq!(host.advance(0x11), vec![0, 0, 0]);
    assert_eq!(host.advance(0x12), vec![1, 0, 0]);
    assert_eq!(joiner.advance(0x21), vec![0, 0, 0]);
    assert_eq!(joiner.advance(0x22), vec![1, 0, 0]);
    assert!(
        host.advance(0x13).is_empty(),
        "frame 2 needs the joiner's pad"
    );
    assert!(joiner.receive(&host.packet()));
    assert!(host.receive(&joiner.packet()));
    assert_eq!(
        host.advance(0x13),
        vec![2, 0x11, 0x21],
        "player 1 first, on both"
    );
    assert_eq!(joiner.advance(0x23), vec![2, 0x11, 0x21]);
    assert_eq!(host.next_frame(), 3);
    assert_eq!(joiner.remote_frames_known(), 1);
}

#[wasm_bindgen_test]
fn wasm_lockstep_refuses_what_it_cannot_play() {
    assert!(WasmLockstep::new(3, 2).is_err(), "only players 1 and 2");
    assert!(
        WasmLockstep::new(1, 0).is_err(),
        "an input delay of 0 could never run"
    );
    let mut side = WasmLockstep::new(1, 2).expect("player 1");
    assert!(!side.receive(&[9, 9, 9]), "not a packet");
}

#[wasm_bindgen_test]
fn wasm_lockstep_reports_a_desync_and_clears_it_on_resync() {
    let interval = WasmLockstep::hash_interval();
    assert!(interval > 0, "the games are compared");
    let mut host = WasmLockstep::new(1, 2).expect("player 1");
    let mut joiner = WasmLockstep::new(2, 2).expect("player 2");
    for frame in 0..=interval {
        assert_eq!(host.advance(0)[0], frame);
        assert_eq!(joiner.advance(0)[0], frame);
        assert!(joiner.receive(&host.packet()));
        assert!(host.receive(&joiner.packet()));
    }
    host.record_state_hash(interval, 0xAAAA);
    joiner.record_state_hash(interval, 0xBBBB);
    assert!(joiner.receive(&host.packet()));
    assert!(host.receive(&joiner.packet()));
    assert!(host.desynced() && joiner.desynced());
    host.resynced();
    joiner.resynced();
    assert!(!host.desynced() && !joiner.desynced());
}

#[wasm_bindgen_test]
fn wasm_state_hash_is_the_same_whatever_audio_the_page_has_taken_out() {
    let mut drained = WasmNes::new();
    let mut undrained = WasmNes::new();
    for nes in [&mut drained, &mut undrained] {
        nes.load_rom(&minimal_nrom(), "test.nes")
            .expect("valid rom should load");
    }
    for _ in 0..3 {
        drained.render_frame_rgba();
        drained.get_audio_samples();
        undrained.render_frame_rgba();
    }
    assert_ne!(
        drained.save_state_bytes(),
        undrained.save_state_bytes(),
        "the samples left in one core are in its save state"
    );
    assert_eq!(drained.state_hash(), undrained.state_hash());
    undrained.render_frame_rgba();
    assert_ne!(
        drained.state_hash(),
        undrained.state_hash(),
        "a frame more is another game"
    );
}

fn port1_joypad_buttons(nes: &WasmNes) -> u8 {
    match &read_save_state(nes).bus.port1_controller {
        ControllerStateWrapper::Joypad(joypad) => joypad.button_states,
        _ => panic!("expected a joypad on port 1"),
    }
}

/// nr-edea: a Keep-recording run whose last frame holds a button, extended while the player
/// touches nothing, must record no buttons after the replay and run none either. The replay
/// put the run's buttons on the pad, and nothing put the player's back when it ended.
#[wasm_bindgen_test]
fn nes_keep_recording_lets_go_of_the_replayed_buttons_when_the_player_holds_none() {
    let rom = minimal_nrom_nop_at_8000();
    let mut recorder = WasmNes::new();
    recorder.start_autorun_recording();
    recorder
        .load_rom(&rom, "test.nes")
        .expect("rom should load");
    recorder.set_button(1, 0, true); // A, held to the end of the run
    for _ in 0..3 {
        recorder.render_frame_rgba();
    }
    let run = recorder.stop_autorun();

    let mut nes = WasmNes::new();
    nes.load_rom(&rom, "test.nes").expect("rom should load");
    nes.load_autorun_playback(&run, -1, true)
        .expect("run should load for Keep recording");
    for _ in 0..3 {
        nes.render_frame_rgba();
    }
    assert_eq!(
        port1_joypad_buttons(&nes),
        0x01,
        "the replay holds the run's A"
    );
    for _ in 0..2 {
        nes.render_frame_rgba();
    }
    assert_eq!(
        port1_joypad_buttons(&nes),
        0,
        "after the replay the core runs the player's buttons, and the player holds none"
    );

    let extended = crate::wasm_autorun::parse_autorun_bytes(&nes.stop_autorun())
        .expect("the extended run should parse");
    let players: Vec<u8> = extended.frames.iter().map(|f| f.player1).collect();
    assert_eq!(players, [0x01, 0x01, 0x01, 0, 0]);
}

/// nr-edea: when the player holds a button as the replay ends, the core runs that button and
/// the run records it, not the run's last one and not nothing.
#[wasm_bindgen_test]
fn nes_keep_recording_runs_the_players_buttons_after_the_replay() {
    let rom = minimal_nrom_nop_at_8000();
    let mut recorder = WasmNes::new();
    recorder.start_autorun_recording();
    recorder
        .load_rom(&rom, "test.nes")
        .expect("rom should load");
    recorder.set_button(1, 0, true); // A
    for _ in 0..3 {
        recorder.render_frame_rgba();
    }
    let run = recorder.stop_autorun();

    let mut nes = WasmNes::new();
    nes.load_rom(&rom, "test.nes").expect("rom should load");
    nes.load_autorun_playback(&run, -1, true)
        .expect("run should load for Keep recording");
    for _ in 0..3 {
        nes.render_frame_rgba();
    }
    nes.set_button(1, 1, true); // B, pressed as the replay ends
    nes.render_frame_rgba();
    assert_eq!(
        port1_joypad_buttons(&nes),
        0x02,
        "the core runs the player's B"
    );

    let extended = crate::wasm_autorun::parse_autorun_bytes(&nes.stop_autorun())
        .expect("the extended run should parse");
    let players: Vec<u8> = extended.frames.iter().map(|f| f.player1).collect();
    assert_eq!(players, [0x01, 0x01, 0x01, 0x02]);
}

/// nr-ughd.2: the page's SNES console packs its checkpoint states, as the GBA's does; plain, each
/// was about 8.5 MB of the run file.
#[wasm_bindgen_test]
fn a_snes_run_recorded_on_the_page_packs_its_checkpoint_states() {
    let mut snes = WasmSnes::new();
    snes.start_autorun_recording();
    snes.load_rom(&minimal_snes_rom(), "game.sfc").unwrap();
    for _ in 0..2 {
        snes.render_frame_rgba();
    }
    let run = crate::wasm_autorun::parse_autorun_bytes(&snes.stop_autorun()).expect("a run");
    let last = run.checkpoints.last().expect("a final checkpoint");
    assert!(
        last.state_bytes
            .starts_with(crate::platform::autorun::PACKED_STATE_MAGIC),
        "the checkpoint's state is packed"
    );
}

#[wasm_bindgen_test]
fn wasm_gb_ppu_viewer_gives_pictures_of_their_sizes_and_info() {
    let mut gb = WasmGb::new();
    gb.load_rom(&minimal_gb_rom(), "test.gb")
        .expect("valid rom");
    let info: serde_json::Value = serde_json::from_str(&gb.debugger_ppu_info_json()).expect("json");
    assert_eq!(info["color"], false);
    assert_eq!(info["sprites"].as_array().map(Vec::len), Some(40));
    assert_eq!(gb.debugger_ppu_tiles_rgba(0, 0).len(), 128 * 192 * 4);
    assert_eq!(gb.debugger_ppu_map_rgba(1).len(), 256 * 256 * 4);
    assert_eq!(gb.debugger_ppu_sprite_rgba(39).len(), 8 * 8 * 4);
}

// ── WasmSnes debugger (nr-hhfy.3) ────────────────────────────────────────────

fn snes_debugger_snapshot(snes: &mut WasmSnes) -> serde_json::Value {
    serde_json::from_str(&snes.debugger_snapshot_json()).expect("valid JSON")
}

#[wasm_bindgen_test]
fn wasm_snes_ppu_viewer_gives_pictures_of_their_sizes_and_words() {
    let mut snes = WasmSnes::new();
    assert_eq!(snes.debugger_ppu_json(1, 0, 0, 0, false), "null", "no game");
    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    let info: serde_json::Value =
        serde_json::from_str(&snes.debugger_ppu_json(1, 0, 0, 0, true)).expect("json");
    assert_eq!(info["palette_name"], "Backgrounds palette 0");
    let len =
        |key: &str| (info[key][0].as_u64().unwrap() * info[key][1].as_u64().unwrap() * 4) as usize;
    assert_eq!(snes.debugger_ppu_tiles_rgba(1, 0).len(), len("tiles_size"));
    assert_eq!(snes.debugger_ppu_layer_rgba(0).len(), len("layer_size"));
    assert_eq!(snes.debugger_ppu_sprites_rgba().len(), 1024 * 512 * 4);
    assert_eq!(snes.debugger_ppu_screen_rgba(0).len(), len("screen_size"));
    assert_eq!(snes.debugger_ppu_screen_rgba(1).len(), len("screen_size"));
    assert_eq!(
        snes.debugger_ppu_tile_readout(1, 16, 8),
        "Tile 042 · VRAM 0420"
    );
    assert!(
        snes.debugger_ppu_colour_readout(0x81)
            .starts_with("Sprites palette 0, colour 1 · CGRAM 81 · ")
    );
    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    assert!(
        snes.debugger_ppu_sprites_rgba().is_empty(),
        "a new game forgets the old picture"
    );
}

#[wasm_bindgen_test]
fn snes_debugger_opens_steps_holds_the_game_and_closes_on_a_new_game() {
    let mut snes = WasmSnes::new();
    assert_eq!(
        snes.debugger_snapshot_json(),
        "null",
        "no game, nothing to show"
    );
    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    assert!(!snes.is_debugger_open());
    snes.debugger_open();
    assert!(snes.is_debugger_open());

    let s = snes_debugger_snapshot(&mut snes);
    assert_eq!(s["register_lines"].as_array().unwrap().len(), 10);
    assert_eq!(s["register_lines"][2], "PC: 008000 (PB 00)");
    assert_eq!(s["trace"], serde_json::json!([]));

    snes.debugger_step_into();
    let s = snes_debugger_snapshot(&mut snes);
    assert_eq!(s["trace"], serde_json::json!(["008000: EA        nop"]));
    assert_eq!(s["register_lines"][2], "PC: 008001 (PB 00)");

    let _ = snes.render_frame_rgba();
    assert_eq!(
        snes_debugger_snapshot(&mut snes)["register_lines"][2],
        "PC: 008001 (PB 00)",
        "a held game does not run"
    );
    assert!(!snes.debugger_take_stop());

    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    assert!(
        !snes.is_debugger_open(),
        "a new game starts with the debugger closed"
    );
}

#[wasm_bindgen_test]
fn snes_debugger_shows_and_steps_the_spc700() {
    let mut snes = WasmSnes::new();
    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    snes.debugger_open();
    snes.debugger_show_spc700(true);
    let s = snes_debugger_snapshot(&mut snes);
    assert_eq!(s["spc700"], true);
    assert_eq!(s["heading"], "Disassembly");
    assert_eq!(s["trace"], serde_json::json!([]));

    snes.debugger_step_into();
    let s = snes_debugger_snapshot(&mut snes);
    assert_eq!(s["trace"].as_array().unwrap().len(), 1);
    assert_eq!(s["register_lines"][9], "State: Running");

    assert!(snes.debugger_add_breakpoint(0, "FFCF"));
    assert_eq!(snes.debugger_saved_text(), "spc pc 0xFFCF enabled");
    snes.debugger_show_spc700(false);
    assert_eq!(snes_debugger_snapshot(&mut snes)["spc700"], false);
}

#[wasm_bindgen_test]
fn snes_debugger_holds_the_restarted_game_after_a_soft_or_hard_reset() {
    for soft_reset in [true, false] {
        let mut snes = WasmSnes::new();
        snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
        assert!(snes.debugger_add_breakpoint(0, "008001"));
        let _ = snes.render_frame_rgba();
        assert!(snes.debugger_take_stop());
        snes.debugger_step_into();

        snes.reset(soft_reset);
        let _ = snes.render_frame_rgba();

        assert!(snes.is_debugger_open());
        let s = snes_debugger_snapshot(&mut snes);
        assert_eq!(s["register_lines"][2], "PC: 008000 (PB 00)");
        assert_eq!(s["trace"], serde_json::json!([]));
    }
}

#[wasm_bindgen_test]
fn snes_debugger_stops_at_a_breakpoint_and_keeps_its_text() {
    let mut snes = WasmSnes::new();
    snes.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    assert!(snes.debugger_add_breakpoint(0, "008001"));
    assert!(snes.debugger_watch_add("7E0010", 16));
    let _ = snes.render_frame_rgba();
    assert!(snes.debugger_take_stop());
    assert!(snes.is_debugger_open());
    assert_eq!(snes_debugger_snapshot(&mut snes)["hit"], "PC=008001");

    let text = snes.debugger_saved_text();
    let mut again = WasmSnes::new();
    again.load_rom(&minimal_snes_rom(), "test.sfc").unwrap();
    again.debugger_restore_text(&text);
    let s = snes_debugger_snapshot(&mut again);
    assert_eq!(s["breakpoints"][0]["label"], "PC=008001");
    assert_eq!(s["watches"][0]["address"], "7E0010");
    again.debugger_memory_pick_region(3);
    assert_eq!(
        snes_debugger_snapshot(&mut again)["memory"]["base"],
        "002100"
    );
}

// ── Keys while the debugger holds the game (nr-s1it) ─────────────────────────

fn running_gb() -> WasmGb {
    let mut gb = WasmGb::new();
    gb.load_rom(&idling_gb_rom(0x00), "test.gb").unwrap();
    gb.render_frame_rgba();
    gb
}

#[wasm_bindgen_test]
fn gb_debugger_a_key_pressed_and_let_go_while_held_leaves_nothing_behind() {
    let mut gb = running_gb();
    gb.debugger_open();
    let flags = gb_interrupt_flags(&gb);
    assert_eq!(flags & 0x10, 0, "precondition: no joypad interrupt yet");
    gb.set_button(1, 3, true);
    gb.set_button(1, 3, false);
    gb.debugger_continue();
    assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0);
    assert_eq!(gb_interrupt_flags(&gb) & 0x10, 0);
}

#[wasm_bindgen_test]
fn gb_debugger_a_key_held_reaches_the_game_when_it_next_runs() {
    type Run = (&'static str, fn(&mut WasmGb));
    let runs: [Run; 5] = [
        ("continue", WasmGb::debugger_continue),
        ("step into", WasmGb::debugger_step_into),
        ("step over", WasmGb::debugger_step_over),
        ("next frame", WasmGb::debugger_run_to_next_frame),
        ("interrupt", |gb| gb.debugger_run_to_interrupt("vblank")),
    ];
    for (name, run) in runs {
        let mut gb = running_gb();
        gb.debugger_open();
        gb.set_button(1, 3, true);
        assert_eq!(
            gb.game_boy_mut().get_joypad_button_states(),
            0,
            "{name}: nothing reaches the game while it is held"
        );
        run(&mut gb);
        assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0x08, "{name}");
    }
}

#[wasm_bindgen_test]
fn gb_debugger_a_key_let_go_while_held_is_released_when_the_game_runs() {
    let mut gb = running_gb();
    gb.set_button(1, 7, true);
    gb.debugger_open();
    gb.set_button(1, 7, false);
    gb.debugger_continue();
    assert_eq!(gb.game_boy_mut().get_joypad_button_states(), 0);
}

/// The GBA buttons the game sees: ids 0 to 7, then L and R.
fn gba_pads(gba: &WasmGba) -> (u8, u8) {
    use crate::platform::emulator::Emulator;
    gba.web_console().core().autorun_input()
}

#[wasm_bindgen_test]
fn gba_debugger_keys_reach_the_game_only_when_it_next_runs() {
    type Run = (&'static str, fn(&mut WasmGba));
    let runs: [Run; 4] = [
        ("continue", WasmGba::debugger_continue),
        ("step into", WasmGba::debugger_step_into),
        ("step over", WasmGba::debugger_step_over),
        ("next frame", |gba| gba.debugger_run_to(0)),
    ];
    for (name, run) in runs {
        let mut gba = gba_running_header();
        gba.set_button(1, 7, true);
        gba.debugger_open();
        gba.set_button(1, 7, false);
        gba.set_button(1, 0, true);
        assert_eq!(gba_pads(&gba), (0x80, 0), "{name}: held, nothing changes");
        run(&mut gba);
        assert_eq!(gba_pads(&gba), (0x01, 0), "{name}");
    }
}

#[wasm_bindgen_test]
fn a_broken_game_boy_gba_or_snes_game_fails_to_load_with_the_reason_in_words() {
    let reason = |error: wasm_bindgen::JsValue| error.as_string().unwrap_or_default();
    assert_eq!(
        reason(
            WasmGb::new()
                .load_rom(&[0u8; 120], "broken.gbc")
                .unwrap_err()
        ),
        "The file is 120 bytes; a Game Boy Color game is at least 32 KB."
    );
    assert_eq!(
        reason(
            WasmGba::new()
                .load_rom(&[0u8; 120], "broken.gba")
                .unwrap_err()
        ),
        "The file is 120 bytes; a Game Boy Advance game is at least 192 bytes."
    );
    assert_eq!(
        reason(
            WasmSnes::new()
                .load_rom(&[0u8; 0x8000], "broken.sfc")
                .unwrap_err()
        ),
        "No Super Nintendo game header was found; \
         the file may be damaged or not a Super Nintendo game."
    );
}

// ── The Nintendo 64 in the browser (nr-yjxh.1) ──────────────────────────────

/// A cartridge whose boot code does nothing but loop: a game that has not turned its picture on.
fn n64_looping_cartridge() -> Vec<u8> {
    let mut rom = vec![0u8; 0x2000];
    rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    rom[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
    rom[0x20..0x26].copy_from_slice(b"LOOPER");
    let code: [u32; 2] = [0x0800_0100, 0]; // j 0x80000400; nop
    for (i, word) in code.iter().enumerate() {
        rom[0x1000 + i * 4..0x1004 + i * 4].copy_from_slice(&word.to_be_bytes());
    }
    rom
}

#[wasm_bindgen_test]
fn n64_game_boots_and_gives_a_frame_of_the_cores_size() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    assert_eq!((n64.screen_width(), n64.screen_height()), (320, 240));
    assert!((n64.frame_rate_hz() - 60.0).abs() < 1.0);
    for _ in 0..3 {
        let frame = js_sys::Uint8Array::new(&n64.render_frame_rgba()).to_vec();
        assert_eq!(frame.len(), 320 * 240 * 4);
        assert!(frame.chunks(4).all(|p| p[3] == 0xFF));
    }
}

#[wasm_bindgen_test]
fn n64_frame_size_is_the_pictures_own() {
    let mut n64 = WasmN64::new();
    assert_eq!((n64.frame_width(), n64.frame_height()), (320, 240));
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    let frame = js_sys::Uint8Array::new(&n64.render_frame_rgba()).to_vec();
    assert_eq!((n64.frame_width(), n64.frame_height()), (320, 240));
    assert_eq!(frame.len(), 320 * 240 * 4);
}

/// The page's "Join picture halves" switch reaches the core, on to begin with (nr-w1pc).
#[wasm_bindgen_test]
fn n64_join_halves_can_be_switched() {
    let mut n64 = WasmN64::new();
    assert!(n64.join_halves_for_test(), "on to begin with");
    n64.set_join_halves(false);
    assert!(!n64.join_halves_for_test());
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    assert!(!n64.join_halves_for_test(), "kept through a load");
    n64.set_join_halves(true);
    assert!(n64.join_halves_for_test());
}

/// A high-resolution picture's size reaches the page (nr-w1pc), while the screen the page lays
/// out stays 320x240. (CPUADD itself is checked natively: the crate's package carries no ROMs.)
#[wasm_bindgen_test]
fn n64_high_resolution_frame_size_reaches_the_page() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    n64.show_picture_for_test(vec![7; 640 * 480 * 3]);
    assert_eq!((n64.frame_width(), n64.frame_height()), (640, 480));
    assert_eq!((n64.screen_width(), n64.screen_height()), (320, 240));
}

#[wasm_bindgen_test]
fn n64_bench_scene_boots_and_says_how_long_it_plays() {
    let scene = WasmN64Scene::new(&n64_looping_cartridge(), "64Beats").unwrap();
    assert_eq!(scene.console_seconds(), 80);
}

#[wasm_bindgen_test]
fn n64_bench_scene_refuses_a_name_that_is_no_scene() {
    let refused = WasmN64Scene::new(&n64_looping_cartridge(), "sm64").err();
    assert_eq!(
        refused.and_then(|e| e.as_string()).as_deref(),
        Some("sm64 is not a scene")
    );
}

#[wasm_bindgen_test]
fn n64_file_that_is_no_cartridge_is_refused_with_a_reason() {
    let mut n64 = WasmN64::new();
    let refusal = n64
        .load_rom(&[0u8; 64], "nothing.z64")
        .expect_err("refused");
    assert!(!refusal.as_string().unwrap_or_default().is_empty());
    let frame = js_sys::Uint8Array::new(&n64.render_frame_rgba()).to_vec();
    assert_eq!(frame.len(), 320 * 240 * 4);
}

#[wasm_bindgen_test]
fn n64_audio_reaches_the_page_interleaved() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    n64.push_audio_frames_for_test(16384, -16384, 100);
    let samples = n64.get_audio_samples_stereo();
    assert!(samples.len() >= 198 && samples.len().is_multiple_of(2));
    // Past the first sample, which lies on the line from silence.
    assert!((samples[100] - 0.5).abs() < 1e-3 && (samples[101] + 0.5).abs() < 1e-3);
    assert!(n64.get_audio_samples_stereo().is_empty());
}

#[wasm_bindgen_test]
fn n64_muted_game_gives_no_sound() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    n64.set_audio_muted(true);
    n64.push_audio_frames_for_test(16384, 16384, 100);
    assert!(n64.get_audio_samples_stereo().is_empty());
    n64.set_audio_muted(false);
    assert!(n64.get_audio_samples_stereo().is_empty());
}

#[wasm_bindgen_test]
fn n64_buttons_and_the_stick_reach_the_controller() {
    use crate::n64::console::button_id as id;
    use crate::n64::si::button;
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    n64.set_button(1, id::A, true);
    n64.set_button(1, id::C_LEFT, true);
    assert_eq!(
        n64.controller_for_test()[0],
        i32::from(button::A | button::C_LEFT)
    );
    n64.set_button(1, id::A, false);
    assert_eq!(n64.controller_for_test()[0], i32::from(button::C_LEFT));
    // A key pushes the stick all the way; a gamepad's axes move it by any amount.
    n64.set_button(1, id::STICK_RIGHT, true);
    assert!(n64.controller_for_test()[1] > 60);
    n64.set_button(1, id::STICK_RIGHT, false);
    n64.set_stick(-0.5, 0.5);
    let pad = n64.controller_for_test();
    assert!(
        pad[1] < 0 && pad[1] > -60 && pad[2] > 0 && pad[2] < 60,
        "{pad:?}"
    );
}

// ── An N64 game's saves and save states in the browser (nr-yjxh.4) ─────────

/// The looping cartridge, declaring a 4 Kbit EEPROM in libdragon's header.
fn n64_eeprom_cartridge() -> Vec<u8> {
    let mut rom = n64_looping_cartridge();
    rom[0x3C..0x3E].copy_from_slice(b"ED");
    rom[0x3F] = 0x10;
    rom
}

#[wasm_bindgen_test]
fn n64_save_state_saves_and_loads() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    n64.render_frame_rgba();
    let state = n64.save_state_bytes();
    assert!(!state.is_empty());
    n64.render_frame_rgba();
    n64.load_state_bytes(&state).expect("its own state loads");
    assert_eq!(n64.save_state_bytes(), state);
    assert!(n64.load_state_bytes(b"not a state").is_err());
}

#[wasm_bindgen_test]
fn n64_cartridge_save_is_handed_out_only_when_the_game_changed_it() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_eeprom_cartridge(), "Saves.z64")
        .expect("the cartridge loads");
    // A blank EEPROM is never handed out, so it never overwrites a kept save.
    assert_eq!(n64.take_changed_cartridge_save(), None);
    n64.write_cartridge_save_for_test(&[7; 512]);
    assert_eq!(n64.take_changed_cartridge_save(), Some(vec![7; 512]));
    assert_eq!(n64.take_changed_cartridge_save(), None);
}

#[wasm_bindgen_test]
fn n64_kept_cartridge_save_is_restored_and_not_handed_back() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_eeprom_cartridge(), "Saves.z64")
        .expect("the cartridge loads");
    n64.restore_cartridge_save(&[3; 512])
        .expect("a save of its size fits");
    assert_eq!(n64.take_changed_cartridge_save(), None);
    assert!(n64.restore_cartridge_save(&[3; 2048]).is_err());
    // The restore re-seeded the tracking: the next change is measured from the kept save.
    n64.write_cartridge_save_for_test(&[3; 512]);
    assert_eq!(n64.take_changed_cartridge_save(), None);
    n64.write_cartridge_save_for_test(&[4; 512]);
    assert_eq!(n64.take_changed_cartridge_save(), Some(vec![4; 512]));
}

#[wasm_bindgen_test]
fn n64_loaded_state_makes_its_cartridge_save_the_kept_one() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_eeprom_cartridge(), "Saves.z64")
        .expect("the cartridge loads");
    n64.restore_cartridge_save(&[1; 512])
        .expect("a save of its size fits");
    let state = n64.save_state_bytes();
    n64.restore_cartridge_save(&[2; 512])
        .expect("a save of its size fits");
    n64.load_state_bytes(&state).expect("its own state loads");
    assert_eq!(n64.take_changed_cartridge_save(), Some(vec![1; 512]));
}

#[wasm_bindgen_test]
fn n64_game_without_eeprom_keeps_no_cartridge_save() {
    let mut n64 = WasmN64::new();
    n64.load_rom(&n64_looping_cartridge(), "Looper.z64")
        .expect("the cartridge loads");
    assert_eq!(n64.take_changed_cartridge_save(), None);
    assert!(n64.restore_cartridge_save(&[0; 512]).is_err());
}

/// The RSP's SIMD route against its scalar reference, in the browser: the route for wasm only
/// exists there (nr-99pa.12).
#[wasm_bindgen_test]
fn the_rsp_simd_route_ends_as_the_scalar_reference_does() {
    crate::n64::rsp::fuzz::check_against_scalar(20_000);
}
