//! White-box tests of CP1, the FPU, written against the VR4300 user's manual and the n64brew
//! `VR4300` page. Krom's CPUTest/CP1 ROMs and nemu64-test prove the same on the whole; these pin
//! one behaviour each and name it.

use super::cp0::*;
use super::{Exception, Vr4300};
use crate::n64::bus::Bus;

const BASE: u64 = 0xFFFF_FFFF_8000_1000;
const CU1: u32 = 1 << 29;
const FR: u32 = 1 << 26;
const FS_BIT: u32 = 1 << 24;
const COND: u32 = 1 << 23;

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read32(&mut self, addr: u32) -> u32 {
        let a = addr as usize;
        self.0
            .get(a..a + 4)
            .map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()))
    }
    fn write32(&mut self, addr: u32, value: u32) {
        let a = addr as usize;
        self.0[a..a + 4].copy_from_slice(&value.to_be_bytes());
    }
}

/// A kernel-mode CPU with CU1 on (and FR as asked) at BASE running `program`.
fn setup(program: &[u32], fr: bool) -> (Vr4300, Ram) {
    let mut ram = Ram(vec![0; 0x10000]);
    for (n, w) in program.iter().enumerate() {
        ram.write32(0x1000 + 4 * n as u32, *w);
    }
    let mut cpu = Vr4300::new();
    cpu.cp0_mut()
        .write(STATUS, (CU1 | if fr { FR } else { 0 }) as u64);
    cpu.reset_to(BASE);
    cpu.warm_icache(&mut ram);
    (cpu, ram)
}

const S: u32 = 16;
const D: u32 = 17;
const W: u32 = 20;
const L: u32 = 21;

fn cop1(fmt: u32, ft: u32, fs: u32, fd: u32, funct: u32) -> u32 {
    (0x11 << 26) | (fmt << 21) | (ft << 16) | (fs << 11) | (fd << 6) | funct
}
fn mtc1(rt: u32, fs: u32) -> u32 {
    cop1(4, rt, fs, 0, 0)
}
fn mfc1(rt: u32, fs: u32) -> u32 {
    cop1(0, rt, fs, 0, 0)
}
fn dmtc1(rt: u32, fs: u32) -> u32 {
    cop1(5, rt, fs, 0, 0)
}
fn dmfc1(rt: u32, fs: u32) -> u32 {
    cop1(1, rt, fs, 0, 0)
}
fn ctc1(rt: u32, fs: u32) -> u32 {
    cop1(6, rt, fs, 0, 0)
}
fn cfc1(rt: u32, fs: u32) -> u32 {
    cop1(2, rt, fs, 0, 0)
}

/// Runs `program` through `step_raw`; the FPU registers start as set by `fpr`, FCR31 as `fcr31`.
fn run(
    program: &[u32],
    fr: bool,
    fpr: &[(usize, u64)],
    fcr31: u32,
) -> (Vr4300, Result<(), Exception>) {
    let (mut cpu, mut ram) = setup(program, fr);
    for &(n, v) in fpr {
        cpu.set_fpr_raw(n, v);
    }
    cpu.set_fcr31(fcr31);
    let mut result = Ok(());
    for _ in 0..program.len() {
        result = cpu.step_raw(&mut ram);
        if result.is_err() {
            break;
        }
    }
    (cpu, result)
}

fn f32b(x: f32) -> u64 {
    x.to_bits() as u64
}
fn f64b(x: f64) -> u64 {
    x.to_bits()
}

// --- registers in both modes ------------------------------------------------------------------

#[test]
fn fr1_has_32_independent_64_bit_registers() {
    let (mut cpu, mut ram) = setup(&[dmtc1(1, 0), dmtc1(2, 1), dmfc1(3, 0), dmfc1(4, 1)], true);
    cpu.set_gpr(1, 0x1111_2222_3333_4444);
    cpu.set_gpr(2, 0x5555_6666_7777_8888);
    for _ in 0..4 {
        cpu.step_raw(&mut ram).unwrap();
    }
    assert_eq!(cpu.gpr(3), 0x1111_2222_3333_4444);
    assert_eq!(cpu.gpr(4), 0x5555_6666_7777_8888);
}

#[test]
fn fr0_odd_register_is_the_high_half_of_the_even_one() {
    let (mut cpu, mut ram) = setup(&[mtc1(1, 0), mtc1(2, 1), dmfc1(3, 0), mfc1(4, 1)], false);
    cpu.set_gpr(1, 0xAAAA_AAAA);
    cpu.set_gpr(2, 0xBBBB_BBBB);
    for _ in 0..4 {
        cpu.step_raw(&mut ram).unwrap();
    }
    assert_eq!(cpu.gpr(3), 0xBBBB_BBBB_AAAA_AAAA);
    assert_eq!(cpu.gpr(4), 0xFFFF_FFFF_BBBB_BBBB, "MFC1 sign-extends");
}

