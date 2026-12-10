//! The words `n64_bench` prints, as agreed in docs/ui/nr-99pa-journey.html and
//! docs/ui/nr-99pa-journey-states.html. Every string a developer reads is made here.

use super::idle::{IdleCell, IdleRow};
use super::rsp::{RspCell, RspRow, ranking};
use super::{Scene, Speed};

/// Where a scene's measurement in one place stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell {
    Waiting,
    Running { second: u64, of: u64 },
    Done,
    Measured(Speed),
    NotRun,
}

/// A scene's row: both places, and the browser's breakdown once it is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub scene: Scene,
    pub native: Cell,
    pub browser: Cell,
    /// CPU, glue, RSP, RDP and VI, in percent of the browser's time.
    pub shares: Option<[f64; 5]>,
    /// Why the scene is not run at all, in either place; it then has no running lines.
    pub missing: Option<String>,
}

impl Row {
    pub fn new(scene: Scene) -> Row {
        Row {
            scene,
            native: Cell::Waiting,
            browser: Cell::Waiting,
            shares: None,
            missing: None,
        }
    }
}

/// Why the Mario scene is not run when no path was given.
pub const MARIO_NOT_GIVEN: &str = "give its path with --mario <file>";
/// Why the 64Beats scene is not run when its cartridge was not fetched.
pub const BEATS_NOT_FETCHED: &str = "fetch it with scripts/fetch_n64_homebrew.sh";

/// The two lines that follow the browser cells when there is no Chrome.
pub const NO_CHROME: [&str; 2] = [
    "Chrome wasn't found, so nothing was measured in the browser.",
    "Install Chrome, or point to it with --chrome <path>.",
];

/// The two lines that refuse a `--mario` file that is not Super Mario 64 (USA).
pub fn not_mario(path: &str) -> [String; 2] {
    [
        format!("{path} isn't Super Mario 64 (USA), so its scene can't be played."),
        "Give the path to Super Mario 64 (USA) with --mario, or leave --mario out to measure 64Beats only."
            .to_string(),
    ]
}

const NAME: usize = 24;
const PLACE: usize = 20;
const LABEL: usize = 32;
const SHARE: usize = 6;

/// A percentage as the report prints it: whole, rounded half away from zero.
pub fn percent(value: f64) -> String {
    format!("{}%", value.round() as i64)
}

fn cell(cell: Cell) -> String {
    match cell {
        Cell::Measured(speed) => {
            format!(
                "{}  slowest {}",
                percent(speed.percent),
                percent(speed.slowest)
            )
        }
        Cell::Waiting => "waiting".to_string(),
        Cell::Running { second, of } => format!("running — {second} s of {of} s console time"),
        Cell::Done => "done".to_string(),
        Cell::NotRun => "not run".to_string(),
    }
}

fn padded(text: &str, width: usize) -> String {
    format!("{text:<width$}")
}

fn line(parts: &[(String, usize)]) -> String {
    let joined: String = parts.iter().map(|(t, w)| padded(t, *w)).collect();
    joined.trim_end().to_string()
}

/// The running lines: one per scene and place, in the order they run, then the RSP's replays,
/// then the idle-loop counts.
pub fn render_progress(rows: &[Row], rsp: &[RspRow], idle: &[IdleRow]) -> String {
    let mut lines = Vec::new();
    for row in rows.iter().filter(|r| r.missing.is_none()) {
        for (place, state) in [("native", row.native), ("browser", row.browser)] {
            lines.push((format!("{}, {place}", row.scene.name()), cell(state)));
        }
    }
    for row in rsp.iter().filter(|r| r.missing.is_none()) {
        for (place, state) in [("native", row.native), ("browser", row.browser)] {
            let label = format!("RSP alone, {}, {place}", row.scene.name());
            lines.push((label, rsp_progress(state)));
        }
    }
    for row in idle.iter().filter(|r| r.missing.is_none()) {
        let label = format!("{IDLE}, {}", row.scene.name());
        let state = match row.cell {
            IdleCell::Waiting => "waiting".to_string(),
            IdleCell::Running { second, of } => cell(Cell::Running { second, of }),
            IdleCell::Counted { .. } => "done".to_string(),
            IdleCell::NotRun => "not run".to_string(),
        };
        lines.push((label, state));
    }
    let width = lines
        .iter()
        .map(|(label, _)| label.chars().count() + 1)
        .fold(LABEL, usize::max);
    lines
        .into_iter()
        .map(|(label, state)| line(&[(label, width), (state, 0)]) + "\n")
        .collect()
}

