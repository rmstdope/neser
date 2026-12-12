//! White-box tests of the integer core, written against the MIPS III / VR4300 instruction
//! definitions (n64brew `VR4300`).

use super::{Exception, Vr4300};
use crate::n64::bus::Bus;

const BASE: u64 = 0xFFFF_FFFF_8000_1000;

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read32(&mut self, addr: u32) -> u32 {
        let a = addr as usize;
        u32::from_be_bytes(self.0[a..a + 4].try_into().unwrap())
    }
    fn write32(&mut self, addr: u32, value: u32) {
        let a = addr as usize;
        self.0[a..a + 4].copy_from_slice(&value.to_be_bytes());
    }
}

fn r(op: u32, rs: u32, rt: u32, rd: u32, sa: u32, funct: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | funct
}
fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
}

/// A CPU at BASE with `program` loaded there, and 64 KiB of RAM.
fn setup(program: &[u32]) -> (Vr4300, Ram) {
    let mut ram = Ram(vec![0; 0x10000]);
    for (n, w) in program.iter().enumerate() {
        ram.write32(0x1000 + 4 * n as u32, *w);
    }
    let mut cpu = Vr4300::new();
    cpu.reset_to(BASE);
    cpu.warm_icache(&mut ram);
    (cpu, ram)
}

fn run(program: &[u32], steps: usize, init: &[(usize, u64)]) -> (Vr4300, Ram) {
    let (mut cpu, mut ram) = setup(program);
    for &(n, v) in init {
        cpu.set_gpr(n, v);
    }
    for _ in 0..steps {
        cpu.step_raw(&mut ram).unwrap();
    }
    (cpu, ram)
}

fn one(word: u32, init: &[(usize, u64)]) -> Result<Vr4300, Exception> {
    let (mut cpu, mut ram) = setup(&[word]);
    for &(n, v) in init {
        cpu.set_gpr(n, v);
    }
    cpu.step_raw(&mut ram).map(|_| cpu)
}

#[test]
fn r0_is_always_zero() {
    let (cpu, _) = run(&[i(0x09, 0, 0, 5)], 1, &[]);
    assert_eq!(cpu.gpr(0), 0);
}

#[test]
fn lui_sign_extends_to_64_bits() {
    let (cpu, _) = run(&[i(0x0F, 0, 1, 0x8000)], 1, &[]);
    assert_eq!(cpu.gpr(1), 0xFFFF_FFFF_8000_0000);
}

#[test]
fn addiu_wraps_and_sign_extends_the_32_bit_result() {
    let (cpu, _) = run(&[i(0x09, 1, 2, 1)], 1, &[(1, 0x7FFF_FFFF)]);
    assert_eq!(cpu.gpr(2), 0xFFFF_FFFF_8000_0000);
}

#[test]
fn addi_overflow_reports_and_writes_nothing() {
    let e = one(i(0x08, 1, 2, 1), &[(1, 0x7FFF_FFFF), (2, 7)]);
    assert_eq!(e.unwrap_err(), Exception::Overflow);
}

#[test]
fn daddi_overflows_at_64_bits_only() {
    assert_eq!(
        one(i(0x18, 1, 2, 1), &[(1, i64::MAX as u64)]).unwrap_err(),
        Exception::Overflow
    );
    let cpu = one(i(0x18, 1, 2, 1), &[(1, 0x7FFF_FFFF)]).unwrap();
    assert_eq!(cpu.gpr(2), 0x8000_0000);
}

#[test]
fn add_sub_and_their_unsigned_forms() {
    let add = r(0, 1, 2, 3, 0, 0x20);
    assert_eq!(
        one(add, &[(1, 0x7FFF_FFFF), (2, 1)]).unwrap_err(),
        Exception::Overflow
    );
    assert_eq!(one(add, &[(1, 5), (2, 6)]).unwrap().gpr(3), 11);
    let addu = r(0, 1, 2, 3, 0, 0x21);
    assert_eq!(
        one(addu, &[(1, 0x7FFF_FFFF), (2, 1)]).unwrap().gpr(3),
        0xFFFF_FFFF_8000_0000
    );
    let sub = r(0, 1, 2, 3, 0, 0x22);
    assert_eq!(
        one(sub, &[(1, 0xFFFF_FFFF_8000_0000), (2, 1)]).unwrap_err(),
        Exception::Overflow
    );
    let subu = r(0, 1, 2, 3, 0, 0x23);
    assert_eq!(one(subu, &[(1, 0), (2, 1)]).unwrap().gpr(3), u64::MAX);
    let dadd = r(0, 1, 2, 3, 0, 0x2C);
    assert_eq!(
        one(dadd, &[(1, i64::MAX as u64), (2, 1)]).unwrap_err(),
        Exception::Overflow
    );
    let daddu = r(0, 1, 2, 3, 0, 0x2D);
    assert_eq!(one(daddu, &[(1, u64::MAX), (2, 2)]).unwrap().gpr(3), 1);
    let dsub = r(0, 1, 2, 3, 0, 0x2E);
    assert_eq!(
        one(dsub, &[(1, i64::MIN as u64), (2, 1)]).unwrap_err(),
        Exception::Overflow
    );
    let dsubu = r(0, 1, 2, 3, 0, 0x2F);
    assert_eq!(one(dsubu, &[(1, 0), (2, 1)]).unwrap().gpr(3), u64::MAX);
}

