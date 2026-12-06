//! Krom's CPUTest ROMs for CP1, the FPU (nr-qwhh.4), run headless.
//!
//! The ROMs (`roms/n64/automated_tests/krom_cputest_cp1`, Unlicense, from
//! <https://github.com/PeterLemon/N64> `CPUTest/CP1`) draw one result row per check the way the
//! integer ROMs do, so they run through the same reader (`krom_cpu::run_path`). Each ROM exercises
//! the operation on single and double operands, in the register mode and rounding mode the boot
//! leaves, and the expected PASS counts are the number of PASS prints in each source.

use super::krom_cpu::run_path;
use std::path::PathBuf;

/// (ROM name, result rows).
const ROMS: &[(&str, usize)] = &[
    ("CP1ABS", 14),
    ("CP1ADD", 14),
    ("CP1CEIL", 28),
    ("CP1CEQ", 18),
    ("CP1CF", 18),
    ("CP1CLE", 18),
    ("CP1CLT", 18),
    ("CP1CNGE", 18),
    ("CP1CNGL", 18),
    ("CP1CNGLE", 18),
    ("CP1CNGT", 18),
    ("CP1COLE", 18),
    ("CP1COLT", 18),
    ("CP1CSEQ", 18),
    ("CP1CSF", 18),
    ("CP1CUEQ", 18),
    ("CP1CULE", 18),
    ("CP1CULT", 18),
    ("CP1CUN", 18),
    ("CP1CVT", 30),
    ("CP1DIV", 14),
    ("CP1FLOOR", 28),
    ("CP1MUL", 14),
    ("CP1NEG", 14),
    ("CP1ROUND", 28),
    ("CP1SQRT", 8),
    ("CP1SUB", 14),
    ("CP1TRUNC", 28),
];

#[test]
fn krom_cputest_cp1_roms_pass() {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests/krom_cputest_cp1");
    let mut problems = Vec::new();
    for &(name, expected) in ROMS {
        let (passes, fails) = run_path(&dir.join(format!("{name}.N64")));
        if fails != 0 || passes != expected {
            problems.push(format!(
                "{name}: {passes} PASS, {fails} FAIL, expected {expected} PASS"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// FNV-1a over the frame buffer.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// COP1FullMode prints no PASS or FAIL: it writes 4 singles and 4 doubles into FPU registers in
/// full register mode and half register mode, and prints what each register holds read back in
/// both modes. Its frame buffer was compared by eye against the console screenshot beside its
/// source (every one of the 16 cells reads the same, only the interlaced line spacing differs);
/// the hash pins that picture.
#[test]
fn krom_cop1_full_mode_matches_the_console_screenshot() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/krom_cputest_cp1/COP1FullMode.N64");
    let rom = std::fs::read(path).unwrap();
    let (mut cpu, mut bus) = crate::n64::test_system::boot_hle(&rom);
    for _ in 0..30_000_000 {
        cpu.step(&mut bus);
    }
    let (origin, width) = bus.frame_buffer();
    let frame = &bus.rdram[origin..origin + width * 480 * 4];
    assert_eq!(
        fnv(frame),
        FULL_MODE_FRAME_HASH,
        "COP1FullMode drew a different picture"
    );
}

const FULL_MODE_FRAME_HASH: u64 = 6825804950983891365;
