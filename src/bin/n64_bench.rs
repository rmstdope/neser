//! `n64_bench [--mario FILE] [--chrome PATH] [--rsp] [--keep DIR] [--idle-loops] [--native-only]
//! [--json FILE]`: measures the N64's speed in two fixed scenes, 64Beats and Mario, castle grounds, natively and
//! in a hidden Chrome, and prints one report: each scene's % of real time and slowest second in
//! both places, then where the browser's time goes (nr-99pa.1). `--rsp` also records the RSP tasks each scene
//! runs natively and replays them with the RSP alone in both places: *RSP alone (replayed
//! tasks)* and *Slowest vector instructions* (nr-99pa.3). `--idle-loops` plays each scene once
//! more, natively, counting the instructions executed inside tight idle loops: *Waiting in idle
//! loops* (nr-99pa.4).
//!
//! To compare two builds (nr-yt7b): `--save-build DIR` puts this binary and its browser build in
//! `DIR`, a *saved build*, which `DIR/n64_bench` plays as it is, building nothing, whatever the
//! source says by then. `--keep DIR` is `--rsp` that keeps each scene's recorded tasks
//! (`DIR/64beats.rsp`, `DIR/mario.rsp`), `--replay FILE` replays a kept file natively and in
//! Chrome without playing a scene, and `--against DIR` replays it with the saved build in `DIR`
//! too, printing both.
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
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const USAGE: &str = concat!(
    "usage: n64_bench [--mario FILE] [--chrome PATH] [--rsp] [--keep DIR] [--idle-loops] ",
    "[--native-only] [--json FILE]\n",
    "       n64_bench --replay FILE... [--against DIR] [--chrome PATH] [--native-only]\n",
    "       n64_bench --save-build DIR"
);
/// A scene's tasks are replayed in this many chunks, each timed on its own, so the running line
/// moves and the browser's clock resolution stays small next to a chunk.
const CHUNKS: usize = 50;
const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// The browser half's script, compiled in so that a saved build keeps the one it was built with.
const RUNNER: &str = include_str!("../../scripts/n64_bench_browser.mjs");

#[derive(Debug, Default, PartialEq)]
struct Args {
    mario: Option<String>,
    chrome: Option<String>,
    native_only: bool,
    json: Option<String>,
    rsp: bool,
    idle_loops: bool,
    keep: Option<String>,
    replay: Vec<String>,
    against: Option<String>,
    save_build: Option<String>,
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
            "--keep" => parsed.keep = Some(value("a folder")?),
            "--replay" => parsed.replay.push(value("a kept recording")?),
            "--against" => parsed.against = Some(value("a saved build's folder")?),
            "--save-build" => parsed.save_build = Some(value("a folder")?),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    parsed.rsp |= parsed.keep.is_some();
    refuse_ignored(&parsed)?;
    Ok(parsed)
}

/// Refuses the options a run would silently ignore.
fn refuse_ignored(args: &Args) -> Result<(), String> {
    if args.save_build.is_some() {
        let alone = Args {
            save_build: args.save_build.clone(),
            ..Args::default()
        };
        if *args != alone {
            return Err(format!("--save-build takes no other option\n{USAGE}"));
        }
    }
    if args.replay.is_empty() {
        if args.against.is_some() {
            return Err(format!("--against needs --replay\n{USAGE}"));
        }
        return Ok(());
    }
    for (given, option) in [
        (args.mario.is_some(), "--mario"),
        (args.keep.is_some(), "--keep"),
        (args.rsp, "--rsp"),
        (args.json.is_some(), "--json"),
        (args.idle_loops, "--idle-loops"),
    ] {
        if given {
            return Err(format!("{option} cannot go with --replay\n{USAGE}"));
        }
    }
    Ok(())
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

/// The `n64_bench` of the saved build in `dir`.
fn saved_binary(dir: &Path) -> PathBuf {
    dir.join(format!("n64_bench{}", std::env::consts::EXE_SUFFIX))
}

/// The browser build beside `binary`: a binary that has one is a saved build.
fn saved_package(binary: &Path) -> Option<PathBuf> {
    let package = binary.parent()?.join("pkg");
    package.join("neser_bg.wasm").is_file().then_some(package)
}

/// Refuses a `--save-build` folder whose build would not stay what was saved: the one holding
/// `default_package`, which every unsaved run builds into again, and `binary`'s own, where a
/// package would turn each later build of it into a saved one.
fn refuse_folder(dir: &Path, binary: &Path, default_package: &Path) -> Result<(), String> {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let is = |other: Option<&Path>| other.is_some_and(|other| real(dir) == real(other));
    let why = if is(default_package.parent()) {
        "every run builds its browser half there"
    } else if is(binary.parent()) {
        "this n64_bench runs from there"
    } else {
        return Ok(());
    };
    Err(format!(
        "{}: {why}; save into a folder of its own, such as target/n64-bench/before",
        dir.display()
    ))
}

/// Saves a build in `dir`: `build` makes the browser build in the folder given it, then `binary`
/// is copied. The binary goes first and comes last, so that a save that fails leaves nothing that
/// looks runnable.
fn save_build(
    dir: &Path,
    binary: &Path,
    build: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let saved = saved_binary(dir);
    let package = dir.join("pkg");
    let gone = |result: std::io::Result<()>| match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", dir.display()))
        }
        _ => Ok(()),
    };
    gone(std::fs::remove_file(&saved))?;
    gone(std::fs::remove_dir_all(&package))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    build(&package)?;
    std::fs::copy(binary, &saved).map_err(|e| format!("{}: {e}", saved.display()))?;
    Ok(())
}

