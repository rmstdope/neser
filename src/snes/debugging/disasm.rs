//! 65816 disassembler for the SNES debugger.
//!
//! Encodings and operand order follow fullsnes ("CPU Memory and Register
//! Transfers", "CPU Jump and Control Instructions"); notably `MVN`/`MVP` are
//! encoded `op dd ss` and written `mvn $ss,$dd`, and `BRK`/`COP` carry a
//! signature byte. Mnemonics and index registers are lowercase, numbers are
//! `$` and uppercase hex: `lda #$00`, `sta $2100,x`, `jsl $7E8000`.

/// How an instruction's operand is written and how long it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Imp,
    Acc,
    /// `#$nn`, always one byte (REP, SEP, BRK, COP, WDM).
    Imm8,
    /// `#$nn` or `#$nnnn` by the M flag.
    ImmM,
    /// `#$nn` or `#$nnnn` by the X flag.
    ImmX,
    Dp,
    DpX,
    DpY,
    DpInd,
    DpIndX,
    DpIndY,
    DpIndLong,
    DpIndLongY,
    Sr,
    SrIndY,
    Abs,
    AbsX,
    AbsY,
    AbsInd,
    AbsIndX,
    AbsIndLong,
    Long,
    LongX,
    Rel8,
    Rel16,
    Block,
}

use Mode::*;

