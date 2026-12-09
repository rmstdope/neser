//! The Nintendo 64 in the browser (nr-yjxh.1): a game loads and shows its picture, at whatever
//! speed it runs. Its sound is nr-yjxh.2; controls and saves are later parts of the same family (nr-yjxh.3, .4).

use crate::n64::console::{N64Console, SCREEN_HEIGHT, SCREEN_WIDTH};
use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::platform::emulator::Emulator;
use crate::web_console::{WebConsole, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Provides a minimal WASM bridge for running the Nintendo 64 emulator in the browser.
#[wasm_bindgen]
pub struct WasmN64 {
    web: WebConsole<N64Console>,
    /// The one RGBA frame buffer `render_frame_rgba` writes into and returns a view of.
    frame_rgba_buffer: Vec<u8>,
}

web_console_bindings!(WasmN64);

impl Default for WasmN64 {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmN64 {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmN64 {
        console_error_panic_hook::set_once();
        let app_context: SharedAppContext = Rc::new(RefCell::new(AppContext::new_with_config(
            Default::default(),
        )));
        WasmN64 {
            web: WebConsole::new(N64Console::new(app_context)),
            frame_rgba_buffer: Vec::new(),
        }
    }

    /// Loads a cartridge image (.z64, .v64 or .n64); the error is the reason the file cannot start.
    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        self.web
            .load_rom(rom, rom_name)
            .map_err(|err| JsValue::from_str(&err))
    }

    fn fill_black(&mut self) {
        self.frame_rgba_buffer.clear();
        self.frame_rgba_buffer
            .resize((SCREEN_WIDTH * SCREEN_HEIGHT * 4) as usize, 0);
        for pixel in self.frame_rgba_buffer.as_chunks_mut::<4>().0 {
            pixel[3] = 0xFF;
        }
    }

    /// Runs the game until it has a picture and returns it, RGBA (`320 × 240 × 4`); opaque black
    /// when no game is loaded.
    ///
    /// # Safety
    ///
    /// The returned `Uint8Array` is a zero-copy view into WASM linear memory; the caller must
    /// consume it before invoking another WASM function that could grow linear memory.
    #[wasm_bindgen]
    pub fn render_frame_rgba(&mut self) -> js_sys::Uint8Array {
        if !self.web.rom_loaded() {
            self.fill_black();
            return unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) };
        }
        self.web.run_until_frame_ready();
        let picture = self.web.core().screen_snapshot();
        self.frame_rgba_buffer.clear();
        self.frame_rgba_buffer.reserve(picture.len() / 3 * 4);
        for rgb in picture.as_chunks::<3>().0 {
            self.frame_rgba_buffer.extend_from_slice(rgb);
            self.frame_rgba_buffer.push(0xFF);
        }
        unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) }
    }

    #[wasm_bindgen]
    pub fn screen_width(&self) -> u32 {
        SCREEN_WIDTH
    }

    #[wasm_bindgen]
    pub fn screen_height(&self) -> u32 {
        SCREEN_HEIGHT
    }

    /// The game's own frames a second (the region's field rate).
    #[wasm_bindgen]
    pub fn frame_rate_hz(&self) -> f64 {
        1.0 / self.web.core().target_frame_duration().as_secs_f64()
    }

    /// Collect all pending stereo audio samples, interleaved left/right, at the page's rate;
    /// empty while muted.
    #[wasm_bindgen]
    pub fn get_audio_samples_stereo(&mut self) -> Vec<f32> {
        self.web.audio_samples_stereo()
    }

    #[cfg(test)]
    #[wasm_bindgen]
    pub fn push_audio_frames_for_test(&mut self, left: i16, right: i16, count: u32) {
        let frames = vec![(left, right); count as usize];
        self.web
            .core_mut()
            .queue_frames_for_test(&frames, crate::web_console::WEB_AUDIO_SAMPLE_RATE);
    }

    /// Controls are a later part (nr-yjxh.3): a key does nothing yet.
    #[wasm_bindgen]
    pub fn set_button(&mut self, _controller: u8, _button: u8, _pressed: bool) {}

    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
    }
}
