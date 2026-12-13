//! The RSP's pre-decoded IMEM: one [`Decoded`] per instruction word (nr-99pa.15).
//!
//! An entry is a pure function of the word and of its address, which branch targets need. The
//! table is all stale to begin with; whoever writes IMEM marks what it wrote stale again
//! ([`Code::invalidate`], through `Rsp::imem_written`), and a stale entry is decoded from IMEM
//! when the program counter next reaches it.

use std::sync::{Arc, LazyLock};

/// What an instruction does: one value per arm of `Rsp::execute`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Op {
    /// Not decoded since the IMEM word was last written.
    #[default]
    Stale,
    /// Everything the RSP does not know.
    Nop,
    Sll,
    Srl,
    Sra,
    Sllv,
    Srlv,
    Srav,
    Jr,
    Jalr,
    Break,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Nor,
    Slt,
    Sltu,
    Bltz,
    Bgez,
    Bltzal,
    Bgezal,
    J,
    Jal,
    Beq,
    Bne,
    Blez,
    Bgtz,
    Addi,
    Slti,
    Sltiu,
    Andi,
    Ori,
    Xori,
    Lui,
    Mfc0,
    Mtc0,
    /// A computational instruction of the vector unit.
    Vector,
    Mfc2,
    Cfc2,
    Mtc2,
    Ctc2,
    Lb,
    Lh,
    Lw,
    Lbu,
    Lhu,
    Sb,
    Sh,
    Sw,
    Lwc2,
    Swc2,
}

/// One instruction, as `Rsp::execute` takes it. `rs`, `rt` and `rd` are the word's register
/// fields; what `imm` holds depends on `op`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Decoded {
    /// The immediate as the instruction reads it (a shift's amount, an extended constant, a
    /// branch's or jump's target); a vector instruction's whole word; a vector move's, load's or
    /// store's element and offset ([`Decoded::element`], [`Decoded::offset`]).
    pub imm: u32,
    pub op: Op,
    pub rs: u8,
    pub rt: u8,
    pub rd: u8,
}

impl Decoded {
    /// The instruction `word`, at IMEM address `at`.
    pub fn new(word: u32, at: u32) -> Self {
        let rs = (word >> 21 & 31) as u8;
        let rt = (word >> 16 & 31) as u8;
        let rd = (word >> 11 & 31) as u8;
        let sa = word >> 6 & 31;
        let signed = word as u16 as i16 as i32 as u32;
        let unsigned = word & 0xFFFF;
        let branch = at.wrapping_add(4).wrapping_add(signed << 2) & 0xFFF;
        let jump = (word << 2) & 0xFFC;
        let element = (word >> 7 & 15) << 16;
        // LWC2's and SWC2's signed 7-bit offset, in the low half.
        let offset = (((word & 0x7F) as i16) << 9 >> 9) as u16 as u32;
        let (op, imm) = match word >> 26 {
            0x00 => match word & 0x3F {
                0x00 => (Op::Sll, sa),
                0x02 => (Op::Srl, sa),
                0x03 => (Op::Sra, sa),
                0x04 => (Op::Sllv, 0),
                0x06 => (Op::Srlv, 0),
                0x07 => (Op::Srav, 0),
                0x08 => (Op::Jr, 0),
                0x09 => (Op::Jalr, 0),
                0x0D => (Op::Break, 0),
                0x20 | 0x21 => (Op::Add, 0),
                0x22 | 0x23 => (Op::Sub, 0),
                0x24 => (Op::And, 0),
                0x25 => (Op::Or, 0),
                0x26 => (Op::Xor, 0),
                0x27 => (Op::Nor, 0),
                0x2A => (Op::Slt, 0),
                0x2B => (Op::Sltu, 0),
                _ => (Op::Nop, 0),
            },
            0x01 => match rt {
                0x00 => (Op::Bltz, branch),
                0x01 => (Op::Bgez, branch),
                0x10 => (Op::Bltzal, branch),
                0x11 => (Op::Bgezal, branch),
                _ => (Op::Nop, 0),
            },
            0x02 => (Op::J, jump),
            0x03 => (Op::Jal, jump),
            0x04 => (Op::Beq, branch),
            0x05 => (Op::Bne, branch),
            0x06 => (Op::Blez, branch),
            0x07 => (Op::Bgtz, branch),
            0x08 | 0x09 => (Op::Addi, signed),
            0x0A => (Op::Slti, signed),
            0x0B => (Op::Sltiu, signed),
            0x0C => (Op::Andi, unsigned),
            0x0D => (Op::Ori, unsigned),
            0x0E => (Op::Xori, unsigned),
            0x0F => (Op::Lui, word << 16),
            0x10 => match rs {
                0 => (Op::Mfc0, 0),
                4 => (Op::Mtc0, 0),
                _ => (Op::Nop, 0),
            },
            0x12 if word & (1 << 25) != 0 => (Op::Vector, word),
            0x12 => match rs {
                0 => (Op::Mfc2, element),
                2 => (Op::Cfc2, element),
                4 => (Op::Mtc2, element),
                6 => (Op::Ctc2, element),
                _ => (Op::Nop, 0),
            },
            0x20 => (Op::Lb, signed),
            0x21 => (Op::Lh, signed),
            0x23 | 0x27 => (Op::Lw, signed),
            0x24 => (Op::Lbu, signed),
            0x25 => (Op::Lhu, signed),
            0x28 => (Op::Sb, signed),
            0x29 => (Op::Sh, signed),
            0x2B => (Op::Sw, signed),
            0x32 => (Op::Lwc2, element | offset),
            0x3A => (Op::Swc2, element | offset),
            _ => (Op::Nop, 0),
        };
        Self {
            imm,
            op,
            rs,
            rt,
            rd,
        }
    }

