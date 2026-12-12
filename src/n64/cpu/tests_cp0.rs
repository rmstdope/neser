//! White-box tests of CP0, exceptions, interrupts, the TLB and Count/Compare, written against the
//! VR4300 user's manual and the n64brew `VR4300` page. The ROM suites (Krom, nemu64-test) prove
//! the same on the whole; these pin one behaviour each and name it.

use super::cp0::*;
use super::{Exception, Vr4300};
use crate::n64::bus::Bus;

pub(super) const BASE: u64 = 0xFFFF_FFFF_8000_1000;
const VECTOR: u64 = 0xFFFF_FFFF_8000_0180;
const SYSCALL: u32 = 0x0000_000C;
pub(super) const NOP: u32 = 0;

pub(super) struct Ram(pub(super) Vec<u8>);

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

/// A kernel-mode CPU (BEV clear, EXL/ERL clear, 32-bit addressing) at BASE running `program`.
pub(super) fn setup(program: &[u32]) -> (Vr4300, Ram) {
    let mut ram = Ram(vec![0; 0x10000]);
    for (n, w) in program.iter().enumerate() {
        ram.write32(0x1000 + 4 * n as u32, *w);
    }
    let mut cpu = Vr4300::new();
    cpu.cp0_mut().write(STATUS, 0);
    cpu.reset_to(BASE);
    cpu.warm_icache(&mut ram);
    (cpu, ram)
}

pub(super) fn mtc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (4 << 21) | (rt << 16) | (rd << 11)
}
pub(super) fn mfc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (rt << 16) | (rd << 11)
}
pub(super) const ERET: u32 = (0x10 << 26) | (1 << 25) | 0x18;
const TLBWI: u32 = (0x10 << 26) | (1 << 25) | 0x02;
const TLBP: u32 = (0x10 << 26) | (1 << 25) | 0x08;
const TLBR: u32 = (0x10 << 26) | (1 << 25) | 0x01;

fn cp0_write(cpu: &mut Vr4300, reg: usize, v: u64) {
    cpu.cp0_mut().write(reg, v);
}

#[test]
fn syscall_enters_the_general_vector_with_epc_at_the_instruction() {
    let (mut cpu, mut ram) = setup(&[SYSCALL]);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), VECTOR);
    assert_eq!(cpu.cp0().epc(), BASE);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::SYS);
    assert_ne!(cpu.cp0().status() & STATUS_EXL, 0);
    assert_eq!(cpu.cp0().cause() & CAUSE_BD, 0);
}

#[test]
fn an_exception_in_a_delay_slot_points_epc_at_the_branch_and_sets_bd() {
    // j . ; syscall
    let (mut cpu, mut ram) = setup(&[(2 << 26) | (BASE as u32 & 0x0FFF_FFFF) >> 2, SYSCALL]);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().epc(), BASE);
    assert_ne!(cpu.cp0().cause() & CAUSE_BD, 0);
}

#[test]
fn a_second_exception_while_exl_is_set_keeps_epc_and_uses_the_general_vector() {
    let (mut cpu, mut ram) = setup(&[SYSCALL, SYSCALL]);
    cpu.step(&mut ram);
    let epc = cpu.cp0().epc();
    cpu.reset_to(BASE + 4);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().epc(), epc, "EPC is not updated while EXL is set");
    assert_eq!(cpu.pc(), VECTOR);
}

#[test]
fn bev_moves_the_vectors_to_the_boot_rom() {
    let (mut cpu, mut ram) = setup(&[SYSCALL]);
    cp0_write(&mut cpu, STATUS, STATUS_BEV as u64);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), 0xFFFF_FFFF_BFC0_0380);
}

#[test]
fn eret_returns_to_epc_clears_exl_and_the_ll_bit() {
    let (mut cpu, mut ram) = setup(&[ERET]);
    cp0_write(&mut cpu, EPC, 0xFFFF_FFFF_8000_2000);
    cp0_write(&mut cpu, STATUS, STATUS_EXL as u64);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), 0xFFFF_FFFF_8000_2000);
    assert_eq!(cpu.cp0().status() & STATUS_EXL, 0);
    assert!(!cpu.ll_bit());
}

