//! nemu64-test (thelemmy/nemu64-test, MIT) for the VR4300's CP0, run headless (nr-qwhh.3).
//!
//! The ROM checks itself and prints `Running <test>...` before each test and `Test '<test>'
//! failed: ...` for each failure, through ISViewer (0x13FF0020), and ends with `Finished in ...
//! Base: Failed N of M tests`. Without the RSP and RDP most of its 4637 tests cannot pass yet, so this
//! asserts only the groups CP0 and CP1 own (`cp0_tests.txt`) and the memory map's: cartridge, PI, MI
//! repeat, RDRAM registers, SP memory accesses, startup (`memory_map_tests.txt`), the RSP's: its scalar
//! and vector unit, its registers, semaphore and DMA (`rsp_tests.txt`, nr-qwhh.6), and the RDP's
//! interface and status tests (`rdp_tests.txt`, nr-qwhh.7), and the `timing` and `cycle` feature
//! sets the ROM is built with (`timing_tests.txt`, `cycle_tests.txt`, nr-99pa.10.1): each must
//! run, and must pass unless `known_failures.txt` names it and the bead that owns the fix. A known
//! failure that starts passing fails the test too, so the list can only shrink.

use crate::n64::test_system::boot_rom;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn rom_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests/nemu64_test")
}

const INSTRUCTION_BUDGET: u64 = 400_000_000;

fn run() -> String {
    let rom = std::fs::read(rom_dir().join("n64-systemtest.z64")).expect("nemu64-test ROM");
    let mut n64 = boot_rom(&rom);
    for n in 0..INSTRUCTION_BUDGET {
        n64.step();
        if n % 4096 == 0 && n64.bus.isviewer_output().contains("Finished in ") {
            return n64.bus.isviewer_output().to_string();
        }
    }
    panic!(
        "nemu64-test did not finish; it printed:\n{}",
        n64.bus.isviewer_output()
    );
}

/// "X with 'args'" is test X run with another input.
fn base(name: &str) -> &str {
    name.split(" with '").next().unwrap()
}

/// The test named by a failure line, `Test 'X' failed: ...`, `Test 'X' with 'args' failed: ...`
/// or `Test 'X' with unknown arguments failed: ...`.
fn failed_test(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("Test '")?;
    let end = rest.find("' with ").or_else(|| rest.find("' failed"))?;
    Some(&rest[..end])
}

#[test]
fn failure_lines_name_the_test_with_or_without_arguments() {
    assert_eq!(failed_test("Test 'MULT' failed: a == b"), Some("MULT"));
    assert_eq!(
        failed_test("Test 'MULT' with '(ff, 12)' failed: a == b"),
        Some("MULT")
    );
    assert_eq!(
        failed_test("Test 'Timing: X' with unknown arguments failed: a == b"),
        Some("Timing: X")
    );
    assert_eq!(failed_test("Running MULT..."), None);
}

fn lines(file: &str) -> Vec<String> {
    std::fs::read_to_string(rom_dir().join(file))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Every test this asserts, from the lists of the groups that own them.
const ASSERTED: [&str; 6] = [
    "cp0_tests.txt",
    "memory_map_tests.txt",
    "rsp_tests.txt",
    "rdp_tests.txt",
    "timing_tests.txt",
    "cycle_tests.txt",
];

fn asserted() -> Vec<String> {
    ASSERTED.iter().flat_map(|file| lines(file)).collect()
}

/// `(bead, test)` for each test that still fails, with the bead that owns the fix.
fn known_failures() -> Vec<(String, String)> {
    lines("known_failures.txt")
        .iter()
        .map(|l| {
            let (bead, name) = l.split_once('\t').expect("<bead><TAB><test>");
            (bead.to_owned(), name.to_owned())
        })
        .collect()
}

#[test]
fn every_known_failure_is_an_asserted_test() {
    let asserted: BTreeSet<String> = asserted().into_iter().collect();
    let strays: Vec<String> = known_failures()
        .into_iter()
        .filter(|(_, name)| !asserted.contains(name))
        .map(|(bead, name)| format!("{bead}\t{name}"))
        .collect();
    assert!(
        strays.is_empty(),
        "known_failures.txt names tests no list asserts:\n{}",
        strays.join("\n")
    );
}

#[test]
fn asserted_tests_pass_except_the_known_failures() {
    let output = run();
    // NEMU64_DUMP=<file> keeps the ROM's whole output, for finding out why a test fails.
    if let Ok(path) = std::env::var("NEMU64_DUMP") {
        std::fs::write(path, &output).unwrap();
    }
    let ran: BTreeSet<&str> = output
        .lines()
        .filter_map(|l| l.strip_prefix("Running ")?.strip_suffix("..."))
        .map(base)
        .collect();
    let failed: BTreeSet<&str> = output.lines().filter_map(failed_test).map(base).collect();
    let known = known_failures();
    let known_names: BTreeSet<&str> = known.iter().map(|(_, n)| n.as_str()).collect();
    let mut problems = Vec::new();
    for name in asserted() {
        if !ran.contains(name.as_str()) {
            problems.push(format!("did not run: {name}"));
        } else if failed.contains(name.as_str()) && !known_names.contains(name.as_str()) {
            problems.push(format!("FAILED: {name}"));
        } else if !failed.contains(name.as_str()) && known_names.contains(name.as_str()) {
            problems.push(format!(
                "now passes, remove from known_failures.txt: {name}"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
