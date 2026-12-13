//! The CPU's own clock: Count's half cycle, Random's instruction count, and what MTC0, a not-taken
//! likely branch, an MFC0 result, an exception and ERET cost (nr-99pa.10.6). The numbers are the
//! ones nemu64-test measures on a console (`Timing: ...`, `Random (...)`); that test runs the
//! whole of it against the machine, these pin one cost each.

use super::Vr4300;
use super::cp0::*;
use super::decode::Decoded;
use super::tests_cp0::{BASE, ERET, NOP, Ram, mfc0, mtc0, setup};
use crate::n64::bus::Bus;

/// Whether `word` waits for a CP0 move into GPR `r`, which it does for a register it reads.
fn reads_gpr(word: u32, r: usize) -> bool {
    Decoded::new(word).waits_for(r as u8)
}

const fn dmtc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (5 << 21) | (rt << 16) | (rd << 11)
}
const fn dmfc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (1 << 21) | (rt << 16) | (rd << 11)
}
const fn addiu(rt: u32, rs: u32, imm: u32) -> u32 {
    (9 << 26) | (rs << 21) | (rt << 16) | imm
}
const fn addi(rt: u32, rs: u32, imm: u32) -> u32 {
    (8 << 26) | (rs << 21) | (rt << 16) | imm
}
const fn srl(rd: u32, rt: u32, sa: u32) -> u32 {
    (rt << 16) | (rd << 11) | (sa << 6) | 2
}
const fn branch(op: u32, rs: u32, rt: u32, offset: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | offset
}
const BREAK: u32 = 0x0D;
const SYSCALL: u32 = 0x0C;
/// MFC1 $5, $f0: a COP1 move out, which does not interlock.
const MFC1: u32 = (0x11 << 26) | (5 << 16);

/// Steps `n` times and returns the CPU cycles they took.
fn cycles_of(cpu: &mut Vr4300, ram: &mut Ram, n: usize) -> u64 {
    let before = cpu.cycles();
    for _ in 0..n {
        cpu.step(ram);
    }
    cpu.cycles() - before
}

// ---- Count -----------------------------------------------------------------------------------

#[test]
fn count_write_clears_the_half_cycle() {
    // Whichever half of a Count period the MTC0 lands in, the reads three instructions later step
    // 1, 0, 1 (nemu64-test, Timing: Half cycle calibration).
    for lead in 0..2 {
        let mut program = vec![NOP; lead];
        program.extend([mtc0(8, COUNT as u32), NOP, NOP]);
        program.extend([mfc0(9, 9), mfc0(10, 9), mfc0(11, 9), mfc0(12, 9)]);
        let (mut cpu, mut ram) = setup(&program);
        cpu.set_gpr(8, 100);
        cycles_of(&mut cpu, &mut ram, program.len());
        let g = |n| cpu.gpr(n) as u32;
        assert_eq!(
            (g(10) - g(9), g(11) - g(10), g(12) - g(11)),
            (1, 0, 1),
            "lead {lead}"
        );
    }
}

#[test]
fn count_ticks_at_half_the_clock_across_multi_cycle_steps() {
    let (mut cpu, mut ram) = setup(&[mtc0(8, 6), NOP, NOP, NOP]);
    cpu.step(&mut ram); // MTC0 Wired: 2 cycles
    let c0 = cpu.cp0().read(COUNT);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 3), 3);
    assert_eq!(cpu.cp0().read(COUNT) - c0, 1);
}

// ---- MTC0 / DMTC0 ----------------------------------------------------------------------------

#[test]
fn mtc0_and_dmtc0_take_two_cycles_whatever_the_register() {
    for reg in [
        INDEX, RANDOM, ENTRY_LO0, ENTRY_LO1, ENTRY_HI, WIRED, COUNT, COMPARE, 7, STATUS,
    ] {
        for word in [mtc0(0, reg as u32), dmtc0(0, reg as u32)] {
            let (mut cpu, mut ram) = setup(&[word]);
            assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 2, "{word:#x} reg {reg}");
        }
    }
}

