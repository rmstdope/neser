//! Every line `n64_lockstep` prints: one per ROM or scene, and under a divergence one per place
//! the machines differ.

use super::Divergence;
use super::record::{Against, Settings};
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

/// The line for a run `--record` wrote: `identical`'s line, and where its checkpoints went.
pub fn recorded(identical: &str, checkpoints: usize, file: &str) -> String {
    format!("{identical}; {checkpoints} checkpoints recorded in {file}")
}

/// The line for a run compared with `file`, another build's record of it; `identical` is the
/// line it gets when nothing differs.
pub fn compared(name: &str, identical: &str, file: &str, against: Against) -> String {
    match against {
        Against::Same { checkpoints } => {
            format!("{identical}, and the same as {file} at all {checkpoints} checkpoints")
        }
        Against::Differs {
            agreed: Some(agreed),
            step,
        } => format!(
            "{name}: differs from {file} first at the checkpoint after step {}; the last that \
             agreed was after step {}",
            grouped(step),
            grouped(agreed)
        ),
        Against::Differs { agreed: None, .. } => format!(
            "{name}: differs from {file} before the first step: the two builds boot or save the \
             machine differently, so their hashes cannot show whether they behave the same"
        ),
        Against::Ends {
            recorded,
            run,
            agreed,
        } => format!(
            "{name}: not compared to the end — {file}'s run ended after step {}, this one after \
             step {}; the checkpoints up to step {} agree",
            grouped(recorded),
            grouped(run),
            grouped(agreed)
        ),
    }
}

/// The line for a run `file` holds with another interval or other presses than this one's.
pub fn other_settings(name: &str, file: &str, recorded: &Settings, ours: &Settings) -> String {
    let why = if recorded.interval != ours.interval {
        format!(
            "{file} was recorded with --interval {}, not {}",
            recorded.interval, ours.interval
        )
    } else {
        format!("{file} was recorded with other presses")
    };
    not_run(name, &why)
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
    fn a_recorded_run_says_how_many_checkpoints_it_wrote() {
        assert_eq!(
            recorded("a: identical", 101, "main.txt"),
            "a: identical; 101 checkpoints recorded in main.txt"
        );
    }

    #[test]
    fn a_run_like_the_recorded_one_says_so() {
        assert_eq!(
            compared(
                "a",
                "a: identical",
                "main.txt",
                Against::Same { checkpoints: 101 }
            ),
            "a: identical, and the same as main.txt at all 101 checkpoints"
        );
    }

    #[test]
    fn a_run_unlike_the_recorded_one_names_the_first_checkpoint() {
        let against = Against::Differs {
            step: 2_000_000,
            agreed: Some(1_000_000),
        };
        assert_eq!(
            compared("a", "unused", "main.txt", against),
            "a: differs from main.txt first at the checkpoint after step 2,000,000; the last that \
             agreed was after step 1,000,000"
        );
        let before = Against::Differs {
            step: 0,
            agreed: None,
        };
        assert_eq!(
            compared("a", "unused", "main.txt", before),
            "a: differs from main.txt before the first step: the two builds boot or save the \
             machine differently, so their hashes cannot show whether they behave the same"
        );
    }

    #[test]
    fn a_run_that_ends_elsewhere_is_not_compared_to_the_end() {
        let against = Against::Ends {
            recorded: 3000,
            run: 2000,
            agreed: 2000,
        };
        assert_eq!(
            compared("a", "unused", "main.txt", against),
            "a: not compared to the end — main.txt's run ended after step 3,000, this one after \
             step 2,000; the checkpoints up to step 2,000 agree"
        );
    }

    #[test]
    fn a_record_of_other_settings_says_which() {
        let recorded = Settings::new(b"rom", 1000, &[]);
        let interval = Settings::new(b"rom", 500, &[]);
        assert_eq!(
            other_settings("a", "main.txt", &recorded, &interval),
            "a: not run — main.txt was recorded with --interval 1000, not 500"
        );
        let presses = Settings {
            presses: "1:2:3:0:0".to_string(),
            ..recorded.clone()
        };
        assert_eq!(
            other_settings("a", "main.txt", &recorded, &presses),
            "a: not run — main.txt was recorded with other presses"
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