fn rsp_progress(cell: RspCell) -> String {
    match cell {
        RspCell::Waiting => "waiting".to_string(),
        RspCell::Running { task, of } => format!(
            "running — task {} of {}",
            thousands(task as u64),
            thousands(of as u64)
        ),
        RspCell::Measured(_) => "done".to_string(),
        RspCell::NotRun => "not run".to_string(),
    }
}

/// A whole number with its thousands separated by commas.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Seconds as whole milliseconds.
pub fn millis(seconds: f64) -> String {
    format!("{} ms", thousands((seconds * 1e3).round() as u64))
}

/// Seconds as whole nanoseconds.
pub fn nanos(seconds: f64) -> String {
    format!("{} ns", thousands((seconds * 1e9).round() as u64))
}

/// The second of the two lines that say a replay did not match.
pub const RSP_FAULT: &str = "That is a fault in the RSP, not in your setup: report it. The scene tables above are not affected.";

const RSP_NAME: usize = 31;

fn right(text: &str, width: usize) -> String {
    format!("{text:>width$}")
}

/// Wraps `text` in an ANSI style when `styled`.
fn styled(text: &str, code: &str, styled: bool) -> String {
    if styled {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// *RSP alone (replayed tasks)* and *Slowest vector instructions*, the lines that say why a
/// replay did not match after them. `terminal` dims the scope and closing lines and reddens the
/// fault.
pub fn render_rsp(rows: &[RspRow], terminal: bool) -> String {
    let ms = |cell: RspCell| match cell {
        RspCell::Measured(seconds) => millis(seconds),
        _ => "not run".to_string(),
    };
    let mut out = "\n".to_string();
    out += &(line(&[
        ("RSP alone (replayed tasks)".to_string(), RSP_NAME),
        ("native".to_string(), 11),
        ("browser (Chrome)".to_string(), 0),
    ]) + "\n");
    // As drawn, 8 wide; a longer time widens it, so the rows stay aligned.
    let native_width = rows
        .iter()
        .map(|r| ms(r.native).chars().count())
        .fold(8, usize::max);
    for row in rows {
        let name = (row.scene.name().to_string(), RSP_NAME);
        out += &match &row.missing {
            Some(why) => line(&[name, (format!("not run — {why}"), 0)]),
            None => line(&[
                name,
                (right(&ms(row.native), native_width), 0),
                (right(&ms(row.browser), 12), 0),
            ]),
        };
        out.push('\n');
    }
    if let Some(ranking) = ranking(rows) {
        let place = if ranking.by_browser {
            "browser's RSP time"
        } else {
            "native RSP time"
        };
        out += "\n";
        out += &(line(&[
            ("Slowest vector instructions".to_string(), RSP_NAME),
            ("time each".to_string(), 19),
            ("share of the".to_string(), 0),
        ]) + "\n");
        let scope = ranking
            .only
            .map(|scene| format!("{} only", scene.name()))
            .unwrap_or_default();
        let gap = " ".repeat(RSP_NAME.saturating_sub(scope.chars().count()));
        let headings = line(&[
            ("native".to_string(), 9),
            ("browser".to_string(), 10),
            (place.to_string(), 0),
        ]);
        out += &styled(&scope, "2", terminal && !scope.is_empty());
        out += &gap;
        out += &headings;
        out.push('\n');
        for r in &ranking.rows {
            let browser = r.browser_each.map_or("not run".to_string(), nanos);
            out += &(line(&[
                (r.name.to_string(), RSP_NAME),
                (right(&nanos(r.native_each), 6), 0),
                (right(&browser, 10), 0),
                (right(&percent(r.share), 6), 0),
            ]) + "\n");
        }
        if ranking.under > 0 {
            let closing = format!("and {} more, each under 1% of the {place}", ranking.under);
            out += &(styled(&closing, "2", terminal) + "\n");
        }
    }
    let faults: Vec<&RspRow> = rows.iter().filter(|r| r.mismatch.is_some()).collect();
    if !faults.is_empty() {
        out += "\n";
        for row in faults {
            let task = thousands(row.mismatch.unwrap() as u64 + 1);
            let why = format!(
                "{}: task {task} didn't end as it did in the scene, so its RSP time isn't shown.",
                row.scene.name()
            );
            out += &(styled(&why, "31", terminal) + "\n");
            out += &(styled(RSP_FAULT, "31", terminal) + "\n");
        }
    }
    out
}

/// The idle-loop section's name, which its running lines start with.
const IDLE: &str = "Waiting in idle loops";
const IDLE_NAME: usize = 28;
const IDLE_COUNT: usize = 17;

/// An average count of instructions: millions with one decimal, rounded half away from zero as
/// the percentages are, and zero as a plain `0`.
pub fn count(instructions: f64) -> String {
    if instructions == 0.0 {
        "0".to_string()
    } else {
        format!("{:.1} M", (instructions / 1e5).round() / 10.0)
    }
}

/// *Waiting in idle loops*: per scene, the instructions in idle loops and all instructions, each
/// averaged per frame, and the share of the first in the second.
pub fn render_idle(rows: &[IdleRow]) -> String {
    let mut out = "\n".to_string();
    out += &(line(&[
        (IDLE.to_string(), IDLE_NAME),
        ("per frame, on average".to_string(), 0),
    ]) + "\n");
    out += &(line(&[
        (String::new(), IDLE_NAME),
        ("in idle loops".to_string(), 16),
        ("all instructions".to_string(), 19),
        ("share".to_string(), 0),
    ]) + "\n");
    for row in rows {
        let name = (row.scene.name().to_string(), IDLE_NAME);
        let figures = match row.cell {
            IdleCell::Counted { idle, all, frames } if frames > 0 && all > 0 => Some((
                count(idle as f64 / frames as f64),
                count(all as f64 / frames as f64),
                percent(100.0 * idle as f64 / all as f64),
            )),
            _ => None,
        };
        out += &match (&row.missing, figures) {
            (Some(why), _) => line(&[name, (format!("not run — {why}"), 0)]),
            (None, Some((idle, all, share))) => line(&[
                name,
                (format!("  {idle}"), IDLE_COUNT + 2),
                (all, IDLE_COUNT),
                (right(&share, 3), 0),
            ]),
            (None, None) => line(&[
                name,
                ("  not run".to_string(), IDLE_COUNT + 2),
                ("not run".to_string(), IDLE_COUNT),
                ("not run".to_string(), 0),
            ]),
        };
        out.push('\n');
    }
    out
}

/// The report: the scene table, *Where the browser's time goes* for the scenes that have it, the
/// `sections` asked for (each starting with its blank line), and then `notes`, the lines that say
/// why something was not run.
pub fn render_report(rows: &[Row], sections: &[String], notes: &[String]) -> String {
    let mut out = line(&[
        ("Scene".to_string(), NAME),
        ("native".to_string(), PLACE),
        ("browser (Chrome)".to_string(), 0),
    ]) + "\n";
    for row in rows {
        let name = (row.scene.name().to_string(), NAME);
        out += &match &row.missing {
            Some(why) => line(&[name, (format!("not run — {why}"), 0)]),
            None => line(&[name, (cell(row.native), PLACE), (cell(row.browser), 0)]),
        };
        out.push('\n');
    }
    let profiled: Vec<&Row> = rows.iter().filter(|r| r.shares.is_some()).collect();
    if !profiled.is_empty() {
        out += "\nWhere the browser's time goes\n";
        let mut header = vec![(String::new(), NAME)];
        header.extend(["CPU", "glue", "RSP", "RDP", "VI"].map(|b| (b.to_string(), SHARE)));
        out += &(line(&header) + "\n");
        for row in profiled {
            let mut parts = vec![(row.scene.name().to_string(), NAME)];
            parts.extend(row.shares.unwrap().map(|s| (percent(s), SHARE)));
            out += &(line(&parts) + "\n");
        }
    }
    for section in sections {
        out += section;
    }
    if !notes.is_empty() {
        out.push('\n');
        for note in notes {
            out += note;
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::idle::IdleRow;
    use super::*;
    use crate::n64::rsp::replay::VectorTime;

    fn measured(percent: f64, slowest: f64) -> Cell {
        Cell::Measured(Speed { percent, slowest })
    }

    fn row(scene: Scene, native: Cell, browser: Cell, shares: Option<[f64; 5]>) -> Row {
        Row {
            scene,
            native,
            browser,
            shares,
            missing: None,
        }
    }

    #[test]
    fn the_report_prints_the_agreed_table() {
        let rows = [
            row(
                Scene::Beats64,
                measured(74.0, 44.0),
                measured(51.0, 30.0),
                Some([55.0, 21.0, 9.0, 11.0, 4.0]),
            ),
            row(
                Scene::MarioCastleGrounds,
                measured(46.0, 37.0),
                measured(31.0, 22.0),
                Some([20.0, 14.0, 15.0, 20.0, 31.0]),
            ),
        ];
        assert_eq!(
            render_report(&rows, &[], &[]),
            "\
Scene                   native              browser (Chrome)
64Beats                 74%  slowest 44%    51%  slowest 30%
Mario, castle grounds   46%  slowest 37%    31%  slowest 22%

Where the browser's time goes
                        CPU   glue  RSP   RDP   VI
64Beats                 55%   21%   9%    11%   4%
Mario, castle grounds   20%   14%   15%   20%   31%
"
        );
    }

    #[test]
    fn without_mario_the_row_says_how_to_give_it() {
        let mut mario = Row::new(Scene::MarioCastleGrounds);
        mario.missing = Some(MARIO_NOT_GIVEN.to_string());
        let rows = [
            row(
                Scene::Beats64,
                measured(74.0, 44.0),
                measured(51.0, 30.0),
                Some([55.0, 21.0, 9.0, 11.0, 4.0]),
            ),
            mario,
        ];
        assert_eq!(
            render_report(&rows, &[], &[]),
            "\
Scene                   native              browser (Chrome)
64Beats                 74%  slowest 44%    51%  slowest 30%
Mario, castle grounds   not run — give its path with --mario <file>

Where the browser's time goes
                        CPU   glue  RSP   RDP   VI
64Beats                 55%   21%   9%    11%   4%
"
        );
    }

    #[test]
    fn without_chrome_the_browser_cells_say_not_run() {
        let rows = [
            row(Scene::Beats64, measured(74.0, 44.0), Cell::NotRun, None),
            row(
                Scene::MarioCastleGrounds,
                measured(46.0, 37.0),
                Cell::NotRun,
                None,
            ),
        ];
        let notes = NO_CHROME.map(String::from);
        assert_eq!(
            render_report(&rows, &[], &notes),
            "\
Scene                   native              browser (Chrome)
64Beats                 74%  slowest 44%    not run
Mario, castle grounds   46%  slowest 37%    not run

Chrome wasn't found, so nothing was measured in the browser.
Install Chrome, or point to it with --chrome <path>.
"
        );
    }

    #[test]
    fn running_lines_say_done_running_and_waiting() {
        let rows = [
            row(
                Scene::Beats64,
                Cell::Done,
                Cell::Running { second: 23, of: 80 },
                None,
            ),
            Row::new(Scene::MarioCastleGrounds),
        ];
        assert_eq!(
            render_progress(&rows, &[], &[]),
            "\
64Beats, native                 done
64Beats, browser                running — 23 s of 80 s console time
Mario, castle grounds, native   waiting
Mario, castle grounds, browser  waiting
"
        );
    }

    #[test]
    fn a_scene_that_is_not_run_has_no_running_lines() {
        let mut mario = Row::new(Scene::MarioCastleGrounds);
        mario.missing = Some(MARIO_NOT_GIVEN.to_string());
        let rows = [Row::new(Scene::Beats64), mario];
        assert_eq!(
            render_progress(&rows, &[], &[]),
            "64Beats, native                 waiting\n64Beats, browser                waiting\n"
        );
    }

    #[test]
    fn not_mario_is_refused_in_two_lines() {
        assert_eq!(
            not_mario("~/roms/mario-kart.z64"),
            [
                "~/roms/mario-kart.z64 isn't Super Mario 64 (USA), so its scene can't be played.",
                "Give the path to Super Mario 64 (USA) with --mario, or leave --mario out to measure 64Beats only.",
            ]
        );
    }

    #[test]
    fn percentages_are_whole_and_round_half_away_from_zero() {
        assert_eq!(percent(73.5), "74%");
        assert_eq!(percent(74.49), "74%");
        assert_eq!(percent(8.5), "9%");
    }

    fn vt(name: &'static str, count: u64, each_ns: f64) -> VectorTime {
        VectorTime {
            name,
            count,
            each: each_ns * 1e-9,
        }
    }

    /// 64Beats replayed in 182 ms natively and 301 ms in the browser; Mario in 640 and 1,090.
    fn rsp_rows(browser: bool) -> Vec<RspRow> {
        let scene = |scene, native: f64, in_browser: f64, vector: Vec<VectorTime>| RspRow {
            native: RspCell::Measured(native),
            browser: if browser {
                RspCell::Measured(in_browser)
            } else {
                RspCell::NotRun
            },
            browser_vector: if browser {
                vector
                    .iter()
                    .map(|t| VectorTime {
                        each: t.each * 1.7,
                        ..t.clone()
                    })
                    .collect()
            } else {
                Vec::new()
            },
            native_vector: vector,
            ..RspRow::new(scene)
        };
        vec![
            scene(
                Scene::Beats64,
                0.182,
                0.301,
                vec![vt("VMADN", 1_000_000, 38.0), vt("VADD", 500_000, 12.0)],
            ),
            scene(
                Scene::MarioCastleGrounds,
                0.640,
                1.090,
                vec![
                    vt("VMADN", 3_000_000, 38.0),
                    vt("VMUDH", 2_000_000, 29.0),
                    vt("VXOR", 1_000, 10.0),
                ],
            ),
        ]
    }

    #[test]
    fn the_rsp_section_prints_both_tables() {
        assert_eq!(
            render_rsp(&rsp_rows(true), false),
            "
RSP alone (replayed tasks)     native     browser (Chrome)
64Beats                          182 ms      301 ms
Mario, castle grounds            640 ms    1,090 ms

Slowest vector instructions    time each          share of the
                               native   browser   browser's RSP time
VMADN                           38 ns     65 ns   19%
VMUDH                           29 ns     49 ns    7%
and 2 more, each under 1% of the browser's RSP time
"
        );
    }

    #[test]
    fn a_time_wider_than_the_column_widens_it_and_the_rows_stay_aligned() {
        let mut rows = rsp_rows(true);
        rows[1].native = RspCell::Measured(13.384);
        rows[1].browser = RspCell::Measured(17.384);
        let text = render_rsp(&rows, false);
        let table: Vec<&str> = text.lines().skip(1).take(3).collect();
        assert_eq!(
            table,
            [
                "RSP alone (replayed tasks)     native     browser (Chrome)",
                "64Beats                           182 ms      301 ms",
                "Mario, castle grounds          13,384 ms   17,384 ms",
            ]
        );
    }

    #[test]
    fn without_mario_the_rsp_section_ranks_64beats_only() {
        let mut rows = rsp_rows(true);
        rows[1] = RspRow::new(Scene::MarioCastleGrounds);
        rows[1].missing = Some(MARIO_NOT_GIVEN.to_string());
        assert_eq!(
            render_rsp(&rows, false),
            "
RSP alone (replayed tasks)     native     browser (Chrome)
64Beats                          182 ms      301 ms
Mario, castle grounds          not run — give its path with --mario <file>

Slowest vector instructions    time each          share of the
64Beats only                   native   browser   browser's RSP time
VMADN                           38 ns     65 ns   21%
VADD                            12 ns     20 ns    3%
"
        );
    }

    #[test]
    fn without_chrome_the_rsp_section_ranks_by_the_native_time() {
        assert_eq!(
            render_rsp(&rsp_rows(false), false),
            "
RSP alone (replayed tasks)     native     browser (Chrome)
64Beats                          182 ms     not run
Mario, castle grounds            640 ms     not run

Slowest vector instructions    time each          share of the
                               native   browser   native RSP time
VMADN                           38 ns   not run   18%
VMUDH                           29 ns   not run    7%
and 2 more, each under 1% of the native RSP time
"
        );
    }

    #[test]
    fn a_replay_that_did_not_match_is_not_run_and_said_in_two_lines() {
        let mut rows = rsp_rows(true);
        rows[1].did_not_match(1203);
        assert_eq!(
            render_rsp(&rows, false),
            "
RSP alone (replayed tasks)     native     browser (Chrome)
64Beats                          182 ms      301 ms
Mario, castle grounds           not run     not run

Slowest vector instructions    time each          share of the
64Beats only                   native   browser   browser's RSP time
VMADN                           38 ns     65 ns   21%
VADD                            12 ns     20 ns    3%

Mario, castle grounds: task 1,204 didn't end as it did in the scene, so its RSP time isn't shown.
That is a fault in the RSP, not in your setup: report it. The scene tables above are not affected.
"
        );
    }

    #[test]
    fn on_a_terminal_the_scope_and_closing_lines_are_dim_and_the_fault_red() {
        let mut rows = rsp_rows(true);
        rows[0].did_not_match(0);
        let text = render_rsp(&rows, true);
        assert!(text.contains("\x1b[2mMario, castle grounds only\x1b[0m     native"));
        assert!(text.contains("\x1b[2mand 1 more, each under 1% of the browser's RSP time\x1b[0m"));
        assert!(text.contains("\x1b[31m64Beats: task 1 didn't end as it did in the scene"));
    }

    #[test]
    fn with_no_scene_replayed_there_is_no_instruction_table() {
        let mut rows = rsp_rows(true);
        rows[0].did_not_match(0);
        rows[1].did_not_match(0);
        assert!(!render_rsp(&rows, false).contains("Slowest vector instructions"));
    }

    #[test]
    fn the_rsp_running_lines_follow_the_scenes_and_count_tasks() {
        let rows = [
            row(Scene::Beats64, Cell::Done, Cell::Done, None),
            row(Scene::MarioCastleGrounds, Cell::Done, Cell::Done, None),
        ];
        let mut rsp = vec![
            RspRow::new(Scene::Beats64),
            RspRow::new(Scene::MarioCastleGrounds),
        ];
        rsp[0].native = RspCell::Measured(0.182);
        rsp[0].browser = RspCell::Running { task: 210, of: 640 };
        assert_eq!(
            render_progress(&rows, &rsp, &[]),
            "\
64Beats, native                           done
64Beats, browser                          done
Mario, castle grounds, native             done
Mario, castle grounds, browser            done
RSP alone, 64Beats, native                done
RSP alone, 64Beats, browser               running — task 210 of 640
RSP alone, Mario, castle grounds, native  waiting
RSP alone, Mario, castle grounds, browser waiting
"
        );
    }

    fn counted(idle: f64, all: f64) -> IdleCell {
        // Over a scene of 4,800 frames, per-frame figures in millions.
        IdleCell::Counted {
            idle: (idle * 1e6 * 4800.0) as u64,
            all: (all * 1e6 * 4800.0) as u64,
            frames: 4800,
        }
    }

    fn idle_rows(beats: IdleCell, mario: IdleCell) -> Vec<IdleRow> {
        vec![
            IdleRow {
                cell: beats,
                ..IdleRow::new(Scene::Beats64)
            },
            IdleRow {
                cell: mario,
                ..IdleRow::new(Scene::MarioCastleGrounds)
            },
        ]
    }

    #[test]
    fn the_idle_section_prints_the_agreed_table() {
        let rows = idle_rows(counted(1.1, 9.3), counted(3.5, 9.2));
        assert_eq!(
            render_idle(&rows),
            "
Waiting in idle loops       per frame, on average
                            in idle loops   all instructions   share
64Beats                       1.1 M            9.3 M            12%
Mario, castle grounds         3.5 M            9.2 M            38%
"
        );
    }

    #[test]
    fn without_mario_the_idle_row_says_how_to_give_it() {
        let mut rows = idle_rows(counted(1.1, 9.3), IdleCell::Waiting);
        rows[1].missing = Some(MARIO_NOT_GIVEN.to_string());
        assert_eq!(
            render_idle(&rows),
            "
Waiting in idle loops       per frame, on average
                            in idle loops   all instructions   share
64Beats                       1.1 M            9.3 M            12%
Mario, castle grounds       not run — give its path with --mario <file>
"
        );
    }

    #[test]
    fn a_scene_with_no_idle_loop_shows_zero() {
        let rows = idle_rows(counted(0.0, 9.3), counted(3.5, 9.2));
        assert_eq!(
            render_idle(&rows),
            "
Waiting in idle loops       per frame, on average
                            in idle loops   all instructions   share
64Beats                       0                9.3 M             0%
Mario, castle grounds         3.5 M            9.2 M            38%
"
        );
    }

    #[test]
    fn a_scene_that_could_not_be_counted_says_not_run() {
        let rows = idle_rows(IdleCell::NotRun, counted(3.5, 9.2));
        let text = render_idle(&rows);
        assert!(text.contains(
            "\n64Beats                       not run          not run          not run\n"
        ));
    }

    #[test]
    fn counts_are_millions_with_one_decimal_and_zero_is_plain() {
        assert_eq!(count(0.0), "0");
        assert_eq!(count(1_149_999.0), "1.1 M");
        assert_eq!(count(9_250_000.0), "9.3 M");
        assert_eq!(count(12_345_678.0), "12.3 M");
        assert_eq!(count(30_000.0), "0.0 M");
    }

    #[test]
    fn the_idle_running_lines_follow_the_rsp_lines() {
        let rows = [
            row(Scene::Beats64, Cell::Done, Cell::Done, None),
            row(Scene::MarioCastleGrounds, Cell::Done, Cell::Done, None),
        ];
        let mut rsp = vec![
            RspRow::new(Scene::Beats64),
            RspRow::new(Scene::MarioCastleGrounds),
        ];
        rsp[0].native = RspCell::Measured(0.1);
        let idle = idle_rows(IdleCell::Running { second: 23, of: 80 }, IdleCell::Waiting);
        let text = render_progress(&rows, &rsp, &idle);
        let tail: Vec<&str> = text.lines().skip(4).collect();
        assert_eq!(
            tail,
            [
                "RSP alone, 64Beats, native                   done",
                "RSP alone, 64Beats, browser                  waiting",
                "RSP alone, Mario, castle grounds, native     waiting",
                "RSP alone, Mario, castle grounds, browser    waiting",
                "Waiting in idle loops, 64Beats               running — 23 s of 80 s console time",
                "Waiting in idle loops, Mario, castle grounds waiting",
            ]
        );
        let done = idle_rows(counted(1.0, 2.0), IdleCell::NotRun);
        let text = render_progress(&rows, &[], &done);
        assert!(text.ends_with(
            "Waiting in idle loops, 64Beats               done\nWaiting in idle loops, Mario, castle grounds not run\n"
        ));
    }

    #[test]
    fn times_are_whole_with_thousands_separated() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_090), "1,090");
        assert_eq!(thousands(12_345_678), "12,345,678");
        assert_eq!(millis(1.0895), "1,090 ms");
        assert_eq!(nanos(37.5e-9), "38 ns");
    }
}
