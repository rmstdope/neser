//! SPC700 disassembler for the SNES debugger's audio-processor window
//! (nr-hhfy.5): lowercase mnemonics with lowercase hex operands, as the
//! mockups write them (`cmp a,#$01`, `mov $f2,#$6c`, `bne $080e`).
//!
//! The opcode map is the core's own (`apu::spc700::cpu`), one template per
//! opcode. Direct page operands are two digits (`$f4`), absolute ones four
//! (`$0abc`), branch targets the address they land on, and bit operands
//! `$0abc.5`.

use super::disasm::{CodeLine, WINDOW_LINES};

/// How many of the window's lines come before the PC.
const LINES_BEFORE_PC: usize = 10;
/// How far back the scan for the lines before the PC looks, in bytes.
const BACK_SCAN_BYTES: u16 = 30;

/// One template per opcode. In a template, `{d}` is the first operand byte
/// as a direct-page address, `{e}` the second; `{i}` the first as an
/// immediate; `{a}` the two as an absolute address; `{r}` and `{s}` the first
/// and second as a branch offset; `{m}` the two as an address and bit;
/// `{u}` the first as a `pcall` page offset. The length follows from the
/// bytes a template uses.
#[rustfmt::skip]
const OPCODES: [&str; 256] = [
    // 0x00
    "nop", "tcall 0", "set1 {d}.0", "bbs {d}.0,{s}", "or a,{d}", "or a,{a}", "or a,(x)", "or a,[{d}+x]",
    "or a,{i}", "or {e},{d}", "or1 c,{m}", "asl {d}", "asl {a}", "push psw", "tset1 {a}", "brk",
    // 0x10
    "bpl {r}", "tcall 1", "clr1 {d}.0", "bbc {d}.0,{s}", "or a,{d}+x", "or a,{a}+x", "or a,{a}+y", "or a,[{d}]+y",
    "or {e},{i}", "or (x),(y)", "decw {d}", "asl {d}+x", "asl a", "dec x", "cmp x,{a}", "jmp [{a}+x]",
    // 0x20
    "clrp", "tcall 2", "set1 {d}.1", "bbs {d}.1,{s}", "and a,{d}", "and a,{a}", "and a,(x)", "and a,[{d}+x]",
    "and a,{i}", "and {e},{d}", "or1 c,/{m}", "rol {d}", "rol {a}", "push a", "cbne {d},{s}", "bra {r}",
    // 0x30
    "bmi {r}", "tcall 3", "clr1 {d}.1", "bbc {d}.1,{s}", "and a,{d}+x", "and a,{a}+x", "and a,{a}+y", "and a,[{d}]+y",
    "and {e},{i}", "and (x),(y)", "incw {d}", "rol {d}+x", "rol a", "inc x", "cmp x,{d}", "call {a}",
    // 0x40
    "setp", "tcall 4", "set1 {d}.2", "bbs {d}.2,{s}", "eor a,{d}", "eor a,{a}", "eor a,(x)", "eor a,[{d}+x]",
    "eor a,{i}", "eor {e},{d}", "and1 c,{m}", "lsr {d}", "lsr {a}", "push x", "tclr1 {a}", "pcall {u}",
    // 0x50
    "bvc {r}", "tcall 5", "clr1 {d}.2", "bbc {d}.2,{s}", "eor a,{d}+x", "eor a,{a}+x", "eor a,{a}+y", "eor a,[{d}]+y",
    "eor {e},{i}", "eor (x),(y)", "cmpw ya,{d}", "lsr {d}+x", "lsr a", "mov x,a", "cmp y,{a}", "jmp {a}",
    // 0x60
    "clrc", "tcall 6", "set1 {d}.3", "bbs {d}.3,{s}", "cmp a,{d}", "cmp a,{a}", "cmp a,(x)", "cmp a,[{d}+x]",
    "cmp a,{i}", "cmp {e},{d}", "and1 c,/{m}", "ror {d}", "ror {a}", "push y", "dbnz {d},{s}", "ret",
    // 0x70
    "bvs {r}", "tcall 7", "clr1 {d}.3", "bbc {d}.3,{s}", "cmp a,{d}+x", "cmp a,{a}+x", "cmp a,{a}+y", "cmp a,[{d}]+y",
    "cmp {e},{i}", "cmp (x),(y)", "addw ya,{d}", "ror {d}+x", "ror a", "mov a,x", "cmp y,{d}", "reti",
    // 0x80
    "setc", "tcall 8", "set1 {d}.4", "bbs {d}.4,{s}", "adc a,{d}", "adc a,{a}", "adc a,(x)", "adc a,[{d}+x]",
    "adc a,{i}", "adc {e},{d}", "eor1 c,{m}", "dec {d}", "dec {a}", "mov y,{i}", "pop psw", "mov {e},{i}",
    // 0x90
    "bcc {r}", "tcall 9", "clr1 {d}.4", "bbc {d}.4,{s}", "adc a,{d}+x", "adc a,{a}+x", "adc a,{a}+y", "adc a,[{d}]+y",
    "adc {e},{i}", "adc (x),(y)", "subw ya,{d}", "dec {d}+x", "dec a", "mov x,sp", "div ya,x", "xcn a",
    // 0xA0
    "ei", "tcall 10", "set1 {d}.5", "bbs {d}.5,{s}", "sbc a,{d}", "sbc a,{a}", "sbc a,(x)", "sbc a,[{d}+x]",
    "sbc a,{i}", "sbc {e},{d}", "mov1 c,{m}", "inc {d}", "inc {a}", "cmp y,{i}", "pop a", "mov (x)+,a",
    // 0xB0
    "bcs {r}", "tcall 11", "clr1 {d}.5", "bbc {d}.5,{s}", "sbc a,{d}+x", "sbc a,{a}+x", "sbc a,{a}+y", "sbc a,[{d}]+y",
    "sbc {e},{i}", "sbc (x),(y)", "movw ya,{d}", "inc {d}+x", "inc a", "mov sp,x", "das a", "mov a,(x)+",
    // 0xC0
    "di", "tcall 12", "set1 {d}.6", "bbs {d}.6,{s}", "mov {d},a", "mov {a},a", "mov (x),a", "mov [{d}+x],a",
    "cmp x,{i}", "mov {a},x", "mov1 {m},c", "mov {d},y", "mov {a},y", "mov x,{i}", "pop x", "mul ya",
    // 0xD0
    "bne {r}", "tcall 13", "clr1 {d}.6", "bbc {d}.6,{s}", "mov {d}+x,a", "mov {a}+x,a", "mov {a}+y,a", "mov [{d}]+y,a",
    "mov {d},x", "mov {d}+y,x", "movw {d},ya", "mov {d}+x,y", "dec y", "mov a,y", "cbne {d}+x,{s}", "daa a",
    // 0xE0
    "clrv", "tcall 14", "set1 {d}.7", "bbs {d}.7,{s}", "mov a,{d}", "mov a,{a}", "mov a,(x)", "mov a,[{d}+x]",
    "mov a,{i}", "mov x,{a}", "not1 {m}", "mov y,{d}", "mov y,{a}", "notc", "pop y", "sleep",
    // 0xF0
    "beq {r}", "tcall 15", "clr1 {d}.7", "bbc {d}.7,{s}", "mov a,{d}+x", "mov a,{a}+x", "mov a,{a}+y", "mov a,[{d}]+y",
    "mov x,{d}", "mov x,{d}+y", "mov {e},{d}", "mov y,{d}+x", "inc y", "mov y,a", "dbnz y,{r}", "stop",
];

