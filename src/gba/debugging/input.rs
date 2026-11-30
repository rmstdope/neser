//! What a person types into the GBA debugger, and how a breakpoint is named
//! back to them. Shared by the desktop window and the browser panel, so both
//! read a value and name a breakpoint the same way.

use crate::platform::debugging::breakpoints::BreakpointKind;

/// The breakpoint kind picker, in order; the index is what
/// [`parse_breakpoint`] takes.
pub const BREAKPOINT_KINDS: [&str; 4] = ["PC", "Cycle", "Write", "Frame"];

/// A GBA address typed in hex, with or without `0x`, at most 8 digits.
pub fn parse_gba_address(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || digits.len() > 8 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// A breakpoint from the kind picker's index and the value box: addresses
/// in hex (PC, Write), counts in decimal (Cycle, Frame).
pub fn parse_breakpoint(kind: usize, value: &str) -> Option<BreakpointKind<u32>> {
    let value = value.trim();
    match kind {
        0 => parse_gba_address(value).map(BreakpointKind::Pc),
        1 => value.parse().ok().map(BreakpointKind::Cycle),
        2 => parse_gba_address(value).map(BreakpointKind::WriteAddress),
        3 => value.parse().ok().map(BreakpointKind::Frame),
        _ => None,
    }
}

/// A breakpoint as the browser panel names it: its kind's picker word and its
/// value, `PC 08000124`, `Write 03007FF0`, `Cycle 1823344`, `Frame 61`.
pub fn format_breakpoint(kind: &BreakpointKind<u32>) -> String {
    match kind {
        BreakpointKind::Pc(addr) => format!("PC {addr:08X}"),
        BreakpointKind::Cycle(n) => format!("Cycle {n}"),
        BreakpointKind::WriteAddress(addr) => format!("Write {addr:08X}"),
        BreakpointKind::Frame(n) => format!("Frame {n}"),
        // No GBA picker word makes one; named as the platform names it.
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_gba_address_reads_up_to_eight_hex_digits() {
        assert_eq!(parse_gba_address("08000124"), Some(0x0800_0124));
        assert_eq!(parse_gba_address(" 0x3000000 "), Some(0x0300_0000));
        assert_eq!(parse_gba_address("ffffffff"), Some(0xFFFF_FFFF));
        assert_eq!(parse_gba_address("100000000"), None, "nine digits");
        assert_eq!(parse_gba_address("zz"), None);
        assert_eq!(parse_gba_address(""), None);
        assert_eq!(parse_gba_address("0x"), None);
    }

    #[test]
    fn parse_breakpoint_reads_each_kind() {
        assert_eq!(
            parse_breakpoint(0, "08000124"),
            Some(BreakpointKind::Pc(0x0800_0124))
        );
        assert_eq!(
            parse_breakpoint(1, "1823344"),
            Some(BreakpointKind::Cycle(1_823_344))
        );
        assert_eq!(
            parse_breakpoint(2, "0x03000000"),
            Some(BreakpointKind::WriteAddress(0x0300_0000))
        );
        assert_eq!(parse_breakpoint(3, "61"), Some(BreakpointKind::Frame(61)));
        assert_eq!(parse_breakpoint(0, "nope"), None);
        assert_eq!(parse_breakpoint(1, "1F"), None, "cycles are decimal");
        assert_eq!(parse_breakpoint(9, "1"), None);
    }

    #[test]
    fn breakpoint_kinds_are_pc_cycle_write_frame() {
        assert_eq!(BREAKPOINT_KINDS, ["PC", "Cycle", "Write", "Frame"]);
    }

    #[test]
    fn format_breakpoint_reads_each_kind() {
        assert_eq!(
            format_breakpoint(&BreakpointKind::Pc(0x0800_0124)),
            "PC 08000124"
        );
        assert_eq!(
            format_breakpoint(&BreakpointKind::WriteAddress(0x0300_7FF0)),
            "Write 03007FF0"
        );
        assert_eq!(
            format_breakpoint(&BreakpointKind::Cycle(1_823_344)),
            "Cycle 1823344"
        );
        assert_eq!(format_breakpoint(&BreakpointKind::Frame(61)), "Frame 61");
    }

    #[test]
    fn every_parsed_breakpoint_names_itself_with_its_picker_word() {
        for (index, word) in BREAKPOINT_KINDS.iter().enumerate() {
            let kind = parse_breakpoint(index, "12").expect("a valid value");
            assert!(format_breakpoint(&kind).starts_with(&format!("{word} ")));
        }
    }
}