#[test]
fn logical_and_set_on_less_than() {
    assert_eq!(
        one(i(0x0C, 1, 2, 0xFFFF), &[(1, u64::MAX)]).unwrap().gpr(2),
        0xFFFF
    );
    assert_eq!(
        one(i(0x0D, 1, 2, 0x8000), &[(1, 1)]).unwrap().gpr(2),
        0x8001
    );
    assert_eq!(
        one(i(0x0E, 1, 2, 0xFFFF), &[(1, 0xFF)]).unwrap().gpr(2),
        0xFF00
    );
    assert_eq!(
        one(r(0, 1, 2, 3, 0, 0x27), &[(1, 0xF0), (2, 0x0F)])
            .unwrap()
            .gpr(3),
        !0xFFu64
    );
    // SLTI compares signed against the sign-extended immediate; SLTIU compares that unsigned.
    assert_eq!(
        one(i(0x0A, 1, 2, 0xFFFF), &[(1, u64::MAX - 1)])
            .unwrap()
            .gpr(2),
        1
    );
    assert_eq!(one(i(0x0B, 1, 2, 0xFFFF), &[(1, 5)]).unwrap().gpr(2), 1);
    assert_eq!(
        one(r(0, 1, 2, 3, 0, 0x2A), &[(1, 1), (2, u64::MAX)])
            .unwrap()
            .gpr(3),
        0
    );
    assert_eq!(
        one(r(0, 1, 2, 3, 0, 0x2B), &[(1, 1), (2, u64::MAX)])
            .unwrap()
            .gpr(3),
        1
    );
}

#[test]
fn shifts_32_bit_sign_extend_and_64_bit_do_not() {
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x00), &[(1, 0x0800_0000)])
            .unwrap()
            .gpr(2),
        0xFFFF_FFFF_8000_0000
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x02), &[(1, 0xFFFF_FFFF_F000_0000)])
            .unwrap()
            .gpr(2),
        0x0F00_0000
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x03), &[(1, 0xFFFF_FFFF_8000_0000)])
            .unwrap()
            .gpr(2),
        0xFFFF_FFFF_F800_0000
    );
    // SRA shifts the whole 64-bit register and keeps the low word (nemu64-test, SRA with a
    // register whose upper half is not the sign extension of the lower).
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x03), &[(1, 0x8000_0000)])
            .unwrap()
            .gpr(2),
        0x0800_0000
    );
    assert_eq!(
        one(r(0, 3, 1, 2, 0, 0x04), &[(1, 1), (3, 33)])
            .unwrap()
            .gpr(2),
        2
    );
    assert_eq!(one(r(0, 0, 1, 2, 4, 0x38), &[(1, 1)]).unwrap().gpr(2), 16);
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x3C), &[(1, 1)]).unwrap().gpr(2),
        1 << 36
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x3A), &[(1, 1 << 63)]).unwrap().gpr(2),
        1 << 59
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x3E), &[(1, 1 << 63)]).unwrap().gpr(2),
        1 << 27
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x3B), &[(1, 1 << 63)]).unwrap().gpr(2),
        0xF800_0000_0000_0000
    );
    assert_eq!(
        one(r(0, 0, 1, 2, 4, 0x3F), &[(1, 1 << 63)]).unwrap().gpr(2),
        0xFFFF_FFFF_F800_0000
    );
    assert_eq!(
        one(r(0, 3, 1, 2, 0, 0x14), &[(1, 1), (3, 65)])
            .unwrap()
            .gpr(2),
        2
    );
}