#[test]
fn mfc0_and_dmfc0_take_one_cycle() {
    for word in [mfc0(8, WIRED as u32), dmfc0(8, COUNT as u32)] {
        let (mut cpu, mut ram) = setup(&[word]);
        assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 1);
    }
}

#[test]
fn compare_raises_ip7_one_cycle_after_count_reaches_it() {
    // Count holds 0 at cycle 1 and 1 at cycle 3: the interrupt shows at cycle 4.
    let mut cp0 = Cp0::new();
    cp0.write(COUNT, 0);
    cp0.write(COMPARE, 1);
    for cycle in 1..=3 {
        cp0.tick(1);
        assert_eq!(cp0.cause() & CAUSE_TIMER, 0, "cycle {cycle}");
    }
    cp0.tick(1);
    assert_ne!(cp0.cause() & CAUSE_TIMER, 0);
}

#[test]
fn a_multi_cycle_step_past_the_compare_cycle_still_raises_ip7() {
    let mut cp0 = Cp0::new();
    cp0.write(COUNT, 0);
    cp0.write(COMPARE, 1);
    cp0.tick(40);
    assert_ne!(cp0.cause() & CAUSE_TIMER, 0);
}

// ---- Random ----------------------------------------------------------------------------------

/// nemu64-test's reference: Random after `instructions` instructions, Wired written to `wired`.
fn simulate(instructions: u32, wired: u32) -> u32 {
    let mut random = 31;
    for _ in 0..instructions {
        random = if random == wired {
            31
        } else {
            (random + 63) & 63
        };
    }
    random
}

/// `MTC0 Wired; NOP; NOP; MFC0 Random` and then the nemu64-test readings 16, 31 and 100
/// instructions after the write; returns what each read.
fn random_readings(wired: u32) -> [u32; 4] {
    let mut program = vec![mtc0(8, WIRED as u32), NOP, NOP, mfc0(9, RANDOM as u32)];
    program.extend([NOP; 14]);
    program.push(mfc0(10, RANDOM as u32));
    program.extend([NOP; 14]);
    program.push(mfc0(11, RANDOM as u32));
    program.extend([NOP; 68]);
    program.push(mfc0(12, RANDOM as u32));
    let (mut cpu, mut ram) = setup(&program);
    cpu.set_gpr(8, u64::from(wired));
    cycles_of(&mut cpu, &mut ram, program.len());
    [9, 10, 11, 12].map(|n| cpu.gpr(n) as u32)
}

#[test]
fn random_reads_30_three_instructions_after_a_wired_write() {
    assert_eq!(random_readings(0)[0], 30);
}

#[test]
fn random_decrements_once_per_instruction_whatever_wired() {
    for wired in 0..=63 {
        assert_eq!(
            random_readings(wired),
            [1, 16, 31, 100].map(|n| simulate(n, wired)),
            "Wired {wired}"
        );
    }
}

#[test]
fn a_write_to_random_is_ignored_and_its_two_cycles_are_one_decrement() {
    // nemu64-test Random (masking): 27 six instructions after Wired, MTC0 Random in between.
    let program = [
        mtc0(8, WIRED as u32),
        NOP,
        NOP,
        mtc0(9, RANDOM as u32),
        NOP,
        NOP,
        mfc0(10, RANDOM as u32),
    ];
    let (mut cpu, mut ram) = setup(&program);
    cpu.set_gpr(9, 0xFFFF_FFFF);
    cycles_of(&mut cpu, &mut ram, program.len());
    assert_eq!(cpu.gpr(10), 27);
}

// ---- Branches --------------------------------------------------------------------------------

#[test]
fn a_not_taken_likely_branch_costs_its_annulled_delay_slot() {
    // BEQL, BNEL, BLEZL, BGTZL, BLTZL and BGEZL (with r1 = -1), and BC1TL with the condition clear.
    let bc1tl = (0x11 << 26) | (8 << 21) | (3 << 16) | 1;
    for (word, r1) in [
        (branch(0x14, 1, 0, 1), 5),
        (branch(0x15, 0, 0, 1), 5),
        (branch(0x16, 1, 0, 1), 5),
        (branch(0x17, 0, 0, 1), 5),
        (branch(0x01, 1, 2, 1), 5),
        (branch(0x01, 1, 3, 1), u64::MAX),
        (bc1tl, 5),
    ] {
        let (mut cpu, mut ram) = setup(&[word, NOP, NOP]);
        cpu.cp0_mut().write(STATUS, CU1);
        cpu.set_gpr(1, r1);
        assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 2, "{word:#x}");
        assert_eq!(cpu.pc(), BASE + 8, "the slot is annulled");
    }
}

