use super::gba_suite_runner::{
    ARMWRESTLER_TEST_PAGE_COUNT, MGBA_SUITE_COUNT, MGBA_SUITE_KEYS, MgbaVideoResult, Suite,
    VIDEO_TEST_NAMES, VideoTestResult, boot_mgba_suite, run_armwrestler,
    run_mgba_bios_math_diagnostics, run_mgba_dma_diagnostics, run_mgba_io_read_diagnostics,
    run_mgba_io_read_diagnostics_after_bios_intro, run_mgba_memory_diagnostics,
    run_mgba_memory_diagnostics_with_bios_path, run_mgba_misc_edge_diagnostics,
    run_mgba_sio_read_diagnostics, run_mgba_sio_timing_diagnostics, run_mgba_suite,
    run_mgba_timer_irq_diagnostics, run_mgba_timers_diagnostics, run_mgba_timing_diagnostics,
    run_mgba_video_tests, run_suite,
};
use crate::gba::bios::EMBEDDED_BIOS;
use crate::gba::integration_tests::gba_suite_runner::GBA_CYCLES_PER_FRAME;
use crate::platform::emulator::Emulator;
use std::collections::HashMap;
use std::io::Write;

const APPROVALS_FILE: &str = "src/gba/integration_tests/gba_suite_crc_approvals.txt";
const APPROVALS_RAW: &str = include_str!("gba_suite_crc_approvals.txt");

fn parse_hex_crc(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    let digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))?;
    if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

fn load_approved_crcs() -> HashMap<String, u32> {
    let mut map = HashMap::new();
    for (line_no, raw_line) in APPROVALS_RAW.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let (suite, crc_text) = line.split_once('=').unwrap_or_else(|| {
            panic!(
                "invalid entry in {APPROVALS_FILE}:{}: expected <suite>=0x<CRC32>",
                line_no + 1
            )
        });
        let suite = suite.trim();
        let crc_text = crc_text.trim();
        let crc = parse_hex_crc(crc_text).unwrap_or_else(|| {
            panic!(
                "invalid CRC in {APPROVALS_FILE}:{}: expected 8 hex digits with 0x prefix, got '{}': {}",
                line_no + 1,
                crc_text,
                raw_line
            )
        });

        let previous = map.insert(suite.to_string(), crc);
        assert!(
            previous.is_none(),
            "duplicate suite entry '{}' in {}:{}",
            suite,
            APPROVALS_FILE,
            line_no + 1
        );
    }
    map
}

fn approved_crc_for_suite(suite: Suite) -> u32 {
    approved_crc_for_suite_key(suite.label())
}

fn approved_crc_for_suite_key(key: &str) -> u32 {
    let approvals = load_approved_crcs();
    *approvals.get(key).unwrap_or_else(|| {
        panic!(
            "missing approved CRC for suite '{}' in {}. Generate captures with NESER_CAPTURE_SCREEN=1 and add {}=0x........ after visual approval.",
            key, APPROVALS_FILE, key
        )
    })
}

fn assert_suite_passes_with_crc(suite: Suite) {
    let suite_label = suite.label();
    let expected_crc32 = approved_crc_for_suite(suite);
    let result = run_suite(suite);
    let ewram_info = result
        .ewram_dump
        .as_deref()
        .map(|d| format!("\n{d}"))
        .unwrap_or_default();
    assert!(
        result.passed,
        "{suite_label} suite failed: index={} reg={} pc=0x{:08X} cpsr=0x{:08X} thumb={} opcode=0x{:08X} fb_crc=0x{:08X} cycles={} exit={:?}{ewram_info}",
        result.failing_index,
        result.reg_name.unwrap_or("n/a"),
        result.pc,
        result.cpsr,
        result.thumb,
        result.opcode_at_pc,
        result.framebuffer_crc32,
        result.cycles,
        result.exit_reason
    );
    assert_eq!(
        result.framebuffer_crc32, expected_crc32,
        "{suite_label} suite framebuffer CRC mismatch: expected=0x{expected_crc32:08X} actual=0x{:08X}{ewram_info}",
        result.framebuffer_crc32
    );
}

#[test]
fn gba_suite_arm_rom_passes() {
    assert_suite_passes_with_crc(Suite::Arm);
}

#[test]
fn gba_suite_thumb_rom_passes() {
    assert_suite_passes_with_crc(Suite::Thumb);
}

#[test]
fn gba_suite_nes_rom_passes() {
    assert_suite_passes_with_crc(Suite::Nes);
}