#[test]
fn fcr0_reads_the_revision_and_fcr31_round_trips_its_defined_bits() {
    let (mut cpu, mut ram) = setup(&[cfc1(1, 0), ctc1(2, 31), cfc1(3, 31)], false);
    cpu.set_gpr(2, 0xFFFF_FFFF_FF00_0003);
    for _ in 0..3 {
        cpu.step_raw(&mut ram).unwrap();
    }
    assert_eq!(cpu.gpr(1), 0x0A00);
    assert_eq!(
        cpu.gpr(3) as u32,
        0x0103_FFFF & 0xFF00_0003 | 3,
        "only defined bits"
    );
}

#[test]
fn coprocessor_unusable_without_cu1() {
    let (mut cpu, mut ram) = setup(&[mtc1(1, 0)], false);
    cpu.cp0_mut().write(STATUS, 0);
    assert_eq!(
        cpu.step_raw(&mut ram),
        Err(Exception::CoprocessorUnusable(1))
    );
}

// --- arithmetic -------------------------------------------------------------------------------

#[test]
fn add_s_and_add_d() {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 0), cop1(D, 5, 4, 3, 0)],
        true,
        &[
            (1, f32b(1.5)),
            (2, f32b(2.25)),
            (4, f64b(1.5)),
            (5, f64b(-4.0)),
        ],
        0,
    );
    assert!(r.is_ok());
    assert_eq!(cpu.fpr_raw(0) as u32, 3.75f32.to_bits());
    assert_eq!(cpu.fpr_raw(3), (-2.5f64).to_bits());
}

#[test]
fn sub_mul_div_sqrt_abs_neg_mov() {
    let (cpu, _) = run(
        &[
            cop1(D, 2, 1, 10, 1),
            cop1(D, 2, 1, 11, 2),
            cop1(D, 2, 1, 12, 3),
            cop1(D, 0, 3, 13, 4),
            cop1(D, 0, 4, 14, 5),
            cop1(D, 0, 1, 15, 7),
            cop1(D, 0, 1, 16, 6),
        ],
        true,
        &[
            (1, f64b(9.0)),
            (2, f64b(3.0)),
            (3, f64b(16.0)),
            (4, f64b(-2.0)),
        ],
        0,
    );
    assert_eq!(f64::from_bits(cpu.fpr_raw(10)), 6.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(11)), 27.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(12)), 3.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(13)), 4.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(14)), 2.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(15)), -9.0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(16)), 9.0);
}

// --- rounding modes ---------------------------------------------------------------------------

fn add_s_with_mode(mode: u32, a: f32, b: f32) -> f32 {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 0)],
        true,
        &[(1, f32b(a)), (2, f32b(b))],
        mode,
    );
    assert!(r.is_ok());
    f32::from_bits(cpu.fpr_raw(0) as u32)
}

#[test]
fn single_addition_rounds_by_the_fcr31_mode() {
    // 1 + 2^-25 is not representable: it lies between 1.0 and 1.0 + 2^-23.
    let tiny = 2f32.powi(-25);
    let up = f32::from_bits(1.0f32.to_bits() + 1);
    assert_eq!(add_s_with_mode(0, 1.0, tiny), 1.0, "nearest");
    assert_eq!(add_s_with_mode(1, 1.0, tiny), 1.0, "toward zero");
    assert_eq!(add_s_with_mode(2, 1.0, tiny), up, "toward +inf");
    assert_eq!(add_s_with_mode(3, 1.0, tiny), 1.0, "toward -inf");
    assert_eq!(
        add_s_with_mode(3, -1.0, -tiny),
        -up,
        "toward -inf, negative"
    );
}

fn cvt_w_d(funct: u32, mode: u32, x: f64) -> u32 {
    let (cpu, r) = run(&[cop1(D, 0, 1, 0, funct)], true, &[(1, f64b(x))], mode);
    assert!(r.is_ok(), "{r:?}");
    cpu.fpr_raw(0) as u32
}

#[test]
fn double_to_word_conversions() {
    // ROUND.W = 0x0C, TRUNC.W = 0x0D, CEIL.W = 0x0E, FLOOR.W = 0x0F, CVT.W = 0x24.
    assert_eq!(cvt_w_d(0x0C, 0, 2.5), 2, "round to nearest even");
    assert_eq!(cvt_w_d(0x0C, 0, 3.5), 4);
    assert_eq!(cvt_w_d(0x0D, 0, -2.7), (-2i32) as u32);
    assert_eq!(cvt_w_d(0x0E, 0, 2.1), 3);
    assert_eq!(cvt_w_d(0x0E, 0, -2.9), (-2i32) as u32);
    assert_eq!(cvt_w_d(0x0F, 0, 2.9), 2);
    assert_eq!(cvt_w_d(0x0F, 0, -2.1), (-3i32) as u32);
    for (mode, expect) in [(0, 2), (1, 2), (2, 3), (3, 2)] {
        assert_eq!(cvt_w_d(0x24, mode, 2.5), expect, "CVT.W in mode {mode}");
    }
    assert_eq!(cvt_w_d(0x24, 1, -2.5), (-2i32) as u32);
    assert_eq!(cvt_w_d(0x24, 3, -2.5), (-3i32) as u32);
}

