//! The N64 speed benchmark's scenes in the browser (nr-99pa.1): `n64_bench` plays a scene here a
//! console second at a time and the page times each second with `performance.now()`, so the
//! browser and the desktop step the same Rust ([`crate::n64::bench::SceneRun`]). Players never
//! see it; only `scripts/n64_bench_browser.mjs` loads it.

use crate::n64::bench::{Scene, SceneRun};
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
