//! The figures of *RSP alone (replayed tasks)* (nr-99pa.3): each scene's RSP tasks replayed with
//! the RSP alone ([`crate::n64::rsp::replay`]) in both places, and the vector instructions ranked
//! by their share of the RSP's time, both scenes together. [`super::report`] prints them.

use super::Scene;
use crate::n64::rsp::replay::VectorTime;

/// Where a scene's replay in one place stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RspCell {
    Waiting,
    Running {
        task: usize,
        of: usize,
    },
    Done,
    /// Host seconds to replay all the scene's tasks.
    Measured(f64),
    NotRun,
}

/// A scene's row of the RSP table.
#[derive(Debug, Clone, PartialEq)]
pub struct RspRow {
    pub scene: Scene,
    pub native: RspCell,
    pub browser: RspCell,
    /// Each place's vector instructions, once its replay is measured.
    pub native_vector: Vec<VectorTime>,
    pub browser_vector: Vec<VectorTime>,
    /// Why the scene is not run at all (as in its scene row); it then has no running lines.
    pub missing: Option<String>,
    /// The index of the first replayed task that did not end as it did in the scene.
    pub mismatch: Option<usize>,
}

impl RspRow {
    pub fn new(scene: Scene) -> RspRow {
        RspRow {
            scene,
            native: RspCell::Waiting,
            browser: RspCell::Waiting,
            native_vector: Vec::new(),
            browser_vector: Vec::new(),
            missing: None,
            mismatch: None,
        }
    }

    /// The task that did not match: both places say `not run`.
    pub fn did_not_match(&mut self, task: usize) {
        self.mismatch = Some(task);
        self.native = RspCell::NotRun;
        self.browser = RspCell::NotRun;
        self.native_vector.clear();
        self.browser_vector.clear();
    }
}

/// A vector instruction's row of *Slowest vector instructions*.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub name: &'static str,
    /// Host seconds one run takes, natively and in the browser (`None`: not run).
    pub native_each: f64,
    pub browser_each: Option<f64>,
    /// Percent of the RSP time it is ranked by.
    pub share: f64,
}

/// *Slowest vector instructions*.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranking {
    /// Every instruction with a share of 1% or more, largest first.
    pub rows: Vec<Ranked>,
    /// How many more instructions ran, each under 1%.
    pub under: usize,
    /// Ranked by the browser's RSP time, or (without browser figures) by the native one.
    pub by_browser: bool,
    /// The one scene ranked, when the other's tasks were not replayed.
    pub only: Option<Scene>,
}

/// The time an instruction took over the given scenes in one place: the summed count × time
/// each, and the count-weighted time each.
fn summed(scenes: &[&Vec<VectorTime>], name: &str) -> (f64, f64) {
    let (mut time, mut count) = (0.0, 0u64);
    for times in scenes {
        if let Some(t) = times.iter().find(|t| t.name == name) {
            time += t.count as f64 * t.each;
            count += t.count;
        }
    }
    (time, if count == 0 { 0.0 } else { time / count as f64 })
}