#[test]
fn a_taken_likely_branch_and_an_ordinary_branch_cost_one_cycle() {
    let (mut cpu, mut ram) = setup(&[branch(0x14, 0, 0, 1), NOP, NOP]);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 1);
    let (mut cpu, mut ram) = setup(&[branch(0x04, 1, 0, 1), NOP, NOP]);
    cpu.set_gpr(1, 5);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 1);
}

// ---- The MFC0 result interlock ---------------------------------------------------------------

#[test]
fn an_instruction_reading_an_mfc0_result_stalls_one_cycle() {
    for (word, what) in [
        (mfc0(8, WIRED as u32), "MFC0"),
        (dmfc0(8, WIRED as u32), "DMFC0"),
    ] {
        // As rs, as rt, and in a branch; each costs 1 + 1 + the stall.
        for user in [addiu(9, 8, 0), srl(9, 8, 1), branch(0x04, 8, 0, 1)] {
            let (mut cpu, mut ram) = setup(&[word, user]);
            assert_eq!(cycles_of(&mut cpu, &mut ram, 2), 3, "{what} then {user:#x}");
        }
    }
}

#[test]
fn an_instruction_not_reading_the_mfc0_result_does_not_stall() {
    let user = |word| {
        let (mut cpu, mut ram) = setup(&[mfc0(8, WIRED as u32), word]);
        cycles_of(&mut cpu, &mut ram, 2)
    };
    assert_eq!(user(addiu(9, 9, 0)), 2, "a different source");
    assert_eq!(
        user(addiu(8, 9, 0)),
        2,
        "it writes the register, not reads it"
    );
    assert_eq!(user(NOP), 2);
    assert_eq!(
        user(BREAK | (8 << 16)),
        2 + 3,
        "BREAK's code is not a register"
    );
}

#[test]
fn the_stall_is_over_after_one_instruction() {
    let (mut cpu, mut ram) = setup(&[mfc0(8, WIRED as u32), NOP, addiu(9, 8, 0)]);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 3), 3);
}

#[test]
fn an_mfc1_result_does_not_interlock() {
    let (mut cpu, mut ram) = setup(&[MFC1, addiu(9, 5, 0)]);
    cp0_status_cu1(&mut cpu);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 2), 2);
}

fn cp0_status_cu1(cpu: &mut Vr4300) {
    cpu.cp0_mut().write(STATUS, 1 << 29);
}

// ---- Exceptions and ERET ---------------------------------------------------------------------

/// The cycles the one instruction `word` takes, with r1 = `r1`, the whole way into the handler.
fn entry_cycles(word: u32, r1: u64, status: u64) -> u64 {
    let (mut cpu, mut ram) = setup(&[word]);
    cpu.set_gpr(1, r1);
    cpu.cp0_mut().write(STATUS, status);
    let cycles = cycles_of(&mut cpu, &mut ram, 1);
    assert_eq!(
        cpu.pc(),
        0xFFFF_FFFF_8000_0180,
        "{word:#x} took the exception"
    );
    cycles
}

const CU1: u64 = 1 << 29;

#[test]
fn break_syscall_and_unusable_coprocessors_enter_in_four_cycles() {
    assert_eq!(entry_cycles(BREAK, 0, 0), 4);
    assert_eq!(entry_cycles(SYSCALL, 0, 0), 4);
    // ADD.S with COP1 unusable, and a reserved opcode.
    assert_eq!(entry_cycles(0x4604_1000, 0, 0), 4);
    assert_eq!(entry_cycles(0x7000_0000, 0, 0), 4);
}