    /// The element field of a vector move, load or store.
    #[inline]
    pub fn element(self) -> usize {
        (self.imm >> 16 & 15) as usize
    }

    /// The offset of a vector load or store.
    #[inline]
    pub fn offset(self) -> i32 {
        self.imm as u16 as i16 as i32
    }
}

const WORDS: usize = 1024;

/// The all-stale table every [`Code`] starts as.
static UNDECODED: LazyLock<Arc<[Decoded; WORDS]>> =
    LazyLock::new(|| Arc::new([Decoded::default(); WORDS]));

/// The decoded entries of IMEM, by address. Shared until written, so an RSP that never runs
/// (a recorded task's start) carries no table of its own.
#[derive(Clone)]
pub(super) struct Code(Arc<[Decoded; WORDS]>);

impl Default for Code {
    fn default() -> Self {
        Self(Arc::clone(&UNDECODED))
    }
}

/// Left out of the RSP's own `Debug`: it is what IMEM already says.
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Code")
    }
}

impl Code {
    fn slot(at: u32) -> usize {
        (at >> 2) as usize % WORDS
    }

    /// Whether nothing was ever decoded into this table.
    #[cfg(test)]
    pub fn is_untouched(&self) -> bool {
        Arc::ptr_eq(&self.0, &UNDECODED)
    }

    #[inline]
    pub fn get(&self, at: u32) -> Decoded {
        self.0[Self::slot(at)]
    }

    #[inline]
    pub fn set(&mut self, at: u32, decoded: Decoded) {
        Arc::make_mut(&mut self.0)[Self::slot(at)] = decoded;
    }