#[rustfmt::skip]
const OPCODES: [(&str, Mode); 256] = [
    // 0x00
    ("brk", Imm8), ("ora", DpIndX), ("cop", Imm8), ("ora", Sr), ("tsb", Dp), ("ora", Dp), ("asl", Dp), ("ora", DpIndLong),
    ("php", Imp), ("ora", ImmM), ("asl", Acc), ("phd", Imp), ("tsb", Abs), ("ora", Abs), ("asl", Abs), ("ora", Long),
    // 0x10
    ("bpl", Rel8), ("ora", DpIndY), ("ora", DpInd), ("ora", SrIndY), ("trb", Dp), ("ora", DpX), ("asl", DpX), ("ora", DpIndLongY),
    ("clc", Imp), ("ora", AbsY), ("inc", Acc), ("tcs", Imp), ("trb", Abs), ("ora", AbsX), ("asl", AbsX), ("ora", LongX),
    // 0x20
    ("jsr", Abs), ("and", DpIndX), ("jsl", Long), ("and", Sr), ("bit", Dp), ("and", Dp), ("rol", Dp), ("and", DpIndLong),
    ("plp", Imp), ("and", ImmM), ("rol", Acc), ("pld", Imp), ("bit", Abs), ("and", Abs), ("rol", Abs), ("and", Long),
    // 0x30
    ("bmi", Rel8), ("and", DpIndY), ("and", DpInd), ("and", SrIndY), ("bit", DpX), ("and", DpX), ("rol", DpX), ("and", DpIndLongY),
    ("sec", Imp), ("and", AbsY), ("dec", Acc), ("tsc", Imp), ("bit", AbsX), ("and", AbsX), ("rol", AbsX), ("and", LongX),
    // 0x40
    ("rti", Imp), ("eor", DpIndX), ("wdm", Imm8), ("eor", Sr), ("mvp", Block), ("eor", Dp), ("lsr", Dp), ("eor", DpIndLong),
    ("pha", Imp), ("eor", ImmM), ("lsr", Acc), ("phk", Imp), ("jmp", Abs), ("eor", Abs), ("lsr", Abs), ("eor", Long),
    // 0x50
    ("bvc", Rel8), ("eor", DpIndY), ("eor", DpInd), ("eor", SrIndY), ("mvn", Block), ("eor", DpX), ("lsr", DpX), ("eor", DpIndLongY),
    ("cli", Imp), ("eor", AbsY), ("phy", Imp), ("tcd", Imp), ("jml", Long), ("eor", AbsX), ("lsr", AbsX), ("eor", LongX),
    // 0x60
    ("rts", Imp), ("adc", DpIndX), ("per", Rel16), ("adc", Sr), ("stz", Dp), ("adc", Dp), ("ror", Dp), ("adc", DpIndLong),
    ("pla", Imp), ("adc", ImmM), ("ror", Acc), ("rtl", Imp), ("jmp", AbsInd), ("adc", Abs), ("ror", Abs), ("adc", Long),
    // 0x70
    ("bvs", Rel8), ("adc", DpIndY), ("adc", DpInd), ("adc", SrIndY), ("stz", DpX), ("adc", DpX), ("ror", DpX), ("adc", DpIndLongY),
    ("sei", Imp), ("adc", AbsY), ("ply", Imp), ("tdc", Imp), ("jmp", AbsIndX), ("adc", AbsX), ("ror", AbsX), ("adc", LongX),
    // 0x80
    ("bra", Rel8), ("sta", DpIndX), ("brl", Rel16), ("sta", Sr), ("sty", Dp), ("sta", Dp), ("stx", Dp), ("sta", DpIndLong),
    ("dey", Imp), ("bit", ImmM), ("txa", Imp), ("phb", Imp), ("sty", Abs), ("sta", Abs), ("stx", Abs), ("sta", Long),
    // 0x90
    ("bcc", Rel8), ("sta", DpIndY), ("sta", DpInd), ("sta", SrIndY), ("sty", DpX), ("sta", DpX), ("stx", DpY), ("sta", DpIndLongY),
    ("tya", Imp), ("sta", AbsY), ("txs", Imp), ("txy", Imp), ("stz", Abs), ("sta", AbsX), ("stz", AbsX), ("sta", LongX),
    // 0xA0
    ("ldy", ImmX), ("lda", DpIndX), ("ldx", ImmX), ("lda", Sr), ("ldy", Dp), ("lda", Dp), ("ldx", Dp), ("lda", DpIndLong),
    ("tay", Imp), ("lda", ImmM), ("tax", Imp), ("plb", Imp), ("ldy", Abs), ("lda", Abs), ("ldx", Abs), ("lda", Long),
    // 0xB0
    ("bcs", Rel8), ("lda", DpIndY), ("lda", DpInd), ("lda", SrIndY), ("ldy", DpX), ("lda", DpX), ("ldx", DpY), ("lda", DpIndLongY),
    ("clv", Imp), ("lda", AbsY), ("tsx", Imp), ("tyx", Imp), ("ldy", AbsX), ("lda", AbsX), ("ldx", AbsY), ("lda", LongX),
    // 0xC0
    ("cpy", ImmX), ("cmp", DpIndX), ("rep", Imm8), ("cmp", Sr), ("cpy", Dp), ("cmp", Dp), ("dec", Dp), ("cmp", DpIndLong),
    ("iny", Imp), ("cmp", ImmM), ("dex", Imp), ("wai", Imp), ("cpy", Abs), ("cmp", Abs), ("dec", Abs), ("cmp", Long),
    // 0xD0
    ("bne", Rel8), ("cmp", DpIndY), ("cmp", DpInd), ("cmp", SrIndY), ("pei", DpInd), ("cmp", DpX), ("dec", DpX), ("cmp", DpIndLongY),
    ("cld", Imp), ("cmp", AbsY), ("phx", Imp), ("stp", Imp), ("jml", AbsIndLong), ("cmp", AbsX), ("dec", AbsX), ("cmp", LongX),
    // 0xE0
    ("cpx", ImmX), ("sbc", DpIndX), ("sep", Imm8), ("sbc", Sr), ("cpx", Dp), ("sbc", Dp), ("inc", Dp), ("sbc", DpIndLong),
    ("inx", Imp), ("sbc", ImmM), ("nop", Imp), ("xba", Imp), ("cpx", Abs), ("sbc", Abs), ("inc", Abs), ("sbc", Long),
    // 0xF0
    ("beq", Rel8), ("sbc", DpIndY), ("sbc", DpInd), ("sbc", SrIndY), ("pea", Abs), ("sbc", DpX), ("inc", DpX), ("sbc", DpIndLongY),
    ("sed", Imp), ("sbc", AbsY), ("plx", Imp), ("xce", Imp), ("jsr", AbsIndX), ("sbc", AbsX), ("inc", AbsX), ("sbc", LongX),
];