#[test]
fn eret_uses_error_epc_when_erl_is_set() {
    let (mut cpu, mut ram) = setup(&[ERET]);
    cp0_write(&mut cpu, EPC, 0xFFFF_FFFF_8000_2000);
    cp0_write(&mut cpu, ERROR_EPC, 0xFFFF_FFFF_8000_3000);
    cp0_write(&mut cpu, STATUS, STATUS_ERL as u64);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), 0xFFFF_FFFF_8000_3000);
    assert_eq!(cpu.cp0().status() & STATUS_ERL, 0);
}

#[test]
fn mtc0_then_mfc0_round_trips_a_writable_register_and_sign_extends() {
    // lui t0,0x8000 ; mtc0 t0,EPC ; mfc0 t1,EPC
    let (mut cpu, mut ram) = setup(&[0x3C08_8000, mtc0(8, EPC as u32), mfc0(9, EPC as u32)]);
    for _ in 0..3 {
        cpu.step(&mut ram);
    }
    assert_eq!(cpu.gpr(9), 0xFFFF_FFFF_8000_0000);
}

#[test]
fn cause_accepts_only_the_two_software_interrupt_bits() {
    let mut cpu = Vr4300::new();
    cpu.cp0_mut().write(CAUSE, 0xFFFF_FFFF);
    assert_eq!(cpu.cp0().cause() & !0x3000_0000, 0x300);
}

#[test]
fn status_bit_19_is_not_writable() {
    let mut cpu = Vr4300::new();
    cpu.cp0_mut().write(STATUS, 0xFFFF_FFFF);
    assert_eq!(cpu.cp0().status(), 0xFFF7_FFFF);
}

#[test]
fn prid_and_config_read_the_vr4300_values() {
    let cpu = Vr4300::new();
    assert_eq!(cpu.cp0().read(PRID), 0x0B22);
    assert_eq!(cpu.cp0().read(CONFIG), 0x7006_E463);
}

#[test]
fn wiring_resets_random_to_31_two_instructions_later() {
    let (mut cpu, mut ram) = setup(&[NOP; 4]);
    cpu.cp0_mut().write(WIRED, 8);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(RANDOM), 31);
}

#[test]
fn random_counts_down_with_each_instruction_and_reloads_at_wired() {
    let (mut cpu, mut ram) = setup(&[NOP; 8]);
    cp0_write(&mut cpu, WIRED, 29);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(RANDOM), 31);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(RANDOM), 30);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(RANDOM), 29);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(RANDOM), 31, "reloads on reaching Wired");
}

#[test]
fn count_ticks_once_every_two_cycles() {
    let (mut cpu, mut ram) = setup(&[NOP; 8]);
    let c0 = cpu.cp0().read(COUNT);
    for _ in 0..6 {
        cpu.step(&mut ram);
    }
    assert_eq!(cpu.cp0().read(COUNT) - c0, 3);
}

#[test]
fn count_reaching_compare_raises_ip7_and_writing_compare_clears_it() {
    let (mut cpu, mut ram) = setup(&[NOP; 8]);
    // Count holds 0 one cycle after the write and 2 four cycles after that; the interrupt shows
    // one cycle later still.
    cp0_write(&mut cpu, COUNT, 0);
    cp0_write(&mut cpu, COMPARE, 2);
    for _ in 0..6 {
        cpu.step(&mut ram);
    }
    assert_ne!(cpu.cp0().cause() & CAUSE_TIMER, 0);
    cp0_write(&mut cpu, COMPARE, 2);
    assert_eq!(cpu.cp0().cause() & CAUSE_TIMER, 0);
}

/// A DDIV holds the pipeline for 69 cycles (nr-99pa.10.2): Count runs on through them, and
/// Compare fires even when Count passes it in the middle of the instruction.
#[test]
fn count_and_the_timer_follow_a_multi_cycle_instruction() {
    const DDIV: u32 = (1 << 21) | (2 << 16) | 0x1E;
    let (mut cpu, mut ram) = setup(&[DDIV, NOP]);
    cp0_write(&mut cpu, COUNT, 0);
    cp0_write(&mut cpu, COMPARE, 10);
    cpu.step(&mut ram);
    assert_eq!(cpu.cycles(), 69);
    assert_eq!(cpu.cp0().read(COUNT), 34);
    assert_ne!(cpu.cp0().cause() & CAUSE_TIMER, 0);
}

#[test]
fn a_pending_enabled_interrupt_is_taken_when_ie_is_set() {
    let (mut cpu, mut ram) = setup(&[NOP, NOP]);
    cp0_write(&mut cpu, STATUS, 0x0401);
    cpu.set_interrupt_line(0, true); // line 0 is Cause.IP2
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), VECTOR);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::INT);
    assert_eq!(cpu.cp0().epc(), BASE);
}

