//! ARM7TDMI disassembler (ARM 32-bit and Thumb 16-bit).
//!
//! The disassembler is intentionally read-only — it produces human-readable
//! mnemonics for use in the debugger UI, CPU traces and trace-to-file
//! support. It mirrors the subset of instructions implemented by the
//! executor in [`crate::gba::cpu::arm`] and [`crate::gba::cpu::thumb`].
//!
//! Coverage: the whole ARMv4T instruction set the ARM7TDMI executes.
//!
//! * **ARM**: data processing, PSR transfer (MRS/MSR), multiply and multiply
//!   long, single data swap, halfword and signed transfers, single and block
//!   data transfer, branch / branch-with-link, BX and SWI, with all 16
//!   condition codes, in pre-UAL syntax (`LDR{cond}H`, `LDM{cond}IA`).
//! * **Thumb**: formats 1–19. A `BL` pair needs both halfwords for its
//!   target, so [`disasm_thumb_with_next`] takes the following halfword;
//!   [`disasm_thumb`] alone names each half `BL (prefix)` / `BL (suffix)`.
//!
//! Instructions outside this subset disassemble to `"<undefined>"` so that
//! debugger output remains useful even when the executor encounters an
//! unimplemented opcode.

// Match arms below intentionally enumerate the bit-patterns from the ARM /
// Thumb encoding tables for readability; suppress the lint that suggests
// rewriting them as numeric ranges.
#![allow(clippy::manual_range_patterns)]
// Test literals deliberately mirror instruction-encoding bit fields.
#![allow(clippy::unusual_byte_groupings)]

/// Mnemonic suffixes for the 16 ARM condition codes (cond field 0..=15).
const COND_SUFFIX: [&str; 16] = [
    "EQ", "NE", "CS", "CC", "MI", "PL", "VS", "VC", "HI", "LS", "GE", "LT", "GT", "LE", "", "NV",
];

/// Format an ARM 32-bit instruction as a human-readable mnemonic string.
///
/// `pc` is the address of the instruction word being disassembled (i.e. the
/// value the CPU loaded the word from), *not* the prefetched value.
pub fn disasm_arm(instr: u32, pc: u32) -> String {
    let cond = ((instr >> 28) & 0xF) as usize;
    let cond_str = COND_SUFFIX[cond];

    // BX: 0001_0010_1111_1111_1111_0001_xxxx
    if (instr & 0x0FFF_FFF0) == 0x012F_FF10 {
        let rm = instr & 0xF;
        return format!("BX{} R{}", cond_str, rm);
    }

    let bits_27_25 = (instr >> 25) & 0x7;
    match bits_27_25 {
        0b000 if instr & 0x0FC0_00F0 == 0x0000_0090 => disasm_arm_multiply(instr, cond_str),
        0b000 if instr & 0x0F80_00F0 == 0x0080_0090 => disasm_arm_multiply_long(instr, cond_str),
        0b000 if instr & 0x0FB0_0FF0 == 0x0100_0090 => disasm_arm_swap(instr, cond_str),
        0b000 if instr & 0x0E00_0090 == 0x0000_0090 && instr & 0x60 != 0 => {
            disasm_arm_halfword_transfer(instr, cond_str)
        }
        // TST/TEQ/CMP/CMN without S is the PSR transfer space.
        0b000 | 0b001 if instr & 0x0190_0000 == 0x0100_0000 => {
            disasm_arm_psr_transfer(instr, cond_str)
        }
        0b000 | 0b001 => disasm_arm_data_processing(instr, cond_str),
        0b011 if instr & 0x10 != 0 => "<undefined>".to_string(),
        0b010 | 0b011 => disasm_arm_single_data_transfer(instr, cond_str),
        0b100 => disasm_arm_block_transfer(instr, cond_str),
        0b101 => disasm_arm_branch(instr, pc, cond_str),
        0b111 if (instr >> 24) & 0xF == 0xF => {
            let comment = instr & 0x00FF_FFFF;
            format!("SWI{} #0x{:06X}", cond_str, comment)
        }
        _ => "<undefined>".to_string(),
    }
}

fn disasm_arm_multiply(instr: u32, cond_str: &str) -> String {
    let accumulate = (instr >> 21) & 1 != 0;
    let s_suffix = if (instr >> 20) & 1 != 0 { "S" } else { "" };
    let rd = (instr >> 16) & 0xF;
    let rn = (instr >> 12) & 0xF;
    let rs = (instr >> 8) & 0xF;
    let rm = instr & 0xF;
    if accumulate {
        format!("MLA{cond_str}{s_suffix} R{rd}, R{rm}, R{rs}, R{rn}")
    } else {
        format!("MUL{cond_str}{s_suffix} R{rd}, R{rm}, R{rs}")
    }
}

fn disasm_arm_multiply_long(instr: u32, cond_str: &str) -> String {
    let signed = (instr >> 22) & 1 != 0;
    let accumulate = (instr >> 21) & 1 != 0;
    let s_suffix = if (instr >> 20) & 1 != 0 { "S" } else { "" };
    let rd_hi = (instr >> 16) & 0xF;
    let rd_lo = (instr >> 12) & 0xF;
    let rs = (instr >> 8) & 0xF;
    let rm = instr & 0xF;
    let mnemonic = match (signed, accumulate) {
        (false, false) => "UMULL",
        (false, true) => "UMLAL",
        (true, false) => "SMULL",
        (true, true) => "SMLAL",
    };
    format!("{mnemonic}{cond_str}{s_suffix} R{rd_lo}, R{rd_hi}, R{rm}, R{rs}")
}

fn disasm_arm_swap(instr: u32, cond_str: &str) -> String {
    let b_suffix = if (instr >> 22) & 1 != 0 { "B" } else { "" };
    let rn = (instr >> 16) & 0xF;
    let rd = (instr >> 12) & 0xF;
    let rm = instr & 0xF;
    format!("SWP{cond_str}{b_suffix} R{rd}, R{rm}, [R{rn}]")
}