/// Ranks the vector instructions of the scenes whose replay was measured natively, both scenes
/// together; `None` when none was.
pub fn ranking(rows: &[RspRow]) -> Option<Ranking> {
    let measured = |cell: RspCell| match cell {
        RspCell::Measured(seconds) => Some(seconds),
        _ => None,
    };
    let ranked: Vec<&RspRow> = rows
        .iter()
        .filter(|r| measured(r.native).is_some())
        .collect();
    if ranked.is_empty() {
        return None;
    }
    let by_browser = ranked.iter().all(|r| measured(r.browser).is_some());
    let total = |place: fn(&RspRow) -> RspCell| -> f64 {
        ranked.iter().filter_map(|r| measured(place(r))).sum()
    };
    let native_total = total(|r| r.native);
    let browser_total = total(|r| r.browser);
    let native: Vec<&Vec<VectorTime>> = ranked.iter().map(|r| &r.native_vector).collect();
    let browser: Vec<&Vec<VectorTime>> = ranked.iter().map(|r| &r.browser_vector).collect();

    let mut names: Vec<&'static str> = native
        .iter()
        .flat_map(|v| v.iter().map(|t| t.name))
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut all: Vec<Ranked> = names
        .into_iter()
        .map(|name| {
            let (native_time, native_each) = summed(&native, name);
            let (browser_time, browser_each) = summed(&browser, name);
            let share = if by_browser {
                100.0 * browser_time / browser_total
            } else {
                100.0 * native_time / native_total
            };
            Ranked {
                name,
                native_each,
                browser_each: by_browser.then_some(browser_each),
                share,
            }
        })
        .collect();
    all.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.name.cmp(b.name)));
    let shown = all.iter().take_while(|r| r.share >= 1.0).count();
    let under = all.len() - shown;
    all.truncate(shown);
    let only = (ranked.len() == 1 && rows.len() > 1).then(|| ranked[0].scene);
    Some(Ranking {
        rows: all,
        under,
        by_browser,
        only,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(name: &'static str, count: u64, each: f64) -> VectorTime {
        VectorTime { name, count, each }
    }

    fn row(scene: Scene, native: f64, browser: Option<f64>, vector: &[VectorTime]) -> RspRow {
        RspRow {
            native: RspCell::Measured(native),
            browser: browser.map_or(RspCell::NotRun, RspCell::Measured),
            native_vector: vector.to_vec(),
            // The browser is twice as slow at everything here.
            browser_vector: if browser.is_some() {
                vector
                    .iter()
                    .map(|t| time(t.name, t.count, t.each * 2.0))
                    .collect()
            } else {
                Vec::new()
            },
            ..RspRow::new(scene)
        }
    }

    #[test]
    fn both_scenes_are_ranked_together_by_the_browsers_share() {
        // 64Beats: 1 s natively, 2 s in the browser; Mario: 3 s and 6 s.
        let beats = row(
            Scene::Beats64,
            1.0,
            Some(2.0),
            &[time("VADD", 100, 0.001), time("VMADN", 100, 0.002)],
        );
        let mario = row(
            Scene::MarioCastleGrounds,
            3.0,
            Some(6.0),
            &[time("VMADN", 300, 0.004), time("VXOR", 1, 0.001)],
        );
        let ranking = ranking(&[beats, mario]).unwrap();
        assert!(ranking.by_browser);
        assert_eq!(ranking.only, None);
        // VMADN: browser 100 × 4 ms + 300 × 8 ms = 2.8 s of 8 s: 35%; its time each is the
        // count-weighted mean, (100 × 2 + 300 × 4) / 400 = 3.5 ms natively.
        // VADD: 100 × 2 ms = 0.2 s of 8 s: 2.5%. VXOR: 2 ms of 8 s: 0.025%.
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let names: Vec<&str> = ranking.rows.iter().map(|r| r.name).collect();
        assert_eq!(names, ["VMADN", "VADD"]);
        let (vmadn, vadd) = (&ranking.rows[0], &ranking.rows[1]);
        assert!(close(vmadn.share, 35.0) && close(vadd.share, 2.5));
        assert!(close(vmadn.native_each, 0.0035) && close(vmadn.browser_each.unwrap(), 0.007));
        assert!(close(vadd.native_each, 0.001) && close(vadd.browser_each.unwrap(), 0.002));
        assert_eq!(ranking.under, 1);
    }

    #[test]
    fn without_browser_figures_the_native_share_ranks() {
        let beats = row(Scene::Beats64, 1.0, None, &[time("VADD", 100, 0.001)]);
        let ranking = ranking(&[beats]).unwrap();
        assert!(!ranking.by_browser);
        assert_eq!(ranking.rows[0].browser_each, None);
        assert!((ranking.rows[0].share - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_share_just_under_one_percent_is_counted_not_named() {
        let beats = row(
            Scene::Beats64,
            1.0,
            None,
            &[time("VADD", 99, 0.0001), time("VSUB", 100, 0.0001)],
        );
        let ranking = ranking(&[beats]).unwrap();
        assert_eq!(ranking.rows.len(), 1);
        assert_eq!(ranking.rows[0].name, "VSUB");
        assert_eq!(ranking.under, 1);
    }

    #[test]
    fn one_scene_replayed_is_named_and_none_replayed_ranks_nothing() {
        let beats = row(Scene::Beats64, 1.0, Some(2.0), &[time("VADD", 1, 0.1)]);
        let mut mario = RspRow::new(Scene::MarioCastleGrounds);
        mario.did_not_match(1203);
        assert_eq!(
            ranking(&[beats, mario.clone()]).unwrap().only,
            Some(Scene::Beats64)
        );
        assert_eq!(ranking(&[mario]), None);
    }

    #[test]
    fn a_scene_without_browser_figures_ranks_both_by_the_native_time() {
        let beats = row(Scene::Beats64, 1.0, Some(2.0), &[time("VADD", 100, 0.001)]);
        let mario = row(
            Scene::MarioCastleGrounds,
            1.0,
            None,
            &[time("VADD", 100, 0.001)],
        );
        let ranking = ranking(&[beats, mario]).unwrap();
        assert!(!ranking.by_browser);
        assert!((ranking.rows[0].share - 10.0).abs() < 1e-9);
    }
}