#[test]
fn gba_suite_memory_rom_passes() {
    assert_suite_passes_with_crc(Suite::Memory);
}

#[test]
fn gba_suite_save_none_rom_passes() {
    assert_suite_passes_with_crc(Suite::SaveNone);
}

#[test]
fn gba_suite_save_sram_rom_passes() {
    assert_suite_passes_with_crc(Suite::SaveSram);
}

#[test]
fn gba_suite_save_flash64_rom_passes() {
    assert_suite_passes_with_crc(Suite::SaveFlash64);
}

#[test]
fn gba_suite_save_flash128_rom_passes() {
    assert_suite_passes_with_crc(Suite::SaveFlash128);
}

#[test]
fn gba_suite_ppu_hello_rom_passes() {
    assert_suite_passes_with_crc(Suite::PpuHello);
}

#[test]
fn gba_suite_ppu_shades_rom_passes() {
    assert_suite_passes_with_crc(Suite::PpuShades);
}

#[test]
fn gba_suite_ppu_stripes_rom_passes() {
    assert_suite_passes_with_crc(Suite::PpuStripes);
}

#[test]
fn gba_fuzzarm_data_processing_passes() {
    assert_suite_passes_with_crc(Suite::FuzzArmDataProcessing);
}

#[test]
fn gba_fuzzarm_any_passes() {
    assert_suite_passes_with_crc(Suite::FuzzArmAny);
}

#[test]
fn gba_fuzzthumb_data_processing_passes() {
    assert_suite_passes_with_crc(Suite::FuzzThumbDataProcessing);
}

#[test]
fn gba_fuzzthumb_any_passes() {
    assert_suite_passes_with_crc(Suite::FuzzThumbAny);
}

#[test]
fn gba_fuzzarm_mixed_passes() {
    assert_suite_passes_with_crc(Suite::FuzzArmMixed);
}

#[test]
fn gba_suite_armwrestler_passes() {
    let approvals = load_approved_crcs();
    let result = run_armwrestler();
    assert_eq!(
        result.page_crcs.len(),
        ARMWRESTLER_TEST_PAGE_COUNT,
        "expected {} test page CRCs but got {}",
        ARMWRESTLER_TEST_PAGE_COUNT,
        result.page_crcs.len()
    );
    for (i, &crc) in result.page_crcs.iter().enumerate() {
        let key = format!("armwrestler_page{i}");
        let expected = approvals.get(&key).unwrap_or_else(|| {
            panic!(
                "missing approved CRC for '{}' in {}. Run with NESER_CAPTURE_SCREEN=1 and add {}=0x{:08X}",
                key, APPROVALS_FILE, key, crc
            )
        });
        assert_eq!(
            crc, *expected,
            "armwrestler page {i} CRC mismatch: expected=0x{expected:08X} actual=0x{crc:08X}"
        );
    }
}

#[test]
fn gba_mgba_suite_passes() {
    let approvals = load_approved_crcs();
    let result = run_mgba_suite();
    assert_eq!(
        result.suite_crcs.len(),
        MGBA_SUITE_COUNT,
        "expected {} sub-suite CRCs but got {}",
        MGBA_SUITE_COUNT,
        result.suite_crcs.len()
    );
    let mut mismatches = Vec::new();
    for (i, &crc) in result.suite_crcs.iter().enumerate() {
        let key = MGBA_SUITE_KEYS[i];
        match approvals.get(key) {
            Some(&expected) if crc == expected => {}
            Some(&expected) => mismatches.push(format!(
                "{key}: expected=0x{expected:08X} actual=0x{crc:08X}"
            )),
            None => mismatches.push(format!("{key}: missing approval actual=0x{crc:08X}")),
        }
    }
    assert!(
        mismatches.is_empty(),
        "mGBA suite approval mismatches:\n{}",
        mismatches.join("\n")
    );
}