#[test]
fn overflow_traps_and_address_errors_enter_in_five_cycles() {
    assert_eq!(entry_cycles(addi(2, 1, 1), 0x7FFF_FFFF, 0), 5);
    // TNE r1, r0 with r1 = 1.
    assert_eq!(entry_cycles((1 << 21) | 0x36, 1, 0), 5);
    // LW r2, 1(r1) with r1 = BASE: misaligned.
    assert_eq!(
        entry_cycles((0x23 << 26) | (1 << 21) | (2 << 16) | 1, BASE, 0),
        5
    );
}

#[test]
fn an_unimplemented_fpu_operation_enters_in_five_cycles_or_six_on_an_integer_format() {
    // Function 0x10 is no operation on any format; CVT.S.S converts a format to itself.
    assert_eq!(entry_cycles(0x4604_1010, 0, CU1), 5, "_F16.S");
    assert_eq!(entry_cycles(0x4684_1010, 0, CU1), 5, "_F16.W");
    assert_eq!(entry_cycles(0x4600_1020, 0, CU1), 5, "CVT.S.S");
    // A real operation on W or L has no such form.
    assert_eq!(entry_cycles(0x4684_1000, 0, CU1), 6, "ADD.W");
    assert_eq!(entry_cycles(0x46A4_1002, 0, CU1), 6, "MUL.L");
    assert_eq!(entry_cycles(0x4680_1024, 0, CU1), 6, "CVT.W.W");
    assert_eq!(entry_cycles(0x4680_100C, 0, CU1), 6, "ROUND.W.W");
}

#[test]
fn eret_takes_two_cycles() {
    let (mut cpu, mut ram) = setup(&[ERET]);
    cpu.cp0_mut().write(EPC, 0xFFFF_FFFF_8000_2000);
    cpu.cp0_mut().write(STATUS, u64::from(STATUS_EXL));
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 2);
}

#[test]
fn an_interrupt_taken_after_an_mfc0_forgets_the_stall() {
    // MFC0 r8, then a software interrupt is taken in place of the next instruction, and the
    // handler's first instruction reads r8: the stall belonged to the instruction that never ran.
    let (mut cpu, mut ram) = setup(&[mfc0(8, WIRED as u32), NOP]);
    ram.0[0x180..0x184].copy_from_slice(&addiu(9, 8, 0).to_be_bytes());
    cpu.step(&mut ram);
    cpu.cp0_mut().write(STATUS, 0x0101);
    cpu.cp0_mut().write(CAUSE, 0x100);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), 0xFFFF_FFFF_8000_0180, "the interrupt was taken");
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 1);
}

/// One word per kind of instruction, and whether it reads each of r1, r2 and r3 (`rs`, `rt` and
/// `rd` of the encodings below): the table nr-99pa.10.5 extends to loads.
#[test]
fn reads_gpr_names_the_registers_each_kind_of_instruction_reads() {
    const SPECIAL: fn(u32, u32, u32, u32) -> u32 =
        |rs, rt, rd, funct| (rs << 21) | (rt << 16) | (rd << 11) | funct;
    let cases: [(&str, u32, [bool; 3]); 20] = [
        (
            "ADD r3, r1, r2",
            SPECIAL(1, 2, 3, 0x20),
            [true, true, false],
        ),
        ("SLL r3, r2", SPECIAL(0, 2, 3, 0x00), [false, true, false]),
        (
            "SLLV r3, r2, r1",
            SPECIAL(1, 2, 3, 0x04),
            [true, true, false],
        ),
        ("JR r1", SPECIAL(1, 0, 0, 0x08), [true, false, false]),
        ("MTHI r1", SPECIAL(1, 0, 0, 0x11), [true, false, false]),
        ("MFHI r3", SPECIAL(0, 0, 3, 0x10), [false, false, false]),
        ("MULT r1, r2", SPECIAL(1, 2, 0, 0x18), [true, true, false]),
        ("ADDIU r2, r1", addiu(2, 1, 0), [true, false, false]),
        ("BEQ r1, r2", branch(0x04, 1, 2, 0), [true, true, false]),
        ("BLEZ r1", branch(0x06, 1, 0, 0), [true, false, false]),
        ("BLTZL r1", branch(0x01, 1, 2, 0), [true, false, false]),
        ("J", 0x0800_0000 | (1 << 21), [false, false, false]),
        (
            "LW r2, 0(r1)",
            (0x23 << 26) | (1 << 21) | (2 << 16),
            [true, false, false],
        ),
        (
            "LWL r2, 0(r1)",
            (0x22 << 26) | (1 << 21) | (2 << 16),
            [true, true, false],
        ),
        (
            "SW r2, 0(r1)",
            (0x2B << 26) | (1 << 21) | (2 << 16),
            [true, true, false],
        ),
        (
            "CACHE 2, 0(r1)",
            (0x2F << 26) | (1 << 21) | (2 << 16),
            [true, false, false],
        ),
        (
            "LWC1 f2, 0(r1)",
            (0x31 << 26) | (1 << 21) | (2 << 16),
            [true, false, false],
        ),
        ("MTC0 r2", mtc0(2, 12), [false, true, false]),
        ("MFC0 r2", mfc0(2, 12), [false, false, false]),
        (
            "CTC1 r2 / MFC1 r2",
            (0x11 << 26) | (6 << 21) | (2 << 16),
            [false, true, false],
        ),
    ];
    for (what, word, expected) in cases {
        for (r, want) in [1, 2, 3].into_iter().zip(expected) {
            assert_eq!(reads_gpr(word, r), want, "{what} reads r{r}");
        }
    }
    let mfc1 = (0x11 << 26) | (2 << 16);
    assert!(!reads_gpr(mfc1, 2), "MFC1 writes its rt");
}

