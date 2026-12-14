//! What the CPU works out about an instruction before running it, worked out once: the
//! instruction cache keeps one [`Decoded`] beside each word it holds (nr-99pa.14).
//!
//! An entry is a pure function of the word. Nothing of the CPU's mode is baked into it, so no
//! mode change makes one stale: the mode is still looked at when the instruction runs.

fn rs_of(i: u32) -> u32 {
    (i >> 21) & 31
}

fn rt_of(i: u32) -> u32 {
    (i >> 16) & 31
}

fn rd_of(i: u32) -> u32 {
    (i >> 11) & 31
}

/// `pending_load`'s mark for the GPR of a memory load; the plain register number is a CP0 move's.
pub(super) const LOADED_GPR: u8 = 32;
/// `pending_load`'s mark for the FPR of LWC1 or LDC1, F0 included.
pub(super) const LOADED_FPR: u8 = 64;

const READS_COUNT: u8 = 1;
const WIDE: u8 = 2;
const ENDS_LINE_RUN: u8 = 4;
const MAY_WAIT: u8 = 8;

/// One instruction word and what is known from it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    word: u32,
    /// The registers this instruction waits for, one bit each, by what the instruction before it
    /// left on its way: a CP0 move's GPR, a memory load's GPR, a load's FPR.
    waits: [u32; 3],
    flags: u8,
}

impl Default for Decoded {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Decoded {
    pub(super) fn new(word: u32) -> Self {
        let mut flags = 0;
        if reads_count(word) {
            flags |= READS_COUNT;
        }
        if is_wide(word) {
            flags |= WIDE;
        }
        // COP0 and CACHE.
        if matches!(word >> 26, 0x10 | 0x2F) {
            flags |= ENDS_LINE_RUN;
        }
        if may_wait(word) {
            flags |= MAY_WAIT;
        }
        Self {
            word,
            waits: [
                reads_gpr(word),
                waits_for_gpr_load(word),
                waits_for_fpr_load(word),
            ],
            flags,
        }
    }

    #[inline]
    pub(super) fn word(self) -> u32 {
        self.word
    }

    /// Whether this is MFC0 or DMFC0 of Count.
    #[inline]
    pub(super) fn reads_count(self) -> bool {
        self.flags & READS_COUNT != 0
    }

    /// Whether this is one of the MIPS III additions: doubleword arithmetic, shifts, loads and
    /// linked stores.
    #[inline]
    pub(super) fn wide(self) -> bool {
        self.flags & WIDE != 0
    }

    /// Whether this instruction can change what the fetch after it sees (the address
    /// translation, the mode, the instruction cache) or what interrupts it: CP0's and CACHE.
    /// A run through a line stops before one (`run`).
    #[inline]
    pub(super) fn ends_line_run(self) -> bool {
        self.flags & ENDS_LINE_RUN != 0
    }

    /// Whether this may be the branch of a loop that only waits: BEQ of a register with itself
    /// to its own address, or a J, whose address says whether it is its own (`idle`).
    #[inline]
    pub(super) fn may_wait(self) -> bool {
        self.flags & MAY_WAIT != 0
    }

