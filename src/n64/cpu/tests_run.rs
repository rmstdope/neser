//! [`Vr4300::run_steps`], which runs straight through a decoded instruction line, against
//! stepping the same program one instruction at a time (nr-99pa.14): the two must leave the same
//! CPU and the same RAM, whatever ends a line's run.

use super::Vr4300;
use super::cp0::*;
use super::tests_cp0::{BASE, NOP, Ram, mtc0, setup};
use crate::n64::bus::Bus;

const KSEG1_BASE: u64 = 0xFFFF_FFFF_A000_1000;

const fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
}

const fn r(rs: u32, rt: u32, rd: u32, funct: u32) -> u32 {
    (rs << 21) | (rt << 16) | (rd << 11) | funct
}

const fn addiu(rt: u32, rs: u32, imm: u32) -> u32 {
    i(0x09, rs, rt, imm)
}
const fn lw(rt: u32, rs: u32, imm: u32) -> u32 {
    i(0x23, rs, rt, imm)
}
const fn sw(rt: u32, rs: u32, imm: u32) -> u32 {
    i(0x2B, rs, rt, imm)
}
/// A branch or jump back to the program's first word, from word `at`.
const fn back(at: u32) -> u32 {
    i(0x04, 0, 0, (0u32).wrapping_sub(at + 1))
}

/// r1: the program's own address, cached. r2: the same, uncached. r3: a data address.
fn prepared(program: &[u32], extra: &dyn Fn(&mut Vr4300)) -> (Vr4300, Ram) {
    let (mut cpu, ram) = setup(program);
    cpu.set_gpr(1, BASE);
    cpu.set_gpr(2, KSEG1_BASE);
    cpu.set_gpr(3, BASE + 0x2000);
    extra(&mut cpu);
    (cpu, ram)
}

fn state(cpu: &Vr4300, ram: &Ram) -> (Vec<u8>, Vec<u8>) {
    (postcard::to_allocvec(cpu).unwrap(), ram.0.clone())
}

/// Runs `steps` steps both ways, the runs split after `split` steps, and compares.
fn same_as_stepping(program: &[u32], extra: &dyn Fn(&mut Vr4300), steps: u64) {
    let (mut stepped, mut stepped_ram) = prepared(program, extra);
    for _ in 0..steps {
        stepped.step(&mut stepped_ram);
    }
    let expected = state(&stepped, &stepped_ram);
    for split in 0..steps.min(24) {
        let (mut run, mut run_ram) = prepared(program, extra);
        for most in [split, steps - split] {
            let ran = run.run_steps(&mut run_ram, most, u64::MAX, |_: &mut Ram, _| false);
            assert_eq!(ran, most);
        }
        assert!(
            state(&run, &run_ram) == expected,
            "split after {split}: pc {:#x} against {:#x}, cycles {} against {}",
            run.pc(),
            stepped.pc(),
            run.cycles(),
            stepped.cycles()
        );
    }
}

const NOTHING: &dyn Fn(&mut Vr4300) = &|_| {};

#[test]
fn a_loop_of_loads_stores_interlocks_and_branches_runs_as_stepped() {
    same_as_stepping(
        &[
            addiu(8, 8, 1),
            sw(8, 3, 0),
            lw(9, 3, 0),
            r(9, 9, 10, 0x21),  // ADDU on the loaded register: the interlock
            r(10, 8, 11, 0x18), // MULT
            i(0x15, 8, 0, 2),   // BNEL, taken
            addiu(12, 12, 1),
            NOP,
            i(0x14, 8, 0, 2), // BEQL, not taken: its slot is annulled
            addiu(13, 13, 1),
            back(10),
            addiu(14, 14, 1),
        ],
        NOTHING,
        100,
    );
}

#[test]
fn a_branch_at_a_lines_end_takes_its_delay_slot_from_the_next_line() {
    let mut program = [addiu(8, 8, 1); 10];
    program[7] = back(7);
    same_as_stepping(&program, NOTHING, 60);
}

#[test]
fn an_exception_in_the_middle_of_a_line_is_taken_there() {
    // LUI r8, 0x7FFF; ADDI r9, r8 overflows the second time round.
    same_as_stepping(
        &[i(0x0F, 0, 8, 0x4000), r(9, 8, 9, 0x20), back(2), NOP],
        NOTHING,
        20,
    );
}

#[test]
fn the_timer_interrupt_is_taken_between_two_instructions_of_a_line() {
    let program = [
        mtc0(4, COMPARE as u32),
        addiu(8, 8, 1),
        addiu(8, 8, 1),
        addiu(8, 8, 1),
        addiu(8, 8, 1),
        addiu(8, 8, 1),
        back(6),
        NOP,
    ];
    for compare in 3..12 {
        same_as_stepping(
            &program,
            &|cpu| {
                cpu.set_gpr(4, compare);
                cpu.cp0_mut()
                    .write(STATUS, u64::from(STATUS_IE | CAUSE_TIMER));
            },
            40,
        );
    }
}

#[test]
fn a_line_invalidated_by_its_own_cache_instruction_is_refetched_as_stepped() {
    // SW the new word over word 6 uncached, invalidate the line (CACHE 16), run on into word 6.
    let program = [
        sw(5, 2, 24),
        NOP,
        NOP,
        i(0x2F, 1, 16, 0),
        NOP,
        NOP,
        addiu(8, 0, 0x1111),
        addiu(9, 9, 1),
        back(8),
        NOP,
    ];
    same_as_stepping(
        &program,
        &|cpu| cpu.set_gpr(5, u64::from(addiu(8, 0, 0x2222))),
        40,
    );
}

#[test]
fn a_run_stops_where_it_is_told_to() {
    let program = [addiu(8, 8, 1); 8];
    let (mut cpu, mut ram) = prepared(&program, NOTHING);
    let mut seen = 0;
    let ran = cpu.run_steps(&mut ram, 100, u64::MAX, |_: &mut Ram, cycles| {
        assert_eq!(cycles, 1);
        seen += 1;
        seen == 3
    });
    assert_eq!(ran, 3);
    assert_eq!(cpu.gpr(8), 3);

    let until = cpu.cycles() + 2;
    let ran = cpu.run_steps(&mut ram, 100, until, |_: &mut Ram, _| false);
    assert_eq!(ran, 2);
    assert_eq!(cpu.cycles(), until);
    let _ = ram.read32(0);
}
