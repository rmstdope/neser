//! `n64_bench [--mario FILE] [--chrome PATH] [--rsp] [--idle-loops] [--native-only]
//! [--json FILE]`: measures the N64's speed in two fixed scenes, 64Beats and Mario, castle grounds, natively and
//! in a hidden Chrome, and prints one report: each scene's % of real time and slowest second in
//! both places, then where the browser's time goes (nr-99pa.1). `--rsp` also records the RSP tasks each scene
//! runs natively and replays them with the RSP alone in both places: *RSP alone (replayed
//! tasks)* and *Slowest vector instructions* (nr-99pa.3). `--idle-loops` plays each scene once
//! more, natively, counting the instructions executed inside tight idle loops: *Waiting in idle
//! loops* (nr-99pa.4).
//!
//! 64Beats needs `scripts/fetch_n64_homebrew.sh` run once; Super Mario 64 (USA) cannot be
//! committed and is given with `--mario`. The browser half is `scripts/n64_bench_browser.mjs`,
//! which builds the web build with function names kept and plays the scene in Chrome through
//! Playwright. `--native-only` and `--json` are the automatic check's: it measures 64Beats
//! natively and keeps the figures as JSON.

use neser::n64::bench::idle::{IdleCell, IdleLoops, IdleRow};
use neser::n64::bench::report::{
    self, BEATS_NOT_FETCHED, Cell, MARIO_NOT_GIVEN, NO_CHROME, Row, not_mario,
};
use neser::n64::bench::rsp::{RspCell, RspRow};
use neser::n64::bench::{
    FRAMED, Scene, SceneRun, Speed, is_super_mario_64_usa, shares, without_frame,
};
use neser::n64::rsp::replay::{Replay, VECTOR_NAMES, VectorTime};
use neser::n64::rsp::tape::Recording;
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

const USAGE: &str = concat!(
    "usage: n64_bench [--mario FILE] [--chrome PATH] [--rsp] [--idle-loops] [--native-only] ",
    "[--json FILE]"
);
/// A scene's tasks are replayed in this many chunks, each timed on its own, so the running line
/// moves and the browser's clock resolution stays small next to a chunk.
const CHUNKS: usize = 50;
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Debug, Default, PartialEq)]
struct Args {
    mario: Option<String>,
    chrome: Option<String>,
    native_only: bool,
    json: Option<String>,
    rsp: bool,
    idle_loops: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |what: &str| args.next().ok_or(format!("{arg} needs {what}"));
        match arg.as_str() {
            "--mario" => parsed.mario = Some(value("the path to Super Mario 64 (USA)")?),
            "--chrome" => parsed.chrome = Some(value("the path to Chrome")?),
            "--json" => parsed.json = Some(value("a file to write")?),
            "--native-only" => parsed.native_only = true,
            "--rsp" => parsed.rsp = true,
            "--idle-loops" => parsed.idle_loops = true,
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    Ok(parsed)
}

/// Where Chrome is: the path given (if it is a file), else where it is installed: the macOS app
/// under one of `app_roots` (`/` and the home folder), or a Linux name on `path_var`.
fn find_chrome(
    given: Option<&str>,
    app_roots: &[PathBuf],
    path_var: Option<&str>,
) -> Option<PathBuf> {
    if let Some(given) = given {
        let given = PathBuf::from(given);
        return given.is_file().then_some(given);
    }
    const MAC_APP: &str = "Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    let mut candidates: Vec<PathBuf> = app_roots.iter().map(|root| root.join(MAC_APP)).collect();
    for dir in std::env::split_paths(path_var.unwrap_or_default()) {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
        ] {
            candidates.push(dir.join(name));
        }
    }
    candidates.into_iter().find(|c| c.is_file())
}

/// The automatic check's record: each scene's native figures, `null` when not run.
fn check_json(rows: &[Row]) -> String {
    let scenes: serde_json::Map<String, serde_json::Value> = rows
        .iter()
        .map(|row| {
            let value = match row.native {
                Cell::Measured(speed) => {
                    serde_json::json!({"percent": speed.percent, "slowest": speed.slowest})
                }
                _ => serde_json::Value::Null,
            };
            (row.scene.name().to_string(), value)
        })
        .collect();
    serde_json::Value::Object(scenes).to_string()
}