#[test]
fn long_conversions_and_integer_to_float() {
    let (cpu, r) = run(&[cop1(D, 0, 1, 0, 0x09)], true, &[(1, f64b(-5.75))], 0);
    assert!(r.is_ok());
    assert_eq!(cpu.fpr_raw(0) as i64, -5, "TRUNC.L.D");
    let (cpu, _) = run(&[cop1(W, 0, 1, 0, 0x21)], true, &[(1, 7)], 0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(0)), 7.0, "CVT.D.W");
    let (cpu, _) = run(&[cop1(L, 0, 1, 0, 0x20)], true, &[(1, 1 << 40)], 0);
    assert_eq!(
        f32::from_bits(cpu.fpr_raw(0) as u32),
        (1u64 << 40) as f32,
        "CVT.S.L"
    );
    let (cpu, _) = run(&[cop1(S, 0, 1, 0, 0x21)], true, &[(1, f32b(0.5))], 0);
    assert_eq!(f64::from_bits(cpu.fpr_raw(0)), 0.5, "CVT.D.S");
    let (cpu, _) = run(&[cop1(D, 0, 1, 0, 0x20)], true, &[(1, f64b(0.1))], 0);
    assert_eq!(f32::from_bits(cpu.fpr_raw(0) as u32), 0.1f32, "CVT.S.D");
}

// --- compares and branches --------------------------------------------------------------------

fn compare(fmt: u32, cond: u32, a: u64, b: u64) -> (bool, Result<(), Exception>) {
    let (cpu, r) = run(
        &[cop1(fmt, 2, 1, 0, 0x30 | cond)],
        true,
        &[(1, a), (2, b)],
        0,
    );
    (cpu.fcr31() & COND != 0, r)
}

#[test]
fn compare_conditions_on_ordered_operands() {
    let (one, two) = (f64b(1.0), f64b(2.0));
    // F UN EQ UEQ OLT ULT OLE ULE
    let expect_lt = [false, false, false, false, true, true, true, true];
    for (c, e) in expect_lt.iter().enumerate() {
        assert_eq!(compare(D, c as u32, one, two).0, *e, "cond {c}, 1 vs 2");
    }
    assert!(compare(D, 2, one, one).0, "EQ");
    assert!(!compare(D, 4, one, one).0, "OLT");
    assert!(compare(D, 6, one, one).0, "OLE");
    // SF NGLE SEQ NGL LT NGE LE NGT
    assert!(!compare(D, 8, one, two).0);
    assert!(compare(D, 12, one, two).0, "LT");
    assert!(compare(D, 13, one, two).0, "NGE");
    assert!(compare(D, 15, two, two).0, "NGT 2 <= 2");
}

#[test]
fn compare_with_a_quiet_nan_is_unordered() {
    let qnan = f64b(f64::from_bits(0x7FF7_FFFF_FFFF_FFFF));
    let one = f64b(1.0);
    let (c, r) = compare(D, 1, qnan, one);
    assert!(r.is_ok());
    assert!(c, "UN is true on a NaN operand");
    let (c, r) = compare(D, 2, qnan, one);
    assert!(r.is_ok() && !c, "EQ is false, and quiet NaNs do not trap");
}

#[test]
fn bc1t_and_bc1f_branch_on_the_condition_bit() {
    // BC1T +2 words; the target skips one instruction.
    let bc1 = |tf: u32, likely: u32| (0x11 << 26) | (8 << 21) | (((likely << 1) | tf) << 16) | 2;
    let (mut cpu, mut ram) = setup(&[bc1(1, 0), 0, 0, 0], false);
    cpu.set_fcr31(COND);
    cpu.step_raw(&mut ram).unwrap();
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(
        cpu.pc(),
        BASE + 4 + 2 * 4,
        "taken: delay slot address + offset"
    );
    let (mut cpu, mut ram) = setup(&[bc1(1, 0), 0, 0, 0], false);
    cpu.step_raw(&mut ram).unwrap();
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(cpu.pc(), BASE + 8, "not taken");
    // BC1FL not taken (condition set) annuls the delay slot.
    let (mut cpu, mut ram) = setup(&[bc1(0, 1), 0, 0, 0], false);
    cpu.set_fcr31(COND);
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(cpu.pc(), BASE + 8, "annulled");
}

// --- exceptions -------------------------------------------------------------------------------

const CAUSE_I: u32 = 1 << 12;
const CAUSE_U: u32 = 1 << 13;
const CAUSE_O: u32 = 1 << 14;
const CAUSE_Z: u32 = 1 << 15;
const CAUSE_V: u32 = 1 << 16;
const CAUSE_E: u32 = 1 << 17;
const FLAG_I: u32 = 1 << 2;
const FLAG_Z: u32 = 1 << 5;
const FLAG_V: u32 = 1 << 6;
const ENABLE_Z: u32 = 1 << 10;

#[test]
fn division_by_zero_sets_the_flag_and_gives_infinity() {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 3)],
        true,
        &[(1, f32b(1.0)), (2, f32b(0.0))],
        0,
    );
    assert!(r.is_ok());
    assert_eq!(f32::from_bits(cpu.fpr_raw(0) as u32), f32::INFINITY);
    assert_eq!(cpu.fcr31() & 0x3_FFFC, CAUSE_Z | FLAG_Z);
}