    /// Whether this instruction waits for `pending`, what the instruction before it left on its
    /// way.
    #[inline]
    pub(super) fn waits_for(self, pending: u8) -> bool {
        let kind = match pending & !31 {
            LOADED_GPR => 1,
            LOADED_FPR => 2,
            _ => 0,
        };
        self.waits[kind] & (1 << (pending & 31)) != 0
    }
}

fn reads_count(i: u32) -> bool {
    i >> 26 == 0x10 && rs_of(i) <= 1 && rd_of(i) == 9
}

fn may_wait(i: u32) -> bool {
    match i >> 26 {
        0x02 => true,
        0x04 => rs_of(i) == rt_of(i) && i & 0xFFFF == 0xFFFF,
        _ => false,
    }
}

fn is_wide(i: u32) -> bool {
    match i >> 26 {
        0x00 => matches!(
            i & 0x3F,
            0x14 | 0x16 | 0x17 | 0x1C..=0x1F | 0x2C..=0x2F | 0x38 | 0x3A..=0x3C | 0x3E | 0x3F
        ),
        0x18 | 0x19 | 0x1A | 0x1B | 0x2C | 0x2D | 0x34 | 0x37 | 0x3C | 0x3F => true,
        _ => false,
    }
}

/// The GPRs instruction `i` reads as sources: what the interlock after a CP0 move looks at.
/// Immediate ALU operations, loads and the register moves out of a coprocessor write their `rt`;
/// a store, a branch or a register ALU operation reads it.
fn reads_gpr(i: u32) -> u32 {
    let (rs, rt) = (1 << rs_of(i), 1 << rt_of(i));
    match i >> 26 {
        0x00 => match i & 0x3F {
            // Shifts by an immediate read rt alone, JR/JALR/MTHI/MTLO rs alone; MFHI, MFLO,
            // SYNC, SYSCALL and BREAK read no register (BREAK's code overlaps the fields).
            0x00 | 0x02 | 0x03 | 0x38 | 0x3A | 0x3B | 0x3C | 0x3E | 0x3F => rt,
            0x08 | 0x09 | 0x11 | 0x13 => rs,
            0x0C | 0x0D | 0x0F | 0x10 | 0x12 => 0,
            _ => rs | rt,
        },
        // REGIMM compares or traps on rs; J and JAL read nothing.
        0x01 | 0x06 | 0x07 | 0x16 | 0x17 => rs,
        0x02 | 0x03 => 0,
        0x04 | 0x05 | 0x14 | 0x15 => rs | rt,
        0x08..=0x0F | 0x18 | 0x19 => rs,
        // Only the moves *to* a coprocessor read a GPR (MTC, DMTC, CTC).
        0x10..=0x12 => {
            if matches!(rs_of(i), 4..=6) {
                rt
            } else {
                0
            }
        }
        // The partial loads merge into rt; every other load only takes its base.
        0x1A | 0x1B | 0x22 | 0x26 => rs | rt,
        0x20 | 0x21 | 0x23 | 0x24 | 0x25 | 0x27 | 0x30 | 0x34 | 0x37 => rs,
        0x28..=0x2E | 0x38 | 0x3C | 0x3F => rs | rt,
        // CACHE's rt is the operation; the coprocessor loads and stores take a base.
        0x2F | 0x31 | 0x32 | 0x35 | 0x36 | 0x39 | 0x3A | 0x3D | 0x3E => rs,
        _ => rs | rt,
    }
}

/// The GPRs instruction `i` waits for when a load has just written one: the VR4300 compares the
/// register with the `rs` and `rt` fields, whether or not they are sources (n64brew, *Load Delay
/// Interlock*). J and JAL have no register fields, the COP1 moves compare `rt` alone, FPU
/// operations and BC1 nothing, and a coprocessor's loads and stores their base alone, their `rt`
/// being a coprocessor register (nemu64-test, `Timing: CPU register dependency`; the COP2 forms
/// are unmeasured and taken as COP1's memory transfers and COP0's moves). So is what the field
/// rule makes of ERET and the TLB instructions, whose CO bit sits in `rs`: they wait after a load
/// into r16.
fn waits_for_gpr_load(i: u32) -> u32 {
    let (rs, rt) = (1 << rs_of(i), 1 << rt_of(i));
    match i >> 26 {
        0x02 | 0x03 => 0,
        0x11 => {
            if matches!(rs_of(i), 0..=2 | 4..=6) {
                rt
            } else {
                0
            }
        }
        0x31 | 0x32 | 0x35 | 0x36 | 0x39 | 0x3A | 0x3D | 0x3E => rs,
        _ => rs | rt,
    }
}

/// The FPRs instruction `i` waits for when a load has just written one: only an instruction of
/// the FPU does (n64brew), through the fields naming FPRs: `fs` and `ft` of an operation, used or
/// not as with the result of an operation (nr-99pa.10.2), `fs` of MFC1 and DMFC1, `ft` of a load
/// or a store. No test measures this side.
fn waits_for_fpr_load(i: u32) -> u32 {
    let (fs, ft) = (1 << rd_of(i), 1 << rt_of(i));
    match i >> 26 {
        0x11 => match rs_of(i) {
            0 | 1 => fs,
            16..=31 => fs | ft,
            _ => 0,
        },
        0x31 | 0x35 | 0x39 | 0x3D => ft,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }

    const fn r(rs: u32, rt: u32, rd: u32, funct: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | funct
    }

    /// The registers a load, or a CP0 move, has on its way that `word` waits for.
    fn waited(word: u32, mark: u8) -> Vec<u8> {
        let d = Decoded::new(word);
        (0..32).filter(|&n| d.waits_for(mark | n)).collect()
    }

    const CP0_MOVE: u8 = 0;

    #[test]
    fn the_word_is_kept() {
        assert_eq!(Decoded::new(0x1234_5678).word(), 0x1234_5678);
        assert_eq!(Decoded::default().word(), 0);
    }

    #[test]
    fn the_default_entry_is_the_one_of_a_zero_word() {
        assert_eq!(Decoded::default(), Decoded::new(0));
    }

    #[test]
    fn a_register_operation_waits_for_both_its_sources() {
        let addu = r(4, 5, 6, 0x21);
        assert_eq!(waited(addu, LOADED_GPR), [4, 5]);
        assert_eq!(waited(addu, CP0_MOVE), [4, 5]);
        assert_eq!(waited(addu, LOADED_FPR), [] as [u8; 0]);
    }

    #[test]
    fn after_a_cp0_move_only_a_real_source_waits_but_after_a_load_either_field_does() {
        // SLL reads rt alone, and its rs field is 0; ADDIU writes its rt.
        assert_eq!(waited(r(4, 5, 6, 0x00), CP0_MOVE), [5]);
        assert_eq!(waited(r(4, 5, 6, 0x00), LOADED_GPR), [4, 5]);
        assert_eq!(waited(i(0x09, 4, 5, 1), CP0_MOVE), [4]);
        assert_eq!(waited(i(0x09, 4, 5, 1), LOADED_GPR), [4, 5]);
        // MFHI reads no register, J none at all.
        assert_eq!(waited(r(4, 5, 6, 0x10), CP0_MOVE), [] as [u8; 0]);
        assert_eq!(waited(i(0x02, 4, 5, 0), CP0_MOVE), [] as [u8; 0]);
        assert_eq!(waited(i(0x02, 4, 5, 0), LOADED_GPR), [] as [u8; 0]);
    }

    #[test]
    fn a_coprocessor_load_waits_for_its_base_alone_and_an_fpu_load_for_its_ft_in_fprs() {
        let lwc1 = i(0x31, 4, 5, 0);
        assert_eq!(waited(lwc1, LOADED_GPR), [4]);
        assert_eq!(waited(lwc1, LOADED_FPR), [5]);
    }

    #[test]
    fn the_cop1_forms_name_their_fprs() {
        // MTC1 rt=5 fs=7; ADD.S fmt=16 ft=5 fs=7 fd=9; BC1F.
        let mtc1 = i(0x11, 4, 5, 7 << 11);
        assert_eq!(waited(mtc1, LOADED_GPR), [5]);
        assert_eq!(waited(mtc1, LOADED_FPR), [] as [u8; 0]);
        let mfc1 = i(0x11, 0, 5, 7 << 11);
        assert_eq!(waited(mfc1, LOADED_FPR), [7]);
        let add_s = i(0x11, 16, 5, (7 << 11) | (9 << 6));
        assert_eq!(waited(add_s, LOADED_FPR), [5, 7]);
        assert_eq!(waited(add_s, LOADED_GPR), [] as [u8; 0]);
        let bc1f = i(0x11, 8, 0, 4);
        assert_eq!(waited(bc1f, LOADED_GPR), [] as [u8; 0]);
        assert_eq!(waited(bc1f, LOADED_FPR), [] as [u8; 0]);
    }

    #[test]
    fn mfc0_and_dmfc0_of_count_read_count() {
        for rs in [0, 1] {
            assert!(Decoded::new(i(0x10, rs, 2, 9 << 11)).reads_count());
        }
        assert!(!Decoded::new(i(0x10, 4, 2, 9 << 11)).reads_count()); // MTC0
        assert!(!Decoded::new(i(0x10, 0, 2, 12 << 11)).reads_count()); // Status
        assert!(!Decoded::new(i(0x09, 0, 2, 9 << 11)).reads_count());
    }

    #[test]
    fn cp0_and_cache_instructions_end_a_lines_run() {
        // MFC0, MTC0, ERET, TLBWI and CACHE.
        for word in [
            0x4002_4800,
            0x4082_4800,
            0x4200_0018,
            0x4200_0002,
            i(0x2F, 1, 16, 0),
        ] {
            assert!(Decoded::new(word).ends_line_run(), "{word:#010x}");
        }
        // LW, ADD.S, MTC1, SYNC, SYSCALL and a branch do not.
        for word in [
            i(0x23, 1, 2, 0),
            0x4600_0000,
            0x4480_0000,
            0x0F,
            0x0C,
            i(0x04, 0, 0, 1),
        ] {
            assert!(!Decoded::new(word).ends_line_run(), "{word:#010x}");
        }
    }

    #[test]
    fn the_mips_iii_additions_are_64_bit_only() {
        for word in [
            i(0x18, 1, 2, 0), // DADDI
            i(0x37, 1, 2, 0), // LD
            i(0x3F, 1, 2, 0), // SD
            r(1, 2, 3, 0x2D), // DADDU
            r(0, 2, 3, 0x38), // DSLL
        ] {
            assert!(Decoded::new(word).wide(), "{word:#010x}");
        }
        for word in [i(0x23, 1, 2, 0), r(1, 2, 3, 0x21), i(0x09, 1, 2, 0), 0] {
            assert!(!Decoded::new(word).wide(), "{word:#010x}");
        }
    }
}