fn disasm_arm_halfword_transfer(instr: u32, cond_str: &str) -> String {
    let p_bit = (instr >> 24) & 1 != 0;
    let u_bit = (instr >> 23) & 1 != 0;
    let imm_form = (instr >> 22) & 1 != 0;
    let w_bit = (instr >> 21) & 1 != 0;
    let l_bit = (instr >> 20) & 1 != 0;
    let rn = (instr >> 16) & 0xF;
    let rd = (instr >> 12) & 0xF;
    // Pre-UAL syntax, as the rest of this file: the condition sits between
    // the base mnemonic and the size suffix (LDR{cond}H).
    let (base, size) = match ((instr >> 5) & 0x3, l_bit) {
        (0b01, false) => ("STR", "H"),
        (0b01, true) => ("LDR", "H"),
        (0b10, true) => ("LDR", "SB"),
        (0b11, true) => ("LDR", "SH"),
        _ => return "<undefined>".to_string(),
    };
    let mnemonic = format!("{base}{cond_str}{size}");
    let sign = if u_bit { "" } else { "-" };
    let offset = if imm_form {
        let imm = ((instr >> 4) & 0xF0) | (instr & 0xF);
        format!("#{sign}0x{imm:X}")
    } else {
        format!("{sign}R{}", instr & 0xF)
    };
    format_arm_transfer(&mnemonic, rd, rn, &offset, p_bit, w_bit)
}

fn format_arm_transfer(
    mnemonic: &str,
    rd: u32,
    rn: u32,
    offset: &str,
    pre_indexed: bool,
    writeback: bool,
) -> String {
    if pre_indexed {
        let bang = if writeback { "!" } else { "" };
        format!("{mnemonic} R{rd}, [R{rn}, {offset}]{bang}")
    } else {
        format!("{mnemonic} R{rd}, [R{rn}], {offset}")
    }
}

fn disasm_arm_psr_transfer(instr: u32, cond_str: &str) -> String {
    let psr = if (instr >> 22) & 1 != 0 {
        "SPSR"
    } else {
        "CPSR"
    };
    if (instr >> 21) & 1 == 0 {
        if instr & 0x0FBF_0FFF == 0x010F_0000 {
            let rd = (instr >> 12) & 0xF;
            return format!("MRS{cond_str} R{rd}, {psr}");
        }
        return "<undefined>".to_string();
    }
    let mask = (instr >> 16) & 0xF;
    let fields: String = [(8, 'f'), (4, 's'), (2, 'x'), (1, 'c')]
        .iter()
        .filter(|(bit, _)| mask & bit != 0)
        .map(|(_, c)| *c)
        .collect();
    let source = if (instr >> 25) & 1 != 0 {
        let imm = instr & 0xFF;
        let rotate = ((instr >> 8) & 0xF) * 2;
        format!("#0x{:X}", imm.rotate_right(rotate))
    } else {
        format!("R{}", instr & 0xF)
    };
    format!("MSR{cond_str} {psr}_{fields}, {source}")
}

fn disasm_arm_block_transfer(instr: u32, cond_str: &str) -> String {
    let p_bit = (instr >> 24) & 1 != 0;
    let u_bit = (instr >> 23) & 1 != 0;
    let s_bit = (instr >> 22) & 1 != 0;
    let w_bit = (instr >> 21) & 1 != 0;
    let l_bit = (instr >> 20) & 1 != 0;
    let rn = (instr >> 16) & 0xF;
    let op = if l_bit { "LDM" } else { "STM" };
    let mode = match (p_bit, u_bit) {
        (false, true) => "IA",
        (true, true) => "IB",
        (false, false) => "DA",
        (true, false) => "DB",
    };
    let bang = if w_bit { "!" } else { "" };
    let caret = if s_bit { "^" } else { "" };
    let regs: Vec<String> = (0..16)
        .filter(|i| instr & (1 << i) != 0)
        .map(|i| format!("R{i}"))
        .collect();
    format!(
        "{op}{cond_str}{mode} R{rn}{bang}, {{{}}}{caret}",
        regs.join(", ")
    )
}

fn disasm_arm_data_processing(instr: u32, cond_str: &str) -> String {
    let opcode = ((instr >> 21) & 0xF) as usize;
    let s_bit = (instr >> 20) & 1 != 0;
    let rn = (instr >> 16) & 0xF;
    let rd = (instr >> 12) & 0xF;
    let i_bit = (instr >> 25) & 1 != 0;

    let mnemonic = [
        "AND", "EOR", "SUB", "RSB", "ADD", "ADC", "SBC", "RSC", "TST", "TEQ", "CMP", "CMN", "ORR",
        "MOV", "BIC", "MVN",
    ][opcode];

    // TST/TEQ/CMP/CMN always set flags; the S-bit suffix is suppressed so
    // disassembly matches the canonical mnemonic.
    let is_test = matches!(opcode, 0x8 | 0x9 | 0xA | 0xB);
    let s_suffix = if s_bit && !is_test { "S" } else { "" };

    let op2 = format_arm_operand2(instr, i_bit);

    match opcode {
        // <op>{cond} Rd, Rn, op2 — write to Rd and read Rn.
        0x0 | 0x1 | 0x2 | 0x3 | 0x4 | 0x5 | 0x6 | 0x7 | 0xC | 0xE => {
            format!(
                "{}{}{} R{}, R{}, {}",
                mnemonic, cond_str, s_suffix, rd, rn, op2
            )
        }
        // TST/TEQ/CMP/CMN: no Rd, only Rn vs op2.
        0x8 | 0x9 | 0xA | 0xB => {
            format!("{}{} R{}, {}", mnemonic, cond_str, rn, op2)
        }
        // MOV/MVN: only Rd, op2 (Rn is ignored).
        0xD | 0xF => {
            format!("{}{}{} R{}, {}", mnemonic, cond_str, s_suffix, rd, op2)
        }
        _ => unreachable!(),
    }
}

fn format_arm_operand2(instr: u32, i_bit: bool) -> String {
    if i_bit {
        let imm = instr & 0xFF;
        let rotate = ((instr >> 8) & 0xF) * 2;
        if rotate == 0 {
            format!("#0x{:X}", imm)
        } else {
            format!("#0x{:X}", imm.rotate_right(rotate))
        }
    } else {
        let rm = instr & 0xF;
        let shift_imm = (instr >> 4) & 1 == 0;
        let shift_type = (instr >> 5) & 0x3;
        let shift_name = ["LSL", "LSR", "ASR", "ROR"][shift_type as usize];
        if shift_imm {
            let amount = (instr >> 7) & 0x1F;
            format_arm_shifted_register(rm, shift_type, shift_name, amount)
        } else {
            let rs = (instr >> 8) & 0xF;
            format!("R{}, {} R{}", rm, shift_name, rs)
        }
    }
}

