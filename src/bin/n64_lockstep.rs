//! `n64_lockstep [--candidate NAME] [--interval STEPS] [--steps STEPS] [--until TEXT]
//! [--press BUTTONS@FROM-TO]... [--record FILE | --against FILE] [--scene 64Beats] [--mario FILE]
//! [ROM...]`: runs each ROM, or the
//! speed benchmark's scenes, on the reference interpreter and on a faster way of running the N64
//! side by side, and prints for each that the two stayed identical, or the first instruction after
//! which they differ and what differs (nr-99pa.2, performance-architecture.md section 5.1).
//!
//! A ROM runs `--steps` steps (100,000,000 unless given), or until the reference has printed
//! `--until`'s text through ISViewer; a scene runs its whole length with its own presses. Exits 1
//! when any run differed and 2 when any could not run, so CI cannot pass on a scene it skipped.
//!
//! Both sides run one build's code, so a change to what they share is compared with itself.
//! `--record FILE` writes the hash of the whole machine at every checkpoint of each identical run,
//! and `--against FILE`, on another build given the same ROMs and options, reports each run as the
//! same or names the first checkpoint that differs (nr-ojhi).

use neser::n64::bench::report::{BEATS_NOT_FETCHED, not_mario};
use neser::n64::bench::{CPU_HZ, Scene, is_super_mario_64_usa};
use neser::n64::boot::simulate_boot;
use neser::n64::cartridge::Cartridge;
use neser::n64::headless::Press;
use neser::n64::lockstep::record::{self, Against, Checkpoint, Record, Settings};
use neser::n64::lockstep::{Candidate, Lockstep, Outcome, machine_hash, report};
use neser::n64::si::ControllerState;
use neser::n64::system::N64;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

const USAGE: &str = "usage: n64_lockstep [--candidate NAME] [--interval STEPS] [--steps STEPS] \
[--until TEXT] [--press BUTTONS@FROM-TO]... [--record FILE | --against FILE] [--scene 64Beats] \
[--mario FILE] [ROM...]";
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Debug, PartialEq)]
struct Args {
    candidate: Candidate,
    interval: u64,
    steps: u64,
    until: Option<String>,
    presses: Vec<Press>,
    record: Option<String>,
    against: Option<String>,
    beats: bool,
    mario: Option<String>,
    roms: Vec<String>,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            candidate: Candidate::Interpreter,
            interval: 1_000_000,
            steps: 100_000_000,
            until: None,
            presses: Vec::new(),
            record: None,
            against: None,
            beats: false,
            mario: None,
            roms: Vec::new(),
        }
    }
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |what: &str| args.next().ok_or(format!("{arg} needs {what}"));
        let count = |text: String| {
            text.replace('_', "")
                .parse::<u64>()
                .map_err(|_| format!("{text} is not a step count"))
        };
        match arg.as_str() {
            "--candidate" => {
                let name = value("a candidate's name")?;
                parsed.candidate = Candidate::from_name(&name).ok_or_else(|| {
                    let known: Vec<&str> = Candidate::ALL.iter().map(|c| c.name()).collect();
                    format!("{name} is not a candidate; known: {}", known.join(", "))
                })?;
            }
            "--interval" => parsed.interval = count(value("a step count")?)?.max(1),
            "--steps" => parsed.steps = count(value("a step count")?)?,
            "--until" => parsed.until = Some(value("the text to stop at")?),
            "--press" => parsed
                .presses
                .push(Press::parse(&value("BUTTONS@FROM-TO")?)?),
            "--record" => parsed.record = Some(value("a file to write")?),
            "--against" => parsed.against = Some(value("a file --record wrote")?),
            "--scene" => match value("a scene's name")?.as_str() {
                name if name == Scene::Beats64.name() => parsed.beats = true,
                name if name == Scene::MarioCastleGrounds.name() => {
                    return Err("Mario, castle grounds is played with --mario <file>".to_string());
                }
                name => return Err(format!("{name} is not a scene; give 64Beats")),
            },
            "--mario" => parsed.mario = Some(value("the path to Super Mario 64 (USA)")?),
            option if option.starts_with("--") => {
                return Err(format!("unknown option {option}\n{USAGE}"));
            }
            _ => parsed.roms.push(arg),
        }
    }
    if parsed.record.is_some() && parsed.against.is_some() {
        return Err("give --record or --against, not both".to_string());
    }
    if parsed.roms.is_empty() && !parsed.beats && parsed.mario.is_none() {
        return Err(format!(
            "give a ROM, --scene 64Beats or --mario <file>\n{USAGE}"
        ));
    }
    Ok(parsed)
}