/// What the saved build of `--against` is run with: the same recordings, in the same places.
fn saved_build_args(args: &Args) -> Vec<String> {
    let mut list = Vec::new();
    for file in &args.replay {
        list.extend(["--replay".to_string(), file.clone()]);
    }
    if let Some(chrome) = &args.chrome {
        list.extend(["--chrome".to_string(), chrome.clone()]);
    }
    if args.native_only {
        list.push("--native-only".to_string());
    }
    list
}

/// The start of the file name of each scene's kept recording.
fn recording_stem(scene: Scene) -> &'static str {
    match scene {
        Scene::Beats64 => "64beats",
        Scene::MarioCastleGrounds => "mario",
    }
}

/// The file `--keep` writes a scene's recording to.
fn recording_name(scene: Scene) -> String {
    format!("{}.rsp", recording_stem(scene))
}

/// The scene whose recording `file` is, by the start of its name.
fn scene_of_recording(file: &Path) -> Result<Scene, String> {
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    Scene::ALL
        .into_iter()
        .find(|scene| name.starts_with(recording_stem(*scene)))
        .ok_or_else(|| {
            format!(
                "{}: a kept recording's name starts with 64beats or mario",
                file.display()
            )
        })
}

fn keep_recording(file: &Path, recording: &Recording) -> Result<(), String> {
    std::fs::write(file, Replay::to_bytes(recording))
        .map_err(|e| format!("{}: {e}", file.display()))
}

