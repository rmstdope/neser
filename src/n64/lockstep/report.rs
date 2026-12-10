//! Every line `n64_lockstep` prints: one per ROM or scene, and under a divergence one per place
//! the machines differ.

use super::Divergence;
use crate::n64::bench::CPU_HZ;
use crate::n64::bench::report::percent;

/// A count with its thousands grouped: `7,500,000,000`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// CPU cycles as seconds of console time.
pub fn console_time(cycles: u64) -> String {
    format!("{:.3} s of console time", cycles as f64 / CPU_HZ as f64)
}

/// A CPU address: 32 bits when the upper half only extends its sign, as in KSEG0 and KSEG1.
pub fn address(pc: u64) -> String {
    if pc as u32 as i32 as i64 as u64 == pc {
        format!("{:#010x}", pc as u32)
    } else {
        format!("{pc:#018x}")
    }
}

/// The line for a run whose machines stayed the same: `percent` is the console time over the
/// time the check took, both machines included.
pub fn identical(name: &str, steps: u64, cycles: u64, real_time_percent: f64) -> String {
    format!(
        "{name}: identical for {} steps ({}), {} of real time",
        grouped(steps),
        console_time(cycles),
        percent(real_time_percent)
    )
}

/// The lines for a run whose machines differed: where, then what.
pub fn diverged(name: &str, divergence: &Divergence) -> String {
    let mut out = format!(
        "{name}: differs after step {} ({}), the instruction at {}",
        grouped(divergence.step),
        console_time(divergence.cycles),
        address(divergence.pc)
    );
    let width = divergence
        .differences
        .iter()
        .map(|d| d.path.len())
        .max()
        .unwrap_or(0);
    for d in &divergence.differences {
        out.push_str(&format!(
            "\n  {:<width$}  reference {}  candidate {}",
            d.path, d.reference, d.candidate
        ));
    }
    out
}

/// The line for a ROM or scene that could not be run, and why.
pub fn not_run(name: &str, why: &str) -> String {
    format!("{name}: not run — {why}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::n64::lockstep::Difference;

    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(7_500_000_000), "7,500,000,000");
    }

    #[test]
    fn addresses_are_32_bits_when_sign_extended() {
        assert_eq!(address(0xFFFF_FFFF_8000_1000), "0x80001000");
        assert_eq!(address(0x0000_0000_0040_0000), "0x00400000");
        assert_eq!(address(0x0000_0000_8000_0000), "0x0000000080000000");
    }

    #[test]
    fn an_identical_run_says_how_long_and_how_fast() {
        assert_eq!(
            identical("64Beats", 7_500_000_000, 7_500_000_000, 31.6),
            "64Beats: identical for 7,500,000,000 steps (80.000 s of console time), 32% of real time"
        );
    }

    #[test]
    fn a_divergence_says_where_and_lists_what_differs() {
        let divergence = Divergence {
            step: 1_234_567,
            pc: 0xFFFF_FFFF_8000_1234,
            cycles: 1_234_567,
            differences: vec![
                Difference {
                    path: "cpu.gpr[8]".into(),
                    reference: "0x1".into(),
                    candidate: "0x2".into(),
                },
                Difference {
                    path: "bus.rdram[0x2000]".into(),
                    reference: "0x0".into(),
                    candidate: "0x7".into(),
                },
            ],
        };
        assert_eq!(
            diverged("CPUADD.N64", &divergence),
            "CPUADD.N64: differs after step 1,234,567 (0.013 s of console time), the instruction at 0x80001234\n\
             \x20 cpu.gpr[8]         reference 0x1  candidate 0x2\n\
             \x20 bus.rdram[0x2000]  reference 0x0  candidate 0x7"
        );
    }

    #[test]
    fn a_scene_that_cannot_run_says_why() {
        assert_eq!(
            not_run("64Beats", "fetch it with scripts/fetch_n64_homebrew.sh"),
            "64Beats: not run — fetch it with scripts/fetch_n64_homebrew.sh"
        );
    }
}