#[test]
fn gba_mgba_memory_diagnostics_reports_mgba_log() {
    let result = run_mgba_memory_diagnostics();

    assert_eq!(
        result.total_count,
        Some(1552),
        "raw mGBA Memory log: {:?}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA Memory diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA Memory diagnostics should pass every test with the embedded BIOS.\nraw log:\n{}",
        result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA Memory diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
    assert!(
        result.raw_log.contains("Memory"),
        "mGBA Memory diagnostics should include the mGBA log, got: {:?}",
        result.raw_log
    );
    assert_eq!(
        result.framebuffer_crc32,
        approved_crc_for_suite_key("mgba_memory")
    );
}

#[test]
fn gba_mgba_io_read_diagnostics_passes_every_register_read() {
    let result = run_mgba_io_read_diagnostics();

    assert_eq!(
        result.total_count,
        Some(130),
        "raw mGBA I/O read log: {:?}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA I/O read diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA I/O read diagnostics should pass every register read with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA I/O read diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_io_read_diagnostics_passes_after_bios_intro() {
    let result = run_mgba_io_read_diagnostics_after_bios_intro();

    assert_eq!(
        result.total_count,
        Some(130),
        "raw mGBA I/O read log after BIOS intro: {:?}",
        result.raw_log
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA I/O read diagnostics should pass after the normal BIOS intro.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA I/O read diagnostics reported failures after the normal BIOS intro: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_timing_diagnostics_passes_every_timing_case() {
    let result = run_mgba_timing_diagnostics();

    assert_eq!(
        result.total_count,
        Some(2020),
        "raw mGBA Timing log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA Timing diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA Timing diagnostics should pass every timing case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA Timing diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_timers_diagnostics_passes_every_count_up_case() {
    let result = run_mgba_timers_diagnostics();

    assert_eq!(
        result.total_count,
        Some(936),
        "raw mGBA Timers log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA Timers diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA Timer count-up diagnostics should pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA Timer count-up diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_timer_irq_diagnostics_passes_every_irq_case() {
    let result = run_mgba_timer_irq_diagnostics();

    assert_eq!(
        result.total_count,
        Some(90),
        "raw mGBA Timer IRQ log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA Timer IRQ diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA Timer IRQ diagnostics should pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA Timer IRQ diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_dma_diagnostics_passes_every_case() {
    let result = run_mgba_dma_diagnostics();

    assert_eq!(
        result.total_count,
        Some(1256),
        "raw mGBA DMA log:\n{}",
        result.raw_log
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA DMA diagnostics should pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA DMA diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_sio_timing_diagnostics_passes_every_counted_case() {
    let result = run_mgba_sio_timing_diagnostics();

    assert_eq!(
        result.total_count,
        Some(4),
        "raw mGBA SIO timing log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA SIO timing diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA SIO timing diagnostics should pass every counted case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA SIO timing diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_sio_read_diagnostics_still_passes_every_case() {
    let result = run_mgba_sio_read_diagnostics();

    assert_eq!(
        result.total_count,
        Some(90),
        "raw mGBA SIO read log:\n{}",
        result.raw_log
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA SIO read diagnostics should still pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA SIO read diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_misc_edge_diagnostics_passes_every_case() {
    let result = run_mgba_misc_edge_diagnostics();

    assert_eq!(
        result.total_count,
        Some(12),
        "raw mGBA Misc edge log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA Misc edge diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA Misc edge diagnostics should pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA Misc edge diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_bios_math_diagnostics_passes_every_case() {
    let result = run_mgba_bios_math_diagnostics();

    assert_eq!(
        result.total_count,
        Some(615),
        "raw mGBA BIOS math log:\n{}",
        result.raw_log
    );
    assert!(
        result.passed_count.is_some(),
        "mGBA BIOS math diagnostics should include a parsed pass count"
    );
    assert_eq!(
        result.passed_count, result.total_count,
        "mGBA BIOS math diagnostics should pass every case with the embedded BIOS.\nfailures: {:?}\nraw log:\n{}",
        result.failures, result.raw_log
    );
    assert!(
        result.failures.is_empty(),
        "mGBA BIOS math diagnostics reported failures with the embedded BIOS: {:?}\nraw log:\n{}",
        result.failures,
        result.raw_log
    );
}

#[test]
fn gba_mgba_memory_proprietary_diagnostics_skip_without_bios_path() {
    let result = run_mgba_memory_diagnostics_with_bios_path(None).unwrap();

    assert!(result.is_none());
}

#[test]
fn gba_mgba_memory_proprietary_diagnostics_run_with_bios_path() {
    let mut bios_file = tempfile::NamedTempFile::new().unwrap();
    bios_file.write_all(EMBEDDED_BIOS).unwrap();

    let result = run_mgba_memory_diagnostics_with_bios_path(Some(bios_file.path())).unwrap();
    let result = result.expect("configured BIOS path should run diagnostics");

    assert_eq!(
        result.framebuffer_crc32,
        approved_crc_for_suite_key("mgba_memory")
    );
    assert_eq!(
        result.total_count,
        Some(1552),
        "raw mGBA Memory log: {:?}",
        result.raw_log
    );
}

#[test]
fn approvals_manifest_parses() {
    let approvals = load_approved_crcs();
    assert_eq!(approvals.get("arm"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("thumb"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("nes"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("memory"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("save_none"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("save_sram"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("save_flash64"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("save_flash128"), Some(&0x12FD_AE0B));
    assert_eq!(approvals.get("ppu_hello"), Some(&0x52F9_B8A4));
    assert_eq!(approvals.get("ppu_shades"), Some(&0x57EB_C4ED));
    assert_eq!(approvals.get("ppu_stripes"), Some(&0xFBAB_D04A));
    assert_eq!(approvals.get("fuzzarm_data_processing"), Some(&0x9A78_A7EB));
    assert_eq!(approvals.get("fuzzarm_any"), Some(&0x9A78_A7EB));
    assert_eq!(
        approvals.get("fuzzthumb_data_processing"),
        Some(&0x9A78_A7EB)
    );
    assert_eq!(approvals.get("fuzzthumb_any"), Some(&0x9A78_A7EB));
    assert_eq!(approvals.get("fuzzarm_mixed"), Some(&0x9A78_A7EB));
    assert_eq!(approvals.get("armwrestler_page0"), Some(&0xAA08_1A57));
    assert_eq!(approvals.get("armwrestler_page1"), Some(&0x7725_D68D));
    assert_eq!(approvals.get("armwrestler_page2"), Some(&0xF9C3_8336));
    assert_eq!(approvals.get("armwrestler_page3"), Some(&0x76CE_D72B));
    assert_eq!(approvals.get("armwrestler_page4"), Some(&0x6795_E0F8));
    assert_eq!(approvals.get("armwrestler_page5"), Some(&0xE215_C2B0));
    assert_eq!(approvals.get("armwrestler_page6"), Some(&0xA522_34A7));
    assert_eq!(approvals.get("armwrestler_page7"), Some(&0x562A_5C65));

    // mgba-emu/suite keys
    assert_eq!(approvals.get("mgba_memory"), Some(&0x61F6_5500));
    assert_eq!(approvals.get("mgba_io_read"), Some(&0x7D32_0909));
    assert_eq!(approvals.get("mgba_timing"), Some(&0xEABA_32BC));
    assert_eq!(approvals.get("mgba_timers"), Some(&0xBAEF_CA7B));
    assert_eq!(approvals.get("mgba_timer_irq"), Some(&0xE779_6772));
    assert_eq!(approvals.get("mgba_shifter"), Some(&0x8B4A_12AA));
    assert_eq!(approvals.get("mgba_carry"), Some(&0xFD9E_45E6));
    assert_eq!(approvals.get("mgba_multiply_long"), Some(&0x6996_55AB));
    assert_eq!(approvals.get("mgba_bios_math"), Some(&0x3C1B_28DE));
    assert_eq!(approvals.get("mgba_dma"), Some(&0x06A6_24A4));
    assert_eq!(approvals.get("mgba_sio_read"), Some(&0xF5D9_8687));
    assert_eq!(approvals.get("mgba_sio_timing"), Some(&0x81BB_7F79));
    assert_eq!(approvals.get("mgba_misc_edge"), Some(&0x9D9A_0C18));
    assert_eq!(approvals.get("mgba_video"), Some(&0xAB7E_C249));
}

/// Verify that the mgba-emu test suite ROM boots to its main menu and
/// responds to button input (DOWN moves the menu cursor).
///
/// The ROM's main loop relies on VBlankIntrWait (SWI 0x05) and the BIOS IRQ
/// dispatcher to pace itself and process input each frame. Without a working
/// enhanced BIOS, the CPU will either:
/// - Get trapped at the IRQ vector (0x18) when the first VBlank fires, or
/// - Race through the loop without proper frame-sync, ignoring input.
///
/// This test boots the ROM, waits for the menu, presses DOWN, and asserts
/// the screen changes (proving the ROM processed the input).
#[test]
fn mgba_suite_boots_to_menu() {
    let (mut gba, _rom) = boot_mgba_suite();

    let max_frames = 60;
    let mut cycles: u64 = 0;

    // Run 10 frames to let the menu render and stabilise.
    for _ in 0..10 {
        advance_one_frame(&mut gba, &mut cycles);
    }
    let menu_crc = gba.screen_crc32();

    // Press DOWN and hold for multiple frames.
    gba.set_joypad_button_states(1, 0x20); // DOWN = bit 5

    // Run frames with DOWN held until the screen changes.
    let mut crc_changed = false;
    for _ in 0..max_frames {
        advance_one_frame(&mut gba, &mut cycles);
        if gba.screen_crc32() != menu_crc {
            crc_changed = true;
            break;
        }
    }
    gba.set_joypad_button_states(1, 0x00);

    assert!(
        crc_changed,
        "mgba suite menu did not respond to DOWN button after {max_frames} frames ({cycles} cycles). \
         The BIOS IRQ dispatch or VBlankIntrWait may not be working correctly, \
         so the ROM cannot process input. CPU PC=0x{:08X}",
        gba.cpu_pc()
    );
}

fn advance_one_frame(gba: &mut crate::gba::Gba, cycles: &mut u64) {
    let budget = GBA_CYCLES_PER_FRAME * 2;
    let mut spent: u64 = 0;
    while spent < budget {
        let tick = gba.run_tick_for_tests() as u64;
        assert!(tick > 0, "CPU halted at PC=0x{:08X}", gba.cpu_pc());
        *cycles += tick;
        spent += tick;
        if gba.is_ready_to_render() {
            gba.clear_ready_to_render();
            return;
        }
    }
    panic!("no frame produced within cycle budget");
}

/// One line per mGBA video sub-test whose actual rendering differs from the
/// expected one, named so a failure reports every mismatch at once.
fn mgba_video_mismatches(result: &MgbaVideoResult) -> Vec<String> {
    if result.tests.len() != VIDEO_TEST_NAMES.len() {
        return vec![format!(
            "expected {} video test results, got {}",
            VIDEO_TEST_NAMES.len(),
            result.tests.len()
        )];
    }
    result
        .tests
        .iter()
        .zip(VIDEO_TEST_NAMES)
        .enumerate()
        .filter(|(_, (test, _))| !test.matches)
        .map(|(idx, (test, name))| {
            format!(
                "'{name}' (test {}): actual=0x{:08X} expected=0x{:08X}",
                idx + 1,
                test.actual_crc,
                test.expected_crc
            )
        })
        .collect()
}

/// Runs the seven-test video sub-suite once and asserts every result by name.
/// One test rather than seven: nextest gives each test its own process, so a
/// shared cache never helped and every per-index test re-ran the whole suite.
#[test]
fn gba_mgba_video_every_test_matches_expected() {
    // The runner writes both actual and expected PNGs when NESER_CAPTURE_SCREEN=1.
    let result = run_mgba_video_tests();
    let mismatches = mgba_video_mismatches(&result);
    assert!(
        mismatches.is_empty(),
        "mGBA video tests should match expected output; matching={}/{}; cycles={}\n{}",
        result.tests.iter().filter(|test| test.matches).count(),
        VIDEO_TEST_NAMES.len(),
        result.cycles,
        mismatches.join("\n"),
    );
}

fn matching_video_result(count: usize) -> MgbaVideoResult {
    MgbaVideoResult {
        tests: (0..count)
            .map(|i| VideoTestResult {
                actual_crc: 0x1000 + i as u32,
                expected_crc: 0x1000 + i as u32,
                matches: true,
            })
            .collect(),
        cycles: 0,
    }
}

#[test]
fn mgba_video_mismatches_is_empty_when_all_seven_match() {
    assert!(mgba_video_mismatches(&matching_video_result(7)).is_empty());
}

#[test]
fn mgba_video_mismatches_names_every_mismatching_test() {
    let mut result = matching_video_result(7);
    for idx in [2, 6] {
        result.tests[idx] = VideoTestResult {
            actual_crc: 0xDEAD_0000 + idx as u32,
            expected_crc: 0xBEEF_0000 + idx as u32,
            matches: false,
        };
    }
    let mismatches = mgba_video_mismatches(&result);
    assert_eq!(mismatches.len(), 2, "{mismatches:?}");
    assert!(mismatches[0].contains("Degenerate OBJ transforms"));
    assert!(mismatches[0].contains("0xDEAD0002") && mismatches[0].contains("0xBEEF0002"));
    assert!(mismatches[1].contains("Window offscreen reset"));
    assert!(mismatches[1].contains("0xDEAD0006") && mismatches[1].contains("0xBEEF0006"));
}

#[test]
fn mgba_video_mismatches_reports_a_wrong_result_count() {
    let mismatches = mgba_video_mismatches(&matching_video_result(6));
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
    assert!(mismatches[0].contains("expected 7 video test results, got 6"));
}