    /// Marks stale every word that `len` bytes written from IMEM address `first` touch, wrapping
    /// at the end of IMEM.
    pub fn invalidate(&mut self, first: u32, len: usize) {
        if len == 0 || Arc::ptr_eq(&self.0, &UNDECODED) {
            return;
        }
        let words = ((first as usize & 3) + len).div_ceil(4).min(WORDS);
        let table = Arc::make_mut(&mut self.0);
        for i in 0..words {
            table[(Self::slot(first) + i) % WORDS] = Decoded::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(word: u32, at: u32) -> (Op, u8, u8, u8, u32) {
        let d = Decoded::new(word, at);
        (d.op, d.rs, d.rt, d.rd, d.imm)
    }

    const fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }

    const fn r(rs: u32, rt: u32, rd: u32, sa: u32, funct: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | funct
    }

    #[test]
    fn an_entry_is_eight_bytes() {
        assert_eq!(std::mem::size_of::<Decoded>(), 8);
    }

    #[test]
    fn a_shift_by_an_immediate_keeps_the_amount() {
        let (op, _, rt, rd, imm) = decoded(r(0, 5, 6, 7, 0x03), 0);
        assert_eq!((op, rt, rd, imm), (Op::Sra, 5, 6, 7));
    }

    #[test]
    fn a_register_operation_keeps_its_three_registers() {
        let (op, rs, rt, rd, _) = decoded(r(4, 5, 6, 0, 0x21), 0);
        assert_eq!((op, rs, rt, rd), (Op::Add, 4, 5, 6));
    }

    #[test]
    fn an_immediate_is_extended_as_the_instruction_reads_it() {
        assert_eq!(decoded(i(0x09, 1, 2, 0x8000), 0).4, 0xFFFF_8000); // ADDIU: signed
        assert_eq!(decoded(i(0x0D, 1, 2, 0x8000), 0).4, 0x0000_8000); // ORI: not
        assert_eq!(decoded(i(0x0F, 0, 2, 0x8000), 0).4, 0x8000_0000); // LUI
    }

    #[test]
    fn a_branch_keeps_its_target_from_where_it_sits_and_wraps_in_imem() {
        assert_eq!(decoded(i(0x04, 1, 2, 3), 0x100).4, 0x110);
        assert_eq!(decoded(i(0x05, 1, 2, 0xFFFF), 0x000).4, 0x000);
        assert_eq!(decoded(i(0x07, 1, 0, 1), 0xFFC).4, 0x004);
        assert_eq!(decoded(i(0x06, 1, 0, 0xFFFE), 0x000).4, 0xFFC);
    }

    #[test]
    fn a_jump_keeps_its_target_inside_imem() {
        assert_eq!(decoded(2 << 26 | 0x7FF, 0).4, 0xFFC);
        assert_eq!(decoded(3 << 26 | 0x041, 0x200).4, 0x104);
    }

    #[test]
    fn regimm_names_its_four_branches_and_nothing_else() {
        for (rt, op) in [
            (0x00, Op::Bltz),
            (0x01, Op::Bgez),
            (0x10, Op::Bltzal),
            (0x11, Op::Bgezal),
            (0x02, Op::Nop),
            (0x12, Op::Nop),
        ] {
            assert_eq!(decoded(i(0x01, 1, rt, 0), 0).0, op, "rt {rt:#x}");
        }
    }

    #[test]
    fn a_vector_instruction_keeps_its_whole_word() {
        let vadd = 0x4A00_0010 | 3 << 21 | 2 << 16 | 1 << 11 | 4 << 6;
        assert_eq!((decoded(vadd, 0).0, decoded(vadd, 0).4), (Op::Vector, vadd));
    }

    #[test]
    fn a_vector_load_or_store_keeps_its_signed_offset_and_element() {
        for (opcode, op) in [(0x32, Op::Lwc2), (0x3A, Op::Swc2)] {
            // base r1, vt 2, op 4 (quad), element 9, offset -3
            let word = i(opcode, 1, 2, 4 << 11 | 9 << 7 | 0x7D);
            let d = Decoded::new(word, 0);
            assert_eq!((d.op, d.rs, d.rt, d.rd), (op, 1, 2, 4));
            assert_eq!((d.element(), d.offset()), (9, -3));
        }
    }

    #[test]
    fn a_move_to_or_from_the_vector_unit_keeps_its_element() {
        for (rs, op) in [
            (0, Op::Mfc2),
            (2, Op::Cfc2),
            (4, Op::Mtc2),
            (6, Op::Ctc2),
            (1, Op::Nop),
        ] {
            let word = i(0x12, rs, 3, 4 << 11 | 5 << 7);
            let d = Decoded::new(word, 0);
            assert_eq!(d.op, op, "rs {rs}");
            if op != Op::Nop {
                assert_eq!((d.rt, d.rd, d.element()), (3, 4, 5));
            }
        }
    }

    #[test]
    fn what_the_rsp_does_not_know_does_nothing() {
        for word in [
            r(1, 2, 3, 0, 0x18), // MULT
            i(0x14, 1, 2, 3),    // BEQL
            i(0x2F, 1, 2, 3),    // CACHE
            i(0x10, 1, 2, 3),    // neither MFC0 nor MTC0
        ] {
            assert_eq!(decoded(word, 0).0, Op::Nop, "{word:#010x}");
        }
    }

    fn filled() -> Code {
        let mut code = Code::default();
        for at in (0..0x1000).step_by(4) {
            code.set(at, Decoded::new(0, at));
        }
        code
    }

    /// The addresses of the stale entries.
    fn stale(code: &Code) -> Vec<u32> {
        (0..0x1000)
            .step_by(4)
            .filter(|&at| code.get(at).op == Op::Stale)
            .collect()
    }

    #[test]
    fn a_table_nothing_was_decoded_into_has_no_memory_of_its_own() {
        let mut code = Code::default();
        code.invalidate(0, 0x1000);
        assert!(code.is_untouched(), "it is already all stale");
        code.set(0, Decoded::new(0, 0));
        assert!(!code.is_untouched());
        assert_eq!(
            Code::default().get(0).op,
            Op::Stale,
            "the shared one is as it was"
        );
    }

    #[test]
    fn a_new_table_is_all_stale() {
        assert_eq!(stale(&Code::default()).len(), 1024);
    }

    #[test]
    fn a_write_makes_the_words_it_touches_stale() {
        let mut code = filled();
        code.invalidate(0x106, 8);
        assert_eq!(stale(&code), [0x104, 0x108, 0x10C]);
    }

    #[test]
    fn a_write_past_the_end_of_imem_wraps_to_its_start() {
        let mut code = filled();
        code.invalidate(0xFF8, 16);
        assert_eq!(stale(&code), [0x000, 0x004, 0xFF8, 0xFFC]);
    }

    #[test]
    fn a_write_longer_than_imem_makes_all_of_it_stale() {
        let mut code = filled();
        code.invalidate(0x800, 0x2000);
        assert_eq!(stale(&code).len(), 1024);
    }
}