/// Length in bytes of the instruction `opcode`; `m8`/`x8` are the 8-bit
/// accumulator and index widths (always set in emulation mode).
pub fn instruction_len(opcode: u8, m8: bool, x8: bool) -> u32 {
    match OPCODES[opcode as usize].1 {
        Imp | Acc => 1,
        ImmM => 3 - u32::from(m8),
        ImmX => 3 - u32::from(x8),
        Imm8 | Dp | DpX | DpY | DpInd | DpIndX | DpIndY | DpIndLong | DpIndLongY | Sr | SrIndY
        | Rel8 => 2,
        Abs | AbsX | AbsY | AbsInd | AbsIndX | AbsIndLong | Rel16 | Block => 3,
        Long | LongX => 4,
    }
}

/// The instruction in `bytes` at `pc` (24-bit): its length and its text.
pub fn disasm(bytes: [u8; 4], pc: u32, m8: bool, x8: bool) -> (u32, String) {
    let (name, mode) = OPCODES[bytes[0] as usize];
    let len = instruction_len(bytes[0], m8, x8);
    let b1 = bytes[1];
    let w = u16::from_le_bytes([bytes[1], bytes[2]]);
    let l = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], 0]);
    // Branch targets stay in the program bank: only the low 16 bits move.
    let in_bank = |offset: i32| {
        (pc as u16)
            .wrapping_add(len as u16)
            .wrapping_add(offset as u16)
    };
    let imm = |len: u32| {
        if len == 2 {
            format!("#${b1:02X}")
        } else {
            format!("#${w:04X}")
        }
    };
    let operand = match mode {
        Imp => String::new(),
        Acc => "a".to_string(),
        Imm8 => format!("#${b1:02X}"),
        ImmM | ImmX => imm(len),
        Dp => format!("${b1:02X}"),
        DpX => format!("${b1:02X},x"),
        DpY => format!("${b1:02X},y"),
        DpInd => format!("(${b1:02X})"),
        DpIndX => format!("(${b1:02X},x)"),
        DpIndY => format!("(${b1:02X}),y"),
        DpIndLong => format!("[${b1:02X}]"),
        DpIndLongY => format!("[${b1:02X}],y"),
        Sr => format!("${b1:02X},s"),
        SrIndY => format!("(${b1:02X},s),y"),
        Abs => format!("${w:04X}"),
        AbsX => format!("${w:04X},x"),
        AbsY => format!("${w:04X},y"),
        AbsInd => format!("(${w:04X})"),
        AbsIndX => format!("(${w:04X},x)"),
        AbsIndLong => format!("[${w:04X}]"),
        Long => format!("${l:06X}"),
        LongX => format!("${l:06X},x"),
        Rel8 => format!("${:04X}", in_bank(i32::from(b1 as i8))),
        Rel16 => format!("${:04X}", in_bank(i32::from(w as i16))),
        // Encoded `op dd ss`, written source first.
        Block => format!("${:02X},${:02X}", bytes[2], bytes[1]),
    };
    let text = if operand.is_empty() {
        name.to_string()
    } else {
        format!("{name} {operand}")
    };
    (len, text)
}

/// One line of disassembly or trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLine {
    /// 24-bit address (bank and offset).
    pub addr: u32,
    pub bytes: Vec<u8>,
    pub text: String,
    pub is_current: bool,
}

/// Lines in the disassembly window, and how many of them come before the PC.
pub const WINDOW_LINES: usize = 20;
const LINES_BEFORE_PC: usize = 10;
/// How far back the scan for the lines before the PC looks, in bytes.
const BACK_SCAN_BYTES: u16 = 40;

/// The instruction at `addr` (24-bit), read through `read`. Addresses stay
/// within `addr`'s bank, as the program counter does.
pub fn line_at(read: &impl Fn(u32) -> u8, addr: u32, m8: bool, x8: bool) -> CodeLine {
    let bank = addr & 0xFF_0000;
    let at = |i: u16| bank | u32::from((addr as u16).wrapping_add(i));
    let raw = [read(at(0)), read(at(1)), read(at(2)), read(at(3))];
    let (len, text) = disasm(raw, addr, m8, x8);
    CodeLine {
        addr,
        bytes: raw[..len as usize].to_vec(),
        text,
        is_current: false,
    }
}