/// Format `Rm` with an immediate shift, applying ARM's special-case encodings:
///
/// * `LSL #0`   → bare `Rm` (no shift applied).
/// * `LSR #0`   → encodes `LSR #32` (the executor treats it as such).
/// * `ASR #0`   → encodes `ASR #32`.
/// * `ROR #0`   → `RRX` (rotate right with extend through carry).
///
/// These match the semantics implemented in [`crate::gba::cpu::arm`] so that
/// disassembled output reflects what the executor actually does.
fn format_arm_shifted_register(rm: u32, shift_type: u32, shift_name: &str, amount: u32) -> String {
    if amount == 0 {
        match shift_type {
            0 => format!("R{}", rm),                         // LSL #0 — no shift
            1 | 2 => format!("R{}, {} #32", rm, shift_name), // LSR/ASR #0 means #32
            3 => format!("R{}, RRX", rm),                    // ROR #0 means RRX
            _ => unreachable!(),
        }
    } else {
        format!("R{}, {} #{}", rm, shift_name, amount)
    }
}

fn disasm_arm_single_data_transfer(instr: u32, cond_str: &str) -> String {
    let i_bit = (instr >> 25) & 1 != 0;
    let p_bit = (instr >> 24) & 1 != 0; // pre-index when set
    let u_bit = (instr >> 23) & 1 != 0; // add when set
    let b_bit = (instr >> 22) & 1 != 0; // byte access when set
    let w_bit = (instr >> 21) & 1 != 0; // writeback when set
    let l_bit = (instr >> 20) & 1 != 0; // load when set
    let rn = (instr >> 16) & 0xF;
    let rd = (instr >> 12) & 0xF;

    let op = if l_bit { "LDR" } else { "STR" };
    let b_suffix = if b_bit { "B" } else { "" };

    let offset = if i_bit {
        // Register offset (with optional shift). Same special-case encodings
        // as data-processing operand2: LSL #0 = no shift, LSR/ASR #0 = #32,
        // ROR #0 = RRX.
        let rm = instr & 0xF;
        let shift_type = (instr >> 5) & 0x3;
        let amount = (instr >> 7) & 0x1F;
        let shift_name = ["LSL", "LSR", "ASR", "ROR"][shift_type as usize];
        let sign = if u_bit { "" } else { "-" };
        let rm_part = format_arm_shifted_register(rm, shift_type, shift_name, amount);
        format!("{}{}", sign, rm_part)
    } else {
        // 12-bit immediate offset.
        let imm = instr & 0xFFF;
        let sign = if u_bit { "" } else { "-" };
        format!("#{}0x{:X}", sign, imm)
    };

    if p_bit {
        let writeback = if w_bit { "!" } else { "" };
        format!(
            "{}{}{} R{}, [R{}, {}]{}",
            op, cond_str, b_suffix, rd, rn, offset, writeback
        )
    } else {
        // Post-indexed; W bit selects user-mode access, but for normal
        // disassembly we just emit the post-index form.
        format!(
            "{}{}{} R{}, [R{}], {}",
            op, cond_str, b_suffix, rd, rn, offset
        )
    }
}

fn disasm_arm_branch(instr: u32, pc: u32, cond_str: &str) -> String {
    let link = (instr >> 24) & 1 != 0;
    let offset24 = (instr & 0x00FF_FFFF) as i32;
    let signed = ((offset24 << 8) >> 8) << 2;
    // Real ARM PC is 8 bytes ahead during execute.
    let target = pc.wrapping_add(8).wrapping_add(signed as u32);
    let mnemonic = if link { "BL" } else { "B" };
    format!("{}{} #0x{:08X}", mnemonic, cond_str, target)
}

/// Format a Thumb 16-bit instruction as a human-readable mnemonic string.
///
/// `pc` is the address of the instruction halfword being disassembled.
pub fn disasm_thumb(instr: u16, pc: u32) -> String {
    let top5 = instr >> 11;
    match top5 {
        0b00000 | 0b00001 | 0b00010 => disasm_thumb_format1(instr),
        0b00011 => disasm_thumb_format2(instr),
        0b00100 | 0b00101 | 0b00110 | 0b00111 => disasm_thumb_format3(instr),
        0b01000 | 0b01001 => {
            if instr & 0xFC00 == 0x4000 {
                disasm_thumb_format4(instr)
            } else if instr & 0xFC00 == 0x4400 {
                disasm_thumb_format5(instr)
            } else {
                disasm_thumb_format6(instr, pc)
            }
        }
        0b01010 | 0b01011 if instr & 0x0200 == 0 => disasm_thumb_format7(instr),
        0b01010 | 0b01011 => disasm_thumb_format8(instr),
        0b01100..=0b01111 => disasm_thumb_format9(instr),
        0b10000 | 0b10001 => disasm_thumb_format10(instr),
        0b10010 | 0b10011 => disasm_thumb_format11(instr),
        0b10100 | 0b10101 => disasm_thumb_format12(instr, pc),
        0b10110 if instr & 0xFF00 == 0xB000 => disasm_thumb_format13(instr),
        0b10110 | 0b10111 if instr & 0xF600 == 0xB400 => disasm_thumb_format14(instr),
        0b11000 | 0b11001 => disasm_thumb_format15(instr),
        0b11010 | 0b11011 => disasm_thumb_format16(instr, pc),
        0b11100 => disasm_thumb_format18(instr, pc),
        0b11110 => "BL (prefix)".to_string(),
        0b11111 => "BL (suffix)".to_string(),
        _ => "<undefined>".to_string(),
    }
}

/// Like [`disasm_thumb`], but given the halfword that follows `instr` so a
/// Thumb `BL` pair (format 19) can be shown with its full target address on
/// the prefix halfword. Any other instruction ignores `next`.
pub fn disasm_thumb_with_next(instr: u16, next: u16, pc: u32) -> String {
    if instr & 0xF800 == 0xF000 && next & 0xF800 == 0xF800 {
        let hi = (((instr & 0x7FF) as i32) << 21) >> 9; // sign-extended << 12
        let lo = ((next & 0x7FF) as i32) << 1;
        let target = (pc.wrapping_add(4) as i32).wrapping_add(hi + lo) as u32;
        return format!("BL #0x{target:08X}");
    }
    disasm_thumb(instr, pc)
}