#[test]
fn an_interrupt_waits_while_ie_is_clear_exl_is_set_or_the_line_is_masked() {
    for status in [0x0400u64, 0x0403, 0x0405, 0x0001] {
        let (mut cpu, mut ram) = setup(&[NOP]);
        cp0_write(&mut cpu, STATUS, status);
        cpu.set_interrupt_line(0, true); // line 0 is Cause.IP2
        cpu.step(&mut ram);
        assert_eq!(cpu.pc(), BASE + 4, "status {status:#x} must not interrupt");
    }
}

#[test]
fn a_software_interrupt_is_raised_by_writing_cause() {
    let (mut cpu, mut ram) = setup(&[NOP]);
    cp0_write(&mut cpu, STATUS, 0x0101);
    cp0_write(&mut cpu, CAUSE, 0x100);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), VECTOR);
}

#[test]
fn coprocessor_unusable_records_the_coprocessor_in_cause_ce() {
    // cop1 instruction with CU1 clear
    let (mut cpu, mut ram) = setup(&[0x4600_0000]);
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::CPU);
    assert_eq!((cpu.cp0().cause() >> 28) & 3, 1);
}

/// A user-mode CPU running `program` from 0x00400000, which a global TLB entry maps to RAM 0x1000.
fn user_setup(program: &[u32]) -> (Vr4300, Ram) {
    let (mut cpu, ram) = setup(program);
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0000);
    cp0_write(&mut cpu, ENTRY_LO0, (1 << 6) | VALID | 1);
    cp0_write(&mut cpu, ENTRY_LO1, 1);
    cpu.cp0_mut().tlb_write(0);
    cp0_write(&mut cpu, STATUS, 0x10);
    cpu.reset_to(0x0040_0000);
    (cpu, ram)
}

#[test]
fn user_mode_cannot_run_cp0_instructions() {
    let (mut cpu, mut ram) = user_setup(&[mfc0(8, STATUS as u32)]);
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::CPU);
    assert_eq!((cpu.cp0().cause() >> 28) & 3, 0);
}

#[test]
fn bad_vaddr_and_context_record_an_address_error() {
    // lw t0, 1(zero): misaligned
    let (mut cpu, mut ram) = setup(&[(0x23 << 26) | 1]);
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::ADEL);
    assert_eq!(cpu.cp0().read(BAD_VADDR), 1);
}

fn translate_with_entry(
    vaddr: u64,
    hi: u64,
    lo0: u64,
    lo1: u64,
    mask: u64,
) -> Result<u32, Exception> {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, STATUS, 0);
    cp0_write(&mut cpu, INDEX, 0);
    cp0_write(&mut cpu, ENTRY_HI, hi);
    cp0_write(&mut cpu, ENTRY_LO0, lo0);
    cp0_write(&mut cpu, ENTRY_LO1, lo1);
    cp0_write(&mut cpu, PAGE_MASK, mask);
    cpu.cp0_mut().tlb_write(0);
    cpu.cp0().translate(vaddr, false).map(|(paddr, _)| paddr)
}

// EntryLo: PFN << 6, C << 3, D = bit 2, V = bit 1, G = bit 0.
const VALID: u64 = 0b10;
const VALID_DIRTY: u64 = 0b110;

#[test]
fn a_tlb_entry_translates_its_even_and_odd_page() {
    let lo0 = (0x10 << 6) | VALID | 1;
    let lo1 = (0x20 << 6) | VALID | 1;
    assert_eq!(
        translate_with_entry(0x0040_0123, 0x0040_0000, lo0, lo1, 0),
        Ok(0x10123)
    );
    assert_eq!(
        translate_with_entry(0x0040_1123, 0x0040_0000, lo0, lo1, 0),
        Ok(0x20123)
    );
}

#[test]
fn a_tlb_miss_is_reported_with_the_32_bit_refill_vector_in_32_bit_mode() {
    assert_eq!(
        translate_with_entry(0x0050_0000, 0x0040_0000, VALID | 1, VALID | 1, 0),
        Err(Exception::TlbMiss {
            vaddr: 0x0050_0000,
            store: false,
            xtlb: false
        })
    );
}

