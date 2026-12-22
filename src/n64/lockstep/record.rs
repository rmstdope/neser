//! The file `n64_lockstep --record` writes and `--against` reads (nr-ojhi): the hash of the whole
//! machine at every checkpoint of each run, so that one build's runs can be compared with another
//! build's. The lockstep check alone cannot do that, as both its sides run the code of one build.
//!
//! [`HEADER`], then per run a line `run <image hash> <interval> <presses> <name>` followed by one
//! line `<step> <hash>` per checkpoint, the first at step 0: the machine as it booted.

use crate::n64::headless::Press;
use sha2::{Digest, Sha256};

/// The first line of the file.
pub const HEADER: &str = "n64_lockstep checkpoints 2\n";

/// The machine's hash after `step` steps, as [`super::machine_hash`] gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    pub step: u64,
    pub hash: [u8; 32],
}

/// What a run was given. Two runs of one ROM are comparable only when these agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// SHA-256 of the ROM image, in hex.
    pub image: String,
    pub interval: u64,
    /// The presses as `from:to:buttons:x:y`, joined by `,`; `-` when there are none.
    pub presses: String,
}

impl Settings {
    pub fn new(image: &[u8], interval: u64, presses: &[Press]) -> Settings {
        let presses: Vec<String> = presses
            .iter()
            .map(|p| {
                let s = p.state;
                format!("{}:{}:{}:{}:{}", p.from, p.to, s.buttons, s.x, s.y)
            })
            .collect();
        Settings {
            image: hex(&Sha256::digest(image)),
            interval,
            presses: if presses.is_empty() {
                "-".to_string()
            } else {
                presses.join(",")
            },
        }
    }
}

/// One run of one ROM or scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub settings: Settings,
    pub checkpoints: Vec<Checkpoint>,
}

impl Record {
    /// The run's lines of the file, after [`HEADER`].
    pub fn to_text(&self) -> String {
        let s = &self.settings;
        let mut out = format!(
            "run {} {} {} {}\n",
            s.image, s.interval, s.presses, self.name
        );
        for c in &self.checkpoints {
            out.push_str(&format!("{} {}\n", c.step, hex(&c.hash)));
        }
        out
    }
}

/// Every run in a file `--record` wrote.
pub fn parse(text: &str) -> Result<Vec<Record>, String> {
    let Some(body) = text.strip_prefix(HEADER) else {
        return Err(format!(
            "not a file --record wrote (its first line is not \"{}\")",
            HEADER.trim_end()
        ));
    };
    let mut records: Vec<Record> = Vec::new();
    for (i, line) in body.lines().enumerate() {
        let wrong = || format!("line {} is not one --record writes: {line}", i + 2);
        if let Some(run) = line.strip_prefix("run ") {
            let mut fields = run.splitn(4, ' ');
            let mut field = || fields.next().ok_or_else(wrong);
            let image = field()?.to_string();
            let interval = field()?.parse().map_err(|_| wrong())?;
            let presses = field()?.to_string();
            let name = field()?.to_string();
            records.push(Record {
                name,
                settings: Settings {
                    image,
                    interval,
                    presses,
                },
                checkpoints: Vec::new(),
            });
        } else {
            let (step, hash) = line.split_once(' ').ok_or_else(wrong)?;
            let checkpoint = Checkpoint {
                step: step.parse().map_err(|_| wrong())?,
                hash: unhex(hash).ok_or_else(wrong)?,
            };
            records
                .last_mut()
                .ok_or_else(wrong)?
                .checkpoints
                .push(checkpoint);
        }
    }
    Ok(records)
}

/// The record of the run called `name` on the image `settings` names, whatever else it was given.
pub fn find<'a>(records: &'a [Record], name: &str, settings: &Settings) -> Option<&'a Record> {
    records
        .iter()
        .find(|r| r.name == name && r.settings.image == settings.image)
}

/// How a run's checkpoints compare with a recorded run's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Against {
    /// The same hash at every checkpoint, and both ended at the same one.
    Same { checkpoints: usize },
    /// The first checkpoint whose hashes differ, and the last one before it, which agreed.
    Differs { step: u64, agreed: Option<u64> },
    /// The hashes agree as far as both go, but one run ends elsewhere than the other.
    Ends {
        recorded: u64,
        run: u64,
        agreed: u64,
    },
}