#[test]
fn enabled_division_by_zero_traps_and_leaves_the_destination_alone() {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 3)],
        true,
        &[(0, 0x1234), (1, f32b(1.0)), (2, f32b(0.0))],
        ENABLE_Z,
    );
    assert_eq!(r, Err(Exception::FloatingPoint));
    assert_eq!(cpu.fpr_raw(0), 0x1234);
    assert_eq!(
        cpu.fcr31() & 0x3_FFFC,
        CAUSE_Z | ENABLE_Z,
        "cause set, flag not"
    );
}

#[test]
fn invalid_operation_gives_the_default_quiet_nan() {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 3)],
        true,
        &[(1, f32b(0.0)), (2, f32b(0.0))],
        0,
    );
    assert!(r.is_ok());
    assert_eq!(cpu.fpr_raw(0) as u32, 0x7FBF_FFFF);
    assert_eq!(cpu.fcr31() & 0x3_FFFC, CAUSE_V | FLAG_V);
}

#[test]
fn inexact_result_sets_the_inexact_flag() {
    let (cpu, _) = run(
        &[cop1(S, 2, 1, 0, 3)],
        true,
        &[(1, f32b(1.0)), (2, f32b(3.0))],
        0,
    );
    assert_eq!(cpu.fcr31() & 0x3_FFFC, CAUSE_I | FLAG_I);
}

#[test]
fn a_denormal_operand_is_an_unimplemented_operation() {
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 0)],
        true,
        &[(1, f32b(f32::from_bits(1))), (2, f32b(1.0))],
        0,
    );
    assert_eq!(r, Err(Exception::FloatingPoint));
    assert_eq!(cpu.fcr31() & 0x3_FFFC, CAUSE_E);
}

#[test]
fn flush_to_zero_turns_a_tiny_result_into_zero_with_underflow_and_inexact() {
    let tiny = f32::MIN_POSITIVE;
    let (cpu, r) = run(
        &[cop1(S, 2, 1, 0, 2)],
        true,
        &[(1, f32b(tiny)), (2, f32b(0.5))],
        FS_BIT,
    );
    assert!(r.is_ok());
    assert_eq!(cpu.fpr_raw(0) as u32, 0);
    assert_eq!(
        cpu.fcr31() & 0x3_FFFC,
        CAUSE_U | CAUSE_I | (1 << 3) | FLAG_I
    );
    let (_, r) = run(
        &[cop1(S, 2, 1, 0, 2)],
        true,
        &[(1, f32b(tiny)), (2, f32b(0.5))],
        0,
    );
    assert_eq!(r, Err(Exception::FloatingPoint), "without FS it traps");
}

#[test]
fn overflow_gives_infinity_or_the_largest_finite_by_mode() {
    let big = f32b(f32::MAX);
    for (mode, expect) in [
        (0, f32::INFINITY),
        (1, f32::MAX),
        (2, f32::INFINITY),
        (3, f32::MAX),
    ] {
        let (cpu, r) = run(&[cop1(S, 2, 1, 0, 0)], true, &[(1, big), (2, big)], mode);
        assert!(r.is_ok());
        assert_eq!(f32::from_bits(cpu.fpr_raw(0) as u32), expect, "mode {mode}");
        assert_eq!(cpu.fcr31() & (CAUSE_O | CAUSE_I), CAUSE_O | CAUSE_I);
    }
}

#[test]
fn ctc1_that_leaves_an_enabled_cause_bit_raises_the_exception() {
    let (mut cpu, mut ram) = setup(&[ctc1(1, 31)], true);
    cpu.set_gpr(1, (CAUSE_V | (1 << 11)) as u64);
    assert_eq!(cpu.step_raw(&mut ram), Err(Exception::FloatingPoint));
    assert_eq!(cpu.fcr31() & CAUSE_V, CAUSE_V, "the write still happened");
}

#[test]
fn float_exception_is_delivered_as_code_15_through_cp0() {
    let (mut cpu, mut ram) = setup(&[cop1(S, 2, 1, 0, 0)], true);
    cpu.set_fpr_raw(1, f32b(f32::from_bits(1)));
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, 15);
    assert_eq!(cpu.cp0().epc(), BASE);
}

#[test]
fn a_quiet_non_trapping_operation_leaves_its_causes_visible() {
    let (cpu, r) = run(
        &[cop1(D, 2, 1, 0, 0)],
        true,
        &[(1, f64b(-f64::MAX)), (2, f64b(-1.0))],
        0,
    );
    assert!(r.is_ok());
    assert_eq!(cpu.fcr31() & 0x3_FFFC, CAUSE_I | FLAG_I);
}

#[test]
fn fr0_arithmetic_pairs_fs_but_not_ft_and_writes_the_named_register() {
    // nemu64-test: in half mode an odd fs reads as the even register, an odd ft names its own,
    // and the result goes to fd as named.
    let (cpu, r) = run(
        &[cop1(D, 3, 0, 5, 0)],
        false,
        &[
            (0, f64b(1.0)),
            (1, f64b(100.0)),
            (2, f64b(7.0)),
            (3, f64b(2.0)),
        ],
        0,
    );
    assert!(r.is_ok());
    assert_eq!(f64::from_bits(cpu.fpr_raw(5)), 3.0, "f0 + f3");
    let (cpu, _) = run(
        &[cop1(D, 2, 1, 4, 0)],
        false,
        &[(0, f64b(1.0)), (1, f64b(100.0)), (2, f64b(7.0))],
        0,
    );
    assert_eq!(f64::from_bits(cpu.fpr_raw(4)), 8.0, "odd fs reads f0");
}