#[test]
fn an_entry_without_the_valid_bit_raises_tlb_invalid() {
    assert_eq!(
        translate_with_entry(0x0040_0000, 0x0040_0000, 1, 1, 0),
        Err(Exception::TlbInvalid {
            vaddr: 0x0040_0000,
            store: false
        })
    );
}

#[test]
fn a_store_to_a_clean_page_raises_tlb_modified() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0000);
    cp0_write(&mut cpu, ENTRY_LO0, VALID | 1);
    cp0_write(&mut cpu, ENTRY_LO1, VALID | 1);
    cpu.cp0_mut().tlb_write(0);
    assert_eq!(
        cpu.cp0().translate(0x0040_0000, true),
        Err(Exception::TlbModified { vaddr: 0x0040_0000 })
    );
    cp0_write(&mut cpu, ENTRY_LO0, VALID_DIRTY | 1);
    cp0_write(&mut cpu, ENTRY_LO1, VALID_DIRTY | 1);
    cpu.cp0_mut().tlb_write(0);
    assert!(cpu.cp0().translate(0x0040_0000, true).is_ok());
}

#[test]
fn an_entry_matches_only_its_asid_unless_global() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0005);
    cp0_write(&mut cpu, ENTRY_LO0, VALID);
    cp0_write(&mut cpu, ENTRY_LO1, VALID);
    cpu.cp0_mut().tlb_write(0);
    cp0_write(&mut cpu, ENTRY_HI, 0x0000_0006);
    assert!(matches!(
        cpu.cp0().translate(0x0040_0000, false),
        Err(Exception::TlbMiss { .. })
    ));
    cp0_write(&mut cpu, ENTRY_HI, 0x0000_0005);
    assert!(cpu.cp0().translate(0x0040_0000, false).is_ok());
}

#[test]
fn a_4k_page_mask_of_one_mib_covers_the_larger_page() {
    // PageMask 0xFF << 13 = 1 MiB pages (pair = 2 MiB)
    let lo0 = (0x100 << 6) | VALID | 1;
    let lo1 = (0x200 << 6) | VALID | 1;
    assert_eq!(
        translate_with_entry(0x0050_0000 + 0x12345, 0x0040_0000, lo0, lo1, 0xFF << 13),
        Ok(0x20_0000 + 0x12345)
    );
}

#[test]
fn kseg0_and_kseg1_map_to_the_low_512_mib_unmapped() {
    let cpu = Vr4300::new();
    let mut cpu = cpu;
    cp0_write(&mut cpu, STATUS, 0);
    assert_eq!(
        cpu.cp0().translate(0xFFFF_FFFF_8000_1234, false),
        Ok((0x1234, true))
    );
    assert_eq!(
        cpu.cp0().translate(0xFFFF_FFFF_A000_1234, false),
        Ok((0x1234, false))
    );
}

#[test]
fn a_32_bit_address_that_is_not_sign_extended_is_an_address_error() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, STATUS, 0);
    assert_eq!(
        cpu.cp0().translate(0x0000_0001_0000_0000, false),
        Err(Exception::AddressError {
            vaddr: 0x0000_0001_0000_0000,
            store: false
        })
    );
}

#[test]
fn user_mode_cannot_reach_kseg0() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, STATUS, 0x10);
    assert!(matches!(
        cpu.cp0().translate(0xFFFF_FFFF_8000_0000, false),
        Err(Exception::AddressError { .. })
    ));
}

#[test]
fn tlbp_finds_a_written_entry_and_flags_a_miss() {
    let (mut cpu, mut ram) = setup(&[TLBWI, TLBP, TLBP]);
    cp0_write(&mut cpu, INDEX, 7);
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0000);
    cp0_write(&mut cpu, ENTRY_LO0, VALID | 1);
    cp0_write(&mut cpu, ENTRY_LO1, VALID | 1);
    cpu.step(&mut ram);
    cp0_write(&mut cpu, INDEX, 0);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(INDEX), 7);
    cp0_write(&mut cpu, ENTRY_HI, 0x0090_0000);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(INDEX) & 0x8000_0000, 0x8000_0000);
}

