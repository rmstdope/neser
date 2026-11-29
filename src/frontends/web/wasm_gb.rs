use crate::gb::console::gameboy::GameBoy;
use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::wasm_autorun::WebAutorun;
use crate::web_console::{WebConsole, opaque_black_rgba, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Provides a minimal WASM bridge for running the Game Boy emulator in the browser.
#[wasm_bindgen]
pub struct WasmGb {
    web: WebConsole<GameBoy>,
    /// The run being recorded or replayed, if any (nr-516e.2).
    autorun: WebAutorun,
    /// The player's pressed buttons as a bitmask (NES-convention IDs), which a recording records.
    buttons: u8,
}

web_console_bindings!(WasmGb);

impl Default for WasmGb {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmGb {
    fn rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
        rgb.as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 0xFF])
            .collect()
    }

    fn gb(&self) -> &GameBoy {
        self.web.core()
    }

    fn gb_mut(&mut self) -> &mut GameBoy {
        self.web.core_mut()
    }

    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmGb {
        console_error_panic_hook::set_once();
        let app_context: SharedAppContext = Rc::new(RefCell::new(AppContext::new_with_config(
            Default::default(),
        )));
        WasmGb {
            web: WebConsole::new(GameBoy::new(app_context)),
            autorun: WebAutorun::default(),
            buttons: 0,
        }
    }

    /// Load a `.gb` ROM from raw bytes.
    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        self.web
            .load_rom(rom, rom_name)
            .map_err(|err| JsValue::from_str(&err))?;
        web_sys::console::log_1(&JsValue::from_str("GB ROM loaded successfully"));
        Ok(())
    }

    /// The Colors button's label: the colour correction's state in the words
    /// of its corner message.
    #[wasm_bindgen]
    pub fn color_label(&self) -> String {
        self.gb().color_correction_label()
    }

    /// The palette in use, as the Palette button names it ("Palette: <name>",
    /// the toast's words), or `""` where F8 cycles no palette.
    #[wasm_bindgen]
    pub fn palette_label(&self) -> String {
        self.gb().palette_label().unwrap_or_default()
    }

    /// Test access to the console, e.g. to choose the hardware.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn game_boy_mut(&mut self) -> &mut GameBoy {
        self.gb_mut()
    }

    /// Test access to the run's checkpoints that did not match the recording.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn autorun_crc_mismatches(&self) -> usize {
        self.autorun.crc_mismatches()
    }

    /// Called when a game starts, with whether the Game Boy LCD filter is on.
    #[wasm_bindgen]
    pub fn start_lcd_filter(&mut self, active: bool) {
        self.gb_mut().start_lcd_filter(active);
    }

    /// Called when the Game Boy LCD filter is switched on or off.
    #[wasm_bindgen]
    pub fn set_lcd_filter_active(&mut self, active: bool) {
        self.gb_mut().set_lcd_filter_active(active);
    }

    /// The LCD filter's palette texture as 2x1 RGBA: background, foreground.
    #[wasm_bindgen]
    pub fn lcd_filter_palette_rgba(&self) -> Vec<u8> {
        let [(br, bg, bb), (fr, fg, fb)] = self.gb().lcd_filter_colors();
        vec![br, bg, bb, 0xFF, fr, fg, fb, 0xFF]
    }

    /// Step the emulator until a full frame is ready and return the pixel buffer (RGBA8888).
    ///
    /// Returns a `Uint8Array` of `160 × 144 × 4` bytes.
    /// When no ROM is loaded, returns an opaque black frame.
    #[wasm_bindgen]
    pub fn render_frame_rgba(&mut self) -> Vec<u8> {
        if !self.web.rom_loaded() {
            return opaque_black_rgba(GameBoy::SCREEN_WIDTH, GameBoy::SCREEN_HEIGHT);
        }
        // While a run replays its input drives the game; otherwise the player's does, which also
        // hands the joypad back to the player the frame after a Keep-recording run's replay ends.
        match self.autorun.begin_frame() {
            Some(frame) => self.gb_mut().set_joypad_button_states(frame.player1),
            None if self.autorun.is_active() => {
                let buttons = self.buttons;
                self.gb_mut().set_joypad_button_states(buttons);
            }
            None => {}
        }
        self.web.run_until_frame_ready();
        if self.autorun.is_active() {
            let gb = self.web.core();
            self.autorun
                .end_frame(gb.screen_crc32(), self.buttons, 0, || {
                    gb.save_state_bytes().unwrap_or_default()
                });
        }
        let rgb = self.gb().screen_snapshot();
        Self::rgb_to_rgba(&rgb)
    }

    /// Returns `true` when a game is loaded and shown in colour (a Game Boy
    /// Color game, or a black-and-white game the Game Boy Color colourises).
    #[wasm_bindgen]
    pub fn is_color(&self) -> bool {
        self.web.rom_loaded() && self.gb().is_cgb_mode()
    }

    /// "Game Boy games run on": whether original Game Boy games run on the
    /// Game Boy Color (`true`) or the Game Boy (`false`, auto-detect, so a
    /// Game Boy Color game still runs on the Game Boy Color). Applies from
    /// the next load or reset; the running game carries on unchanged.
    #[wasm_bindgen]
    pub fn set_original_games_on_color(&mut self, on: bool) {
        self.gb()
            .app_context()
            .borrow_mut()
            .config_mut()
            .gb
            .hardware = on.then_some(crate::gb::model::GbHardware::Cgb);
    }

    /// `true` when an original Game Boy game is loaded, on either console.
    #[wasm_bindgen]
    pub fn is_original_game(&self) -> bool {
        self.web.rom_loaded() && self.gb().is_original_game()
    }

    /// Turn the Game Boy Color LCD colour correction on or off.
    ///
    /// Takes effect from the next rendered frame, and stays set for any game
    /// later loaded into this instance.
    #[wasm_bindgen]
    pub fn set_cgb_color_correction(&mut self, enabled: bool) {
        self.gb_mut()
            .app_context()
            .borrow_mut()
            .config_mut()
            .gb
            .cgb_color_correction = enabled;
    }

    /// Whether the Game Boy Color LCD colour correction is on (set by the
    /// Colors button or switched with F8).
    #[wasm_bindgen]
    pub fn cgb_color_correction(&self) -> bool {
        self.gb().cgb_color_correction()
    }

    /// Returns the display width in pixels (always 160 for Game Boy).
    #[wasm_bindgen]
    pub fn screen_width(&self) -> u32 {
        GameBoy::SCREEN_WIDTH
    }

    /// Returns the display height in pixels (always 144 for Game Boy).
    #[wasm_bindgen]
    pub fn screen_height(&self) -> u32 {
        GameBoy::SCREEN_HEIGHT
    }

    /// Returns the nominal Game Boy refresh rate in Hz.
    ///
    /// DMG: 4,194,304 Hz / 70,224 cycles per frame ≈ 59.7275 Hz.
    #[wasm_bindgen]
    pub fn frame_rate_hz(&self) -> f64 {
        4_194_304.0 / 70_224.0
    }

    /// Set button state for the Game Boy joypad.
    ///
    /// Uses NES-convention IDs: A=0, B=1, Select=2, Start=3, Up=4, Down=5, Left=6, Right=7.
    /// Only controller port 1 is used (Game Boy has a single joypad).
    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        if controller == 1 && button < 8 {
            // While a run records or replays, the game takes the buttons once a frame (in
            // `render_frame_rgba`), from exactly what is recorded; a replay ignores them. A press
            // passed straight on would raise the joypad interrupt between frames, which the run
            // could neither record nor replay.
            if !self.autorun.is_active() {
                self.gb_mut().set_button(button, pressed);
            }
            if pressed {
                self.buttons |= 1 << button;
            } else {
                self.buttons &= !(1 << button);
            }
        }
    }

    /// Arm a recording; call before `load_rom` so it starts at power-on. Every frame rendered
    /// after it is recorded until `stop_autorun`.
    #[wasm_bindgen]
    pub fn start_autorun_recording(&mut self) {
        self.autorun.start_recording();
    }

    /// Arm a replay of a saved run from checkpoint `checkpoint_idx` (-1: the beginning), recording
    /// on after it when `extend`. Returns the state to restore with `load_state_bytes` before the
    /// first frame, empty when none.
    #[wasm_bindgen]
    pub fn load_autorun_playback(
        &mut self,
        bytes: &[u8],
        checkpoint_idx: i32,
        extend: bool,
    ) -> Result<Vec<u8>, JsValue> {
        let restore = self
            .autorun
            .load_playback(bytes, checkpoint_idx, extend)
            .map_err(|e| JsValue::from_str(&e))?;
        // A replay from power-on starts on the console the run was recorded on, as a checkpoint's
        // state does when it is restored, whatever "Game Boy games run on" says now.
        if restore.is_empty()
            && let Some(state) = self.autorun.last_checkpoint_state().map(<[u8]>::to_vec)
        {
            let _ = self.gb_mut().power_on_console_saved_in(&state);
        }
        Ok(restore)
    }

    /// End the run: a recording is returned as its saved file's bytes, anything else as empty.
    #[wasm_bindgen]
    pub fn stop_autorun(&mut self) -> Vec<u8> {
        if !self.autorun.is_recording() {
            self.clear_autorun();
            return Vec::new();
        }
        let crc = self.gb().screen_crc32();
        let state = self.gb().save_state_bytes().unwrap_or_default();
        let bytes = self.autorun.stop(crc, state);
        self.hand_joypad_to_player();
        bytes
    }

    /// Throw away any run.
    #[wasm_bindgen]
    pub fn clear_autorun(&mut self) {
        self.autorun.clear();
        self.hand_joypad_to_player();
    }

    /// The player's buttons drive the game again once no run takes them a frame at a time.
    fn hand_joypad_to_player(&mut self) {
        let buttons = self.buttons;
        self.gb_mut().set_joypad_button_states(buttons);
    }

    /// `true` while a run records or replays.
    #[wasm_bindgen]
    pub fn is_autorun_active(&self) -> bool {
        self.autorun.is_active()
    }

    /// `true` while the run records, a Keep-recording replay included.
    #[wasm_bindgen]
    pub fn autorun_is_recording(&self) -> bool {
        self.autorun.is_recording()
    }

    /// `true` for a pure replay.
    #[wasm_bindgen]
    pub fn autorun_is_playback(&self) -> bool {
        self.autorun.is_playback()
    }

    /// `true` once a pure replay has played every frame of its run.
    #[wasm_bindgen]
    pub fn autorun_playback_finished(&self) -> bool {
        self.autorun.playback_finished()
    }

    /// `true` while the run's own input plays (the Record chip's Replaying).
    #[wasm_bindgen]
    pub fn autorun_is_replaying(&self) -> bool {
        self.autorun.is_replaying()
    }

    /// Frames of the run played or recorded so far (0 with no run).
    #[wasm_bindgen]
    pub fn autorun_frame_index(&self) -> u32 {
        self.autorun.frame_index()
    }

    /// The run's length in frames: recorded so far, or the loaded run's length.
    #[wasm_bindgen]
    pub fn autorun_total_frames(&self) -> u32 {
        self.autorun.total_frames()
    }

    /// Reset the emulator; an original Game Boy game starts over on the
    /// console chosen with `set_original_games_on_color` if that changed.
    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
    }

    /// Serialize the current emulator state to bytes.
    #[wasm_bindgen]
    pub fn save_state_bytes(&self) -> Vec<u8> {
        self.gb().save_state_bytes().unwrap_or_default()
    }

    /// Restore emulator state from previously serialized bytes, on the
    /// console it was saved on.
    #[wasm_bindgen]
    pub fn load_state_bytes(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.gb_mut()
            .load_state_bytes_as_saved(bytes)
            .map_err(|e| JsValue::from_str(&e))
    }
}
