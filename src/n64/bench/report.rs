//! The words `n64_bench` prints, as agreed in docs/ui/nr-99pa-journey.html and
//! docs/ui/nr-99pa-journey-states.html. Every string a developer reads is made here.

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

/// The running lines: one per scene and place, in the order they run.
pub fn render_progress(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows.iter().filter(|r| r.missing.is_none()) {
        for (place, state) in [("native", row.native), ("browser", row.browser)] {
            let label = format!("{}, {place}", row.scene.name());
            out += &line(&[(label, LABEL), (cell(state), 0)]);
            out.push('\n');
        }
    }
    out
}

/// The report: the scene table, *Where the browser's time goes* for the scenes that have it, and
/// then `notes`, the lines that say why something was not run.
pub fn render_report(rows: &[Row], notes: &[String]) -> String {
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
    use super::*;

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
            render_report(&rows, &[]),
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
            render_report(&rows, &[]),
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
            render_report(&rows, &notes),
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
            render_progress(&rows),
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
            render_progress(&rows),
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
}