/// What one run is: its name, its image, its presses, and when it ends.
struct Target {
    name: String,
    image: Vec<u8>,
    presses: Vec<Press>,
    steps: u64,
    /// Seconds of console time, for a scene: it ends at the first comparison past them (at most
    /// one interval more), whatever `steps` says.
    seconds: Option<u64>,
}

/// Boots `image` as the console does: simulated boot, a controller in port 1.
fn boot(image: &[u8]) -> Result<N64, String> {
    let cartridge = Cartridge::from_bytes(image).map_err(|e| e.player_message())?;
    let mut n64 = N64::new(cartridge);
    simulate_boot(&mut n64);
    n64.set_controller(0, Some(ControllerState::default()));
    Ok(n64)
}

/// What is done with the hash of the machine at each checkpoint.
enum Checkpoints {
    Unused,
    /// Written to `file` for another build's `--against`.
    Record {
        path: String,
        file: std::fs::File,
    },
    /// Compared with what another build's `--record` wrote.
    Against {
        path: String,
        records: Vec<Record>,
    },
}

impl Checkpoints {
    /// Creates the file at once, so a path that cannot be written fails before the runs.
    fn record(path: &str) -> Result<Checkpoints, String> {
        let file = std::fs::File::create(path)
            .and_then(|mut file| {
                file.write_all(record::HEADER.as_bytes())?;
                Ok(file)
            })
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(Checkpoints::Record {
            path: path.to_string(),
            file,
        })
    }

    fn against(path: &str) -> Result<Checkpoints, String> {
        let records = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| record::parse(&text))
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(Checkpoints::Against {
            path: path.to_string(),
            records,
        })
    }

    /// The recorded run this one is compared with, `None` when nothing is compared; an error is
    /// the line saying why this one cannot be.
    fn recorded(&self, name: &str, settings: &Settings) -> Result<Option<Vec<Checkpoint>>, String> {
        let Checkpoints::Against { path, records } = self else {
            return Ok(None);
        };
        let Some(recorded) = record::find(records, name, settings) else {
            let why = format!(
                "{path} has no record of this ROM (a run that did not stay identical is not \
                 recorded)"
            );
            return Err(report::not_run(name, &why));
        };
        if recorded.settings != *settings {
            return Err(report::other_settings(
                name,
                path,
                &recorded.settings,
                settings,
            ));
        }
        Ok(Some(recorded.checkpoints.clone()))
    }

    /// Ends a run whose two sides stayed identical: `line` says so, `record` holds its checkpoints.
    fn finish(&mut self, record: Record, line: String) -> Verdict {
        match self {
            Checkpoints::Unused => println!("{line}"),
            Checkpoints::Record { path, file } => {
                if let Err(e) = file.write_all(record.to_text().as_bytes()) {
                    println!("{}", report::not_run(&record.name, &format!("{path}: {e}")));
                    return Verdict::NotRun;
                }
                println!(
                    "{}",
                    report::recorded(&line, record.checkpoints.len(), path)
                );
            }
            Checkpoints::Against { path, records } => {
                let recorded = record::find(records, &record.name, &record.settings)
                    .map_or(&[][..], |r| &r.checkpoints);
                let against = record::against(recorded, &record.checkpoints);
                println!("{}", report::compared(&record.name, &line, path, against));
                return match against {
                    Against::Same { .. } => Verdict::Identical,
                    Against::Differs { .. } => Verdict::Differs,
                    Against::Ends { .. } => Verdict::NotRun,
                };
            }
        }
        Verdict::Identical
    }
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Identical,
    Differs,
    NotRun,
}