// ---- The fetch runs ahead of Count (nr-99pa.10.3) --------------------------------------------

/// Runs `lead` NOPs from a cold instruction cache, then an MFC0 of Count, and returns the cycles
/// the MFC0 and the three NOPs after it took, one by one.
fn count_read_after(lead: usize) -> [u64; 4] {
    let mut ram = Ram(vec![0; 0x10000]);
    ram.write32(0x1000 + 4 * lead as u32, mfc0(9, 9));
    let mut cpu = Vr4300::new();
    cpu.cp0_mut().write(STATUS, 0);
    cpu.reset_to(BASE);
    cycles_of(&mut cpu, &mut ram, lead);
    std::array::from_fn(|_| cycles_of(&mut cpu, &mut ram, 1))
}

#[test]
fn an_mfc0_of_count_three_instructions_before_a_line_end_waits_for_the_next_lines_fill() {
    // The line's fifth word, with its end three instructions on: the fill comes before the read.
    assert_eq!(count_read_after(5), [49, 1, 1, 1]);
    // One word earlier the fourth instruction is still in this line.
    assert_eq!(count_read_after(4), [1, 1, 1, 1]);
}

// ---- The load-use interlock (nr-99pa.10.5) ---------------------------------------------------

/// Where the interlock tests' loads read and their stores write: a data cache line of its own,
/// whose first word holds this address, so that a loaded register can be a base again.
const DATA: u64 = BASE + 0x1000;

/// An I-type word: a load, a store, CACHE or a coprocessor's memory transfer.
const fn mem(op: u32, rt: u32, base: u32, offset: u32) -> u32 {
    (op << 26) | (base << 21) | (rt << 16) | offset
}
const fn special(rs: u32, rt: u32, rd: u32, funct: u32) -> u32 {
    (rs << 21) | (rt << 16) | (rd << 11) | funct
}
const fn lw(rt: u32) -> u32 {
    mem(0x23, rt, 3, 0)
}
/// A COP1 word: `rs` is the move or the format, `rt` the GPR or ft, `rd` fs.
const fn cop1(rs: u32, rt: u32, rd: u32, fd: u32, funct: u32) -> u32 {
    (0x11 << 26) | (rs << 21) | (rt << 16) | (rd << 11) | (fd << 6) | funct
}

