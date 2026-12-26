//! `n64_run <image> [--steps N] [--until TEXT] [--press BUTTONS@FROM-TO]... [--screenshot FILE.png] [--every N] [--speed SECONDS] [--rdp-dump DIR]`: loads a Nintendo 64 cartridge image (.z64, .n64
//! or .v64), boots it without a PIF file, runs it with no window, and prints what it printed
//! through ISViewer and where it stopped. With `--every N` the picture is also written every N
//! steps, beside the screenshot as `FILE-<step>.png`. With `--rdp-dump DIR` the image is run only
//! until the RDP's first Sync Full, and `DIR` receives `rdram-before.bin`, `commands.bin` (both
//! big-endian) and `rdram-after.bin`, which `scripts/reference_capture/compare_angrylion_n64.py`
//! replays through angrylion.

use neser::n64::headless::{
    Press, RunOptions, capture_rdp_list, measure_speed, run_image_watching,
};
use neser::n64::rdp::ListCapture;

fn main() {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut options = RunOptions::default();
    let mut screenshot = None;
    let mut speed = None;
    let mut rdp_dump = None;
    let mut steps_given = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--steps" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => {
                    options.max_steps = n;
                    steps_given = true;
                }
                None => fail("--steps needs a number"),
            },
            "--until" => match args.next() {
                Some(text) => options.until = Some(text),
                None => fail("--until needs the text to wait for"),
            },
            "--press" => match args.next().map(|t| Press::parse(&t)) {
                Some(Ok(press)) => options.presses.push(press),
                Some(Err(e)) => fail(&format!("--press: {e}")),
                None => fail("--press needs BUTTONS@FROM-TO"),
            },
            "--every" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) if n > 0 => options.watch_every = Some(n),
                _ => fail("--every needs a number of steps"),
            },
            "--screenshot" => match args.next() {
                Some(file) => screenshot = Some(file),
                None => fail("--screenshot needs a file name"),
            },
            "--rdp-dump" => match args.next() {
                Some(dir) => rdp_dump = Some(dir),
                None => fail("--rdp-dump needs a directory"),
            },
            "--speed" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) if n > 0 => speed = Some(n),
                _ => fail("--speed needs a number of seconds of console time"),
            },
            flag if flag.starts_with("--") => fail(&format!("unknown option {flag}")),
            _ if path.is_some() => fail("only one image can be run"),
            _ => path = Some(arg),
        }
    }
    let Some(path) = path else {
        fail(
            "usage: n64_run <image> [--steps N] [--until TEXT] [--press BUTTONS@FROM-TO]... [--screenshot FILE.png] [--every N] [--speed SECONDS] [--rdp-dump DIR]",
        );
    };
    let image = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if let Some(dir) = rdp_dump {
        if let Some(flag) = dump_conflict(&options, screenshot.is_some(), speed.is_some()) {
            fail(&format!("--rdp-dump cannot be combined with {flag}"));
        }
        let list = capture_rdp_list(&image, options.max_steps)
            .unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        write_dump(std::path::Path::new(&dir), &list)
            .unwrap_or_else(|e| fail(&format!("{dir}: {e}")));
        return;
    }
    if let Some(seconds) = speed {
        if let Some(flag) = speed_conflict(&options, steps_given, screenshot.is_some()) {
            fail(&format!("--speed cannot be combined with {flag}"));
        }
        let report = measure_speed(&image, seconds, &options.presses)
            .unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        println!(
            "{:.1} s of console time in {:.1} s: {:.0}% of real time (slowest second {:.0}%), {} fields",
            report.console_seconds,
            report.wall_seconds,
            report.percent(),
            report.slowest_percent,
            report.fields
        );
        return;
    }
    if options.watch_every.is_some() && screenshot.is_none() {
        fail("--every needs --screenshot to name the files after");
    }
    let along = |steps: u64, frame: &neser::n64::vi::Frame| {
        if let Some(file) = &screenshot {
            write_png(&numbered(file, steps), frame);
        }
    };
    match run_image_watching(&image, &options, along) {
        Ok(report) => {
            print!("{}{}", report.output, line_break_after(&report.output));
            if let Some(file) = &screenshot {
                match &report.frame {
                    Some(frame) => write_png(file, frame),
                    None => fail("the video interface showed no picture, nothing to capture"),
                }
            }
            println!(
                "{}: started at {:#018x}, ran {} steps ({:.1} s of console time), stopped at {:#018x}{}",
                report.title,
                report.entry,
                report.steps,
                report.cycles as f64 / 93_750_000.0,
                report.final_pc,
                if report.stopped_on_text {
                    " after the awaited text"
                } else if report.hit_step_budget {
                    " (hit the step budget before the awaited text; raise --steps)"
                } else {
                    ""
                }
            );
        }
        Err(e) => fail(&format!("{path}: {e}")),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn write_png(file: &str, frame: &neser::n64::vi::Frame) {
    let out = std::fs::File::create(file).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(out),
        frame.width as u32,
        frame.height as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&frame.rgba))
        .unwrap_or_else(|e| fail(&format!("{file}: {e}")));
}