fn run(target: Target, args: &Args, checkpoints: &mut Checkpoints) -> Verdict {
    let settings = Settings::new(&target.image, args.interval, &target.presses);
    let recorded = match checkpoints.recorded(&target.name, &settings) {
        Ok(recorded) => recorded,
        Err(line) => {
            println!("{line}");
            return Verdict::NotRun;
        }
    };
    let mut booted = match boot(&target.image) {
        Ok(n64) => n64,
        Err(why) => {
            println!("{}", report::not_run(&target.name, &why));
            return Verdict::NotRun;
        }
    };
    let hashed = !matches!(checkpoints, Checkpoints::Unused);
    let mut hashes = Vec::new();
    // The machine as it booted: builds that save it differently differ here already.
    if hashed {
        hashes.push(Checkpoint {
            step: 0,
            hash: machine_hash(&mut booted),
        });
    }
    if let Some(recorded) = &recorded
        && differs(recorded, &hashes)
    {
        let record = Record {
            name: target.name,
            settings,
            checkpoints: hashes,
        };
        return checkpoints.finish(record, String::new());
    }
    let ends_at = target.seconds.map(|s| booted.cpu.cycles() + s * CPU_HZ);
    let until = args.until.as_deref();
    let mut lockstep = Lockstep::new(
        booted,
        args.candidate.runner(),
        target.presses,
        args.interval,
    );
    let started = Instant::now();
    let outcome = lockstep.run(target.steps, |step, reference| {
        if hashed {
            let hash = machine_hash(reference);
            hashes.push(Checkpoint { step, hash });
        }
        recorded.as_ref().is_some_and(|r| differs(r, &hashes))
            || ends_at.is_some_and(|end| reference.cpu.cycles() >= end)
            || until.is_some_and(|text| reference.bus.isviewer_output().contains(text))
    });
    match outcome {
        Outcome::Identical { steps } => {
            let console = lockstep.cycles() as f64 / CPU_HZ as f64;
            let wall = started.elapsed().as_secs_f64().max(f64::EPSILON);
            let line = report::identical(
                &target.name,
                steps,
                lockstep.cycles(),
                100.0 * console / wall,
            );
            let record = Record {
                name: target.name,
                settings,
                checkpoints: hashes,
            };
            checkpoints.finish(record, line)
        }
        Outcome::Diverged(divergence) => {
            println!("{}", report::diverged(&target.name, &divergence));
            Verdict::Differs
        }
    }
}

/// Whether the newest of a run's checkpoints has another hash than the recorded one of the same
/// step, so that there is nothing more to learn from running on.
fn differs(recorded: &[Checkpoint], run: &[Checkpoint]) -> bool {
    run.last().is_some_and(|newest| {
        recorded
            .get(run.len() - 1)
            .is_some_and(|r| r.step == newest.step && r.hash != newest.hash)
    })
}

fn targets(args: &Args) -> (Vec<Target>, bool) {
    let mut targets = Vec::new();
    let mut skipped = false;
    for path in &args.roms {
        let name = Path::new(path)
            .file_name()
            .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
        match std::fs::read(path) {
            Ok(image) => targets.push(Target {
                name,
                image,
                presses: args.presses.clone(),
                steps: args.steps,
                seconds: None,
            }),
            Err(e) => {
                println!("{}", report::not_run(&name, &format!("{path}: {e}")));
                skipped = true;
            }
        }
    }
    let scene = |scene: Scene, image: Vec<u8>| Target {
        name: scene.name().to_string(),
        image,
        presses: scene.presses(),
        steps: u64::MAX,
        seconds: Some(scene.console_seconds()),
    };
    if args.beats {
        let path = Path::new(ROOT).join("roms/n64/homebrew/gamejam2024.z64");
        match std::fs::read(path) {
            Ok(image) => targets.push(scene(Scene::Beats64, image)),
            Err(_) => {
                println!(
                    "{}",
                    report::not_run(Scene::Beats64.name(), BEATS_NOT_FETCHED)
                );
                skipped = true;
            }
        }
    }
    if let Some(path) = &args.mario {
        let name = Scene::MarioCastleGrounds.name();
        match std::fs::read(path) {
            Ok(image) if is_super_mario_64_usa(&image) => {
                targets.push(scene(Scene::MarioCastleGrounds, image));
            }
            Ok(_) => {
                println!("{}", report::not_run(name, &not_mario(path)[0]));
                skipped = true;
            }
            Err(e) => {
                println!("{}", report::not_run(name, &format!("{path}: {e}")));
                skipped = true;
            }
        }
    }
    (targets, skipped)
}

