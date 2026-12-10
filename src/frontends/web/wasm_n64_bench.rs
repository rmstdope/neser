//! The N64 speed benchmark's scenes in the browser (nr-99pa.1): `n64_bench` plays a scene here a
//! console second at a time and the page times each second with `performance.now()`, so the
//! browser and the desktop step the same Rust ([`crate::n64::bench::SceneRun`]). Players never
//! see it; only `scripts/n64_bench_browser.mjs` loads it.

use crate::n64::bench::{Scene, SceneRun};
use crate::n64::rsp::replay::Replay;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WasmN64Scene {
    run: SceneRun,
    seconds: u64,
}

#[wasm_bindgen]
impl WasmN64Scene {
    /// Boots `rom`, ready to play the scene named `scene` (`64Beats` or `Mario, castle grounds`).
    #[wasm_bindgen(constructor)]
    pub fn new(rom: &[u8], scene: &str) -> Result<WasmN64Scene, JsValue> {
        console_error_panic_hook::set_once();
        let scene = Scene::from_name(scene)
            .ok_or_else(|| JsValue::from_str(&format!("{scene} is not a scene")))?;
        let run = SceneRun::new(rom, scene.presses()).map_err(|e| JsValue::from_str(&e))?;
        Ok(WasmN64Scene {
            run,
            seconds: scene.console_seconds(),
        })
    }

    /// How many seconds of console time the scene plays.
    pub fn console_seconds(&self) -> u32 {
        self.seconds as u32
    }

    /// Plays the next second of console time.
    pub fn run_second(&mut self) {
        self.run.run_second();
    }
}

/// A scene's recorded RSP tasks replayed with the RSP alone (nr-99pa.3): `n64_bench --rsp`
/// records them natively and the page replays them here, timed with `performance.now()`, through
/// the same Rust as natively ([`crate::n64::rsp::replay::Replay`]).
#[wasm_bindgen]
pub struct WasmN64RspReplay {
    replay: Replay,
    mismatch: Option<u32>,
}

fn performance_now() -> impl FnMut() -> f64 {
    let performance = web_sys::window()
        .and_then(|w| w.performance())
        .expect("the page has performance.now()");
    move || performance.now() / 1000.0
}

#[wasm_bindgen]
impl WasmN64RspReplay {
    /// Reads a recording as `n64_bench` wrote it.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<WasmN64RspReplay, JsValue> {
        console_error_panic_hook::set_once();
        let replay = Replay::from_bytes(bytes).map_err(|e| JsValue::from_str(&e))?;
        Ok(WasmN64RspReplay {
            replay,
            mismatch: None,
        })
    }

    pub fn tasks(&self) -> u32 {
        self.replay.tasks() as u32
    }

    /// Checks, counts and times tasks `from..to`: host seconds, or NaN when one did not end as it
    /// did in the scene ([`Self::mismatch`] says which).
    pub fn time_tasks(&mut self, from: u32, to: u32) -> f64 {
        match self
            .replay
            .time_tasks(from as usize, to as usize, &mut performance_now())
        {
            Ok(seconds) => seconds,
            Err(task) => {
                self.mismatch = Some(task as u32);
                f64::NAN
            }
        }
    }

    /// The index of the task that did not match.
    pub fn mismatch(&self) -> Option<u32> {
        self.mismatch
    }

    /// The vector instructions of the tasks checked so far, as JSON:
    /// `[[name, count, host seconds each], ...]`.
    pub fn time_vector_instructions(&mut self) -> String {
        let times = self.replay.time_vector_instructions(&mut performance_now());
        let rows: Vec<serde_json::Value> = times
            .iter()
            .map(|t| serde_json::json!([t.name, t.count, t.each]))
            .collect();
        serde_json::Value::Array(rows).to_string()
    }
}