#[test]
fn mov_leaves_the_cause_bits_alone_but_arithmetic_clears_them() {
    let (cpu, _) = run(&[cop1(D, 0, 1, 2, 6)], true, &[(1, f64b(1.0))], CAUSE_V);
    assert_eq!(cpu.fcr31() & CAUSE_V, CAUSE_V, "MOV.D");
    let (cpu, _) = run(&[cop1(D, 0, 1, 2, 5)], true, &[(1, f64b(1.0))], CAUSE_V);
    assert_eq!(cpu.fcr31() & CAUSE_V, 0, "ABS.D");
}

#[test]
fn directed_rounding_of_double_operations() {
    // 1/3 in the four modes: the nearest double is below 1/3, so rounding up gives the next one.
    let third = |mode| {
        let (cpu, _) = run(
            &[cop1(D, 2, 1, 0, 3)],
            true,
            &[(1, f64b(1.0)), (2, f64b(3.0))],
            mode,
        );
        f64::from_bits(cpu.fpr_raw(0))
    };
    let down = f64::from_bits(third(1).to_bits());
    assert_eq!(third(0), down, "nearest");
    assert_eq!(third(3), down, "toward -inf");
    assert_eq!(third(2).to_bits(), down.to_bits() + 1, "toward +inf");
    // The nearest double to sqrt(2) lies above it: toward -inf is one place below, toward +inf is it.
    for (mode, delta) in [(0, 0i64), (1, -1), (2, 0), (3, -1)] {
        let (cpu, _) = run(&[cop1(D, 0, 1, 0, 4)], true, &[(1, f64b(2.0))], mode);
        assert_eq!(
            f64::from_bits(cpu.fpr_raw(0)).to_bits() as i64,
            2f64.sqrt().to_bits() as i64 + delta,
            "sqrt(2) in mode {mode}"
        );
    }
}

fn lwc1(ft: u32, base: u32, off: u32) -> u32 {
    (0x31 << 26) | (base << 21) | (ft << 16) | off
}
fn ldc1(ft: u32, base: u32, off: u32) -> u32 {
    (0x35 << 26) | (base << 21) | (ft << 16) | off
}
fn swc1(ft: u32, base: u32, off: u32) -> u32 {
    (0x39 << 26) | (base << 21) | (ft << 16) | off
}

#[test]
fn lwc1_with_an_odd_register_in_fr0_writes_the_high_half_of_the_even_one() {
    let (mut cpu, mut ram) = setup(&[lwc1(1, 4, 0)], false);
    cpu.set_gpr(4, 0xFFFF_FFFF_8000_2000);
    ram.write32(0x2000, 0xCAFE_F00D);
    cpu.set_fpr_raw(0, 0x1111_1111_2222_2222);
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(cpu.fpr_raw(0), 0xCAFE_F00D_2222_2222);
}

#[test]
fn ldc1_and_sdc1_in_fr0_use_the_even_register_of_the_pair() {
    let (mut cpu, mut ram) = setup(&[ldc1(1, 4, 0)], false);
    cpu.set_gpr(4, 0xFFFF_FFFF_8000_2000);
    ram.write32(0x2000, 0x0102_0304);
    ram.write32(0x2004, 0x0506_0708);
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(cpu.fpr_raw(0), 0x0102_0304_0506_0708);
}

#[test]
fn a_misaligned_ldc1_is_an_address_error() {
    let (mut cpu, mut ram) = setup(&[ldc1(0, 4, 4)], true);
    cpu.set_gpr(4, 0xFFFF_FFFF_8000_2000);
    assert_eq!(
        cpu.step_raw(&mut ram),
        Err(Exception::AddressError {
            vaddr: 0xFFFF_FFFF_8000_2004,
            store: false
        })
    );
}

#[test]
fn swc1_in_kernel_mode_stores_without_the_reverse_endian_swap() {
    let (mut cpu, mut ram) = setup(&[swc1(0, 4, 0)], true);
    // Through uncached kseg1, since kseg0 stores sit in the write-back data cache.
    // The reverse-endian swap is nemu64-test's `RE user mode ... + COP1` groups' to prove.
    cpu.cp0_mut().write(STATUS, (CU1 | FR) as u64);
    cpu.set_gpr(4, 0xFFFF_FFFF_A000_2000);
    cpu.set_fpr_raw(0, 0x1234_5678);
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(ram.read32(0x2000), 0x1234_5678, "kernel mode: no swap");
}

#[test]
fn reserved_bc1_conditions_and_dcfc1_dctc1_are_unimplemented_operations() {
    for word in [
        (0x11 << 26) | (8 << 21) | (4 << 16),
        cop1(3, 0, 0, 0, 0),
        cop1(7, 0, 0, 0, 0),
    ] {
        let (cpu, r) = run(&[word], true, &[], 0);
        assert_eq!(r, Err(Exception::FloatingPoint), "{word:08x}");
        assert_eq!(cpu.fcr31() & CAUSE_E, CAUSE_E);
    }
}