pub fn against(recorded: &[Checkpoint], run: &[Checkpoint]) -> Against {
    let mut agreed = None;
    for (a, b) in recorded.iter().zip(run) {
        if a.step != b.step {
            break;
        }
        if a.hash != b.hash {
            return Against::Differs {
                step: b.step,
                agreed,
            };
        }
        agreed = Some(b.step);
    }
    if recorded == run {
        return Against::Same {
            checkpoints: run.len(),
        };
    }
    let last = |c: &[Checkpoint]| c.last().map_or(0, |c| c.step);
    Against::Ends {
        recorded: last(recorded),
        run: last(run),
        agreed: agreed.unwrap_or(0),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    let digits: Vec<u32> = text
        .chars()
        .map(|c| c.to_digit(16))
        .collect::<Option<_>>()?;
    let mut out = [0; 32];
    if digits.len() != 2 * out.len() {
        return None;
    }
    for (byte, pair) in out.iter_mut().zip(digits.chunks(2)) {
        *byte = (pair[0] * 16 + pair[1]) as u8;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::n64::si::{ControllerState, button};

    fn at(step: u64, byte: u8) -> Checkpoint {
        Checkpoint {
            step,
            hash: [byte; 32],
        }
    }

    fn record(name: &str, image: &[u8]) -> Record {
        let press = Press {
            from: 100,
            to: 200,
            state: ControllerState {
                buttons: button::A,
                x: -5,
                y: 7,
            },
        };
        Record {
            name: name.to_string(),
            settings: Settings::new(image, 1000, &[press]),
            checkpoints: vec![at(0, 1), at(1000, 2), at(1500, 0xAB)],
        }
    }

    #[test]
    fn a_record_reads_back_what_was_written() {
        let records = vec![
            record("Mario, castle grounds", b"one"),
            Record {
                settings: Settings::new(b"two", 5, &[]),
                ..record("CPUADD.N64", b"two")
            },
        ];
        let text = format!("{HEADER}{}{}", records[0].to_text(), records[1].to_text());
        assert_eq!(parse(&text).unwrap(), records);
    }

    #[test]
    fn the_settings_tell_images_intervals_and_presses_apart() {
        let base = record("a", b"one").settings;
        assert_eq!(base, record("a", b"one").settings);
        assert_ne!(base.image, record("a", b"two").settings.image);
        assert_ne!(base.presses, Settings::new(b"one", 1000, &[]).presses);
    }

    #[test]
    fn a_file_that_is_not_a_record_is_refused() {
        assert_eq!(
            parse("hello\n").unwrap_err(),
            "not a file --record wrote (its first line is not \"n64_lockstep checkpoints 2\")"
        );
        for bad in ["5 00", "run x\n", "nonsense\n"] {
            let text = format!("{HEADER}{bad}");
            assert!(parse(&text).unwrap_err().starts_with("line 2"), "{bad}");
        }
        let cut = format!("{HEADER}{}", record("a", b"one").to_text());
        assert!(parse(&cut[..cut.len() - 10]).is_err());
    }

    #[test]
    fn a_run_is_found_by_its_name_and_image() {
        let records = vec![record("a", b"one"), record("a", b"two")];
        let wanted = Settings::new(b"two", 1, &[]);
        assert_eq!(find(&records, "a", &wanted), Some(&records[1]));
        assert_eq!(find(&records, "b", &wanted), None);
    }

    #[test]
    fn the_same_checkpoints_are_the_same_run() {
        let run = [at(0, 1), at(1000, 2)];
        assert_eq!(against(&run, &run), Against::Same { checkpoints: 2 });
    }

    #[test]
    fn the_first_differing_checkpoint_is_named_with_the_last_that_agreed() {
        let recorded = [at(0, 1), at(1000, 2), at(2000, 3)];
        let run = [at(0, 1), at(1000, 9), at(2000, 9)];
        assert_eq!(
            against(&recorded, &run),
            Against::Differs {
                step: 1000,
                agreed: Some(0)
            }
        );
        assert_eq!(
            against(&recorded, &[at(0, 9)]),
            Against::Differs {
                step: 0,
                agreed: None
            }
        );
    }

    #[test]
    fn runs_of_different_lengths_are_not_the_same() {
        let long = [at(0, 1), at(1000, 2), at(2000, 3)];
        let short = [at(0, 1), at(1000, 2)];
        let ends = |recorded, run| Against::Ends {
            recorded,
            run,
            agreed: 1000,
        };
        assert_eq!(against(&long, &short), ends(2000, 1000));
        assert_eq!(against(&short, &long), ends(1000, 2000));
        // A last, shorter interval: the steps differ before any hash can be compared.
        assert_eq!(
            against(&long, &[at(0, 1), at(1000, 2), at(1500, 7)]),
            ends(2000, 1500)
        );
    }
}