fn main() {
    let args = parse_args(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let checkpoints = match (&args.record, &args.against) {
        (Some(path), _) => Checkpoints::record(path),
        (None, Some(path)) => Checkpoints::against(path),
        (None, None) => Ok(Checkpoints::Unused),
    };
    let mut checkpoints = checkpoints.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let (targets, mut skipped) = targets(&args);
    let mut differed = false;
    for target in targets {
        match run(target, &args, &mut checkpoints) {
            Verdict::Identical => {}
            Verdict::Differs => differed = true,
            Verdict::NotRun => skipped = true,
        }
    }
    std::process::exit(if differed {
        1
    } else if skipped {
        2
    } else {
        0
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn roms_take_the_defaults() {
        assert_eq!(
            parse(&["a.z64", "b.n64"]).unwrap(),
            Args {
                roms: vec!["a.z64".into(), "b.n64".into()],
                ..Args::default()
            }
        );
    }

    #[test]
    fn every_option_is_read() {
        let args = parse(&[
            "--candidate",
            "interpreter",
            "--interval",
            "4_000_000",
            "--steps",
            "20000000",
            "--until",
            "Finished in ",
            "--press",
            "START@100-200",
            "--scene",
            "64Beats",
            "--mario",
            "sm64.z64",
            "rom.z64",
        ])
        .unwrap();
        assert_eq!(args.candidate, Candidate::Interpreter);
        assert_eq!(args.interval, 4_000_000);
        assert_eq!(args.steps, 20_000_000);
        assert_eq!(args.until.as_deref(), Some("Finished in "));
        assert_eq!(args.presses, vec![Press::parse("START@100-200").unwrap()]);
        assert!(args.beats);
        assert_eq!(args.mario.as_deref(), Some("sm64.z64"));
        assert_eq!(args.roms, vec!["rom.z64".to_string()]);
    }

    #[test]
    fn a_scene_alone_is_enough() {
        assert!(parse(&["--scene", "64Beats"]).unwrap().beats);
        assert!(parse(&["--mario", "x.z64"]).is_ok());
    }

    #[test]
    fn nothing_to_run_is_refused() {
        assert!(parse(&[]).unwrap_err().starts_with("give a ROM"));
        assert!(
            parse(&["--steps", "5"])
                .unwrap_err()
                .starts_with("give a ROM")
        );
    }

    #[test]
    fn record_and_against_are_read() {
        let record = parse(&["--record", "main.txt", "a"]).unwrap();
        assert_eq!(record.record.as_deref(), Some("main.txt"));
        let against = parse(&["--against", "main.txt", "a"]).unwrap();
        assert_eq!(against.against.as_deref(), Some("main.txt"));
        assert_eq!(
            parse(&["--record", "a.txt", "--against", "b.txt", "a"]).unwrap_err(),
            "give --record or --against, not both"
        );
    }

    /// A ROM that boots to nothing: the boot code is zeros, so the CPU runs nops.
    fn target(steps: u64) -> Target {
        let mut image = vec![0u8; 0x2000];
        image[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        Target {
            name: "nops.z64".to_string(),
            image,
            presses: Vec::new(),
            steps,
            seconds: None,
        }
    }

    #[test]
    fn a_run_is_recorded_and_compared() {
        let path = std::env::temp_dir().join(format!("n64_lockstep-{}.txt", std::process::id()));
        let path = path.to_str().unwrap().to_string();
        let args = Args {
            interval: 100,
            ..Args::default()
        };

        let mut record = Checkpoints::record(&path).unwrap();
        assert_eq!(run(target(250), &args, &mut record), Verdict::Identical);
        drop(record);
        let written = std::fs::read_to_string(&path).unwrap();
        let steps: Vec<u64> = record::parse(&written).unwrap()[0]
            .checkpoints
            .iter()
            .map(|c| c.step)
            .collect();
        assert_eq!(steps, [0, 100, 200, 250]);

        let against =
            |target, args: &Args| run(target, args, &mut Checkpoints::against(&path).unwrap());
        assert_eq!(against(target(250), &args), Verdict::Identical);
        assert_eq!(against(target(150), &args), Verdict::NotRun);
        let other = Args {
            interval: 50,
            ..Args::default()
        };
        assert_eq!(against(target(250), &other), Verdict::NotRun);
        let unknown = Target {
            name: "other.z64".to_string(),
            ..target(250)
        };
        assert_eq!(against(unknown, &args), Verdict::NotRun);

        // Another build's hash at step 200.
        let line = written.lines().find(|l| l.starts_with("200 ")).unwrap();
        let tampered = written.replace(line, &format!("200 {}", "0".repeat(64)));
        std::fs::write(&path, tampered).unwrap();
        assert_eq!(against(target(250), &args), Verdict::Differs);

        // A build that boots or saves the machine differently.
        let line = written.lines().find(|l| l.starts_with("0 ")).unwrap();
        let tampered = written.replace(line, &format!("0 {}", "0".repeat(64)));
        std::fs::write(&path, tampered).unwrap();
        assert_eq!(against(target(250), &args), Verdict::Differs);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(
            parse(&["--candidate", "jit", "a"]).unwrap_err(),
            "jit is not a candidate; known: interpreter, batched"
        );
        assert_eq!(
            parse(&["--steps", "many", "a"]).unwrap_err(),
            "many is not a step count"
        );
        assert_eq!(
            parse(&["a", "--steps"]).unwrap_err(),
            "--steps needs a step count"
        );
        assert!(
            parse(&["--fast", "a"])
                .unwrap_err()
                .starts_with("unknown option --fast")
        );
        assert_eq!(
            parse(&["--scene", "Zelda"]).unwrap_err(),
            "Zelda is not a scene; give 64Beats"
        );
        assert_eq!(
            parse(&["--scene", "Mario, castle grounds"]).unwrap_err(),
            "Mario, castle grounds is played with --mario <file>"
        );
    }
}
