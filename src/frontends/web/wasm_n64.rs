//! The Nintendo 64 in the browser (nr-yjxh.1): a game loads and shows its picture, at whatever
//! speed it runs. Its sound is nr-yjxh.2, controls nr-yjxh.3, and its saves and save states nr-yjxh.4.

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
    /// The cartridge save as last handed to the page or restored from it, so only a change the
    /// game made is handed out (and a blank EEPROM, SRAM or Flash never overwrites a kept save).
    cartridge_save_seen: Option<Vec<u8>>,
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
            cartridge_save_seen: None,
        }
    }

    /// Loads a cartridge image (.z64, .v64 or .n64); the error is the reason the file cannot start.
    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        self.web
            .load_rom(rom, rom_name)
            .map_err(|err| JsValue::from_str(&err))?;
        self.cartridge_save_seen = self.web.core().cartridge_save().map(<[u8]>::to_vec);
        Ok(())
    }

    /// Serialize the current emulator state to bytes.
    #[wasm_bindgen]
    pub fn save_state_bytes(&self) -> Vec<u8> {
        self.web.core().save_state_bytes().unwrap_or_default()
    }

    /// Restore emulator state from previously serialized bytes.
    #[wasm_bindgen]
    pub fn load_state_bytes(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.web
            .core_mut()
            .load_state_bytes(bytes)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Puts the game's kept cartridge save back; the error says why it does not fit.
    #[wasm_bindgen]
    pub fn restore_cartridge_save(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.web
            .core_mut()
            .restore_cartridge_save(bytes)
            .map_err(|e| JsValue::from_str(&e))?;
        self.cartridge_save_seen = Some(bytes.to_vec());
        Ok(())
    }

    /// The cartridge save's bytes when the game changed them since they were last handed out or
    /// restored, for the page to keep; nothing otherwise.
    #[wasm_bindgen]
    pub fn take_changed_cartridge_save(&mut self) -> Option<Vec<u8>> {
        let now = self.web.core().cartridge_save()?;
        if self.cartridge_save_seen.as_deref() == Some(now) {
            return None;
        }
        let changed = now.to_vec();
        self.cartridge_save_seen = Some(changed.clone());
        Some(changed)
    }

    /// Writes the cartridge save as the game would, past the change tracking.
    #[cfg(test)]
    pub fn write_cartridge_save_for_test(&mut self, bytes: &[u8]) {
        self.web
            .core_mut()
            .restore_cartridge_save(bytes)
            .expect("the test's save fits");
    }

    fn fill_black(&mut self) {
        self.frame_rgba_buffer.clear();
        self.frame_rgba_buffer
            .resize((SCREEN_WIDTH * SCREEN_HEIGHT * 4) as usize, 0);
        for pixel in self.frame_rgba_buffer.as_chunks_mut::<4>().0 {
            pixel[3] = 0xFF;
        }
    }

    /// Runs the game until it has a picture and returns it, RGBA at `frame_width` × `frame_height`
    /// (320 × 240, or 640 × 480 while the game draws at high resolution); opaque black when no game
    /// is loaded.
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
        // A batch per call, not an instruction (nr-99pa.6, nr-99pa.7).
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

    /// Width in pixels of the current picture, the frame `render_frame_rgba` returns: 320, or 640
    /// at high resolution (nr-w1pc). The screen the page lays out stays `screen_width`.
    #[wasm_bindgen]
    pub fn frame_width(&self) -> u32 {
        if self.web.rom_loaded() {
            self.web.core().screen_width()
        } else {
            SCREEN_WIDTH
        }
    }

    /// Height in pixels of the current picture: 240, or 480 at high resolution.
    #[wasm_bindgen]
    pub fn frame_height(&self) -> u32 {
        if self.web.rom_loaded() {
            self.web.core().screen_height()
        } else {
            SCREEN_HEIGHT
        }
    }

    /// The screen the page lays out: always 320 × 240, whatever size the frame has.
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
    pub fn show_picture_for_test(&mut self, rgb: Vec<u8>) {
        self.web.core_mut().show_picture_for_test(rgb);
    }

    #[cfg(test)]
    #[wasm_bindgen]
    pub fn push_audio_frames_for_test(&mut self, left: i16, right: i16, count: u32) {
        let frames = vec![(left, right); count as usize];
        self.web
            .core_mut()
            .queue_frames_for_test(&frames, crate::web_console::WEB_AUDIO_SAMPLE_RATE);
    }

    /// Presses or releases a controller button, or a key's push of the analog stick all the
    /// way (`platform::key_bindings::N64Button::id`). There is one controller: the first.
    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        self.web.core_mut().set_button(controller, button, pressed);
    }

    /// Where a gamepad's stick is, each axis from -1 to 1 (up and right positive): the stick
    /// follows it by any amount. A stick key held overrides its axis.
    #[wasm_bindgen]
    pub fn set_stick(&mut self, x: f32, y: f32) {
        self.web.core_mut().set_stick(x, y);
    }

    /// Whether the two halves of a picture a game draws in two fields are joined into one
    /// steady picture (the default), or each is shown alone as it comes (nr-w1pc). The page
    /// applies its "Join picture halves" switch here; it holds from the next field.
    #[wasm_bindgen]
    pub fn set_join_halves(&mut self, on: bool) {
        self.web.core_mut().set_join_halves(on);
    }

    #[cfg(test)]
    #[wasm_bindgen]
    pub fn join_halves_for_test(&self) -> bool {
        self.web.core().join_halves()
    }

    /// The controller the game reads: its button bits and the stick's x and y.
    #[cfg(test)]
    #[wasm_bindgen]
    pub fn controller_for_test(&self) -> Vec<i32> {
        let controller = self.web.core().controller();
        vec![
            i32::from(controller.buttons),
            i32::from(controller.x),
            i32::from(controller.y),
        ]
    }

    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
    }
}