#[test]
fn tlbr_loads_the_entry_back_into_the_registers() {
    let (mut cpu, mut ram) = setup(&[TLBWI, TLBR]);
    cp0_write(&mut cpu, INDEX, 3);
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0002);
    cp0_write(&mut cpu, ENTRY_LO0, (5 << 6) | VALID | 1);
    cp0_write(&mut cpu, ENTRY_LO1, (6 << 6) | VALID | 1);
    cpu.step(&mut ram);
    cp0_write(&mut cpu, ENTRY_HI, 0);
    cp0_write(&mut cpu, ENTRY_LO0, 0);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(ENTRY_HI), 0x0040_0002);
    assert_eq!(cpu.cp0().read(ENTRY_LO0), (5 << 6) | VALID | 1);
}

#[test]
fn a_tlb_miss_sets_bad_vaddr_context_and_entry_hi_and_takes_the_refill_vector() {
    // lw t0, 0x1234(zero)... address 0x0040_0000 via lui
    let (mut cpu, mut ram) = setup(&[0x3C08_0040, (0x23 << 26) | (8 << 21) | (9 << 16)]);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.pc(), 0xFFFF_FFFF_8000_0000, "32-bit refill vector");
    assert_eq!(cpu.cp0().read(BAD_VADDR), 0x0040_0000);
    assert_eq!(cpu.cp0().read(ENTRY_HI) & 0xFFFF_E000, 0x0040_0000);
    assert_eq!((cpu.cp0().read(CONTEXT) >> 4) & 0x7FFFF, 0x0040_0000 >> 13);
}

#[test]
fn sixty_four_bit_instructions_in_user_mode_with_32_bit_addressing_are_reserved() {
    // daddu t0,t0,t0 in user mode
    let (mut cpu, mut ram) = user_setup(&[(8 << 21) | (8 << 16) | (8 << 11) | 0x2D]);
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::RI);
}

#[test]
fn cfc0_ctc0_and_bc0_are_recognised_and_do_nothing() {
    for word in [0x4040_0000u32, 0x40C0_0000, 0x4100_0000] {
        let (mut cpu, mut ram) = setup(&[word]);
        cpu.step(&mut ram);
        assert_eq!(cpu.pc(), BASE + 4, "{word:#x}");
    }
}

#[test]
fn co_function_0x10_is_reserved_whatever_the_other_bits_say() {
    for word in [0x4200_0010u32, 0x43FF_FFD0 & !0x2F | 0x10] {
        let (mut cpu, mut ram) = setup(&[word]);
        cpu.step(&mut ram);
        assert_eq!((cpu.cp0().cause() >> 2) & 31, code::RI, "{word:#x}");
    }
}

#[test]
fn mtc0_does_not_sign_extend_the_low_word_before_writing() {
    // nemu64-test "ExceptPC (no masking)": the full 64-bit register reaches EPC.
    let (mut cpu, mut ram) = setup(&[mtc0(8, EPC as u32)]);
    cpu.set_gpr(8, 0x1_8000_0000);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(EPC), 0x1_8000_0000);
}

#[test]
fn cop2_is_a_latch_mtc2_then_mfc2_reads_back_what_was_written() {
    let cop2 = |rs: u32, rt: u32| (0x12 << 26) | (rs << 21) | (rt << 16);
    let (mut cpu, mut ram) = setup(&[cop2(4, 8), cop2(0, 9)]);
    cp0_write(&mut cpu, STATUS, 0x4000_0000);
    cpu.set_gpr(8, 0x1234);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.gpr(9), 0x1234);
}

#[test]
fn tlbwr_writes_the_entry_the_random_register_selects() {
    let tlbwr = (0x10 << 26) | (1 << 25) | 0x06;
    let (mut cpu, mut ram) = setup(&[tlbwr, TLBP]);
    cp0_write(&mut cpu, ENTRY_HI, 0x0040_0000);
    cp0_write(&mut cpu, ENTRY_LO0, VALID | 1);
    cp0_write(&mut cpu, ENTRY_LO1, VALID | 1);
    let random = cpu.cp0().read(RANDOM);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(cpu.cp0().read(INDEX), random);
}

#[test]
fn xkphys_is_unmapped_and_kernel_only_in_64_bit_mode() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, STATUS, STATUS_KX as u64);
    assert_eq!(
        cpu.cp0().translate(0x9000_0000_0000_1234, false),
        Ok((0x1234, false))
    );
    cp0_write(&mut cpu, STATUS, (STATUS_UX | 0x10) as u64);
    assert!(matches!(
        cpu.cp0().translate(0x9000_0000_0000_1234, false),
        Err(Exception::AddressError { .. })
    ));
}

