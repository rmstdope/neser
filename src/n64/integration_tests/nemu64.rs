//! nemu64-test (thelemmy/nemu64-test, MIT) for the VR4300's CP0, run headless (nr-qwhh.3).
//!
//! The ROM checks itself and prints each failure and a closing `Done! Tests: N. Failed: M` through
//! ISViewer (0x13FF0020). Without the RSP, RDP, MI and PI there is no point in reading that final
//! count: the test selects the failure lines of the groups CP0 owns.

use crate::n64::test_system::boot_libdragon;
use std::path::PathBuf;

fn rom_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/nemu64_test/n64-systemtest.z64")
}

/// `loaded_rom_end` of the vendored ROM's ELF: where its .bss starts.
const LOADED_IMAGE_END: usize = 0x2143C0;
const INSTRUCTION_BUDGET: u64 = 400_000_000;

fn run() -> String {
    run_with(INSTRUCTION_BUDGET)
}

fn run_with(budget: u64) -> String {
    let rom = std::fs::read(rom_path()).expect("nemu64-test ROM");
    let (mut cpu, mut bus) = boot_libdragon(&rom, LOADED_IMAGE_END);
    for n in 0..budget {
        let before = cpu.cp0().cause();
        cpu.step(&mut bus);
        if std::env::var("NEMU64_TRACE_RI").is_ok()
            && cpu.cp0().cause() != before
            && (cpu.cp0().cause() >> 2) & 31 == 10
        {
            use crate::n64::bus::Bus;
            let epc = cpu.cp0().epc();
            let w = bus.read32(epc as u32 & 0x1FFF_FFFF);
            eprintln!("RI at {epc:#x} word {w:08x} n={n}");
        }
        if n % 4096 == 0 && bus.isviewer_output.contains("Done! Tests:") {
            break;
        }
    }
    eprintln!(
        "pc {:#x} status {:#x} cause {:#x} epc {:#x} bad {:#x} cycles {}",
        cpu.pc(),
        cpu.cp0().status(),
        cpu.cp0().cause(),
        cpu.cp0().epc(),
        cpu.cp0().bad_vaddr(),
        cpu.cycles()
    );
    bus.isviewer_output
}

#[test]
#[ignore]
fn dump() {
    let out = run();
    if let Ok(path) = std::env::var("NEMU64_DUMP") {
        std::fs::write(path, &out).unwrap();
    }
}