#[test]
fn out_of_range_float_to_integer_conversions_are_unimplemented_operations() {
    // CVT.W.D = 0x24, CVT.L.D = 0x25.
    for (funct, value) in [
        (0x24, 2147483648.0),
        (0x24, -2147483649.0),
        (0x25, 9007199254740992.0),
    ] {
        let (_, r) = run(&[cop1(D, 0, 1, 0, funct)], true, &[(1, f64b(value))], 0);
        assert_eq!(r, Err(Exception::FloatingPoint), "{funct:#x} {value}");
    }
}

#[test]
fn long_to_single_rounds_once_not_twice() {
    // 2^40 + 2^16 + 1 is just above the midpoint between two singles (their spacing is 2^17).
    let v: u64 = (1 << 40) + (1 << 16) + 1;
    let single = |mode| {
        let (cpu, r) = run(&[cop1(L, 0, 1, 0, 0x20)], true, &[(1, v)], mode);
        assert!(r.is_ok());
        cpu.fpr_raw(0) as u32
    };
    let down = ((1u64 << 40) as f32).to_bits();
    assert_eq!(single(1), down, "toward zero");
    assert_eq!(single(2), down + 1, "toward +inf");
    assert_eq!(single(0), down + 1, "nearest: above the halfway point");
    // 55 bits (2^54 + 2^30 + 1): a double drops the last 1, leaving an exact tie that rounds to even (down); the
    // single rounding must still go up.
    let v: u64 = (1 << 54) + (1 << 30) + 1;
    let (cpu, _) = run(&[cop1(L, 0, 1, 0, 0x20)], true, &[(1, v)], 0);
    assert_eq!(
        cpu.fpr_raw(0) as u32,
        ((1u64 << 54) as f32).to_bits() + 1,
        "tie broken by the lost bit"
    );
}

// --- the multiply's rounding remainder where it underflows ------------------------------------

/// nemu64-test's "MUL.D (randomized - quick)": the remainder of a product near the subnormal range
/// is below the smallest double, so the fused multiply-add reports 0. Its sign still decides the
/// rounding modes and the tininess, and is the opposite of the product's when `p` was rounded up.
#[test]
fn multiply_remainder_sign_is_exact_where_it_underflows() {
    use super::fpu::mul_error_sign;
    let min = f64::from_bits(1);
    let a = 2f64.powi(-1000);
    // exact = 2^-1074 + 2^-1126: nearest is 2^-1074, the exact product lies above it.
    let b = 2f64.powi(-74) * (1.0 + 2f64.powi(-52));
    assert_eq!(a * b, min);
    assert_eq!(mul_error_sign(a, b, a * b), min);
    // exact = 2^-1073 - 2^-1126: nearest is 2^-1073, the exact product lies below it.
    let b = 2f64.powi(-74) * (2.0 - 2f64.powi(-52));
    assert_eq!(a * b, 2.0 * min);
    assert_eq!(mul_error_sign(a, b, a * b), -min);
    // The same product negated flips the remainder with it.
    assert_eq!(mul_error_sign(-a, b, -a * b), min);
    // Below half the smallest subnormal the product rounds to zero and the remainder keeps its sign.
    assert_eq!(
        mul_error_sign(2f64.powi(-600), -(2f64.powi(-600)), -0.0),
        -min
    );
    // A normal product can have an underflowing remainder too: 2^-1000 * (1 + 2^-51 + 2^-104).
    let x = 2f64.powi(-500) * (1.0 + 2f64.powi(-52));
    assert!((x * x).is_normal());
    assert_eq!(mul_error_sign(x, x, x * x), min);
    assert_eq!(mul_error_sign(-x, x, -x * x), -min);
    // An exactly representable subnormal product has no remainder.
    assert_eq!(
        mul_error_sign(
            1.5 * 2f64.powi(-600),
            2f64.powi(-440),
            1.5 * 2f64.powi(-1040)
        ),
        0.0
    );
}

/// nemu64-test "Fire exception through CTC1 (followed by MFC1/MFC2)": the exception fires while the
/// next instruction is in the pipeline, and Cause.CE is that instruction's coprocessor.
#[test]
fn a_ctc1_exception_takes_cause_ce_from_the_instruction_after_it() {
    let ce = |next: u32| {
        let (mut cpu, mut ram) = setup(&[ctc1(1, 31), next], true);
        cpu.set_gpr(1, (CAUSE_V | (1 << 11)) as u64);
        cpu.cp0_mut().set_cause_raw(0x3000_0000);
        cpu.step(&mut ram);
        assert_eq!((cpu.cp0().cause() >> 2) & 31, 15);
        assert_eq!(cpu.cp0().epc(), BASE);
        (cpu.cp0().cause() >> 28) & 3
    };
    assert_eq!(ce(mfc1(0, 0)), 1, "MFC1");
    assert_eq!(ce(0x4800_0000), 2, "MFC2");
    assert_eq!(ce(0), 0, "NOP");
}