#[test]
fn a_tlb_entry_is_uncached_only_when_its_c_field_is_2() {
    let cached = |c: u64| {
        let lo = VALID | (c << 3);
        let mut cpu = Vr4300::new();
        cp0_write(&mut cpu, STATUS, 0);
        cp0_write(&mut cpu, ENTRY_HI, 0x0040_0000);
        cp0_write(&mut cpu, ENTRY_LO0, lo);
        cp0_write(&mut cpu, ENTRY_LO1, lo);
        cp0_write(&mut cpu, PAGE_MASK, 0);
        cpu.cp0_mut().tlb_write(0);
        cpu.cp0().translate(0x0040_0123, false).unwrap().1
    };
    assert!(!cached(2));
    assert!(cached(3));
}

#[test]
fn xkphys_and_the_64_bit_compatibility_segments_report_their_cacheability() {
    let mut cpu = Vr4300::new();
    cp0_write(&mut cpu, STATUS, STATUS_KX as u64);
    assert!(cpu.cp0().translate(0x9800_0000_0000_1234, false).unwrap().1);
    assert!(!cpu.cp0().translate(0x9000_0000_0000_1234, false).unwrap().1);
    assert!(cpu.cp0().translate(0xFFFF_FFFF_8000_1234, false).unwrap().1);
    assert!(!cpu.cp0().translate(0xFFFF_FFFF_A000_1234, false).unwrap().1);
}

#[test]
fn cache_in_user_mode_is_coprocessor_unusable_and_does_nothing() {
    // cache 0x11 (data hit invalidate), 0(r0)
    let (mut cpu, mut ram) = user_setup(&[(0x2F << 26) | (0x11 << 16)]);
    cpu.step(&mut ram);
    assert_eq!((cpu.cp0().cause() >> 2) & 31, code::CPU);
    assert_eq!((cpu.cp0().cause() >> 28) & 3, 0);
}

/// Random, Count and the timer interrupt against a model stepped one single-cycle instruction at a
/// time, across writes to Wired, Count and Compare at either half of a Count period (nr-k6k0). A
/// Wired write takes hold two instructions later, and a Count write leaves Count holding exactly
/// its value one cycle after (nr-99pa.10.6); Random is not read inside that two-instruction window.
#[test]
fn random_count_and_the_timer_follow_an_instruction_by_instruction_model_across_writes() {
    const WRAP: u64 = (2 << 32) - 1;
    let mut cp0 = Cp0::new();
    let (mut random, mut wired, mut compare) = (31u32, 0u32, 0u32);
    // Count as the full-rate counter that its upper 32 bits show.
    let mut full = 0u64;
    let (mut timer, mut fire_next, mut lag) = (false, false, 0u32);
    let mut seed = 0x2545_F491u32;
    for step in 0..200_000u32 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let count = (full >> 1) as u32;
        match seed % 97 {
            0 => {
                wired = (seed >> 8) & 63;
                lag = 2;
                cp0.write(WIRED, u64::from(wired));
            }
            1 => {
                // Near Compare, so the timer fires within the run, and near the wrap of Count.
                let value = if seed & 0x100 == 0 {
                    compare.wrapping_sub((seed >> 9) & 7)
                } else {
                    u32::MAX - ((seed >> 9) & 7)
                };
                // Count holds `value` exactly one cycle after the write.
                full = ((u64::from(value) << 1).wrapping_sub(1)) & WRAP;
                fire_next = false;
                cp0.write(COUNT, u64::from(value));
            }
            2 => {
                compare = count.wrapping_add((seed >> 8) % 40);
                timer = false;
                fire_next = false;
                cp0.write(COMPARE, u64::from(compare));
            }
            _ => {}
        }
        if lag > 0 {
            lag -= 1;
            if lag == 0 {
                random = 31;
            }
        } else {
            random = if random == wired {
                31
            } else {
                (random + 63) & 63
            };
        }
        full = (full + 1) & WRAP;
        // The interrupt shows a cycle after Count reaches Compare.
        timer |= fire_next;
        fire_next = full == u64::from(compare) << 1;
        cp0.tick(1);
        if lag == 0 {
            assert_eq!(cp0.read(RANDOM), u64::from(random), "Random at {step}");
        }
        assert_eq!(cp0.read(COUNT), full >> 1, "Count at {step}");
        let pending = cp0.read(CAUSE) & u64::from(CAUSE_TIMER) != 0;
        assert_eq!(pending, timer, "timer at {step}");
    }
}
