//! `n64_bench [--mario FILE] [--chrome PATH] [--native-only] [--json FILE]`: measures the N64's
//! speed in two fixed scenes, 64Beats and Mario, castle grounds, natively and in a hidden Chrome,
//! and prints one report: each scene's % of real time and slowest second in both places, then
//! where the browser's time goes (nr-99pa.1).
//!
//! 64Beats needs `scripts/fetch_n64_homebrew.sh` run once; Super Mario 64 (USA) cannot be
//! committed and is given with `--mario`. The browser half is `scripts/n64_bench_browser.mjs`,
//! which builds the web build with function names kept and plays the scene in Chrome through
//! Playwright. `--native-only` and `--json` are the automatic check's: it measures 64Beats
//! natively and keeps the figures as JSON.

use neser::n64::bench::report::{
    self, BEATS_NOT_FETCHED, Cell, MARIO_NOT_GIVEN, NO_CHROME, Row, not_mario,
};
use neser::n64::bench::{Scene, SceneRun, Speed, is_super_mario_64_usa, shares};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

const USAGE: &str = "usage: n64_bench [--mario FILE] [--chrome PATH] [--native-only] [--json FILE]";
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Debug, Default, PartialEq)]
struct Args {
    mario: Option<String>,
    chrome: Option<String>,
    native_only: bool,
    json: Option<String>,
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

/// The running lines on a terminal, rewritten in place; nothing when piped.
struct Progress {
    shown: usize,
    terminal: bool,
}

impl Progress {
    fn show(&mut self, rows: &[Row]) {
        if !self.terminal {
            return;
        }
        let text = report::render_progress(rows);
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
    }

    let mut progress = Progress {
        shown: 0,
        terminal: std::io::stdout().is_terminal(),
    };
    progress.show(&rows);
    let chrome = chrome.and_then(|chrome| match build_browser_bench() {
        Ok(()) => Some(chrome),
        Err(e) => {
            rows.iter_mut().for_each(|r| r.browser = Cell::NotRun);
            progress.show(&rows);
            notes.push(format!("Nothing was measured in the browser: {e}"));
            None
        }
    });
    for index in 0..rows.len() {
        let Some(image) = images[index].clone() else {
            continue;
        };
        rows[index].native = measure_native(&image, index, &mut rows, &mut progress);
        let Some(chrome) = &chrome else { continue };
        match measure_browser(chrome, &image, index, &mut rows, &mut progress) {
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
        progress.show(&rows);
    }
    progress.clear();
    print!("{}", report::render_report(&rows, &notes));
    if let Some(file) = &args.json {
        std::fs::write(file, check_json(&rows) + "\n")
            .unwrap_or_else(|e| fail(&format!("{file}: {e}")));
    }
}

fn measure_native(image: &Path, index: usize, rows: &mut [Row], progress: &mut Progress) -> Cell {
    let scene = rows[index].scene;
    let Ok(bytes) = std::fs::read(image) else {
        return Cell::NotRun;
    };
    let Ok(mut run) = SceneRun::new(&bytes, scene.presses()) else {
        return Cell::NotRun;
    };
    let of = scene.console_seconds();
    let mut times = Vec::new();
    for second in 0..of {
        rows[index].native = Cell::Running { second, of };
        progress.show(rows);
        let began = Instant::now();
        run.run_second();
        times.push(began.elapsed().as_secs_f64());
    }
    rows[index].native = Cell::Done;
    Speed::from_second_times(&times).map_or(Cell::NotRun, Cell::Measured)
}

fn browser_runner() -> Command {
    let mut command = Command::new("node");
    command
        .arg(Path::new(ROOT).join("scripts/n64_bench_browser.mjs"))
        .current_dir(ROOT);
    command
}

/// Builds the web build the browser half plays, once per run.
fn build_browser_bench() -> Result<(), String> {
    let output = browser_runner()
        .arg("build")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("node could not be started: {e}"))?;
    if output.status.success() {
        Ok(())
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
    progress: &mut Progress,
) -> BrowserResult {
    let scene = rows[index].scene;
    let of = scene.console_seconds();
    rows[index].browser = Cell::Running { second: 0, of };
    progress.show(rows);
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
            progress.show(rows);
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
        ])
        .unwrap();
        assert_eq!(all.mario.as_deref(), Some("sm64.z64"));
        assert_eq!(all.chrome.as_deref(), Some("/opt/chrome"));
        assert!(all.native_only);
        assert_eq!(all.json.as_deref(), Some("out.json"));
    }

    #[test]
    fn an_unknown_option_or_a_missing_value_is_refused() {
        assert!(
            args(&["--rsp"])
                .unwrap_err()
                .starts_with("unknown option --rsp")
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