const SUB_S: f32 = f32::from_bits(1); // the smallest subnormal single
const SUB_D: f64 = f64::from_bits(1);

/// The cycles one COP1 operation `funct` of format `fmt` takes with F2 = `a` and F4 = `b` (raw
/// bits), exceptions disabled and FS set, as nemu64-test's COP1 timing tests run it.
fn op_cycles(fmt: u32, funct: u32, a: u64, b: u64) -> u64 {
    let (mut cpu, mut ram) = setup(&[cop1(fmt, 4, 2, 0, funct)], true);
    cpu.set_fpr_raw(2, a);
    cpu.set_fpr_raw(4, b);
    cpu.set_fcr31(FS_BIT);
    // `step_raw` gives back the instruction's own cycle when the operation traps (a NaN
    // operand), where the exception's entry would count for it.
    let trapped = cpu.step_raw(&mut ram).is_err();
    cpu.cycles() + u64::from(trapped)
}

fn s(x: f32) -> u64 {
    u64::from(x.to_bits())
}
fn d(x: f64) -> u64 {
    x.to_bits()
}

/// nemu64-test's `Timing: COP1 instruction (32 bit)` and `(64 bit)` (measured on the console): an
/// operation takes its full latency, or 2 cycles when an operand makes the result trivial.
#[test]
fn fpu_operations_take_their_cycles() {
    let (add, sub, mul, div, sqrt, abs, mov, neg) = (0, 1, 2, 3, 4, 5, 6, 7);
    let (round_w, trunc_l, ceil_w, floor_l) = (0x0C, 0x09, 0x0E, 0x0B);
    let (cvt_s, cvt_d, cvt_w, cvt_l, c_eq) = (0x20, 0x21, 0x24, 0x25, 0x32);
    let nan_s = s(f32::from_bits(0x7FBF_FFFF));
    let nan_d = d(f64::from_bits(0x7FF7_FFFF_FFFF_FFFF));
    let cases: &[(&str, u32, u32, u64, u64, u64)] = &[
        ("ADD.S", S, add, s(1.0), s(-1000.0), 3),
        ("ADD.S overflow", S, add, s(3e38), s(8e37), 3),
        ("ADD.S zero", S, add, s(-0.0), s(-1000.0), 2),
        ("ADD.S infinity", S, add, s(-1000.0), s(f32::INFINITY), 2),
        ("ADD.S NaN", S, add, s(123.0), nan_s, 2),
        ("ADD.S subnormal", S, add, s(1.1), s(SUB_S), 2),
        ("MUL.D subnormal", D, mul, d(SUB_D), d(1.1), 2),
        ("DIV.S subnormal", S, div, s(SUB_S), s(1.0), 2),
        ("ROUND.W.S subnormal", S, round_w, s(SUB_S), 0, 2),
        (
            "ROUND.W.S 2^32 is trivial",
            S,
            round_w,
            s(4294967296.0),
            0,
            2,
        ),
        (
            "ROUND.W.S below 2^32 is not",
            S,
            round_w,
            s(4294967040.0),
            0,
            5,
        ),
        (
            "ROUND.L.D 2^53 is trivial",
            D,
            0x08,
            d(9007199254740992.0),
            0,
            2,
        ),
        ("SUB.D", D, sub, d(12345678.0), d(0.55), 3),
        ("SUB.D zero", D, sub, d(0.0), d(-1000.0), 2),
        ("MUL.S", S, mul, s(123.0), s(0.66), 5),
        ("MUL.S power of two", S, mul, s(123.0), s(0.125), 2),
        ("MUL.S power of two first", S, mul, s(0.125), s(123.0), 2),
        ("MUL.S overflow", S, mul, s(f32::MAX), s(f32::MAX), 5),
        ("MUL.S underflow", S, mul, s(f32::MIN_POSITIVE), s(0.222), 2),
        ("MUL.S zero", S, mul, s(0.0), s(123.0), 2),
        ("MUL.D", D, mul, d(123.0), d(3.0), 8),
        ("MUL.D power of two", D, mul, d(123.0), d(65536.0), 2),
        ("MUL.D underflow", D, mul, d(f64::MIN_POSITIVE), d(0.222), 2),
        ("DIV.S", S, div, s(123.0), s(0.66), 29),
        (
            "DIV.S power of two is not trivial",
            S,
            div,
            s(123.0),
            s(1.0),
            29,
        ),
        ("DIV.S by zero", S, div, s(123.0), s(-0.0), 2),
        ("DIV.S infinity", S, div, s(f32::INFINITY), s(-1000.0), 2),
        ("DIV.D", D, div, d(1.0), d(123.0), 58),
        ("DIV.D NaN", D, div, d(123.0), nan_d, 2),
        ("SQRT.S", S, sqrt, s(f32::MAX), 0, 29),
        ("SQRT.S negative", S, sqrt, s(-123.0), 0, 2),
        ("SQRT.D", D, sqrt, d(16.0), 0, 58),
        ("SQRT.D zero", D, sqrt, d(-0.0), 0, 2),
        ("ABS.S", S, abs, s(-123.0), 0, 1),
        ("MOV.D", D, mov, d(123.0), 0, 1),
        ("NEG.S", S, neg, s(f32::INFINITY), 0, 1),
        ("C.EQ.D", D, c_eq, d(1.0), d(1.0), 1),
        ("ROUND.W.S", S, round_w, s(123.15), 0, 5),
        ("ROUND.W.S zero is not trivial", S, round_w, s(0.0), 0, 5),
        ("CEIL.W.D", D, ceil_w, d(-123.15), 0, 5),
        ("TRUNC.L.S", S, trunc_l, s(100.0), 0, 5),
        ("FLOOR.L.D", D, floor_l, d(-15.0), 0, 5),
        ("CVT.W.D", D, cvt_w, d(0.0), 0, 5),
        ("CVT.L.S", S, cvt_l, s(-1.5), 0, 5),
        ("CVT.D.S", S, cvt_d, s(0.1111), 0, 1),
        ("CVT.S.D", D, cvt_s, d(f64::MAX), 0, 2),
        ("CVT.S.W", W, cvt_s, 1234567891, 0, 5),
        ("CVT.S.W zero", W, cvt_s, 0, 0, 2),
        ("CVT.D.L", L, cvt_d, (-2i64) as u64, 0, 5),
        ("CVT.D.L zero", L, cvt_d, 0, 0, 2),
    ];
    for &(name, fmt, funct, a, b, cycles) in cases {
        assert_eq!(op_cycles(fmt, funct, a, b), cycles, "{name}");
    }
}

