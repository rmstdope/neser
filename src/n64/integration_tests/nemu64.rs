//! nemu64-test (thelemmy/nemu64-test, MIT) for the VR4300's CP0, run headless (nr-qwhh.3).
//!
//! The ROM checks itself and prints `Running <test>...` before each test and `Test '<test>'
//! failed: ...` for each failure, through ISViewer (0x13FF0020), and ends with `Finished in ...
//! Base: Failed N of M tests`. Without the RSP and RDP most of its 4637 tests cannot pass yet, so this
//! asserts only the groups CP0 and CP1 own (`cp0_tests.txt`) and the memory map's: cartridge, PI, MI
//! repeat, RDRAM registers, SP memory accesses, startup (`memory_map_tests.txt`), the RSP's: its scalar
//! and vector unit, its registers, semaphore and DMA (`rsp_tests.txt`, nr-qwhh.6), and the RDP's
//! interface and status tests (`rdp_tests.txt`, nr-qwhh.7): each must run, and must pass unless
//! `known_failures.txt` names it and the bead that owns the fix. A known failure that starts
//! passing fails the test too, so the list can only shrink.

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

/// The test named by a failure line, `Test 'X' failed: ...` or `Test 'X' with 'args' failed: ...`.
fn failed_test(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("Test '")?;
    let end = rest.find("' with '").or_else(|| rest.find("' failed"))?;
    Some(&rest[..end])
}

#[test]
fn failure_lines_name_the_test_with_or_without_arguments() {
    assert_eq!(failed_test("Test 'MULT' failed: a == b"), Some("MULT"));
    assert_eq!(
        failed_test("Test 'MULT' with '(ff, 12)' failed: a == b"),
        Some("MULT")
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

#[test]
fn cp0_tests_pass_except_the_known_failures() {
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
    let known: Vec<(String, String)> = lines("known_failures.txt")
        .iter()
        .map(|l| {
            let (bead, name) = l.split_once('\t').expect("<bead><TAB><test>");
            (bead.to_owned(), name.to_owned())
        })
        .collect();
    let known_names: BTreeSet<&str> = known.iter().map(|(_, n)| n.as_str()).collect();
    let mut problems = Vec::new();
    for name in lines("cp0_tests.txt")
        .into_iter()
        .chain(lines("memory_map_tests.txt"))
        .chain(lines("rsp_tests.txt"))
        .chain(lines("rdp_tests.txt"))
    {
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
