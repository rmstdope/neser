//! What a person types into the SNES debugger, and how a breakpoint is named
//! back to them: one six-digit hex number for every 65816 address (`008124`,
//! `7E0010`) and one four-digit number for every SPC700 address (`0813`,
//! `00F5`, nr-hhfy.5), with or without `0x`.

use crate::platform::debugging::breakpoints::BreakpointKind;

/// The breakpoint kind picker, in order; the index is what
/// [`parse_breakpoint`] takes.
pub const BREAKPOINT_KINDS: [&str; 4] = ["PC", "Cycle", "Write", "Frame"];

/// A hex number of at most `max_digits` digits, with or without `0x`.
fn parse_hex(text: &str, max_digits: usize) -> Option<u32> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || digits.len() > max_digits {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// An SNES address typed in hex, with or without `0x`, at most six digits.
pub fn parse_snes_address(text: &str) -> Option<u32> {
    parse_hex(text, 6)
}

/// An SPC700 address typed in hex, with or without `0x`, at most four digits.
pub fn parse_spc_address(text: &str) -> Option<u16> {
    parse_hex(text, 4).map(|addr| addr as u16)
}

/// An SPC700 breakpoint from the kind picker's index and the value box, as
/// [`parse_breakpoint`] reads a 65816 one.
pub fn parse_spc_breakpoint(kind: usize, value: &str) -> Option<BreakpointKind<u16>> {
    let value = value.trim();
    match kind {
        0 => parse_spc_address(value).map(BreakpointKind::Pc),
        1 => value.parse().ok().map(BreakpointKind::Cycle),
        2 => parse_spc_address(value).map(BreakpointKind::WriteAddress),
        3 => value.parse().ok().map(BreakpointKind::Frame),
        _ => None,
    }
}

/// An SPC700 breakpoint as its row shows it: `PC=0813`, `CYC=<n>`, `WR=00F5`, `FRM=<n>`.
pub fn spc_breakpoint_label(kind: &BreakpointKind<u16>) -> String {
    // The platform's names already use four digits for a 16-bit address.
    kind.to_string()
}

/// A breakpoint from the kind picker's index and the value box: addresses
/// in hex (PC, Write), counts in decimal (Cycle, Frame).
pub fn parse_breakpoint(kind: usize, value: &str) -> Option<BreakpointKind<u32>> {
    let value = value.trim();
    match kind {
        0 => parse_snes_address(value).map(BreakpointKind::Pc),
        1 => value.parse().ok().map(BreakpointKind::Cycle),
        2 => parse_snes_address(value).map(BreakpointKind::WriteAddress),
        3 => value.parse().ok().map(BreakpointKind::Frame),
        _ => None,
    }
}

/// A breakpoint as its row shows it: `PC=008124`, `CYC=<n>`, `WR=7E0010`, `FRM=<n>`.
pub fn breakpoint_label(kind: &BreakpointKind<u32>) -> String {
    match kind {
        BreakpointKind::Pc(addr) => format!("PC={addr:06X}"),
        BreakpointKind::WriteAddress(addr) => format!("WR={addr:06X}"),
        // Cycle and Frame read as the platform names them; no SNES kind makes another.
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_up_to_six_hex_digits() {
        assert_eq!(parse_snes_address("008124"), Some(0x00_8124));
        assert_eq!(parse_snes_address(" 0x7E0010 "), Some(0x7E_0010));
        assert_eq!(parse_snes_address("0X10"), Some(0x10));
        assert_eq!(parse_snes_address("ffffff"), Some(0xFF_FFFF));
        assert_eq!(parse_snes_address("12345678"), None, "eight digits");
        assert_eq!(parse_snes_address("1234567"), None, "seven digits");
        assert_eq!(parse_snes_address("7G0010"), None);
        assert_eq!(parse_snes_address(""), None);
        assert_eq!(parse_snes_address("0x"), None);
        assert_eq!(parse_snes_address("00:8124"), None, "no bank colon");
    }

    #[test]
    fn breakpoints_read_each_kind() {
        assert_eq!(
            parse_breakpoint(0, "008124"),
            Some(BreakpointKind::Pc(0x00_8124))
        );
        assert_eq!(
            parse_breakpoint(1, "1834562"),
            Some(BreakpointKind::Cycle(1_834_562))
        );
        assert_eq!(
            parse_breakpoint(2, "0x7E0010"),
            Some(BreakpointKind::WriteAddress(0x7E_0010))
        );
        assert_eq!(parse_breakpoint(3, "42"), Some(BreakpointKind::Frame(42)));
        assert_eq!(parse_breakpoint(0, "12345678"), None);
        assert_eq!(parse_breakpoint(1, "1F"), None, "cycles are decimal");
        assert_eq!(parse_breakpoint(4, "1"), None);
    }

    #[test]
    fn labels_write_addresses_as_six_digits() {
        assert_eq!(
            breakpoint_label(&BreakpointKind::Pc(0x00_8124)),
            "PC=008124"
        );
        assert_eq!(
            breakpoint_label(&BreakpointKind::WriteAddress(0x7E_0010)),
            "WR=7E0010"
        );
        assert_eq!(breakpoint_label(&BreakpointKind::Cycle(77)), "CYC=77");
        assert_eq!(breakpoint_label(&BreakpointKind::Frame(61)), "FRM=61");
    }

    #[test]
    fn spc700_addresses_are_up_to_four_hex_digits() {
        assert_eq!(parse_spc_address("0813"), Some(0x0813));
        assert_eq!(parse_spc_address(" 0xF5 "), Some(0x00F5));
        assert_eq!(parse_spc_address("ffff"), Some(0xFFFF));
        assert_eq!(parse_spc_address("10000"), None, "five digits");
        assert_eq!(parse_spc_address("0G13"), None);
        assert_eq!(parse_spc_address(""), None);
    }

    #[test]
    fn spc700_breakpoints_read_and_label_with_four_digits() {
        assert_eq!(
            parse_spc_breakpoint(0, "0813"),
            Some(BreakpointKind::Pc(0x0813))
        );
        assert_eq!(
            parse_spc_breakpoint(2, "0x00F5"),
            Some(BreakpointKind::WriteAddress(0x00F5))
        );
        assert_eq!(
            parse_spc_breakpoint(1, "1048576"),
            Some(BreakpointKind::Cycle(1_048_576))
        );
        assert_eq!(
            parse_spc_breakpoint(3, "60"),
            Some(BreakpointKind::Frame(60))
        );
        assert_eq!(parse_spc_breakpoint(0, "008124"), None, "six digits");
        assert_eq!(spc_breakpoint_label(&BreakpointKind::Pc(0x0813)), "PC=0813");
        assert_eq!(
            spc_breakpoint_label(&BreakpointKind::WriteAddress(0x00F5)),
            "WR=00F5"
        );
        assert_eq!(spc_breakpoint_label(&BreakpointKind::Cycle(5)), "CYC=5");
        assert_eq!(spc_breakpoint_label(&BreakpointKind::Frame(6)), "FRM=6");
    }

    #[test]
    fn kinds_are_pc_cycle_write_frame() {
        assert_eq!(BREAKPOINT_KINDS, ["PC", "Cycle", "Write", "Frame"]);
    }
}
