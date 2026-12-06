//! `n64_run <image> [--steps N] [--until TEXT]`: loads a Nintendo 64 cartridge image (.z64, .n64
//! or .v64), boots it without a PIF file, runs it with no window, and prints what it printed
//! through ISViewer and where it stopped.

use neser::n64::headless::{RunOptions, run_image};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut options = RunOptions::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--steps" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => options.max_steps = n,
                None => fail("--steps needs a number"),
            },
            "--until" => match args.next() {
                Some(text) => options.until = Some(text),
                None => fail("--until needs the text to wait for"),
            },
            flag if flag.starts_with("--") => fail(&format!("unknown option {flag}")),
            _ if path.is_some() => fail("only one image can be run"),
            _ => path = Some(arg),
        }
    }
    let Some(path) = path else {
        fail("usage: n64_run <image> [--steps N] [--until TEXT]");
    };
    let image = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    match run_image(&image, &options) {
        Ok(report) => {
            print!("{}", report.output);
            println!(
                "{}: started at {:#018x}, ran {} steps, stopped at {:#018x}{}",
                report.title,
                report.entry,
                report.steps,
                report.final_pc,
                if report.stopped_on_text {
                    " after the awaited text"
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
