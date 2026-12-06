//! Krom's CPUTest ROMs for CP0 and the exceptions (nr-qwhh.3), run headless.
//!
//! The ROMs (`roms/n64/automated_tests/krom_cputest_cp0`, Unlicense, from
//! <https://github.com/PeterLemon/N64> `CPUTest/CP0` and `CPUTest/Exceptions`) show each result as
//! the word PASS in a green font or FAIL in a red one in the right-hand column of a 32-bit frame
//! buffer; the video interface registers they write say where it is. There is no video interface
//! yet, so the test reads the pixels straight out of RDRAM once the ROM sits in its idle loop
//! (`j Loop; nop`), and counts the PASS and FAIL rows. The pass counts are those of the reference
//! screenshots Krom took on a console.

use crate::n64::test_system::boot_hle;
use std::path::PathBuf;

const GREEN: u32 = 0x0080_00FF;
const RED: u32 = 0xFF00_00FF;
const HEIGHT: usize = 240;
/// CompareDisabled waits for four timer interrupts of 2^24 counts, 2^25 cycles, each.
const INSTRUCTION_BUDGET: u64 = 400_000_000;
/// Steps spent bouncing between the same two instructions before the ROM counts as idle.
const IDLE_STEPS: u32 = 1000;

/// COP0Register redraws its table forever instead of idling; it is read after this many steps,
/// several full passes.
const REDRAW_STEPS: u64 = 20_000_000;

fn run(name: &str, expected_pass: usize) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/krom_cputest_cp0")
        .join(name);
    let rom = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (mut cpu, mut bus) = boot_hle(&rom);
    let redraws = name.starts_with("COP0Register");
    let budget = if redraws {
        REDRAW_STEPS
    } else {
        INSTRUCTION_BUDGET
    };
    let (mut prev, mut prev2, mut same) = (0, 0, 0);
    for _ in 0..budget {
        cpu.step(&mut bus);
        let pc = cpu.pc();
        same = if pc == prev2 { same + 1 } else { 0 };
        if same >= IDLE_STEPS {
            break;
        }
        prev2 = prev;
        prev = pc;
    }
    assert!(
        redraws || same >= IDLE_STEPS,
        "{name} never reached its idle loop"
    );
    let (origin, width) = bus.frame_buffer();
    let (mut pass, mut fail) = (0, 0);
    let (mut in_pass, mut in_fail) = (false, false);
    for y in 0..HEIGHT {
        let (mut green, mut red) = (0, 0);
        for x in width * 4 / 5..width {
            let a = origin + (y * width + x) * 4;
            match u32::from_be_bytes(bus.rdram[a..a + 4].try_into().unwrap()) {
                GREEN => green += 1,
                RED => red += 1,
                _ => {}
            }
        }
        if green > 8 && !in_pass {
            pass += 1;
        }
        if red > 8 && !in_fail {
            fail += 1;
        }
        (in_pass, in_fail) = (green > 8, red > 8);
    }
    assert_eq!(fail, 0, "{name}: {fail} FAIL rows");
    assert_eq!(pass, expected_pass, "{name}: PASS rows");
}

macro_rules! krom {
    ($($test:ident: $rom:literal, $pass:literal;)*) => {
        $(#[test] fn $test() { run($rom, $pass); })*
    };
}

krom! {
    cp0_cause: "COP0Cause.N64", 5;
    cp0_register: "COP0Register.N64", 2;
    compare_disabled: "ExceptionCompareDisabled.n64", 5;
    compare_registers: "ExceptionCompareRegisters.n64", 5;
    syscall: "ExceptionSyscall.n64", 5;
    syscall_delay: "ExceptionSyscallDelay.n64", 5;
    syscall_delay2: "ExceptionSyscallDelay2.n64", 5;
    syscall_while_in_exception: "ExceptionSyscallWhileInException.n64", 5;
    trap_teq: "ExceptionTEQ.n64", 7;
    trap_teq_delay: "ExceptionTEQDelay.n64", 7;
    tlb_read_miss: "ExceptionTLBReadMiss.n64", 7;
    tlb_read_miss_delay: "ExceptionTLBReadMissDelay.n64", 7;
    tlb_read_miss_nested: "ExceptionTLBReadMissNested.n64", 7;
    tlb_read_miss_nested_delay: "ExceptionTLBReadMissNestedDelay.n64", 7;
    tlb_write_miss: "ExceptionTLBWriteMiss.n64", 7;
    tlb_write_miss_delay: "ExceptionTLBWriteMissDelay.n64", 7;
    unaligned: "ExceptionUnaligned.n64", 6;
    unaligned_delay: "ExceptionUnalignedDelay.n64", 6;
}