/// The cycles `user` waits when `load` runs just before it, against a NOP there. Both runs start
/// with the same registers, the data line cached and `r` holding what the load leaves in it.
fn load_stall(load: u32, r: u32, user: u32) -> u64 {
    let run = |first: u32| {
        // LW r0 first: it fills the line, and a load into r0 makes nobody wait.
        let (mut cpu, mut ram) = setup(&[lw(0), first, user]);
        ram.write32(0x2000, DATA as u32);
        cpu.cp0_mut().write(STATUS, CU1);
        cpu.set_gpr(3, DATA);
        cpu.set_gpr(r as usize, DATA);
        cycles_of(&mut cpu, &mut ram, 2);
        let cycles = cycles_of(&mut cpu, &mut ram, 1);
        assert_eq!(cpu.cp0().read(STATUS) & 2, 0, "{user:#x} took an exception");
        cycles
    };
    run(load) - run(NOP)
}

#[test]
fn a_load_makes_the_next_instruction_wait_when_it_names_the_loaded_register() {
    // nemu64-test, `Timing: CPU register dependency`: the console compares the loaded register
    // with the next instruction's rs and rt fields, whether or not they are sources.
    let loads = [
        0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x1A, 0x1B, 0x30, 0x34, 0x37,
    ];
    for op in loads {
        let load = mem(op, 8, 3, 0);
        assert_eq!(load_stall(load, 8, addiu(9, 8, 0)), 1, "load {op:#x}");
        assert_eq!(load_stall(load, 8, addiu(9, 9, 0)), 0, "load {op:#x}");
    }
    let cases: &[(&str, u32, u32, u64)] = &[
        ("ADDIU's rt, a destination", 8, addiu(8, 9, 0), 1),
        ("LUI's rt", 8, mem(0x0F, 8, 0, 0), 1),
        ("LUI's unused rs", 8, mem(0x0F, 9, 8, 0), 1),
        ("ADD's rs", 8, special(8, 0, 0, 0x20), 1),
        ("ADD's rt", 8, special(0, 8, 0, 0x20), 1),
        ("ADD's rd", 8, special(0, 0, 8, 0x20), 0),
        ("SLL's unused rs", 8, special(8, 0, 0, 0x00), 1),
        ("SYNC's unused rt", 8, special(0, 8, 0, 0x0F), 1),
        ("MFLO's rd", 8, special(0, 0, 8, 0x12), 0),
        ("MFLO's unused rs", 8, special(8, 0, 9, 0x12), 1),
        ("MULT's rt", 8, special(0, 8, 0, 0x18), 1),
        ("BEQ's rt", 8, branch(0x04, 0, 8, 1), 1),
        ("BLEZ's unused rt", 8, branch(0x06, 0, 8, 1), 1),
        ("BGTZL's rs", 8, branch(0x17, 8, 0, 1), 1),
        ("JR's rs", 8, special(8, 0, 0, 0x08), 1),
        // J's target bits are no register fields.
        ("J", 8, 0x0800_0000 | (8 << 21) | (8 << 16), 0),
        ("JAL", 8, 0x0C00_0000 | (8 << 21) | (8 << 16), 0),
        ("TGEI's rs", 10, branch(0x01, 10, 8, 0x7FFF), 1),
        // TGEI's code, 8, sits in the rt field.
        ("TGEI's rt", 8, branch(0x01, 0, 8, 0x7FFF), 1),
        ("a load's base", 8, mem(0x23, 9, 8, 4), 1),
        ("a second load into it", 8, lw(8), 1),
        ("a second load", 8, lw(9), 0),
        // The second half of an unaligned load merges into the first's register.
        ("LWR into it", 8, mem(0x26, 8, 3, 3), 1),
        ("a load into R0", 0, addiu(9, 0, 0), 0),
        ("a store's data", 8, mem(0x2B, 8, 3, 4), 1),
        ("a store's base", 8, mem(0x2B, 9, 8, 4), 1),
        ("CACHE's operation", 5, mem(0x2F, 5, 3, 0), 1),
        ("CACHE's base", 8, mem(0x2F, 5, 8, 0), 1),
        // MTC0's own rs code is 4, DMTC0's 5.
        ("MTC0's rt", 8, mtc0(8, 7), 1),
        ("MTC0's code", 4, mtc0(0, 7), 1),
        ("DMTC0's code", 5, dmtc0(0, 7), 1),
        ("MFC0's rt", 8, mfc0(8, 7), 1),
        ("MFC0, another register", 8, mfc0(9, 7), 0),
        // The COP1 moves compare rt alone: their codes (0 to 6) are not registers.
        ("MTC1's rt", 8, cop1(4, 8, 0, 0, 0), 1),
        ("MTC1's code", 4, cop1(4, 9, 0, 0, 0), 0),
        ("MFC1's rt", 8, cop1(0, 8, 0, 0, 0), 1),
        ("DMTC1's code", 5, cop1(5, 9, 0, 0, 0), 0),
        ("CFC1's code", 2, cop1(2, 9, 31, 0, 0), 0),
        ("CTC1's rt", 8, cop1(6, 8, 0, 0, 0), 1),
        // An FPU operation's ft is no GPR.
        ("ADD.S's ft", 8, cop1(16, 8, 2, 4, 0), 0),
        ("LWC1's base", 8, mem(0x31, 2, 8, 0), 1),
        ("LWC1's ft", 8, mem(0x31, 8, 3, 0), 0),
        ("SDC1's base", 8, mem(0x3D, 2, 8, 8), 1),
        ("SDC1's ft", 8, mem(0x3D, 8, 3, 8), 0),
    ];
    for &(what, r, user, stall) in cases {
        assert_eq!(load_stall(lw(r), r, user), stall, "{what}");
    }
}