/// The instruction's length in bytes: 1 plus the operand bytes its template uses.
fn length(template: &str) -> u16 {
    if ["{e}", "{s}", "{a}", "{m}"]
        .iter()
        .any(|token| template.contains(token))
    {
        3
    } else if ["{d}", "{i}", "{r}", "{u}"]
        .iter()
        .any(|token| template.contains(token))
    {
        2
    } else {
        1
    }
}

/// `raw` (the opcode and the two bytes after it) at `addr`, as length and text.
fn disasm(raw: [u8; 3], addr: u16) -> (u16, String) {
    let template = OPCODES[usize::from(raw[0])];
    let len = length(template);
    let next = addr.wrapping_add(len);
    let target = |offset: u8| next.wrapping_add_signed(i16::from(offset as i8));
    let word = u16::from_le_bytes([raw[1], raw[2]]);
    let text = template
        .replace("{d}", &format!("${:02x}", raw[1]))
        .replace("{e}", &format!("${:02x}", raw[2]))
        .replace("{i}", &format!("#${:02x}", raw[1]))
        .replace("{a}", &format!("${word:04x}"))
        .replace("{r}", &format!("${:04x}", target(raw[1])))
        .replace("{s}", &format!("${:04x}", target(raw[2])))
        .replace("{m}", &format!("${:04x}.{}", word & 0x1FFF, word >> 13))
        .replace("{u}", &format!("${:02x}", raw[1]));
    (len, text)
}

/// The instruction at `addr`, read through `read`; addresses wrap at 64 KB.
pub fn spc_line_at(read: &impl Fn(u16) -> u8, addr: u16) -> CodeLine {
    let raw = [
        read(addr),
        read(addr.wrapping_add(1)),
        read(addr.wrapping_add(2)),
    ];
    let (len, text) = disasm(raw, addr);
    CodeLine {
        addr: u32::from(addr),
        bytes: raw[..usize::from(len)].to_vec(),
        text,
        is_current: false,
    }
}