/// The running lines on a terminal, rewritten in place; nothing when piped. The idle-loop rows
/// are kept here, since they change only after every other line is done.
struct Progress {
    shown: usize,
    terminal: bool,
    idle: Vec<IdleRow>,
}

impl Progress {
    fn show(&mut self, rows: &[Row], rsp: &[RspRow]) {
        if !self.terminal {
            return;
        }
        let text = report::render_progress(rows, rsp, &self.idle);
        let mut out = std::io::stdout().lock();
        if self.shown > 0 {
            let _ = write!(out, "\x1b[{}A\x1b[J", self.shown);
        }
        let _ = write!(out, "{text}");
        let _ = out.flush();
        self.shown = text.lines().count();
    }

    fn clear(&mut self) {
        if self.terminal && self.shown > 0 {
            print!("\x1b[{}A\x1b[J", self.shown);
            self.shown = 0;
        }
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let args = parse_args(std::env::args().skip(1)).unwrap_or_else(|e| fail(&e));
    let mario = args.mario.as_ref().map(|path| {
        let image = std::fs::read(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        if !is_super_mario_64_usa(&image) {
            fail(&not_mario(path).join("\n"));
        }
        PathBuf::from(path)
    });
    let beats = Path::new(ROOT).join("roms/n64/homebrew/gamejam2024.z64");

    let mut rows = Vec::new();
    let mut rsp_rows = Vec::new();
    let mut images = Vec::new();
    for (scene, image) in [
        (Scene::Beats64, beats.is_file().then_some(beats)),
        (Scene::MarioCastleGrounds, mario),
    ] {
        let mut row = Row::new(scene);
        if image.is_none() {
            row.missing = Some(
                match scene {
                    Scene::Beats64 => BEATS_NOT_FETCHED,
                    Scene::MarioCastleGrounds => MARIO_NOT_GIVEN,
                }
                .to_string(),
            );
        }
        if args.rsp {
            rsp_rows.push(RspRow {
                missing: row.missing.clone(),
                ..RspRow::new(scene)
            });
        }
        rows.push(row);
        images.push(image);
    }

    let mut notes = Vec::new();
    let chrome = if args.native_only {
        None
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let path = std::env::var("PATH").ok();
        let roots: Vec<PathBuf> = std::iter::once(PathBuf::from("/")).chain(home).collect();
        let found = find_chrome(args.chrome.as_deref(), &roots, path.as_deref());
        if found.is_none() {
            notes.extend(NO_CHROME.map(String::from));
        }
        found
    };
    if chrome.is_none() {
        rows.iter_mut().for_each(|r| r.browser = Cell::NotRun);
        rsp_rows
            .iter_mut()
            .for_each(|r| r.browser = RspCell::NotRun);
    }

    let terminal = std::io::stdout().is_terminal();
    let idle = if args.idle_loops {
        rows.iter()
            .map(|row| IdleRow {
                missing: row.missing.clone(),
                ..IdleRow::new(row.scene)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut progress = Progress {
        shown: 0,
        terminal,
        idle,
    };
    progress.show(&rows, &rsp_rows);
    let chrome = chrome.and_then(|chrome| match build_browser_bench() {
        Ok(()) => Some(chrome),
        Err(e) => {
            rows.iter_mut().for_each(|r| r.browser = Cell::NotRun);
            rsp_rows
                .iter_mut()
                .for_each(|r| r.browser = RspCell::NotRun);
            progress.show(&rows, &rsp_rows);
            notes.push(format!("Nothing was measured in the browser: {e}"));
            None
        }
    });
    let mut recordings = vec![Recording::default(); rows.len()];
    for index in 0..rows.len() {
        let Some(image) = images[index].clone() else {
            continue;
        };
        let (native, recorded) =
            measure_native(&image, index, &mut rows, &rsp_rows, &mut progress, args.rsp);
        rows[index].native = native;
        recordings[index] = recorded;
        let Some(chrome) = &chrome else { continue };
        match measure_browser(chrome, &image, index, &mut rows, &rsp_rows, &mut progress) {
            Ok((speed, browser_shares)) => {
                rows[index].browser = Cell::Measured(speed);
                rows[index].shares = browser_shares;
            }
            Err(e) => {
                rows[index].browser = Cell::NotRun;
                let first = e.lines().next().unwrap_or("it stopped").to_string();
                notes.push(format!(
                    "{} in the browser: {first}",
                    rows[index].scene.name()
                ));
            }
        }
        progress.show(&rows, &rsp_rows);
    }
    for index in 0..rsp_rows.len() {
        if rsp_rows[index].missing.is_some() {
            continue;
        }
        if !matches!(rows[index].native, Cell::Measured(_)) {
            rsp_rows[index].native = RspCell::NotRun;
            rsp_rows[index].browser = RspCell::NotRun;
            continue;
        }
        let recording = std::mem::take(&mut recordings[index]);
        let of = recording.tasks.len();
        // The browser's copy is written before the native replay takes the recording.
        let file =
            std::env::temp_dir().join(format!("n64_bench_rsp_{}_{index}.bin", std::process::id()));
        let written = chrome.as_ref().map(|_| {
            std::fs::write(&file, Replay::to_bytes(&recording)).map_err(|e| e.to_string())
        });
        replay_native(recording, index, &rows, &mut rsp_rows, &mut progress);
        let browser = match (&chrome, written) {
            (Some(chrome), Some(written)) if rsp_rows[index].mismatch.is_none() => written
                .and_then(|()| {
                    replay_browser(
                        chrome,
                        &file,
                        of,
                        index,
                        &rows,
                        &mut rsp_rows,
                        &mut progress,
                    )
                }),
            _ => Ok(()),
        };
        let _ = std::fs::remove_file(&file);
        if let Err(e) = browser {
            rsp_rows[index].browser = RspCell::NotRun;
            rsp_rows[index].browser_vector.clear();
            let first = e.lines().next().unwrap_or("it stopped").to_string();
            notes.push(format!(
                "RSP alone, {}, in the browser: {first}",
                rows[index].scene.name()
            ));
        }
        progress.show(&rows, &rsp_rows);
    }
    if args.idle_loops {
        for (index, image) in images.iter().enumerate() {
            if let Some(image) = image {
                count_idle_loops(image, index, &rows, &rsp_rows, &mut progress);
            }
        }
    }
    progress.clear();
    let mut sections = Vec::new();
    if args.rsp {
        sections.push(report::render_rsp(&rsp_rows, terminal));
    }
    if args.idle_loops {
        sections.push(report::render_idle(&progress.idle));
    }
    print!("{}", report::render_report(&rows, &sections, &notes));
    if let Some(file) = &args.json {
        std::fs::write(file, check_json(&rows) + "\n")
            .unwrap_or_else(|e| fail(&format!("{file}: {e}")));
    }
}

/// Plays the scene once more, natively and untimed, counting the instructions executed inside
/// tight idle loops.
fn count_idle_loops(
    image: &Path,
    index: usize,
    rows: &[Row],
    rsp_rows: &[RspRow],
    progress: &mut Progress,
) {
    let scene = rows[index].scene;
    let run = std::fs::read(image)
        .ok()
        .and_then(|bytes| SceneRun::new(&bytes, scene.presses()).ok());
    let Some(mut run) = run else {
        progress.idle[index].cell = IdleCell::NotRun;
        progress.show(rows, rsp_rows);
        return;
    };
    let mut idle = IdleLoops::default();
    let of = scene.console_seconds();
    let frames = run.fields();
    for second in 0..of {
        progress.idle[index].cell = IdleCell::Running { second, of };
        progress.show(rows, rsp_rows);
        run.count_idle_second(&mut idle);
    }
    progress.idle[index].cell = IdleCell::Counted {
        idle: idle.idle(),
        all: idle.all(),
        frames: run.fields() - frames,
    };
    progress.show(rows, rsp_rows);
}

/// A clock in seconds, for the replay's timings.
fn clock() -> impl FnMut() -> f64 {
    let origin = Instant::now();
    move || origin.elapsed().as_secs_f64()
}

/// The chunks a scene's `tasks` tasks are replayed in.
fn chunks(tasks: usize) -> impl Iterator<Item = (usize, usize)> {
    let size = tasks.div_ceil(CHUNKS).max(1);
    (0..tasks)
        .step_by(size)
        .map(move |from| (from, (from + size).min(tasks)))
}

/// Replays a scene's recorded tasks natively: checked, timed and counted.
fn replay_native(
    recording: Recording,
    index: usize,
    rows: &[Row],
    rsp_rows: &mut [RspRow],
    progress: &mut Progress,
) {
    let mut replay = Replay::new(recording);
    let of = replay.tasks();
    let mut now = clock();
    let mut total = 0.0;
    for (from, to) in chunks(of) {
        rsp_rows[index].native = RspCell::Running { task: from + 1, of };
        progress.show(rows, rsp_rows);
        match replay.time_tasks(from, to, &mut now) {
            Ok(seconds) => total += seconds,
            Err(task) => {
                rsp_rows[index].did_not_match(task);
                progress.show(rows, rsp_rows);
                return;
            }
        }
    }
    rsp_rows[index].native_vector = replay.time_vector_instructions(&mut now);
    rsp_rows[index].native = RspCell::Measured(total);
    progress.show(rows, rsp_rows);
}

/// What the browser's replay of a scene came to.
#[derive(Debug, PartialEq)]
enum BrowserRsp {
    Measured(f64, Vec<VectorTime>),
    Mismatch(usize),
}

/// Replays a scene's `of` recorded tasks, written to `file`, in Chrome, as natively.
fn replay_browser(
    chrome: &Path,
    file: &Path,
    of: usize,
    index: usize,
    rows: &[Row],
    rsp_rows: &mut [RspRow],
    progress: &mut Progress,
) -> Result<(), String> {
    rsp_rows[index].browser = RspCell::Running { task: 1, of };
    progress.show(rows, rsp_rows);
    let result = (|| {
        let mut child = browser_runner()
            .arg("rsp")
            .args(["--chrome".as_ref(), chrome.as_os_str()])
            .args(["--tasks".as_ref(), file.as_os_str()])
            .args(["--chunks", &CHUNKS.to_string()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("node could not be started: {e}"))?;
        let stdout = child.stdout.take().expect("piped");
        let mut last = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if let Some(task) = message["task"].as_u64() {
                rsp_rows[index].browser = RspCell::Running {
                    task: task as usize,
                    of,
                };
                progress.show(rows, rsp_rows);
            } else {
                last = Some(message);
            }
        }
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        let message = last.ok_or_else(|| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            stderr.lines().last().unwrap_or("it stopped").to_string()
        })?;
        browser_rsp_figures(&message)
    })();
    match result? {
        BrowserRsp::Measured(total, vector) => {
            rsp_rows[index].browser = RspCell::Measured(total);
            rsp_rows[index].browser_vector = vector;
        }
        BrowserRsp::Mismatch(task) => rsp_rows[index].did_not_match(task),
    }
    Ok(())
}

/// Reads the runner's last RSP line: `{"total": s, "vector": [[name, count, each], ...]}`,
/// `{"mismatch": task}` or `{"error": ...}`.
fn browser_rsp_figures(message: &serde_json::Value) -> Result<BrowserRsp, String> {
    if let Some(error) = message["error"].as_str() {
        return Err(error.to_string());
    }
    if let Some(task) = message["mismatch"].as_u64() {
        return Ok(BrowserRsp::Mismatch(task as usize));
    }
    let total = message["total"].as_f64().ok_or("no replay was timed")?;
    let vector = message["vector"]
        .as_array()
        .map(|v| {
            v.iter()
                .filter_map(|t| {
                    let name = VECTOR_NAMES
                        .into_iter()
                        .find(|n| t[0].as_str() == Some(n))?;
                    Some(VectorTime {
                        name,
                        count: t[1].as_u64()?,
                        each: t[2].as_f64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(BrowserRsp::Measured(total, vector))
}

/// Plays the scene natively, recording its RSP tasks when `record`.
fn measure_native(
    image: &Path,
    index: usize,
    rows: &mut [Row],
    rsp_rows: &[RspRow],
    progress: &mut Progress,
    record: bool,
) -> (Cell, Recording) {
    let scene = rows[index].scene;
    let Ok(bytes) = std::fs::read(image) else {
        return (Cell::NotRun, Recording::default());
    };
    let Ok(mut run) = SceneRun::new(&bytes, scene.presses()) else {
        return (Cell::NotRun, Recording::default());
    };
    if record {
        run.record_rsp_tasks();
    }
    let of = scene.console_seconds();
    let mut times = Vec::new();
    for second in 0..of {
        rows[index].native = Cell::Running { second, of };
        progress.show(rows, rsp_rows);
        let began = Instant::now();
        run.run_second();
        times.push(began.elapsed().as_secs_f64());
    }
    rows[index].native = Cell::Done;
    let cell = Speed::from_second_times(&times).map_or(Cell::NotRun, Cell::Measured);
    (cell, run.take_rsp_recording())
}

fn browser_runner() -> Command {
    let mut command = Command::new("node");
    command
        .arg(Path::new(ROOT).join("scripts/n64_bench_browser.mjs"))
        .current_dir(ROOT);
    command
}

/// The names of [`FRAMED`], as the runner's `--framed` takes them.
fn framed_names() -> String {
    FRAMED.map(|(name, _)| name).join(",")
}

/// Fails, naming them, when functions of [`FRAMED`] have no frame in the built wasm, whose
/// functions `function_map` lists.
fn check_frames(function_map: &str) -> Result<(), String> {
    let missing = without_frame(function_map);
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the web build failed: no frame of its own in the built wasm: {}",
            missing.join(", ")
        ))
    }
}

/// Builds the web build the browser half plays, once per run.
fn build_browser_bench() -> Result<(), String> {
    let output = browser_runner()
        .args(["build", "--framed", &framed_names()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("node could not be started: {e}"))?;
    if output.status.success() {
        check_frames(&String::from_utf8_lossy(&output.stdout))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "the web build failed: {}",
            stderr.lines().last().unwrap_or("no message")
        ))
    }
}

type BrowserResult = Result<(Speed, Option<[f64; 5]>), String>;

fn measure_browser(
    chrome: &Path,
    image: &Path,
    index: usize,
    rows: &mut [Row],
    rsp_rows: &[RspRow],
    progress: &mut Progress,
) -> BrowserResult {
    let scene = rows[index].scene;
    let of = scene.console_seconds();
    rows[index].browser = Cell::Running { second: 0, of };
    progress.show(rows, rsp_rows);
    let mut child = browser_runner()
        .arg("run")
        .args(["--chrome".as_ref(), chrome.as_os_str()])
        .args(["--rom".as_ref(), image.as_os_str()])
        .args(["--scene", scene.name()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("node could not be started: {e}"))?;
    let stdout = child.stdout.take().expect("piped");
    let mut last = None;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(second) = message["second"].as_u64() {
            rows[index].browser = Cell::Running { second, of };
            progress.show(rows, rsp_rows);
        } else {
            last = Some(message);
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let message = last.ok_or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        stderr.lines().last().unwrap_or("it stopped").to_string()
    })?;
    browser_figures(&message)
}

/// Reads the runner's last line: `{"times": [...], "samples": [[name, n], ...]}` or `{"error": ...}`.
fn browser_figures(message: &serde_json::Value) -> BrowserResult {
    if let Some(error) = message["error"].as_str() {
        return Err(error.to_string());
    }
    let times: Vec<f64> = message["times"]
        .as_array()
        .map(|t| t.iter().filter_map(|v| v.as_f64()).collect())
        .unwrap_or_default();
    let speed = Speed::from_second_times(&times).ok_or("no second was timed")?;
    let samples: Vec<(String, u64)> = message["samples"]
        .as_array()
        .map(|s| {
            s.iter()
                .filter_map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_u64()?)))
                .collect()
        })
        .unwrap_or_default();
    Ok((speed, shares(&samples)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments_are_read() {
        assert_eq!(args(&[]), Ok(Args::default()));
        let all = args(&[
            "--mario",
            "sm64.z64",
            "--chrome",
            "/opt/chrome",
            "--native-only",
            "--json",
            "out.json",
            "--rsp",
            "--idle-loops",
        ])
        .unwrap();
        assert!(all.rsp);
        assert!(all.idle_loops);
        assert_eq!(all.mario.as_deref(), Some("sm64.z64"));
        assert_eq!(all.chrome.as_deref(), Some("/opt/chrome"));
        assert!(all.native_only);
        assert_eq!(all.json.as_deref(), Some("out.json"));
    }

    #[test]
    fn an_unknown_option_or_a_missing_value_is_refused() {
        assert!(
            args(&["--fast"])
                .unwrap_err()
                .starts_with("unknown option --fast")
        );
        assert!(args(&["--mario"]).unwrap_err().starts_with("--mario needs"));
    }

    #[test]
    fn chrome_is_looked_for_where_it_is_installed() {
        let dir = std::env::temp_dir().join(format!("n64_bench_chrome_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let chrome = dir.join("google-chrome");
        std::fs::write(&chrome, "").unwrap();
        let on_path = dir.to_str().unwrap();
        let app = dir.join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        assert_eq!(
            find_chrome(None, &[], Some(on_path)).as_deref(),
            Some(chrome.as_path())
        );
        assert_eq!(
            find_chrome(Some(chrome.to_str().unwrap()), &[], None).as_deref(),
            Some(chrome.as_path())
        );
        // The macOS app comes before a name on PATH.
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "").unwrap();
        assert_eq!(
            find_chrome(None, std::slice::from_ref(&dir), Some(on_path)).as_deref(),
            Some(app.as_path())
        );
        // A path given that names nothing is no Chrome, whatever is installed.
        assert_eq!(
            find_chrome(Some("/nonexistent/chrome"), &[], Some(on_path)),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_check_json_holds_the_native_figures() {
        let mut beats = Row::new(Scene::Beats64);
        beats.native = Cell::Measured(Speed {
            percent: 74.5,
            slowest: 44.0,
        });
        let mario = Row::new(Scene::MarioCastleGrounds);
        assert_eq!(
            check_json(&[beats, mario]),
            r#"{"64Beats":{"percent":74.5,"slowest":44.0},"Mario, castle grounds":null}"#
        );
    }

    #[test]
    fn the_runners_rsp_figures_become_a_time_and_vector_instructions() {
        let message = serde_json::json!({
            "total": 0.301,
            "vector": [["VMADN", 1000, 6.4e-8], ["VADD", 10, 2.1e-8]],
        });
        assert_eq!(
            browser_rsp_figures(&message),
            Ok(BrowserRsp::Measured(
                0.301,
                vec![
                    VectorTime {
                        name: "VMADN",
                        count: 1000,
                        each: 6.4e-8
                    },
                    VectorTime {
                        name: "VADD",
                        count: 10,
                        each: 2.1e-8
                    },
                ]
            ))
        );
        assert_eq!(
            browser_rsp_figures(&serde_json::json!({"mismatch": 1203})),
            Ok(BrowserRsp::Mismatch(1203))
        );
        assert_eq!(
            browser_rsp_figures(&serde_json::json!({"error": "the page crashed"})),
            Err("the page crashed".to_string())
        );
    }

    #[test]
    fn a_web_build_that_lost_a_frame_fails_naming_the_function() {
        let framed_but = |without: &str| -> String {
            FRAMED
                .iter()
                .filter(|(name, _)| *name != without)
                .map(|(name, _)| format!("1:neser::{name}\n"))
                .collect()
        };
        assert_eq!(check_frames(&framed_but("")), Ok(()));
        let error = check_frames(&framed_but("run_rsp_lag")).unwrap_err();
        assert!(error.ends_with(": run_rsp_lag"), "{error}");
        assert!(framed_names().split(',').any(|name| name == "run_steps"));
    }

    #[test]
    fn the_runners_figures_become_speed_and_shares() {
        let message = serde_json::json!({
            "times": [1.0, 2.0],
            "samples": [["neser::n64::cpu::Vr4300::step", 3], ["memcpy", 1]],
        });
        let (speed, shares) = browser_figures(&message).unwrap();
        assert!((speed.percent - 100.0 * 2.0 / 3.0).abs() < 1e-9);
        assert_eq!(shares, Some([75.0, 25.0, 0.0, 0.0, 0.0]));
        let error = serde_json::json!({"error": "the page crashed"});
        assert_eq!(browser_figures(&error), Err("the page crashed".to_string()));
    }
}