#[test]
fn an_fpu_load_makes_the_next_fpu_instruction_wait() {
    // n64brew: a load into an FPR interlocks with FPU instructions alone, through the fields that
    // name FPRs.
    let user: &[(&str, u32, u64)] = &[
        ("ADD.S's fs", cop1(16, 4, 2, 6, 0), 1),
        ("ADD.S's ft", cop1(16, 2, 4, 6, 0), 1),
        ("ADD.S's fd", cop1(16, 4, 4, 2, 0), 0),
        ("MOV.S's unused ft", cop1(16, 2, 4, 6, 6), 1),
        ("C.F.S's fs", cop1(16, 4, 2, 0, 0x30), 1),
        ("MFC1's fs", cop1(0, 9, 2, 0, 0), 1),
        ("DMFC1's fs", cop1(1, 9, 2, 0, 0), 1),
        ("MFC1's rt", cop1(0, 2, 4, 0, 0), 0),
        ("MTC1's fs", cop1(4, 9, 2, 0, 0), 0),
        ("SWC1's ft", mem(0x39, 2, 3, 4), 1),
        ("SWC1's base", mem(0x39, 4, 2, 4), 0),
        ("a second LWC1 into it", mem(0x31, 2, 3, 4), 1),
        ("ADDIU reading GPR 2", addiu(9, 2, 0), 0),
    ];
    // The word at DATA + 8 is zero: a number the FPU takes, where DATA itself is a denormal.
    for load in [mem(0x31, 2, 3, 8), mem(0x35, 2, 3, 8)] {
        for &(what, word, stall) in user {
            assert_eq!(load_stall(load, 2, word), stall, "{what} after {load:#x}");
        }
    }
    // F0 is not exempt, as the zero register is.
    let load = mem(0x31, 0, 3, 8);
    assert_eq!(load_stall(load, 9, cop1(16, 2, 0, 6, 0)), 1, "F0");
}

#[test]
fn a_load_that_faults_makes_nobody_wait() {
    // LW r8, 1(r3) is misaligned: the handler's first instruction reads r8 without waiting.
    let (mut cpu, mut ram) = setup(&[mem(0x23, 8, 3, 1)]);
    ram.0[0x180..0x184].copy_from_slice(&addiu(9, 8, 0).to_be_bytes());
    cpu.set_gpr(3, DATA);
    cpu.step(&mut ram);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 1);
}

#[test]
fn a_data_cache_index_load_tag_takes_six_cycles() {
    // nemu64-test, `Timing: CPU register dependency`: LD then CACHE (DataIndexLoadTag) is 7
    // cycles, and 8 where the CACHE waits for the load.
    let (mut cpu, mut ram) = setup(&[mem(0x2F, 0x05, 3, 0)]);
    cpu.set_gpr(3, DATA);
    assert_eq!(cycles_of(&mut cpu, &mut ram, 1), 6);
}