/// nemu64-test's COP1 timing rows with exceptions on: a DIV.S whose inexact exception is enabled
/// still spends its 29 cycles before the exception is taken (`DIV.S (inexact)`: 29 plus the
/// entry), and one trapped on a trivial operand only its 2.
#[test]
fn an_fpu_exception_keeps_the_operations_cycles() {
    const ENABLE_I: u32 = 1 << 7;
    let div = cop1(S, 4, 2, 0, 3);
    for (a, b, cycles) in [(0.123_456_79f32, 10.1f32, 29), (15.0, 0.0, 2)] {
        let (mut cpu, mut ram) = setup(&[div], true);
        cpu.set_fpr_raw(2, s(a));
        cpu.set_fpr_raw(4, s(b));
        cpu.set_fcr31(FS_BIT | ENABLE_I | ENABLE_Z);
        cpu.step(&mut ram);
        assert_eq!((cpu.cp0().cause() >> 2) & 31, 15, "{a}/{b} traps");
        // The exception's entry (5 cycles, nr-99pa.10.6) takes the place of the instruction's own
        // cycle: nemu64-test's rows are the operation plus 5, the last of them its own MFC0.
        assert_eq!(cpu.cycles(), cycles - 1 + 5, "{a}/{b}");
    }
}

/// nemu64-test's `Timing: COP1 register dependency` (measured on the console): a COP1 operation
/// whose fs or ft field names the register the operation just before it wrote waits one cycle,
/// even an ft a one-operand operation does not read. MTC1 and DMTC1 never make it wait.
#[test]
fn a_cop1_op_reading_the_previous_ops_result_waits_one_cycle() {
    let (add, sqrt, mov) = (0, 4, 6);
    let first = cop1(S, 4, 2, 0, add); // F0 = F2 + F4: 3 cycles
    let cases: &[(&str, u32, u32, u64)] = &[
        ("no dependency", first, cop1(S, 4, 2, 6, add), 6),
        ("same destination", first, cop1(S, 4, 2, 0, add), 6),
        ("ft", first, cop1(S, 0, 2, 6, add), 7),
        ("fs", first, cop1(S, 4, 0, 6, add), 7),
        ("compare after", first, cop1(S, 4, 0, 0, 0x30), 5),
        (
            "ft of a one-operand op",
            cop1(S, 0, 2, 0, mov),
            cop1(S, 0, 2, 6, mov),
            3,
        ),
        (
            "ft != 0 of a one-operand op",
            cop1(S, 0, 2, 0, mov),
            cop1(S, 2, 2, 6, mov),
            2,
        ),
        (
            "SQRT reading its result",
            cop1(S, 0, 2, 0, sqrt),
            cop1(S, 0, 0, 6, sqrt),
            59,
        ),
        ("MTC1 never", mtc1(4, 0), cop1(S, 0, 2, 6, add), 4),
        ("DMTC1 never", dmtc1(4, 0), cop1(S, 4, 0, 6, add), 4),
    ];
    // R4 holds 0.55, which MTC1 and DMTC1 move into F0.
    let cycles_of = |program: &[u32]| {
        let (mut cpu, mut ram) = setup(program, true);
        cpu.set_gpr(4, s(0.55));
        cpu.set_fpr_raw(2, s(12345678.0));
        cpu.set_fpr_raw(4, s(0.55));
        cpu.set_fcr31(FS_BIT);
        for _ in program {
            cpu.step_raw(&mut ram).unwrap();
        }
        cpu.cycles()
    };
    for &(name, one, two, cycles) in cases {
        assert_eq!(cycles_of(&[one, two]), cycles, "{name}");
    }
    // Only the very next instruction waits: 3 + 1 (the NOP) + 3.
    assert_eq!(cycles_of(&[first, 0, cop1(S, 4, 0, 6, add)]), 7);
}