/// The disassembly window around `pc`: up to ten lines before it, it, and
/// the rest after, [`WINDOW_LINES`] in all. The lines before are found as the
/// 65816 window finds them: decoding forward from each start up to
/// [`BACK_SCAN_BYTES`] back, keeping the earliest that lands exactly on the PC.
pub fn spc_window(read: impl Fn(u16) -> u8, pc: u16) -> Vec<CodeLine> {
    let mut before: Vec<CodeLine> = Vec::new();
    for back in (1..=BACK_SCAN_BYTES).rev() {
        let mut lines = Vec::new();
        let mut at = pc.wrapping_sub(back);
        let mut walked = 0u16;
        while walked < back {
            let line = spc_line_at(&read, at);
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
    let mut at = pc;
    let mut current = true;
    while lines.len() < WINDOW_LINES {
        let mut line = spc_line_at(&read, at);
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

    /// The instruction `bytes` at `addr`, as text and length.
    fn text_at(addr: u16, bytes: &[u8]) -> (String, usize) {
        let mut raw = [0u8; 3];
        raw[..bytes.len()].copy_from_slice(bytes);
        let line = spc_line_at(&|a: u16| raw[usize::from(a.wrapping_sub(addr))], addr);
        (line.text, line.bytes.len())
    }

    fn text(bytes: &[u8]) -> String {
        text_at(0x0200, bytes).0
    }

    #[test]
    fn mockup_lines_disassemble_as_agreed() {
        assert_eq!(text_at(0x0813, &[0x68, 0x01]), ("cmp a,#$01".into(), 2));
        assert_eq!(
            text_at(0x080E, &[0x8F, 0x6C, 0xF2]),
            ("mov $f2,#$6c".into(), 3)
        );
        assert_eq!(text_at(0x0811, &[0xE4, 0xF4]), ("mov a,$f4".into(), 2));
        assert_eq!(text_at(0x0815, &[0xD0, 0xF7]), ("bne $080e".into(), 2));
        assert_eq!(text_at(0x0920, &[0xEF]), ("sleep".into(), 1));
        assert_eq!(text_at(0x0920, &[0xFF]), ("stop".into(), 1));
    }

    #[test]
    fn two_operand_direct_page_forms_name_the_destination_first() {
        // The source byte comes first in memory: `fa ss dd` is `mov dd,ss`.
        assert_eq!(text(&[0xFA, 0x12, 0x34]), "mov $34,$12");
        assert_eq!(text(&[0x09, 0x12, 0x34]), "or $34,$12");
        assert_eq!(text(&[0x18, 0x12, 0x34]), "or $34,#$12");
        assert_eq!(text(&[0x78, 0xCC, 0xF4]), "cmp $f4,#$cc");
    }

    #[test]
    fn addressing_modes_read_as_written() {
        assert_eq!(text(&[0xE5, 0xBC, 0x0A]), "mov a,$0abc");
        assert_eq!(text(&[0xF5, 0x00, 0x03]), "mov a,$0300+x");
        assert_eq!(text(&[0xF6, 0x00, 0x03]), "mov a,$0300+y");
        assert_eq!(text(&[0xF4, 0x10]), "mov a,$10+x");
        assert_eq!(text(&[0xF9, 0x10]), "mov x,$10+y");
        assert_eq!(text(&[0xE6]), "mov a,(x)");
        assert_eq!(text(&[0xBF]), "mov a,(x)+");
        assert_eq!(text(&[0xAF]), "mov (x)+,a");
        assert_eq!(text(&[0xE7, 0x20]), "mov a,[$20+x]");
        assert_eq!(text(&[0xF7, 0x20]), "mov a,[$20]+y");
        assert_eq!(text(&[0x99]), "adc (x),(y)");
        assert_eq!(text(&[0x1F, 0x00, 0x12]), "jmp [$1200+x]");
        assert_eq!(text(&[0xBA, 0xF4]), "movw ya,$f4");
        assert_eq!(text(&[0xDA, 0xF4]), "movw $f4,ya");
        assert_eq!(text(&[0x9E]), "div ya,x");
        assert_eq!(text(&[0xCF]), "mul ya");
        assert_eq!(text(&[0x0D]), "push psw");
    }

    #[test]
    fn branches_land_relative_to_the_next_instruction() {
        assert_eq!(text_at(0x0200, &[0x2F, 0x00]), ("bra $0202".into(), 2));
        assert_eq!(text_at(0x0200, &[0x2F, 0xFE]), ("bra $0200".into(), 2));
        assert_eq!(text_at(0x0200, &[0xFE, 0x10]), ("dbnz y,$0212".into(), 2));
        assert_eq!(
            text_at(0x0200, &[0x6E, 0x40, 0xFD]),
            ("dbnz $40,$0200".into(), 3)
        );
        assert_eq!(
            text_at(0x0200, &[0x2E, 0x40, 0x02]),
            ("cbne $40,$0205".into(), 3)
        );
        assert_eq!(
            text_at(0x0200, &[0xDE, 0x40, 0x02]),
            ("cbne $40+x,$0205".into(), 3)
        );
        assert_eq!(text_at(0xFFFE, &[0x2F, 0x00]), ("bra $0000".into(), 2));
    }

    #[test]
    fn bit_instructions_name_their_bit() {
        assert_eq!(
            text_at(0x0200, &[0x63, 0x12, 0x01]),
            ("bbs $12.3,$0204".into(), 3)
        );
        assert_eq!(
            text_at(0x0200, &[0x73, 0x12, 0x01]),
            ("bbc $12.3,$0204".into(), 3)
        );
        assert_eq!(text(&[0xE2, 0x12]), "set1 $12.7");
        assert_eq!(text(&[0x12, 0x12]), "clr1 $12.0");
        // mem.bit: thirteen address bits and three bit-number bits.
        assert_eq!(text(&[0xAA, 0xBC, 0xAA]), "mov1 c,$0abc.5");
        assert_eq!(text(&[0xCA, 0xBC, 0x0A]), "mov1 $0abc.0,c");
        assert_eq!(text(&[0x2A, 0xBC, 0xEA]), "or1 c,/$0abc.7");
        assert_eq!(text(&[0xEA, 0x34, 0x12]), "not1 $1234.0");
    }

    #[test]
    fn calls_read_as_written() {
        assert_eq!(text(&[0x3F, 0x00, 0x08]), "call $0800");
        assert_eq!(text(&[0x4F, 0x12]), "pcall $12");
        assert_eq!(text(&[0x31]), "tcall 3");
        assert_eq!(text(&[0xF1]), "tcall 15");
        assert_eq!(text(&[0x6F]), "ret");
        assert_eq!(text(&[0x7F]), "reti");
        assert_eq!(text(&[0x0F]), "brk");
    }

    #[test]
    fn every_opcode_is_one_to_three_bytes_and_lowercase() {
        for opcode in 0..=255u8 {
            let (text, len) = text_at(0x0200, &[opcode, 0xAB, 0xCD]);
            assert!((1..=3).contains(&len), "{opcode:02X}: {len}");
            assert!(!text.contains('{'), "{opcode:02X}: {text}");
            assert_eq!(text, text.to_lowercase(), "{opcode:02X}");
        }
        // The column of one-byte transfers and the three-byte absolute column.
        assert_eq!(text_at(0x0200, &[0x01]).1, 1);
        assert_eq!(text_at(0x0200, &[0xC5]).1, 3);
    }

    #[test]
    fn every_length_is_how_far_the_core_moves_the_pc() {
        use crate::snes::apu::spc700::{FlatRamBus, Spc700};
        // Whatever changes the flow of control does not land after itself.
        let flow = |op: u8| {
            matches!(op & 0x0F, 0x01 | 0x03)
                || (op & 0x1F == 0x10)
                || matches!(
                    op,
                    0x0F | 0x1F
                        | 0x2E
                        | 0x2F
                        | 0x3F
                        | 0x4F
                        | 0x5F
                        | 0x6E
                        | 0x6F
                        | 0x7F
                        | 0xDE
                        | 0xEF
                        | 0xFE
                        | 0xFF
                )
        };
        for opcode in (0..=255u8).filter(|&op| !flow(op)) {
            let mut bus = FlatRamBus::new();
            bus.load(0x0200, &[opcode, 0x10, 0x20]);
            let mut cpu = Spc700::new();
            cpu.load_state_for_processor_test(0, 0, 0, 0xEF, 0x0200, 0);
            cpu.step(&mut bus);
            let (_, len) = text_at(0x0200, &[opcode, 0x10, 0x20]);
            assert_eq!(cpu.pc(), 0x0200 + len as u16, "opcode {opcode:02X}");
        }
    }

    #[test]
    fn the_window_marks_the_pc_and_lines_up_the_lines_before_it() {
        // 0200: mov a,#$00 ; mov x,#$ef ; nop ; mov $f2,#$6c ; then nops
        let mut ram = vec![0u8; 0x10000];
        ram[0x200..0x209].copy_from_slice(&[0xE8, 0x00, 0xCD, 0xEF, 0x00, 0x8F, 0x6C, 0xF2, 0x00]);
        let lines = spc_window(|a| ram[usize::from(a)], 0x0205);
        assert_eq!(lines.len(), WINDOW_LINES);
        let current: Vec<_> = lines.iter().filter(|l| l.is_current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].addr, 0x0205);
        assert_eq!(current[0].text, "mov $f2,#$6c");
        let at = lines.iter().position(|l| l.is_current).unwrap();
        assert_eq!(lines[at - 1].addr, 0x0204, "nop before it");
    }
}