#[test]
fn mult_and_div_family_fill_hi_and_lo() {
    let c = one(
        r(0, 1, 2, 0, 0, 0x18),
        &[(1, 0xFFFF_FFFF_FFFF_FFFF), (2, 2)],
    )
    .unwrap();
    assert_eq!((c.hi(), c.lo()), (u64::MAX, 0xFFFF_FFFF_FFFF_FFFE));
    let c = one(
        r(0, 1, 2, 0, 0, 0x19),
        &[(1, 0xFFFF_FFFF), (2, 0xFFFF_FFFF)],
    )
    .unwrap();
    assert_eq!((c.hi(), c.lo()), (0xFFFF_FFFF_FFFF_FFFE, 1));
    let c = one(r(0, 1, 2, 0, 0, 0x1C), &[(1, u64::MAX), (2, u64::MAX)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (0, 1));
    let c = one(r(0, 1, 2, 0, 0, 0x1D), &[(1, u64::MAX), (2, u64::MAX)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (u64::MAX - 1, 1));
    let c = one(r(0, 1, 2, 0, 0, 0x1A), &[(1, (-7i64) as u64), (2, 2)]).unwrap();
    assert_eq!((c.hi() as i64, c.lo() as i64), (-1, -3));
    let c = one(r(0, 1, 2, 0, 0, 0x1B), &[(1, 7), (2, 2)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (1, 3));
    let c = one(r(0, 1, 2, 0, 0, 0x1E), &[(1, (-7i64) as u64), (2, 2)]).unwrap();
    assert_eq!((c.hi() as i64, c.lo() as i64), (-1, -3));
    let c = one(r(0, 1, 2, 0, 0, 0x1F), &[(1, u64::MAX), (2, 2)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (1, u64::MAX / 2));
}

#[test]
fn mult_takes_rs_whole_and_rt_as_its_low_35_bits_sign_extended() {
    // Expected values are the console's, from nemu64-test's MULT cases.
    let mult = |rs: u64, rt: u64| {
        let c = one(r(0, 1, 2, 0, 0, 0x18), &[(1, rs), (2, rt)]).unwrap();
        (c.hi(), c.lo())
    };
    assert_eq!(mult(0xF_0000_0000, 0x10), (0xF0, 0));
    assert_eq!(mult(0xFFFF_FFFF, 0x10), (0xF, 0xFFFF_FFFF_FFFF_FFF0));
    assert_eq!(
        mult(0x10, 0xEE_FFFF_FFFF),
        (u64::MAX - 0x10, 0xFFFF_FFFF_FFFF_FFF0)
    );
    assert_eq!(mult(1, 0x4_0000_0000), (0xFFFF_FFFF_FFFF_FFFC, 0));
    assert_eq!(mult(1, 0x8_0000_0000), (0, 0));
    assert_eq!(mult(0x12334, 0xFF0_1234_5678), (0x14B5, 0x30EB_F860));
}

#[test]
fn division_edge_cases_do_not_trap() {
    // Divide by zero: LO is -1 (or 1 for a negative dividend of a signed divide), HI the dividend.
    let c = one(r(0, 1, 2, 0, 0, 0x1A), &[(1, 5), (2, 0)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (5, u64::MAX));
    let c = one(r(0, 1, 2, 0, 0, 0x1A), &[(1, (-5i64) as u64), (2, 0)]).unwrap();
    assert_eq!((c.hi() as i64, c.lo()), (-5, 1));
    let c = one(r(0, 1, 2, 0, 0, 0x1B), &[(1, 5), (2, 0)]).unwrap();
    assert_eq!((c.hi(), c.lo()), (5, u64::MAX));
    // The most negative value over -1.
    let c = one(
        r(0, 1, 2, 0, 0, 0x1A),
        &[(1, 0xFFFF_FFFF_8000_0000), (2, u64::MAX)],
    )
    .unwrap();
    assert_eq!((c.hi(), c.lo()), (0, 0xFFFF_FFFF_8000_0000));
    let c = one(
        r(0, 1, 2, 0, 0, 0x1E),
        &[(1, i64::MIN as u64), (2, u64::MAX)],
    )
    .unwrap();
    assert_eq!((c.hi(), c.lo()), (0, i64::MIN as u64));
}

#[test]
fn hi_lo_moves() {
    let (cpu, _) = run(
        &[
            r(0, 1, 0, 0, 0, 0x11),
            r(0, 2, 0, 0, 0, 0x13),
            r(0, 0, 0, 3, 0, 0x10),
            r(0, 0, 0, 4, 0, 0x12),
        ],
        4,
        &[(1, 11), (2, 22)],
    );
    assert_eq!((cpu.gpr(3), cpu.gpr(4)), (11, 22));
}

#[test]
fn branch_runs_its_delay_slot_then_jumps() {
    // beq r0,r0,+2 ; addiu r1,r1,1 (delay) ; addiu r2,r2,1 (skipped) ; addiu r3,r3,1 (target)
    let (cpu, _) = run(
        &[i(4, 0, 0, 2), i(9, 1, 1, 1), i(9, 2, 2, 1), i(9, 3, 3, 1)],
        3,
        &[],
    );
    assert_eq!((cpu.gpr(1), cpu.gpr(2), cpu.gpr(3)), (1, 0, 1));
}

#[test]
fn untaken_branch_still_runs_its_delay_slot_but_likely_annuls_it() {
    let (cpu, _) = run(&[i(5, 0, 0, 5), i(9, 1, 1, 1), i(9, 2, 2, 1)], 3, &[]);
    assert_eq!((cpu.gpr(1), cpu.gpr(2)), (1, 1));
    // bnel r0,r0 is not taken: the delay slot is skipped.
    let (cpu, _) = run(&[i(0x15, 0, 0, 5), i(9, 1, 1, 1), i(9, 2, 2, 1)], 2, &[]);
    assert_eq!((cpu.gpr(1), cpu.gpr(2)), (0, 1));
    // beql taken: the delay slot runs.
    let (cpu, _) = run(
        &[
            i(0x14, 0, 0, 2),
            i(9, 1, 1, 1),
            i(9, 2, 2, 1),
            i(9, 3, 3, 1),
        ],
        3,
        &[],
    );
    assert_eq!((cpu.gpr(1), cpu.gpr(2), cpu.gpr(3)), (1, 0, 1));
}

#[test]
fn conditional_branches_compare_all_64_bits() {
    // 0x1_0000_0000 is zero in its low 32 bits but not zero.
    let taken = |op: u32, rs_val: u64| {
        let (cpu, _) = run(&[i(op, 1, 0, 2), 0, i(9, 2, 2, 1)], 2, &[(1, rs_val)]);
        cpu.pc() == BASE + 12
    };
    assert!(!taken(6, 1 << 32)); // blez
    assert!(taken(7, 1 << 32)); // bgtz
    assert!(taken(6, u64::MAX)); // blez on -1
    assert!(!taken(7, u64::MAX));
}

#[test]
fn regimm_branches_and_links() {
    // bltzal r1: always writes the return address, branches when negative.
    let cpu = one(i(1, 1, 0x10, 4), &[(1, u64::MAX)]).unwrap();
    assert_eq!(cpu.gpr(31), BASE + 8);
    assert_eq!(cpu.next_pc(), BASE + 4 + 16);
    let cpu = one(i(1, 1, 0x11, 4), &[(1, u64::MAX)]).unwrap();
    assert_eq!(cpu.gpr(31), BASE + 8);
    assert_eq!(cpu.next_pc(), BASE + 8);
    // bgezall not taken annuls the slot.
    let cpu = one(i(1, 1, 0x13, 4), &[(1, u64::MAX)]).unwrap();
    assert_eq!(cpu.pc(), BASE + 8);
}

#[test]
fn jumps_use_the_delay_slot_pc_region() {
    let cpu = one((2 << 26) | 0x40, &[]).unwrap();
    assert_eq!(cpu.next_pc(), (BASE + 4) & !0x0FFF_FFFF | 0x100);
    let cpu = one((3 << 26) | 0x40, &[]).unwrap();
    assert_eq!(cpu.gpr(31), BASE + 8);
    let cpu = one(r(0, 1, 0, 0, 0, 0x08), &[(1, 0xFFFF_FFFF_8000_2000)]).unwrap();
    assert_eq!(cpu.next_pc(), 0xFFFF_FFFF_8000_2000);
    let cpu = one(r(0, 1, 0, 5, 0, 0x09), &[(1, 0xFFFF_FFFF_8000_2000)]).unwrap();
    assert_eq!(
        (cpu.gpr(5), cpu.next_pc()),
        (BASE + 8, 0xFFFF_FFFF_8000_2000)
    );
}

#[test]
fn the_delay_slot_flag_covers_exactly_the_slot() {
    let (mut cpu, mut ram) = setup(&[i(4, 0, 0, 1), 0, 0]);
    cpu.step_raw(&mut ram).unwrap();
    assert!(cpu.in_delay_slot());
    cpu.step_raw(&mut ram).unwrap();
    assert!(!cpu.in_delay_slot());
}

#[test]
fn traps_fire_on_their_condition() {
    assert_eq!(
        one(r(0, 1, 2, 0, 0, 0x34), &[(1, 3), (2, 3)]).unwrap_err(),
        Exception::Trap
    );
    assert!(one(r(0, 1, 2, 0, 0, 0x34), &[(1, 3), (2, 4)]).is_ok());
    assert_eq!(
        one(r(0, 1, 2, 0, 0, 0x36), &[(1, 3), (2, 4)]).unwrap_err(),
        Exception::Trap
    );
    assert_eq!(
        one(r(0, 1, 2, 0, 0, 0x32), &[(1, u64::MAX), (2, 0)]).unwrap_err(),
        Exception::Trap
    );
    assert!(one(r(0, 1, 2, 0, 0, 0x33), &[(1, u64::MAX), (2, 0)]).is_ok());
    assert_eq!(
        one(i(1, 1, 0x0C, 7), &[(1, 7)]).unwrap_err(),
        Exception::Trap
    );
    assert_eq!(
        one(i(1, 1, 0x0E, 7), &[(1, 8)]).unwrap_err(),
        Exception::Trap
    );
    assert_eq!(
        one(i(1, 1, 0x08, 0), &[(1, 0)]).unwrap_err(),
        Exception::Trap
    );
}

#[test]
fn syscall_break_and_unknown_opcodes_report() {
    assert_eq!(
        one(r(0, 0, 0, 0, 0, 0x0C), &[]).unwrap_err(),
        Exception::Syscall
    );
    assert_eq!(
        one(r(0, 0, 0, 0, 0, 0x0D), &[]).unwrap_err(),
        Exception::Break
    );
    assert_eq!(
        one(0x4C00_0000, &[]).unwrap_err(),
        Exception::ReservedInstruction
    );
}

#[test]
fn a_failed_instruction_leaves_pc_and_registers_alone() {
    let (mut cpu, mut ram) = setup(&[i(0x08, 1, 2, 1)]);
    cpu.set_gpr(1, 0x7FFF_FFFF);
    let _ = cpu.step_raw(&mut ram);
    assert_eq!((cpu.pc(), cpu.gpr(2), cpu.cycles()), (BASE, 0, 0));
}

#[test]
fn loads_extend_by_width_and_signedness() {
    let mut ram = Ram(vec![0; 0x10000]);
    ram.write32(0x2000, 0x8180_7F01);
    ram.write32(0x2004, 0xFEDC_BA98);
    let base = 0xFFFF_FFFF_A000_2000u64;
    let load = |op: u32, off: u32| {
        let (mut cpu, mut r2) = setup(&[i(op, 1, 2, off)]);
        r2.0[0x2000..0x2008].copy_from_slice(&ram.0[0x2000..0x2008]);
        cpu.set_gpr(1, base);
        cpu.step_raw(&mut r2).map(|_| cpu.gpr(2))
    };
    assert_eq!(load(0x20, 0).unwrap(), 0xFFFF_FFFF_FFFF_FF81); // lb
    assert_eq!(load(0x24, 0).unwrap(), 0x81); // lbu
    assert_eq!(load(0x20, 3).unwrap(), 1);
    assert_eq!(load(0x21, 0).unwrap(), 0xFFFF_FFFF_FFFF_8180); // lh
    assert_eq!(load(0x25, 2).unwrap(), 0x7F01); // lhu
    assert_eq!(load(0x23, 0).unwrap(), 0xFFFF_FFFF_8180_7F01); // lw
    assert_eq!(load(0x27, 0).unwrap(), 0x8180_7F01); // lwu
    assert_eq!(load(0x37, 0).unwrap(), 0x8180_7F01_FEDC_BA98); // ld
}

#[test]
fn misaligned_accesses_are_address_errors() {
    let vaddr = 0xFFFF_FFFF_8000_2001u64;
    let e = one(i(0x23, 1, 2, 0), &[(1, vaddr)]).unwrap_err();
    assert_eq!(
        e,
        Exception::AddressError {
            vaddr,
            store: false
        }
    );
    let e = one(i(0x2B, 1, 2, 0), &[(1, vaddr)]).unwrap_err();
    assert_eq!(e, Exception::AddressError { vaddr, store: true });
    assert!(one(i(0x37, 1, 2, 0), &[(1, 0xFFFF_FFFF_8000_2004)]).is_err());
    assert!(one(i(0x21, 1, 2, 0), &[(1, vaddr)]).is_err());
    // A misaligned fetch.
    let (mut cpu, mut ram) = setup(&[]);
    cpu.reset_to(BASE + 2);
    assert!(matches!(
        cpu.step_raw(&mut ram),
        Err(Exception::AddressError { .. })
    ));
}

#[test]
fn addresses_outside_kseg0_and_kseg1_are_left_to_the_tlb() {
    let e = one(i(0x23, 1, 2, 0), &[(1, 0x2000)]).unwrap_err();
    assert_eq!(
        e,
        Exception::TlbMiss {
            vaddr: 0x2000,
            store: false,
            xtlb: false
        }
    );
    assert!(one(i(0x23, 1, 2, 0), &[(1, 0xFFFF_FFFF_A000_2000)]).is_ok());
    // A 64-bit address that is not the sign extension of a 32-bit one.
    assert!(one(i(0x23, 1, 2, 0), &[(1, 0x0000_0001_8000_2000)]).is_err());
}

#[test]
fn stores_write_big_endian() {
    let (cpu, mut ram) = run(
        &[
            i(0x29, 1, 2, 0),
            i(0x28, 1, 2, 3),
            i(0x2B, 1, 3, 4),
            i(0x3F, 1, 3, 8),
        ],
        4,
        &[
            (1, 0xFFFF_FFFF_A000_2000),
            (2, 0xAABB_CCDD),
            (3, 0x1122_3344_5566_7788),
        ],
    );
    let _ = cpu;
    assert_eq!(ram.read32(0x2000), 0xCCDD_00DD);
    assert_eq!(ram.read32(0x2004), 0x5566_7788);
    assert_eq!(ram.read64(0x2008), 0x1122_3344_5566_7788);
}

#[test]
fn unaligned_word_loads_and_stores() {
    let base = 0xFFFF_FFFF_A000_2000u64;
    let mut ram = Ram(vec![0; 0x10000]);
    ram.write32(0x2000, 0x0102_0304);
    ram.write32(0x2004, 0x0506_0708);
    let exec = |word: u32, rt: u64, ram: &mut Ram| {
        ram.write32(0x1000, word);
        let mut cpu = Vr4300::new();
        cpu.reset_to(BASE);
        cpu.set_gpr(1, base);
        cpu.set_gpr(2, rt);
        cpu.step_raw(ram).unwrap();
        cpu.gpr(2)
    };
    // lwl rt,1(base) fills the high bytes from 02 03 04, keeps rt's low byte.
    assert_eq!(
        exec(i(0x22, 1, 2, 1), 0xFFFF_FFFF_AABB_CCDD, &mut ram),
        0x0203_04DD
    );
    // lwr rt,2(base) fills the low bytes from 01 02 03, keeps rt's high byte and, being a partial
    // word, its upper half (nemu64-test "Loads from 32 bit address ... LWR result").
    assert_eq!(exec(i(0x26, 1, 2, 2), 0xAABB_CCDD, &mut ram), 0xAA01_0203);
    assert_eq!(
        exec(i(0x26, 1, 2, 2), 0xBEEF_0000_AABB_CCDD, &mut ram),
        0xBEEF_0000_AA01_0203
    );
    // lwr at offset 3 loads the whole word.
    assert_eq!(exec(i(0x26, 1, 2, 3), 0, &mut ram), 0x0102_0304);
    // swl rt,1(base) stores the high three bytes of rt at 1..3.
    exec(i(0x2A, 1, 2, 1), 0x1122_3344, &mut ram);
    assert_eq!(ram.read32(0x2000), 0x0111_2233);
    // swr rt,2(base) stores the low three bytes... of rt at 0..2.
    ram.write32(0x2000, 0x0102_0304);
    exec(i(0x2E, 1, 2, 2), 0x1122_3344, &mut ram);
    assert_eq!(ram.read32(0x2000), 0x2233_4404);
}

#[test]
fn unaligned_doubleword_loads_and_stores() {
    let base = 0xFFFF_FFFF_A000_2000u64;
    let mut ram = Ram(vec![0; 0x10000]);
    ram.write64(0x2000, 0x0102_0304_0506_0708);
    let exec = |word: u32, rt: u64, ram: &mut Ram| {
        ram.write32(0x1000, word);
        let mut cpu = Vr4300::new();
        cpu.reset_to(BASE);
        cpu.set_gpr(1, base);
        cpu.set_gpr(2, rt);
        cpu.step_raw(ram).unwrap();
        cpu.gpr(2)
    };
    assert_eq!(
        exec(i(0x1A, 1, 2, 3), 0xAAAA_AAAA_AAAA_AAAA, &mut ram),
        0x0405_0607_08AA_AAAA
    );
    assert_eq!(
        exec(i(0x1B, 1, 2, 4), 0xAAAA_AAAA_AAAA_AAAA, &mut ram),
        0xAAAA_AA01_0203_0405
    );
    assert_eq!(exec(i(0x1B, 1, 2, 7), 0, &mut ram), 0x0102_0304_0506_0708);
    exec(i(0x2C, 1, 2, 2), 0x1122_3344_5566_7788, &mut ram);
    assert_eq!(ram.read64(0x2000), 0x0102_1122_3344_5566);
    ram.write64(0x2000, 0x0102_0304_0506_0708);
    exec(i(0x2D, 1, 2, 5), 0x1122_3344_5566_7788, &mut ram);
    assert_eq!(ram.read64(0x2000), 0x3344_5566_7788_0708);
}

#[test]
fn linked_load_store_conditional() {
    let a = 0xFFFF_FFFF_A000_2000u64;
    let (cpu, mut ram) = run(
        &[i(0x30, 1, 2, 0), i(0x38, 1, 3, 0), i(0x38, 1, 4, 0)],
        3,
        &[(1, a), (3, 0x55)],
    );
    // SC does not clear the LLbit, so both SCs succeed (nemu64-test).
    assert_eq!((cpu.gpr(3), cpu.gpr(4)), (1, 1));
    // ... and the second stores r4, which is 0.
    assert_eq!(ram.read32(0x2000), 0);
    let (cpu, mut ram) = run(
        &[i(0x34, 1, 2, 0), i(0x3C, 1, 3, 0)],
        2,
        &[(1, a), (3, 0x1234_5678_9ABC_DEF0)],
    );
    assert_eq!(cpu.gpr(3), 1);
    assert_eq!(ram.read64(0x2000), 0x1234_5678_9ABC_DEF0);
    // SC without a preceding LL fails and does not store.
    let (cpu, mut ram) = run(&[i(0x38, 1, 3, 0)], 1, &[(1, a), (3, 9)]);
    assert_eq!(cpu.gpr(3), 0);
    assert_eq!(ram.read32(0x2000), 0);
}

#[test]
fn cache_only_checks_alignment_and_sync_is_a_no_op() {
    assert!(one(i(0x2F, 1, 0, 0), &[(1, 0xFFFF_FFFF_8000_2000)]).is_ok());
    assert_eq!(
        one(i(0x2F, 1, 0, 0), &[(1, 0xFFFF_FFFF_8000_2001)]).err(),
        Some(Exception::AddressError {
            vaddr: 0xFFFF_FFFF_8000_2001,
            store: false
        })
    );
    assert!(one(r(0, 0, 0, 0, 0, 0x0F), &[]).is_ok());
}

#[test]
fn a_misaligned_fetch_outside_kseg0_is_an_address_error_not_a_tlb_miss() {
    let (mut cpu, mut ram) = setup(&[]);
    cpu.reset_to(0x2002);
    assert_eq!(
        cpu.step_raw(&mut ram).unwrap_err(),
        Exception::AddressError {
            vaddr: 0x2002,
            store: false
        }
    );
}

/// Whether the branch `word` (offset 4) is taken, given rs.
fn branches(word: u32, rs_val: u64) -> bool {
    let cpu = one(word, &[(1, rs_val)]).unwrap();
    cpu.next_pc() == BASE + 4 + 16
}

#[test]
fn every_branch_condition_matches_its_definition() {
    let (neg, zero, pos) = (u64::MAX, 0u64, 1u64);
    // (opcode or REGIMM rt, taken for negative, zero, positive)
    let plain: [(u32, [bool; 3]); 4] = [
        (6, [true, true, false]),
        (7, [false, false, true]),
        (0x16, [true, true, false]),
        (0x17, [false, false, true]),
    ];
    for (op, want) in plain {
        for (k, v) in [neg, zero, pos].into_iter().enumerate() {
            assert_eq!(branches(i(op, 1, 0, 4), v), want[k], "op {op:#x} rs {v:#x}");
        }
    }
    let regimm: [(u32, [bool; 3]); 8] = [
        (0x00, [true, false, false]),
        (0x01, [false, true, true]),
        (0x02, [true, false, false]),
        (0x03, [false, true, true]),
        (0x10, [true, false, false]),
        (0x11, [false, true, true]),
        (0x12, [true, false, false]),
        (0x13, [false, true, true]),
    ];
    for (rt, want) in regimm {
        for (k, v) in [neg, zero, pos].into_iter().enumerate() {
            assert_eq!(
                branches(i(1, 1, rt, 4), v),
                want[k],
                "regimm {rt:#x} rs {v:#x}"
            );
        }
    }
}

#[test]
fn likely_branches_annul_the_slot_only_when_not_taken_and_links_are_unconditional() {
    for (rt, likely, link) in [
        (0x00, false, false),
        (0x02, true, false),
        (0x10, false, true),
        (0x12, true, true),
    ] {
        // rs = 1: bltz-family is not taken.
        let cpu = one(i(1, 1, rt, 4), &[(1, 1)]).unwrap();
        assert_eq!(
            cpu.pc(),
            if likely { BASE + 8 } else { BASE + 4 },
            "rt {rt:#x}"
        );
        assert_eq!(cpu.in_delay_slot(), !likely, "rt {rt:#x}");
        assert_eq!(cpu.gpr(31), if link { BASE + 8 } else { 0 }, "rt {rt:#x}");
    }
    for op in [0x16u32, 0x17] {
        let rs = if op == 0x16 { 1 } else { 0 };
        let cpu = one(i(op, 1, 0, 4), &[(1, rs)]).unwrap();
        assert_eq!(cpu.pc(), BASE + 8, "op {op:#x} not taken, slot annulled");
    }
}

#[test]
fn every_trap_instruction_fires_on_its_condition_only() {
    let neg1 = u64::MAX;
    // (SPECIAL funct, rs, rt, fires)
    let special = [
        (0x30, 5, 5, true),
        (0x30, neg1, 0, false),
        (0x30, 0, neg1, true),
        (0x31, neg1, 0, true),
        (0x31, 0, neg1, false),
        (0x32, neg1, 0, true),
        (0x32, 0, neg1, false),
        (0x33, 0, neg1, true),
        (0x33, neg1, 0, false),
        (0x34, 1, 1, true),
        (0x34, 1, 2, false),
        (0x36, 1, 2, true),
        (0x36, 1, 1, false),
    ];
    for (f, a, b, fires) in special {
        let res = one(r(0, 1, 2, 0, 0, f), &[(1, a), (2, b)]);
        assert_eq!(res.is_err(), fires, "funct {f:#x} {a:#x} {b:#x}");
    }
    // (REGIMM rt, rs, immediate, fires); the immediate -1 is 0xFFFF, sign-extended.
    let regimm = [
        (0x08, 3, 3, true),
        (0x08, neg1, 0, false),
        (0x09, neg1, 0xFFFF, true),
        (0x09, 0, 0xFFFF, false),
        (0x0A, neg1, 0, true),
        (0x0A, 0, 0, false),
        (0x0B, 0, 0xFFFF, true),
        (0x0B, neg1, 0, false),
        (0x0C, 7, 7, true),
        (0x0C, 7, 8, false),
        (0x0E, 7, 8, true),
        (0x0E, 7, 7, false),
    ];
    for (rt, a, imm, fires) in regimm {
        let res = one(i(1, 1, rt, imm), &[(1, a)]);
        assert_eq!(res.is_err(), fires, "regimm {rt:#x} {a:#x} {imm:#x}");
    }
}

#[test]
fn lwr_of_a_whole_word_sign_extends() {
    // lwr at offset 3 loads the whole word, and that one sign-extends.
    let (mut cpu, mut ram) = setup(&[i(0x26, 1, 2, 3)]);
    ram.write32(0x2000, 0x8000_0001);
    cpu.set_gpr(1, 0xFFFF_FFFF_8000_2000);
    cpu.set_gpr(2, 0x1234_5678_0000_0000);
    cpu.step_raw(&mut ram).unwrap();
    assert_eq!(cpu.gpr(2), 0xFFFF_FFFF_8000_0001);
}

/// nemu64-test "BEQ: Within delay slot of J": a branch in a jump's delay slot adds its offset to
/// the jump target (the address fetched after it), not to its own address + 4.
#[test]
fn a_branch_in_a_jumps_delay_slot_adds_its_offset_to_the_jump_target() {
    // 0: J to word 6; 1: BEQ r0,r0,+2 (in the slot); 6: NOP (the BEQ's delay slot).
    let target = ((BASE + 24) as u32 >> 2) & 0x03FF_FFFF;
    let mut program = vec![0u32; 16];
    program[0] = (2 << 26) | target;
    program[1] = i(0x04, 0, 0, 2);
    let (mut cpu, mut ram) = setup(&program);
    for _ in 0..3 {
        cpu.step_raw(&mut ram).unwrap();
    }
    // The BEQ's slot is the word at 6; its target is 6 + 2 words further on (not word 1 + 1 + 2).
    assert_eq!(cpu.pc(), BASE + 24 + 8);
}

/// A not-taken BEQL in a jump's delay slot annuls the instruction fetched after it, which is the
/// one at the jump target (ares `pipeline.skip()`), and execution resumes after that.
#[test]
fn a_not_taken_likely_branch_in_a_jumps_delay_slot_annuls_the_instruction_at_the_jump_target() {
    // 0: J to word 6; 1: BEQL r1,r0 (r1 != 0, not taken); 6: ADDIU r2,r0,1 (annulled);
    // 7: ADDIU r3,r0,1 (runs).
    let target = ((BASE + 24) as u32 >> 2) & 0x03FF_FFFF;
    let mut program = vec![0u32; 16];
    program[0] = (2 << 26) | target;
    program[1] = i(0x14, 1, 0, 2);
    program[6] = i(0x09, 0, 2, 1);
    program[7] = i(0x09, 0, 3, 1);
    let (mut cpu, mut ram) = setup(&program);
    cpu.set_gpr(1, 5);
    for _ in 0..3 {
        cpu.step_raw(&mut ram).unwrap();
    }
    assert_eq!(
        cpu.gpr(2),
        0,
        "the instruction at the jump target is annulled"
    );
    assert_eq!(cpu.gpr(3), 1, "the one after it runs");
}

/// nemu64-test's `Timing: Individual instructions (CPU)` and `Timing: MULT/DIV to MFLO interlock`
/// (measured on the console): the multiply/divide unit holds the pipeline for its whole latency at
/// the instruction itself, so the moves from HI/LO that follow never wait.
#[test]
fn mult_and_divide_take_their_cycles() {
    for (funct, cycles) in [
        (0x18, 5),  // MULT
        (0x19, 5),  // MULTU
        (0x1C, 8),  // DMULT
        (0x1D, 8),  // DMULTU
        (0x1A, 37), // DIV
        (0x1B, 37), // DIVU
        (0x1E, 69), // DDIV
        (0x1F, 69), // DDIVU
        (0x10, 1),  // MFHI
        (0x12, 1),  // MFLO
        (0x11, 1),  // MTHI
        (0x13, 1),  // MTLO
    ] {
        let cpu = one(r(0, 1, 2, 3, 0, funct), &[(1, 1234), (2, 7)]).unwrap();
        assert_eq!(cpu.cycles(), cycles, "funct {funct:#x}");
    }
}
