//! What a typed breakpoint means: the kind picked (PC, Cycle, Write, Frame) and the value typed.
//!
//! Shared by the desktop and the web Game Boy debuggers, so both accept the same text.

use crate::platform::debugging::breakpoints::BreakpointKind;

/// The breakpoint for kind `kind_idx` (0 PC, 1 Cycle, 2 Write, 3 Frame) and the typed value, or
/// `None` when the value does not fit the kind.
pub fn parse_breakpoint_kind(kind_idx: usize, value_str: &str) -> Option<BreakpointKind> {
    let value_str = value_str.trim();
    match kind_idx {
        0 => {
            // PC - parse as hex by default (addresses are displayed in hex)
            let value = if value_str.starts_with("0x") || value_str.starts_with("0X") {
                u16::from_str_radix(&value_str[2..], 16).ok()?
            } else {
                // Accept plain hex like "C000" or decimal like "49152"
                u16::from_str_radix(value_str, 16)
                    .or_else(|_| value_str.parse::<u16>())
                    .ok()?
            };
            Some(BreakpointKind::Pc(value))
        }
        1 => {
            // Cycle
            Some(BreakpointKind::Cycle(value_str.parse().ok()?))
        }
        2 => {
            // Write - parse as hex by default (addresses are displayed in hex)
            let value = if value_str.starts_with("0x") || value_str.starts_with("0X") {
                u16::from_str_radix(&value_str[2..], 16).ok()?
            } else {
                // Accept plain hex like "C000" or decimal like "60000"
                u16::from_str_radix(value_str, 16)
                    .or_else(|_| value_str.parse::<u16>())
                    .ok()?
            };
            Some(BreakpointKind::WriteAddress(value))
        }
        3 => {
            // Frame
            Some(BreakpointKind::Frame(value_str.parse().ok()?))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_breakpoint_kind_pc_accepts_hex_and_decimal() {
        assert_eq!(
            parse_breakpoint_kind(0, "0x1234"),
            Some(BreakpointKind::Pc(0x1234))
        );
        // Without 0x prefix, parse as hex by default (per review comment)
        assert_eq!(
            parse_breakpoint_kind(0, "1234"),
            Some(BreakpointKind::Pc(0x1234))
        );
        assert_eq!(
            parse_breakpoint_kind(0, "  0x00FF  "),
            Some(BreakpointKind::Pc(0x00FF))
        );
        // Pure hex like "C000" works without 0x prefix
        assert_eq!(
            parse_breakpoint_kind(0, "C000"),
            Some(BreakpointKind::Pc(0xC000))
        );
        // Decimal values that don't look like hex still work as fallback
        assert_eq!(
            parse_breakpoint_kind(0, "60000"),
            Some(BreakpointKind::Pc(60000))
        );
    }

    #[test]
    fn parse_breakpoint_kind_cycle() {
        assert_eq!(
            parse_breakpoint_kind(1, "12345"),
            Some(BreakpointKind::Cycle(12345))
        );
        assert_eq!(
            parse_breakpoint_kind(1, "  999  "),
            Some(BreakpointKind::Cycle(999))
        );
    }

    #[test]
    fn parse_breakpoint_kind_write() {
        assert_eq!(
            parse_breakpoint_kind(2, "0xC000"),
            Some(BreakpointKind::WriteAddress(0xC000))
        );
        // Without 0x prefix, parse as hex by default (per review comment)
        assert_eq!(
            parse_breakpoint_kind(2, "C000"),
            Some(BreakpointKind::WriteAddress(0xC000))
        );
        // Decimal values that don't look like hex still work as fallback
        assert_eq!(
            parse_breakpoint_kind(2, "60000"),
            Some(BreakpointKind::WriteAddress(60000))
        );
    }

    #[test]
    fn parse_breakpoint_kind_frame() {
        assert_eq!(
            parse_breakpoint_kind(3, "100"),
            Some(BreakpointKind::Frame(100))
        );
    }

    #[test]
    fn parse_breakpoint_kind_rejects_invalid_input() {
        assert_eq!(parse_breakpoint_kind(0, ""), None);
        assert_eq!(parse_breakpoint_kind(0, "invalid"), None);
        assert_eq!(parse_breakpoint_kind(1, "not_a_number"), None);
        assert_eq!(parse_breakpoint_kind(4, "100"), None); // Invalid kind index
    }
}