/// The disassembly window around `pc`: up to ten lines before it, it, and the
/// rest after, [`WINDOW_LINES`] in all. The 65816 cannot be decoded
/// backwards, so the lines before are found by decoding forward from each
/// start up to [`BACK_SCAN_BYTES`] back and keeping the earliest start whose
/// instructions land exactly on the PC. Every immediate is as wide as M and X
/// say now.
pub fn window(read: impl Fn(u32) -> u8, pc: u32, m8: bool, x8: bool) -> Vec<CodeLine> {
    let bank = pc & 0xFF_0000;
    let offset = pc as u16;
    let mut before: Vec<CodeLine> = Vec::new();
    for back in (1..=BACK_SCAN_BYTES).rev() {
        let mut lines = Vec::new();
        let mut at = offset.wrapping_sub(back);
        let mut walked = 0u16;
        while walked < back {
            let line = line_at(&read, bank | u32::from(at), m8, x8);
            let len = line.bytes.len() as u16;
            lines.push(line);
            at = at.wrapping_add(len);
            walked += len;
        }
        if walked == back {
            before = lines;
            break;
        }
    }
    let skip = before.len().saturating_sub(LINES_BEFORE_PC);
    let mut lines: Vec<CodeLine> = before.into_iter().skip(skip).collect();
    let mut at = offset;
    let mut current = true;
    while lines.len() < WINDOW_LINES {
        let mut line = line_at(&read, bank | u32::from(at), m8, x8);
        line.is_current = current;
        current = false;
        at = at.wrapping_add(line.bytes.len() as u16);
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8], m8: bool, x8: bool) -> String {
        let mut b = [0u8; 4];
        b[..bytes.len()].copy_from_slice(bytes);
        let (len, text) = disasm(b, 0x00_8000, m8, x8);
        assert_eq!(len as usize, bytes.len(), "{text}");
        text
    }

    /// `code` placed at 00:8000, NOPs everywhere else.
    fn reader(code: &'static [u8]) -> impl Fn(u32) -> u8 {
        move |addr: u32| {
            let off = addr.wrapping_sub(0x8000) as usize;
            code.get(off).copied().unwrap_or(0xEA)
        }
    }

    #[test]
    fn window_holds_twenty_lines_with_the_pc_after_ten() {
        // 32 NOPs at 8000; PC at 8010.
        let lines = window(reader(&[]), 0x00_8010, true, true);
        assert_eq!(lines.len(), WINDOW_LINES);
        assert_eq!(lines[10].addr, 0x00_8010);
        assert!(lines[10].is_current);
        assert_eq!(lines.iter().filter(|l| l.is_current).count(), 1);
        assert_eq!(lines[0].addr, 0x00_8006);
        assert_eq!(lines[19].addr, 0x00_8019);
    }

    #[test]
    fn window_back_scan_lands_on_the_pc_through_long_instructions() {
        // 8000: sep #$20 ; 8002: lda #$00 ; 8004: sta $2100 ; 8007: jsl $7E8000 ; 800B: nop (PC)
        static CODE: [u8; 12] = [
            0xE2, 0x20, 0xA9, 0x00, 0x8D, 0x00, 0x21, 0x22, 0x00, 0x80, 0x7E, 0xEA,
        ];
        let lines = window(reader(&CODE), 0x00_800B, true, true);
        let pc = lines.iter().position(|l| l.is_current).unwrap();
        let before: Vec<u32> = lines[..pc].iter().map(|l| l.addr).collect();
        assert!(
            before.ends_with(&[0x8000, 0x8002, 0x8004, 0x8007]),
            "{before:X?}"
        );
        assert_eq!(lines[pc].text, "nop");
        assert_eq!(lines[pc - 1].text, "jsl $7E8000");
        assert_eq!(lines[pc - 1].bytes, vec![0x22, 0x00, 0x80, 0x7E]);
        assert_eq!(lines.len(), WINDOW_LINES);
    }

    #[test]
    fn every_addressing_mode_formats_as_agreed() {
        let cases: &[(&[u8], &str)] = &[
            (&[0xEA], "nop"),
            (&[0x0A], "asl a"),
            (&[0xA9, 0x00], "lda #$00"),
            (&[0xC2, 0x30], "rep #$30"),
            (&[0x00, 0x12], "brk #$12"),
            (&[0xA5, 0x10], "lda $10"),
            (&[0xB5, 0x10], "lda $10,x"),
            (&[0xB6, 0x10], "ldx $10,y"),
            (&[0xB2, 0x10], "lda ($10)"),
            (&[0xA1, 0x10], "lda ($10,x)"),
            (&[0xB1, 0x10], "lda ($10),y"),
            (&[0xA7, 0x10], "lda [$10]"),
            (&[0xB7, 0x10], "lda [$10],y"),
            (&[0xA3, 0x03], "lda $03,s"),
            (&[0xB3, 0x03], "lda ($03,s),y"),
            (&[0x8D, 0x00, 0x21], "sta $2100"),
            (&[0xBD, 0x34, 0x12], "lda $1234,x"),
            (&[0xB9, 0x34, 0x12], "lda $1234,y"),
            (&[0xAF, 0x10, 0x00, 0x7E], "lda $7E0010"),
            (&[0xBF, 0x10, 0x00, 0x7E], "lda $7E0010,x"),
            (&[0x6C, 0x34, 0x12], "jmp ($1234)"),
            (&[0x7C, 0x34, 0x12], "jmp ($1234,x)"),
            (&[0xFC, 0x34, 0x12], "jsr ($1234,x)"),
            (&[0xDC, 0x34, 0x12], "jml [$1234]"),
            (&[0x4C, 0x30, 0x81], "jmp $8130"),
            (&[0x20, 0x30, 0x81], "jsr $8130"),
            (&[0x22, 0x00, 0x80, 0x7E], "jsl $7E8000"),
            (&[0x5C, 0x00, 0x80, 0x7E], "jml $7E8000"),
            (&[0x80, 0xFE], "bra $8000"),
            (&[0xD0, 0x10], "bne $8012"),
            (&[0x82, 0xFD, 0xFF], "brl $8000"),
            (&[0x62, 0x00, 0x01], "per $8103"),
            (&[0xF4, 0x34, 0x12], "pea $1234"),
            (&[0xD4, 0x10], "pei ($10)"),
            (&[0x54, 0x7E, 0x00], "mvn $00,$7E"),
            (&[0x44, 0x7E, 0x00], "mvp $00,$7E"),
            (&[0x42, 0x01], "wdm #$01"),
            (&[0xCB], "wai"),
            (&[0xDB], "stp"),
        ];
        for (bytes, want) in cases {
            assert_eq!(text(bytes, true, true), *want, "{bytes:02X?}");
        }
    }

    #[test]
    fn immediate_widths_follow_m_and_x() {
        assert_eq!(text(&[0xA9, 0x34, 0x12], false, true), "lda #$1234");
        assert_eq!(text(&[0xA9, 0x34], true, false), "lda #$34");
        assert_eq!(text(&[0xA2, 0x00, 0x02], true, false), "ldx #$0200");
        assert_eq!(text(&[0xA0, 0x02], false, true), "ldy #$02");
        assert_eq!(text(&[0x89, 0x01, 0x00], false, false), "bit #$0001");
        assert_eq!(text(&[0xE0, 0x01, 0x00], false, false), "cpx #$0001");
        assert_eq!(
            text(&[0xC2, 0x30], false, false),
            "rep #$30",
            "REP is always 8-bit"
        );
    }

    #[test]
    fn instruction_lengths_follow_m_and_x() {
        assert_eq!(instruction_len(0xA9, true, true), 2);
        assert_eq!(instruction_len(0xA9, false, true), 3);
        assert_eq!(instruction_len(0xA2, true, true), 2);
        assert_eq!(instruction_len(0xA2, true, false), 3);
        assert_eq!(instruction_len(0xEA, false, false), 1);
        assert_eq!(instruction_len(0x22, false, false), 4);
        assert_eq!(instruction_len(0x54, false, false), 3);
    }

    #[test]
    fn branch_targets_stay_in_the_program_bank() {
        let (_, t) = disasm([0x80, 0x10, 0, 0], 0x01_FFF0, true, true);
        assert_eq!(t, "bra $0002", "wraps within bank 01");
    }

    #[test]
    fn every_opcode_disassembles_to_a_known_length() {
        for op in 0..=255u8 {
            for (m8, x8) in [(true, true), (false, false)] {
                let (len, t) = disasm([op, 0, 0, 0], 0x8000, m8, x8);
                assert!((1..=4).contains(&len), "{op:02X}");
                assert_eq!(len, instruction_len(op, m8, x8), "{op:02X}");
                let mnemonic = t.split(' ').next().unwrap();
                assert!(
                    mnemonic.len() == 3 && mnemonic == mnemonic.to_lowercase(),
                    "{t}"
                );
            }
        }
    }
}