fn read_recording(file: &Path) -> Result<(Scene, Recording), String> {
    let scene = scene_of_recording(file)?;
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let recording =
        Recording::from_bytes(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((scene, recording))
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
    let mut args = parse_args(std::env::args().skip(1)).unwrap_or_else(|e| fail(&e));
    // The browser half runs from the repository, not from where this was started.
    let absolute = |path: &mut String| {
        if let Ok(full) = std::path::absolute(&path) {
            *path = full.to_string_lossy().into_owned();
        }
    };
    args.mario
        .iter_mut()
        .chain(&mut args.chrome)
        .chain(&mut args.keep)
        .chain(&mut args.against)
        .chain(&mut args.save_build)
        .chain(&mut args.replay)
        .for_each(absolute);
    let binary = std::env::current_exe()
        .and_then(std::path::absolute)
        .unwrap_or_else(|e| fail(&format!("this binary could not be found: {e}")));
    let saved = saved_package(&binary);
    let browser = Browser {
        build: saved.is_none(),
        package: saved.unwrap_or_else(|| Path::new(ROOT).join("target/n64-bench/pkg")),
    };
    if let Some(dir) = &args.save_build {
        if !browser.build {
            fail("this is a saved build: save from the source with cargo run");
        }
        refuse_folder(Path::new(dir), &binary, &browser.package)
            .and_then(|()| save_build(Path::new(dir), &binary, build_browser_bench))
            .unwrap_or_else(|e| fail(&e));
        println!(
            "Saved this build. {} runs it, building nothing.",
            saved_binary(Path::new(dir)).display()
        );
    } else if args.replay.is_empty() {
        run_scenes(&args, &browser);
    } else {
        run_replays(&args, &browser);
    }
}

/// The browser half's build: where it is, and whether this run makes it first.
struct Browser {
    package: PathBuf,
    build: bool,
}

impl Browser {
    fn ready(&self) -> Result<(), String> {
        if self.build {
            build_browser_bench(&self.package)
        } else {
            Ok(())
        }
    }
}

/// Where Chrome is, unless the browser is left out; a note says when it was not found.
fn chrome_for(args: &Args, notes: &mut Vec<String>) -> Option<PathBuf> {
    if args.native_only {
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = std::env::var("PATH").ok();
    let roots: Vec<PathBuf> = std::iter::once(PathBuf::from("/")).chain(home).collect();
    let found = find_chrome(args.chrome.as_deref(), &roots, path.as_deref());
    if found.is_none() {
        notes.extend(NO_CHROME.map(String::from));
    }
    found
}

/// Replays kept recordings, with the saved build of `--against` first.
fn run_replays(args: &Args, browser: &Browser) {
    let kept: Vec<(Scene, Recording)> = args
        .replay
        .iter()
        .map(|file| read_recording(Path::new(file)).unwrap_or_else(|e| fail(&e)))
        .collect();
    let against = args.against.as_ref().map(|dir| {
        let binary = saved_binary(Path::new(dir));
        if saved_package(&binary).is_none() || !binary.is_file() {
            fail(&format!("{dir}: no build was saved here with --save-build"));
        }
        binary
    });
    let mut notes = Vec::new();
    // Built before either build is timed, so that the two are measured one after the other.
    let chrome = chrome_for(args, &mut notes).and_then(|chrome| match browser.ready() {
        Ok(()) => Some(chrome),
        Err(e) => {
            notes.push(format!("Nothing was measured in the browser: {e}"));
            None
        }
    });
    if let Some(binary) = against {
        println!(
            "Saved build {}:",
            binary.parent().unwrap_or(&binary).display()
        );
        let status = Command::new(&binary).args(saved_build_args(args)).status();
        if !status.is_ok_and(|s| s.success()) {
            fail("the saved build did not replay the recordings");
        }
        println!("\nThis build:");
    }
    let terminal = std::io::stdout().is_terminal();
    let mut progress = Progress {
        shown: 0,
        terminal,
        idle: Vec::new(),
    };
    let mut rsp_rows: Vec<RspRow> = kept.iter().map(|(scene, _)| RspRow::new(*scene)).collect();
    if chrome.is_none() {
        rsp_rows
            .iter_mut()
            .for_each(|r| r.browser = RspCell::NotRun);
    }
    for (index, ((_, recording), file)) in kept.into_iter().zip(&args.replay).enumerate() {
        replay_both(
            chrome.as_deref().map(|chrome| (chrome, browser)),
            recording,
            Path::new(file),
            index,
            &[],
            &mut rsp_rows,
            &mut progress,
            &mut notes,
        );
    }
    progress.clear();
    print!("{}", report::render_rsp(&rsp_rows, terminal));
    for note in notes {
        println!("{note}");
    }
}

/// Replays a scene's recording with the RSP alone, natively and then, from `file`, in Chrome.
#[allow(clippy::too_many_arguments)]
fn replay_both(
    chrome: Option<(&Path, &Browser)>,
    recording: Recording,
    file: &Path,
    index: usize,
    rows: &[Row],
    rsp_rows: &mut [RspRow],
    progress: &mut Progress,
    notes: &mut Vec<String>,
) {
    let of = recording.tasks.len();
    replay_native(recording, index, rows, rsp_rows, progress);
    if let Some((chrome, browser)) = chrome
        && rsp_rows[index].mismatch.is_none()
        && let Err(e) = replay_browser(chrome, browser, file, of, index, rows, rsp_rows, progress)
    {
        rsp_rows[index].browser = RspCell::NotRun;
        rsp_rows[index].browser_vector.clear();
        let first = e.lines().next().unwrap_or("it stopped").to_string();
        notes.push(format!(
            "RSP alone, {}, in the browser: {first}",
            rsp_rows[index].scene.name()
        ));
    }
    progress.show(rows, rsp_rows);
}

/// Measures the scenes, and what `--rsp` and `--idle-loops` add.
fn run_scenes(args: &Args, browser: &Browser) {
    if let Some(dir) = &args.keep {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
    }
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
    let chrome = chrome_for(args, &mut notes);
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
    let chrome = chrome.and_then(|chrome| match browser.ready() {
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
        match measure_browser(
            chrome,
            browser,
            &image,
            index,
            &mut rows,
            &rsp_rows,
            &mut progress,
        ) {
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
    let mut unkept = false;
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
        // The browser reads the recording from a file, written before the native replay takes it:
        // the kept one, or one that lasts as long as the replay.
        let file = match &args.keep {
            Some(dir) => Path::new(dir).join(recording_name(rsp_rows[index].scene)),
            None => std::env::temp_dir()
                .join(format!("n64_bench_rsp_{}_{index}.bin", std::process::id())),
        };
        let mut in_browser = chrome.as_deref().map(|chrome| (chrome, browser));
        if (args.keep.is_some() || in_browser.is_some())
            && let Err(e) = keep_recording(&file, &recording)
        {
            if args.keep.is_some() {
                unkept = true;
                let _ = std::fs::remove_file(&file);
                notes.push(format!("The recording was not kept: {e}"));
            } else {
                notes.push(e);
            }
            rsp_rows[index].browser = RspCell::NotRun;
            in_browser = None;
        }
        replay_both(
            in_browser,
            recording,
            &file,
            index,
            &rows,
            &mut rsp_rows,
            &mut progress,
            &mut notes,
        );
        if args.keep.is_none() {
            let _ = std::fs::remove_file(&file);
        }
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
    if unkept {
        std::process::exit(1);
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
#[allow(clippy::too_many_arguments)]
fn replay_browser(
    chrome: &Path,
    browser: &Browser,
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
        let mut child = spawn_runner(
            &browser.package,
            "rsp",
            &[
                "--chrome".as_ref(),
                chrome.as_os_str(),
                "--tasks".as_ref(),
                file.as_os_str(),
                "--chunks".as_ref(),
                CHUNKS.to_string().as_ref(),
            ],
        )?;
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

/// Starts the browser half's `command` on the browser build in `package`: the script is read by
/// node from its standard input, with the repository as the working folder.
fn spawn_runner(package: &Path, command: &str, args: &[&std::ffi::OsStr]) -> Result<Child, String> {
    let mut child = Command::new("node")
        .args(["--input-type=module", "-", command, "--pkg"])
        .arg(package)
        .args(args)
        .current_dir(ROOT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("node could not be started: {e}"))?;
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(RUNNER.as_bytes())
        .map_err(|e| format!("node could not be given the script: {e}"))?;
    Ok(child)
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

/// Builds the web build the browser half plays into `package`.
fn build_browser_bench(package: &Path) -> Result<(), String> {
    let output = spawn_runner(
        package,
        "build",
        &["--framed".as_ref(), framed_names().as_ref()],
    )?
    .wait_with_output()
    .map_err(|e| e.to_string())?;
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
    browser: &Browser,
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
    let mut child = spawn_runner(
        &browser.package,
        "run",
        &[
            "--chrome".as_ref(),
            chrome.as_os_str(),
            "--rom".as_ref(),
            image.as_os_str(),
            "--scene".as_ref(),
            scene.name().as_ref(),
        ],
    )?;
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

    /// An empty folder of this test's own.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("n64_bench_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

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
    fn the_flags_that_keep_replay_and_save_builds_are_read() {
        assert!(args(&["--keep", "kept"]).unwrap().rsp, "keeping records");
        let replay = args(&["--replay", "a.rsp", "--replay", "b.rsp", "--against", "old"]).unwrap();
        assert_eq!(replay.replay, ["a.rsp", "b.rsp"]);
        assert_eq!(replay.against.as_deref(), Some("old"));
        let saved = args(&["--save-build", "old"]).unwrap();
        assert_eq!(saved.save_build.as_deref(), Some("old"));
    }

    #[test]
    fn flags_that_would_be_ignored_are_refused() {
        for list in [
            &["--replay", "a.rsp", "--mario", "m.z64"][..],
            &["--replay", "a.rsp", "--keep", "kept"],
            &["--replay", "a.rsp", "--rsp"],
            &["--replay", "a.rsp", "--json", "out.json"],
            &["--replay", "a.rsp", "--idle-loops"],
            &["--against", "old"],
            &["--save-build", "old", "--rsp"],
            &["--save-build", "old", "--native-only"],
        ] {
            assert!(args(list).is_err(), "{list:?}");
        }
        assert!(args(&["--save-build", "old", "--chrome", "c"]).is_err());
    }

    #[test]
    fn a_kept_recording_is_named_for_its_scene() {
        for scene in Scene::ALL {
            let path = Path::new("kept").join(recording_name(scene));
            assert_eq!(scene_of_recording(&path), Ok(scene));
        }
        assert_eq!(recording_name(Scene::Beats64), "64beats.rsp");
        assert_eq!(
            scene_of_recording(Path::new("old/mario-base.rsp")),
            Ok(Scene::MarioCastleGrounds)
        );
        let error = scene_of_recording(Path::new("tasks.bin")).unwrap_err();
        assert!(error.contains("64beats or mario"), "{error}");
    }

    #[test]
    fn a_kept_recording_is_read_back_and_a_damaged_one_refused() {
        let dir = temp_dir("kept");
        let file = dir.join("mario.rsp");
        keep_recording(&file, &Recording::default()).unwrap();
        let (scene, recording) = read_recording(&file).unwrap();
        assert_eq!(scene, Scene::MarioCastleGrounds);
        assert!(recording.tasks.is_empty());
        std::fs::write(&file, b"\xFF\xFF\xFF").unwrap();
        let error = read_recording(&file).err().unwrap();
        assert!(error.contains("mario.rsp"), "{error}");
        assert!(read_recording(&dir.join("64beats.rsp")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_saved_build_holds_the_package_and_then_the_binary() {
        let dir = temp_dir("save");
        let exe = dir.join("built");
        std::fs::write(&exe, "new").unwrap();
        let saved = dir.join("saved");
        let built = |pkg: &Path| {
            std::fs::create_dir_all(pkg).unwrap();
            std::fs::write(pkg.join("neser_bg.wasm"), "wasm").unwrap();
            Ok(())
        };
        save_build(&saved, &exe, built).unwrap();
        let binary = saved_binary(&saved);
        assert_eq!(std::fs::read_to_string(&binary).unwrap(), "new");
        assert_eq!(saved_package(&binary), Some(saved.join("pkg")));
        assert_eq!(saved_package(&exe), None);
        // A save that fails leaves nothing that looks runnable, nor the older package.
        let error = save_build(&saved, &exe, |_| Err("no wasm".to_string()));
        assert_eq!(error, Err("no wasm".to_string()));
        assert!(!binary.exists() && !saved.join("pkg").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_that_would_not_keep_its_build_is_refused() {
        let dir = temp_dir("refuse");
        let binary = dir.join("release/n64_bench");
        let package = dir.join("n64-bench/pkg");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, "bin").unwrap();
        // Every unsaved run builds into the package of this folder again.
        let error = refuse_folder(&dir.join("n64-bench"), &binary, &package).unwrap_err();
        assert!(error.contains("every run builds"), "{error}");
        // A package beside the running binary would make the next build a saved one.
        for own in [dir.join("release"), dir.join("release/../release")] {
            let error = refuse_folder(&own, &binary, &package).unwrap_err();
            assert!(error.contains("runs from"), "{error}");
        }
        assert_eq!(
            refuse_folder(&dir.join("n64-bench/before"), &binary, &package),
            Ok(())
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_saved_build_replays_the_same_files_the_same_way() {
        let parsed = args(&[
            "--replay",
            "/kept/64beats.rsp",
            "--replay",
            "/kept/mario.rsp",
            "--against",
            "old",
            "--chrome",
            "/opt/chrome",
            "--native-only",
        ])
        .unwrap();
        assert_eq!(
            saved_build_args(&parsed),
            [
                "--replay",
                "/kept/64beats.rsp",
                "--replay",
                "/kept/mario.rsp",
                "--chrome",
                "/opt/chrome",
                "--native-only",
            ]
        );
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