fn thumb_reg_list(list: u16) -> String {
    (0..8)
        .filter(|i| list & (1 << i) != 0)
        .map(|i| format!("R{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn disasm_thumb_format7(instr: u16) -> String {
    let load = (instr >> 11) & 1 != 0;
    let byte = (instr >> 10) & 1 != 0;
    let ro = (instr >> 6) & 0x7;
    let rb = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let op = if load { "LDR" } else { "STR" };
    let b = if byte { "B" } else { "" };
    format!("{op}{b} R{rd}, [R{rb}, R{ro}]")
}

fn disasm_thumb_format8(instr: u16) -> String {
    let ro = (instr >> 6) & 0x7;
    let rb = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let op = match (instr >> 10) & 0x3 {
        0b00 => "STRH",
        0b01 => "LDRSB",
        0b10 => "LDRH",
        _ => "LDRSH",
    };
    format!("{op} R{rd}, [R{rb}, R{ro}]")
}

fn disasm_thumb_format9(instr: u16) -> String {
    let byte = (instr >> 12) & 1 != 0;
    let load = (instr >> 11) & 1 != 0;
    let imm5 = (instr >> 6) & 0x1F;
    let rb = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let op = if load { "LDR" } else { "STR" };
    let (b, offset) = if byte { ("B", imm5) } else { ("", imm5 << 2) };
    format!("{op}{b} R{rd}, [R{rb}, #0x{offset:X}]")
}

fn disasm_thumb_format10(instr: u16) -> String {
    let load = (instr >> 11) & 1 != 0;
    let offset = ((instr >> 6) & 0x1F) << 1;
    let rb = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let op = if load { "LDRH" } else { "STRH" };
    format!("{op} R{rd}, [R{rb}, #0x{offset:X}]")
}

fn disasm_thumb_format11(instr: u16) -> String {
    let load = (instr >> 11) & 1 != 0;
    let rd = (instr >> 8) & 0x7;
    let offset = (instr & 0xFF) << 2;
    let op = if load { "LDR" } else { "STR" };
    format!("{op} R{rd}, [SP, #0x{offset:X}]")
}

fn disasm_thumb_format12(instr: u16, pc: u32) -> String {
    let sp = (instr >> 11) & 1 != 0;
    let rd = (instr >> 8) & 0x7;
    let offset = ((instr & 0xFF) as u32) << 2;
    if sp {
        format!("ADD R{rd}, SP, #0x{offset:X}")
    } else {
        let target = (pc.wrapping_add(4) & !0x2).wrapping_add(offset);
        format!("ADD R{rd}, PC, #0x{offset:X} ; =0x{target:08X}")
    }
}

fn disasm_thumb_format13(instr: u16) -> String {
    let offset = (instr & 0x7F) << 2;
    let sign = if (instr >> 7) & 1 != 0 { "-" } else { "" };
    format!("ADD SP, #{sign}0x{offset:X}")
}

fn disasm_thumb_format15(instr: u16) -> String {
    let load = (instr >> 11) & 1 != 0;
    let rb = (instr >> 8) & 0x7;
    let op = if load { "LDMIA" } else { "STMIA" };
    format!("{op} R{rb}!, {{{}}}", thumb_reg_list(instr & 0xFF))
}

fn disasm_thumb_format1(instr: u16) -> String {
    let op = (instr >> 11) & 0x3;
    let amount = (instr >> 6) & 0x1F;
    let rs = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let mnemonic = ["LSL", "LSR", "ASR"][op as usize];
    // For LSR/ASR, the encoded amount of 0 means "shift by 32" (matches the
    // executor in `crate::gba::cpu::thumb::exec_format1`). LSL #0 is a plain
    // register move and is rendered with #0.
    let display_amount = if amount == 0 && (op == 0b01 || op == 0b10) {
        32
    } else {
        amount
    };
    format!("{} R{}, R{}, #{}", mnemonic, rd, rs, display_amount)
}

fn disasm_thumb_format2(instr: u16) -> String {
    let imm_flag = (instr >> 10) & 1 != 0;
    let op_sub = (instr >> 9) & 1 != 0;
    let rn_or_imm = (instr >> 6) & 0x7;
    let rs = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let mnemonic = if op_sub { "SUB" } else { "ADD" };
    if imm_flag {
        format!("{} R{}, R{}, #{}", mnemonic, rd, rs, rn_or_imm)
    } else {
        format!("{} R{}, R{}, R{}", mnemonic, rd, rs, rn_or_imm)
    }
}

fn disasm_thumb_format3(instr: u16) -> String {
    let op = (instr >> 11) & 0x3;
    let rd = (instr >> 8) & 0x7;
    let imm = instr & 0xFF;
    let mnemonic = ["MOV", "CMP", "ADD", "SUB"][op as usize];
    format!("{} R{}, #{}", mnemonic, rd, imm)
}

fn disasm_thumb_format4(instr: u16) -> String {
    let op = (instr >> 6) & 0xF;
    let rs = (instr >> 3) & 0x7;
    let rd = instr & 0x7;
    let mnemonic = [
        "AND", "EOR", "LSL", "LSR", "ASR", "ADC", "SBC", "ROR", "TST", "NEG", "CMP", "CMN", "ORR",
        "MUL", "BIC", "MVN",
    ][op as usize];
    format!("{} R{}, R{}", mnemonic, rd, rs)
}

fn disasm_thumb_format5(instr: u16) -> String {
    let op = (instr >> 8) & 0x3;
    let h1 = (instr >> 7) & 1;
    let h2 = (instr >> 6) & 1;
    let rs = ((instr >> 3) & 0x7) | (h2 << 3);
    let rd = (instr & 0x7) | (h1 << 3);
    match op {
        0b00 => format!("ADD R{}, R{}", rd, rs),
        0b01 => format!("CMP R{}, R{}", rd, rs),
        0b10 => format!("MOV R{}, R{}", rd, rs),
        0b11 => format!("BX R{}", rs),
        _ => unreachable!(),
    }
}

fn disasm_thumb_format6(instr: u16, pc: u32) -> String {
    let rd = (instr >> 8) & 0x7;
    let imm = (instr & 0xFF) as u32;
    // PC bit 1 forced to zero, then add imm * 4. PC is already 4 ahead during execute.
    let base = (pc.wrapping_add(4)) & !0x2;
    let target = base.wrapping_add(imm << 2);
    format!("LDR R{}, [PC, #0x{:X}] ; =0x{:08X}", rd, imm << 2, target)
}

fn disasm_thumb_format14(instr: u16) -> String {
    let load = (instr >> 11) & 1 != 0;
    let extra = (instr >> 8) & 1 != 0;
    let reg_list = (instr & 0xFF) as u8;
    let mnemonic = if load { "POP" } else { "PUSH" };
    let extra_reg = if load { "PC" } else { "LR" };
    let mut regs: Vec<String> = (0..8)
        .filter(|i| reg_list & (1 << i) != 0)
        .map(|i| format!("R{}", i))
        .collect();
    if extra {
        regs.push(extra_reg.to_string());
    }
    format!("{} {{{}}}", mnemonic, regs.join(", "))
}

fn disasm_thumb_format16(instr: u16, pc: u32) -> String {
    let cond = ((instr >> 8) & 0xF) as usize;
    if cond == 0xF {
        let comment = instr & 0xFF;
        return format!("SWI #0x{:02X}", comment);
    }
    if cond == 0xE {
        return "<undefined>".to_string();
    }
    let offset = ((instr & 0xFF) as i8) as i32 * 2;
    // Thumb PC is 4 ahead during execute.
    let target = (pc.wrapping_add(4) as i32).wrapping_add(offset) as u32;
    format!("B{} #0x{:08X}", COND_SUFFIX[cond], target)
}

fn disasm_thumb_format18(instr: u16, pc: u32) -> String {
    let offset11 = (instr & 0x7FF) as i32;
    let signed = ((offset11 << 21) >> 21) << 1;
    let target = (pc.wrapping_add(4) as i32).wrapping_add(signed) as u32;
    format!("B #0x{:08X}", target)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------------------------------------------------------------
    // ARM
    // ---------------------------------------------------------------

    #[test]
    fn arm_data_processing_add_immediate() {
        // ADD R1, R2, #0x10  (cond=AL, I=1, opcode=0x4)
        // 1110_001_0100_0_0010_0001_0000_00010000
        let instr = 0xE282_1010;
        assert_eq!(disasm_arm(instr, 0), "ADD R1, R2, #0x10");
    }

    #[test]
    fn arm_data_processing_adds_uses_s_suffix() {
        // ADDS R0, R0, #1
        let instr = 0xE290_0001;
        assert_eq!(disasm_arm(instr, 0), "ADDS R0, R0, #0x1");
    }

    #[test]
    fn arm_data_processing_register_form() {
        // ADD R3, R4, R5
        // cond=1110, 000, opcode=0100, S=0, Rn=4, Rd=3, shifter=R5 (LSL #0)
        let instr = 0xE084_3005;
        assert_eq!(disasm_arm(instr, 0), "ADD R3, R4, R5");
    }

    #[test]
    fn arm_data_processing_register_with_shift() {
        // ADD R0, R1, R2, LSL #4
        // shifter = Rm=2, shift=000_(LSL), shift_imm bit 4 =0, amount=4
        let instr = 0xE081_0202;
        assert_eq!(disasm_arm(instr, 0), "ADD R0, R1, R2, LSL #4");
    }

    #[test]
    fn arm_shifter_lsr_zero_renders_as_shift_by_32() {
        // ADD R0, R1, R2, LSR #0  — encoded amount=0, shift_type=01.
        // The ARM7TDMI treats this as LSR #32, so the disassembler must too.
        let instr = 0xE081_0022;
        assert_eq!(disasm_arm(instr, 0), "ADD R0, R1, R2, LSR #32");
    }

    #[test]
    fn arm_shifter_asr_zero_renders_as_shift_by_32() {
        // ADD R0, R1, R2, ASR #0 — encoded amount=0, shift_type=10.
        let instr = 0xE081_0042;
        assert_eq!(disasm_arm(instr, 0), "ADD R0, R1, R2, ASR #32");
    }

    #[test]
    fn arm_shifter_ror_zero_renders_as_rrx() {
        // ADD R0, R1, R2, ROR #0 — encoded amount=0, shift_type=11; means RRX.
        let instr = 0xE081_0062;
        assert_eq!(disasm_arm(instr, 0), "ADD R0, R1, R2, RRX");
    }

    #[test]
    fn arm_data_processing_mov_immediate() {
        // MOV R0, #0x12
        let instr = 0xE3A0_0012;
        assert_eq!(disasm_arm(instr, 0), "MOV R0, #0x12");
    }

    #[test]
    fn arm_data_processing_movs_register() {
        // MOVS R0, R1
        let instr = 0xE1B0_0001;
        assert_eq!(disasm_arm(instr, 0), "MOVS R0, R1");
    }

    #[test]
    fn arm_data_processing_cmp_immediate_no_s_suffix() {
        // CMP R0, #5
        let instr = 0xE350_0005;
        assert_eq!(disasm_arm(instr, 0), "CMP R0, #0x5");
    }

    #[test]
    fn arm_data_processing_all_test_ops_render_without_s() {
        // TST R0, #1 / TEQ R0, #1 / CMP R0, #1 / CMN R0, #1
        assert_eq!(disasm_arm(0xE310_0001, 0), "TST R0, #0x1");
        assert_eq!(disasm_arm(0xE330_0001, 0), "TEQ R0, #0x1");
        assert_eq!(disasm_arm(0xE350_0001, 0), "CMP R0, #0x1");
        assert_eq!(disasm_arm(0xE370_0001, 0), "CMN R0, #0x1");
    }

    #[test]
    fn arm_data_processing_mvn_register() {
        // MVN R0, R1
        let instr = 0xE1E0_0001;
        assert_eq!(disasm_arm(instr, 0), "MVN R0, R1");
    }

    #[test]
    fn arm_branch_forward() {
        // B #0x10 from PC=0  -> offset24 = 0x000000 means target = pc+8.
        let instr = 0xEA00_0000;
        assert_eq!(disasm_arm(instr, 0), "B #0x00000008");
    }

    #[test]
    fn arm_branch_with_link_and_negative_offset() {
        // BL with offset24 = 0xFFFFFE -> signed = -8 -> target = pc+8-8 = pc.
        let instr = 0xEBFF_FFFE;
        assert_eq!(disasm_arm(instr, 0x100), "BL #0x00000100");
    }

    #[test]
    fn arm_branch_uses_condition_code() {
        // BEQ #0x10 (cond=0000=EQ) at pc=0 -> target = 8 + 0 = 8
        let instr = 0x0A00_0000;
        assert_eq!(disasm_arm(instr, 0), "BEQ #0x00000008");
    }

    #[test]
    fn arm_bx_register() {
        // BX R14
        let instr = 0xE12F_FF1E;
        assert_eq!(disasm_arm(instr, 0), "BX R14");
    }

    #[test]
    fn arm_ldr_pre_indexed_immediate() {
        // LDR R0, [R1, #4]  cond=1110, 010, P=1, U=1, B=0, W=0, L=1, Rn=1, Rd=0, imm12=4
        let instr = 0xE591_0004;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, #0x4]");
    }

    #[test]
    fn arm_ldrb_pre_indexed_immediate() {
        // LDRB R0, [R1, #4]
        let instr = 0xE5D1_0004;
        assert_eq!(disasm_arm(instr, 0), "LDRB R0, [R1, #0x4]");
    }

    #[test]
    fn arm_str_post_indexed_immediate_negative() {
        // STR R0, [R1], #-4  P=0, U=0, L=0
        let instr = 0xE401_0004;
        assert_eq!(disasm_arm(instr, 0), "STR R0, [R1], #-0x4");
    }

    #[test]
    fn arm_ldr_with_writeback() {
        // LDR R0, [R1, #4]!  W=1
        let instr = 0xE5B1_0004;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, #0x4]!");
    }

    #[test]
    fn arm_ldr_register_offset_with_shift_special_cases() {
        // LDR R0, [R1, R2]  (LSL #0 → bare register)
        // I=1, P=1, U=1, B=0, W=0, L=1, Rn=1, Rd=0, shift_type=00, amount=0, Rm=2
        let instr = 0xE791_0002;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, R2]");
        // LDR R0, [R1, R2, LSR #32]   — amount=0, shift_type=01.
        let instr = 0xE791_0022;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, R2, LSR #32]");
        // LDR R0, [R1, R2, ASR #32]   — amount=0, shift_type=10.
        let instr = 0xE791_0042;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, R2, ASR #32]");
        // LDR R0, [R1, R2, RRX]       — amount=0, shift_type=11.
        let instr = 0xE791_0062;
        assert_eq!(disasm_arm(instr, 0), "LDR R0, [R1, R2, RRX]");
    }

    #[test]
    fn arm_swi() {
        // SWI #0x123456
        let instr = 0xEF12_3456;
        assert_eq!(disasm_arm(instr, 0), "SWI #0x123456");
    }

    #[test]
    fn arm_undefined_opcode_class() {
        // bits_27_25 = 0b110 — coprocessor data transfer, not yet supported.
        let instr = 0xEC00_0000;
        assert_eq!(disasm_arm(instr, 0), "<undefined>");
    }

    // ---------------------------------------------------------------
    // Thumb
    #[test]
    fn arm_mul_and_mla() {
        // MUL R0, R1, R2: cond=AL, Rd=0 (19-16), Rs=2 (11-8), 1001, Rm=1
        assert_eq!(disasm_arm(0xE000_0291, 0), "MUL R0, R1, R2");
        // MULS R3, R4, R5
        assert_eq!(disasm_arm(0xE013_0594, 0), "MULS R3, R4, R5");
        // MLA R0, R1, R2, R3: A=1, Rn=3 (15-12)
        assert_eq!(disasm_arm(0xE020_3291, 0), "MLA R0, R1, R2, R3");
        // MULNE R0, R1, R2
        assert_eq!(disasm_arm(0x1000_0291, 0), "MULNE R0, R1, R2");
    }

    #[test]
    fn arm_long_multiplies() {
        // UMULL R0, R1, R2, R3: RdHi=1 (19-16), RdLo=0 (15-12), Rs=3, Rm=2
        assert_eq!(disasm_arm(0xE081_0392, 0), "UMULL R0, R1, R2, R3");
        // UMLAL: A=1
        assert_eq!(disasm_arm(0xE0A1_0392, 0), "UMLAL R0, R1, R2, R3");
        // SMULL: U(signed)=1
        assert_eq!(disasm_arm(0xE0C1_0392, 0), "SMULL R0, R1, R2, R3");
        // SMLALS: signed, accumulate, S
        assert_eq!(disasm_arm(0xE0F1_0392, 0), "SMLALS R0, R1, R2, R3");
    }

    #[test]
    fn arm_swp() {
        // SWP R0, R1, [R2]: Rn=2 (19-16), Rd=0 (15-12), Rm=1
        assert_eq!(disasm_arm(0xE102_0091, 0), "SWP R0, R1, [R2]");
        assert_eq!(disasm_arm(0xE142_0091, 0), "SWPB R0, R1, [R2]");
    }

    #[test]
    fn arm_halfword_and_signed_transfers() {
        // LDRH R0, [R1, #0x12]: P=1 U=1 I=1 L=1, imm hi=1 lo=2, SH=01
        assert_eq!(disasm_arm(0xE1D1_01B2, 0), "LDRH R0, [R1, #0x12]");
        // STRH R0, [R1, #-0x4]: U=0, L=0
        assert_eq!(disasm_arm(0xE141_00B4, 0), "STRH R0, [R1, #-0x4]");
        // LDRSB R2, [R3, R4]: register offset, SH=10
        assert_eq!(disasm_arm(0xE193_20D4, 0), "LDRSB R2, [R3, R4]");
        // LDRSH R2, [R3], #0x2: post-indexed, SH=11
        assert_eq!(disasm_arm(0xE0D3_20F2, 0), "LDRSH R2, [R3], #0x2");
        // LDRH R0, [R1, #0x2]!: writeback
        assert_eq!(disasm_arm(0xE1F1_00B2, 0), "LDRH R0, [R1, #0x2]!");
    }

    #[test]
    fn arm_mrs_msr() {
        assert_eq!(disasm_arm(0xE10F_0000, 0), "MRS R0, CPSR");
        assert_eq!(disasm_arm(0xE14F_1000, 0), "MRS R1, SPSR");
        // MSR CPSR_fc, R0 (field mask f+c = 1001)
        assert_eq!(disasm_arm(0xE129_F000, 0), "MSR CPSR_fc, R0");
        // MSR SPSR_f, #0xF0000000 (imm 0xF0 ror 8)
        assert_eq!(disasm_arm(0xE368_F4F0, 0), "MSR SPSR_f, #0xF0000000");
    }

    #[test]
    fn arm_ldm_stm() {
        // STMDB R13!, {R0, R1, R14}: P=1 U=0 W=1 L=0
        assert_eq!(disasm_arm(0xE92D_4003, 0), "STMDB R13!, {R0, R1, R14}");
        // LDMIA R13!, {R0, R1, R15}
        assert_eq!(disasm_arm(0xE8BD_8003, 0), "LDMIA R13!, {R0, R1, R15}");
        // LDMIB R2, {R3}
        assert_eq!(disasm_arm(0xE992_0008, 0), "LDMIB R2, {R3}");
        // STMDA R4, {R5}^ (S bit)
        assert_eq!(disasm_arm(0xE844_0020, 0), "STMDA R4, {R5}^");
    }

    #[test]
    fn arm_register_shift_and_test_ops_still_decode_as_alu() {
        // ADD R0, R1, R2, LSL R3 (bit 4 set, bit 7 clear) is not a multiply.
        assert_eq!(disasm_arm(0xE081_0312, 0), "ADD R0, R1, R2, LSL R3");
        // TST R0, #1 with S=1 is ALU, not MSR.
        assert_eq!(disasm_arm(0xE310_0001, 0), "TST R0, #0x1");
    }

    // ---------------------------------------------------------------

    #[test]
    fn thumb_format1_lsl_immediate() {
        // LSL R0, R1, #2  -> 000_00_00010_001_000
        let instr = 0b00000_00010_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "LSL R0, R1, #2");
    }

    #[test]
    fn thumb_format1_asr_immediate() {
        // ASR R2, R3, #5
        let instr = 0b00010_00101_011_010u16;
        assert_eq!(disasm_thumb(instr, 0), "ASR R2, R3, #5");
    }

    #[test]
    fn thumb_format1_lsr_zero_renders_as_shift_by_32() {
        // LSR R0, R1, #0  → encoded amount=0 means LSR #32 (matches executor).
        let instr = 0b00001_00000_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "LSR R0, R1, #32");
    }

    #[test]
    fn thumb_format1_asr_zero_renders_as_shift_by_32() {
        // ASR R0, R1, #0  → encoded amount=0 means ASR #32.
        let instr = 0b00010_00000_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "ASR R0, R1, #32");
    }

    #[test]
    fn thumb_format1_lsl_zero_stays_zero() {
        // LSL R0, R1, #0 — plain register copy; renders with #0.
        let instr = 0b00000_00000_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "LSL R0, R1, #0");
    }

    #[test]
    fn thumb_format2_add_register() {
        // ADD R2, R0, R1 (imm=0, op_sub=0)
        let instr = 0b0001100_001_000_010u16;
        assert_eq!(disasm_thumb(instr, 0), "ADD R2, R0, R1");
    }

    #[test]
    fn thumb_format2_sub_immediate3() {
        // SUB R0, R1, #7 (imm=1, op_sub=1, imm3=7)
        let instr = 0b0001111_111_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "SUB R0, R1, #7");
    }

    #[test]
    fn thumb_format3_mov_immediate() {
        // MOV R0, #42
        let instr = 0b00100_000_00101010u16;
        assert_eq!(disasm_thumb(instr, 0), "MOV R0, #42");
    }

    #[test]
    fn thumb_format3_cmp_immediate() {
        // CMP R3, #10
        let instr = 0b00101_011_00001010u16;
        assert_eq!(disasm_thumb(instr, 0), "CMP R3, #10");
    }

    #[test]
    fn thumb_format4_and_register() {
        // AND R0, R1: 010000_0000_001_000
        let instr = 0b010000_0000_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "AND R0, R1");
    }

    #[test]
    fn thumb_format4_mul_register() {
        // MUL R2, R3: 010000_1101_011_010
        let instr = 0b010000_1101_011_010u16;
        assert_eq!(disasm_thumb(instr, 0), "MUL R2, R3");
    }

    #[test]
    fn thumb_format5_mov_high_register() {
        // MOV R8, R1  (op=10, h1=1, h2=0, Rs=1, Rd=0)
        let instr = 0b010001_10_10_001_000u16;
        assert_eq!(disasm_thumb(instr, 0), "MOV R8, R1");
    }

    #[test]
    fn thumb_format5_bx_register() {
        // BX R14  (op=11, h1=0, h2=1, Rs=110, Rd ignored)
        let instr = 0b010001_11_01_110_000u16;
        assert_eq!(disasm_thumb(instr, 0), "BX R14");
    }

    #[test]
    fn thumb_format6_pc_relative_load() {
        // LDR R0, [PC, #0x10]  imm = 4 -> imm*4 = 0x10
        let instr = 0b01001_000_00000100u16;
        // PC = 0 -> base = (0+4) & !2 = 4 -> target = 4 + 0x10 = 0x14
        let s = disasm_thumb(instr, 0);
        assert_eq!(s, "LDR R0, [PC, #0x10] ; =0x00000014");
    }

    #[test]
    fn thumb_format14_push_with_lr() {
        // PUSH {R0, R1, LR}  -> 1011_0_10_1_0000_0011
        let instr = 0b1011_0_10_1_0000_0011u16;
        assert_eq!(disasm_thumb(instr, 0), "PUSH {R0, R1, LR}");
    }

    #[test]
    fn thumb_format14_pop_with_pc() {
        // POP {R0, PC}
        let instr = 0b1011_1_10_1_0000_0001u16;
        assert_eq!(disasm_thumb(instr, 0), "POP {R0, PC}");
    }

    #[test]
    fn thumb_format14_push_no_extra() {
        // PUSH {R3, R4}
        let instr = 0b1011_0_10_0_0001_1000u16;
        assert_eq!(disasm_thumb(instr, 0), "PUSH {R3, R4}");
    }

    #[test]
    fn thumb_format16_conditional_branch() {
        // BEQ #0x10  (cond=0000=EQ, offset8=6 -> *2 = +12, pc+4+12 = 0x10)
        let instr = 0b1101_0000_0000_0110u16;
        assert_eq!(disasm_thumb(instr, 0), "BEQ #0x00000010");
    }

    #[test]
    fn thumb_format16_negative_branch() {
        // BNE with signed offset -2 (offset8 = 0xFF -> -1 *2 = -2). PC=4 -> 4+4-2 = 6
        let instr = 0b1101_0001_1111_1111u16;
        assert_eq!(disasm_thumb(instr, 4), "BNE #0x00000006");
    }

    #[test]
    fn thumb_format16_swi() {
        // SWI #0x12 -> 1101_1111_00010010
        let instr = 0b1101_1111_00010010u16;
        assert_eq!(disasm_thumb(instr, 0), "SWI #0x12");
    }

    #[test]
    fn thumb_format18_unconditional_branch() {
        // B #0xC  (offset11 = 4 -> *2 = 8, PC=0 -> pc+4+8 = 0xC)
        let instr = 0b11100_000_0000_0100u16;
        assert_eq!(disasm_thumb(instr, 0), "B #0x0000000C");
    }

    #[test]
    fn thumb_undefined_opcode() {
        // 0b11101 is the ARMv5 BLX suffix: undefined on the ARM7TDMI.
        assert_eq!(disasm_thumb(0xE800, 0), "<undefined>");
        // Format 16 with cond=1110 is undefined.
        assert_eq!(disasm_thumb(0xDE00, 0), "<undefined>");
    }

    #[test]
    fn thumb_format7_register_offset_load_store() {
        // STR R0, [R1, R2]: 0101 L=0 B=0 0 Ro=2 Rb=1 Rd=0
        assert_eq!(disasm_thumb(0x5088, 0), "STR R0, [R1, R2]");
        // LDRB R3, [R4, R5]: L=1 B=1
        assert_eq!(disasm_thumb(0x5D63, 0), "LDRB R3, [R4, R5]");
    }

    #[test]
    fn thumb_format8_sign_extended_load_store() {
        // STRH R0, [R1, R2]: 0101 H=0 S=0 1
        assert_eq!(disasm_thumb(0x5288, 0), "STRH R0, [R1, R2]");
        // LDSB -> LDRSB R0, [R1, R2]: H=0 S=1
        assert_eq!(disasm_thumb(0x5688, 0), "LDRSB R0, [R1, R2]");
        // LDRH: H=1 S=0
        assert_eq!(disasm_thumb(0x5A88, 0), "LDRH R0, [R1, R2]");
        // LDSH -> LDRSH: H=1 S=1
        assert_eq!(disasm_thumb(0x5E88, 0), "LDRSH R0, [R1, R2]");
    }

    #[test]
    fn thumb_format9_immediate_offset_load_store() {
        // STR R0, [R1, #0x4]: 011 B=0 L=0 imm5=1
        assert_eq!(disasm_thumb(0x6048, 0), "STR R0, [R1, #0x4]");
        // LDRB R2, [R3, #0x1F]: B=1 L=1 imm5=31 (bytes, not scaled)
        assert_eq!(disasm_thumb(0x7FDA, 0), "LDRB R2, [R3, #0x1F]");
    }

    #[test]
    fn thumb_format10_halfword_load_store() {
        // LDRH R0, [R1, #0x6]: 1000 L=1 imm5=3 (×2)
        assert_eq!(disasm_thumb(0x88C8, 0), "LDRH R0, [R1, #0x6]");
        assert_eq!(disasm_thumb(0x80C8, 0), "STRH R0, [R1, #0x6]");
    }

    #[test]
    fn thumb_format11_sp_relative_load_store() {
        // STR R2, [SP, #0x8]: 1001 L=0 Rd=2 imm8=2 (×4)
        assert_eq!(disasm_thumb(0x9202, 0), "STR R2, [SP, #0x8]");
        assert_eq!(disasm_thumb(0x9A02, 0), "LDR R2, [SP, #0x8]");
    }

    #[test]
    fn thumb_format12_load_address() {
        // ADD R0, PC, #0x10: 1010 SP=0 Rd=0 imm8=4; PC is (pc+4)&!2
        assert_eq!(
            disasm_thumb(0xA004, 0x102),
            "ADD R0, PC, #0x10 ; =0x00000114"
        );
        // ADD R1, SP, #0x10
        assert_eq!(disasm_thumb(0xA904, 0), "ADD R1, SP, #0x10");
    }

    #[test]
    fn thumb_format13_adjust_stack_pointer() {
        assert_eq!(disasm_thumb(0xB004, 0), "ADD SP, #0x10");
        assert_eq!(disasm_thumb(0xB084, 0), "ADD SP, #-0x10");
    }

    #[test]
    fn thumb_format15_ldmia_stmia() {
        // STMIA R0!, {R1, R2}: 1100 L=0 Rb=0
        assert_eq!(disasm_thumb(0xC006, 0), "STMIA R0!, {R1, R2}");
        assert_eq!(disasm_thumb(0xCB01, 0), "LDMIA R3!, {R0}");
    }

    #[test]
    fn thumb_format19_bl_pair() {
        // BL from 0x08000000 to 0x08000100: offset 0xFC = (hi 0, lo 0x7E)
        assert_eq!(
            disasm_thumb_with_next(0xF000, 0xF87E, 0x0800_0000),
            "BL #0x08000100"
        );
        // Backwards: target 0x08000000 from 0x08000100: offset -0x104
        assert_eq!(
            disasm_thumb_with_next(0xF7FF, 0xFF7E, 0x0800_0100),
            "BL #0x08000000"
        );
        // Each half on its own names its role.
        assert_eq!(disasm_thumb(0xF000, 0), "BL (prefix)");
        assert_eq!(disasm_thumb(0xF87E, 0), "BL (suffix)");
        // A non-BL instruction ignores the following halfword.
        assert_eq!(disasm_thumb_with_next(0x2000, 0xF87E, 0), "MOV R0, #0");
    }
}