/// `shots/a.png` at step 100 is `shots/a-100.png`.
fn numbered(file: &str, steps: u64) -> String {
    let stem = file.strip_suffix(".png").unwrap_or(file);
    format!("{stem}-{steps}.png")
}

/// What must be printed after the ROM's output so the status line starts a line of its own: a newline when the output
/// stopped mid-line, nothing when it is empty or already ends in one.
fn line_break_after(output: &str) -> &'static str {
    if output.is_empty() || output.ends_with('\n') {
        ""
    } else {
        "\n"
    }
}

fn write_dump(dir: &std::path::Path, list: &ListCapture) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let commands: Vec<u8> = list.commands.iter().flat_map(|w| w.to_be_bytes()).collect();
    std::fs::write(dir.join("rdram-before.bin"), &list.rdram_before)?;
    std::fs::write(dir.join("commands.bin"), commands)?;
    std::fs::write(dir.join("rdram-after.bin"), &list.rdram_after)
}

/// The first option given that an `--rdp-dump` run does not use.
fn dump_conflict(options: &RunOptions, screenshot: bool, speed: bool) -> Option<&'static str> {
    [
        (speed, "--speed"),
        (options.until.is_some(), "--until"),
        (!options.presses.is_empty(), "--press"),
        (options.watch_every.is_some(), "--every"),
        (screenshot, "--screenshot"),
    ]
    .into_iter()
    .find_map(|(given, flag)| given.then_some(flag))
}

/// The first option given that a `--speed` run does not use.
fn speed_conflict(options: &RunOptions, steps: bool, screenshot: bool) -> Option<&'static str> {
    [
        (steps, "--steps"),
        (options.until.is_some(), "--until"),
        (options.watch_every.is_some(), "--every"),
        (screenshot, "--screenshot"),
    ]
    .into_iter()
    .find_map(|(given, flag)| given.then_some(flag))
}

#[cfg(test)]
mod tests {
    use super::{dump_conflict, line_break_after, numbered, speed_conflict};
    use neser::n64::headless::RunOptions;

    #[test]
    fn a_speed_measurement_refuses_the_options_it_would_ignore() {
        let plain = RunOptions::default();
        assert_eq!(speed_conflict(&plain, false, false), None);
        assert_eq!(speed_conflict(&plain, true, false), Some("--steps"));
        assert_eq!(speed_conflict(&plain, false, true), Some("--screenshot"));
        let until = RunOptions {
            until: Some("done".into()),
            ..RunOptions::default()
        };
        assert_eq!(speed_conflict(&until, false, false), Some("--until"));
        let every = RunOptions {
            watch_every: Some(1),
            ..RunOptions::default()
        };
        assert_eq!(speed_conflict(&every, false, false), Some("--every"));
    }

    #[test]
    fn a_picture_along_the_run_is_named_after_its_step() {
        assert_eq!(numbered("shots/a.png", 100), "shots/a-100.png");
        assert_eq!(numbered("a", 5), "a-5.png");
    }

    #[test]
    fn partial_output_gets_a_line_break_before_the_status_line() {
        assert_eq!(line_break_after("Heap range: "), "\n");
    }

    #[test]
    fn output_ending_in_a_newline_or_empty_output_gets_none() {
        assert_eq!(line_break_after("done\n"), "");
        assert_eq!(line_break_after(""), "");
    }

    #[test]
    fn a_dump_refuses_the_options_it_does_not_use() {
        let plain = RunOptions::default();
        assert_eq!(dump_conflict(&plain, false, false), None);
        assert_eq!(dump_conflict(&plain, true, false), Some("--screenshot"));
        assert_eq!(dump_conflict(&plain, false, true), Some("--speed"));
        let until = RunOptions {
            until: Some("ok".into()),
            ..RunOptions::default()
        };
        assert_eq!(dump_conflict(&until, false, false), Some("--until"));
        let pressed = RunOptions {
            presses: vec![neser::n64::headless::Press::parse("A@1-2").unwrap()],
            ..RunOptions::default()
        };
        assert_eq!(dump_conflict(&pressed, false, false), Some("--press"));
        let watched = RunOptions {
            watch_every: Some(1),
            ..RunOptions::default()
        };
        assert_eq!(dump_conflict(&watched, false, false), Some("--every"));
    }
}
