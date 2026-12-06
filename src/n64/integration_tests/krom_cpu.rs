//! Krom's CPUTest ROMs for the VR4300's integer core, run headless (nr-qwhh.2).
//!
//! The ROMs (`roms/n64/automated_tests/krom_cputest`, Unlicense, from
//! <https://github.com/PeterLemon/N64> `CPUTest/CPU`) do their own checking: each result row ends
//! in the word PASS drawn in a green font or FAIL drawn in a red one, at x = 528 (560 in LL_LLD_SC_SCD) of a 640x480 RGBA32
//! frame buffer at RDRAM 0x100000. The test reads the pixels
//! straight out of RDRAM once the ROM reaches its idle loop.

use std::path::PathBuf;

const FRAMEBUFFER: usize = 0x10_0000;
const WIDTH: usize = 640;
const HEIGHT: usize = 480;
const GREEN: u32 = 0x0080_00FF;
const RED: u32 = 0xFF00_00FF;
const RESULT_X: usize = 528;
const INSTRUCTION_BUDGET: u64 = 40_000_000;
const IDLE_STEPS: u32 = 1000;

/// (ROM name, number of result rows the ROM draws, counted from its source).
const ROMS: &[(&str, usize)] = &[
    ("CPUADD", 14),
    ("CPUADDU", 14),
    ("CPUAND", 14),
    ("CPUDADD", 14),
    ("CPUDADDU", 14),
    ("CPUDDIV", 20),
    ("CPUDDIVU", 18),
    ("CPUDIV", 20),
    ("CPUDIVU", 18),
    ("CPUDMULT", 14),
    ("CPUDMULTU", 18),
    ("CPUDSUB", 7),
    ("CPUDSUBU", 7),
    ("CPULB", 14),
    ("CPULD", 39),
    ("CPULH", 14),
    ("CPULW", 30),
    ("LL_LLD_SC_SCD", 9),
    ("CPUSB", 11),
    ("CPUSD", 39),
    ("CPUSH", 9),
    ("CPUSW", 23),
    ("CPUMULT", 14),
    ("CPUMULTU", 14),
    ("CPUNOR", 7),
    ("CPUOR", 14),
    ("CPUDSLL", 32),
    ("CPUDSLL32", 32),
    ("CPUDSLLV", 32),
    ("CPUDSRA", 32),
    ("CPUDSRA32", 32),
    ("CPUDSRAV", 32),
    ("CPUDSRL", 32),
    ("CPUDSRL32", 32),
    ("CPUDSRLV", 32),
    ("CPUSLL", 32),
    ("CPUSLLV", 32),
    ("CPUSRA", 32),
    ("CPUSRAV", 32),
    ("CPUSRL", 32),
    ("CPUSRLV", 32),
    ("CPUSUB", 7),
    ("CPUSUBU", 7),
    ("CPUXOR", 14),
];

fn rom_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/krom_cputest")
        .join(format!("{name}.N64"))
}

/// Runs the ROM until it has drawn its results and reached its idle loop, then returns (passes, fails): the result rows
/// whose text is green or red.
fn run(name: &str) -> (usize, usize) {
    run_path(&rom_path(name))
}

/// [`run`] for any ROM that draws its results the way Krom's CPUTest ROMs do.
pub(super) fn run_path(path: &std::path::Path) -> (usize, usize) {
    let rom = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut n64 = crate::n64::test_system::boot_rom(&rom);
    // The ROM ends in a two-instruction loop once it has drawn its results.
    let (mut prev, mut prev2, mut same) = (0, 0, 0);
    for _ in 0..INSTRUCTION_BUDGET {
        n64.step();
        let pc = n64.cpu.pc();
        same = if pc == prev2 { same + 1 } else { 0 };
        if same >= IDLE_STEPS {
            break;
        }
        prev2 = prev;
        prev = pc;
    }
    let (mut passes, mut fails) = (0, 0);
    // The first three rows are the column headings (in red); results start at y = 24.
    for row in 3..HEIGHT / 8 {
        let (mut green, mut red) = (false, false);
        for y in row * 8..row * 8 + 8 {
            for x in RESULT_X..RESULT_X + 64 {
                let a = FRAMEBUFFER + (y * WIDTH + x) * 4;
                match u32::from_be_bytes(n64.bus.rdram[a..a + 4].try_into().unwrap()) {
                    GREEN => green = true,
                    RED => red = true,
                    _ => {}
                }
            }
        }
        passes += green as usize;
        fails += red as usize;
    }
    (passes, fails)
}

#[test]
fn krom_cputest_integer_roms_pass() {
    let mut problems = Vec::new();
    for &(name, expected) in ROMS {
        let (passes, fails) = run(name);
        if fails != 0 || passes != expected {
            problems.push(format!(
                "{name}: {passes} PASS, {fails} FAIL, expected {expected} PASS"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
