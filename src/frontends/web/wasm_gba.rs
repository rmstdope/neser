use crate::gba::Gba;
use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::platform::autorun::pack_state;
use crate::platform::emulator::Emulator;
use crate::wasm_autorun::{
    WasmAutorunState, gba_buttons_from_frame, gba_frame_from_buttons, wasm_autorun_status_bindings,
};
use crate::web_console::{WebConsole, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Provides a minimal WASM bridge for running the Game Boy Advance emulator in the browser.
#[wasm_bindgen]
pub struct WasmGba {
    web: WebConsole<Gba>,
    frame_rgba_buffer: Vec<u8>,
    frame_rgb_buffer: Vec<u8>,
    /// The run being recorded or replayed (nr-gghl.2), as on the NES.
    autorun_state: Option<WasmAutorunState>,
    /// The player's held buttons by platform button id (0 A … 9 R), what a recording keeps.
    buttons: u16,
}

web_console_bindings!(WasmGba);
wasm_autorun_status_bindings!(WasmGba);

impl Default for WasmGba {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmGba {
    fn create_with_skip_bios_intro(skip_bios_intro: bool) -> WasmGba {
        console_error_panic_hook::set_once();
        let mut config = crate::platform::config::Config::default();
        config.gba.skip_bios_intro = skip_bios_intro;
        let app_context: SharedAppContext =
            Rc::new(RefCell::new(AppContext::new_with_config(config)));
        WasmGba {
            web: WebConsole::new(Gba::new(app_context)),
            frame_rgba_buffer: Vec::new(),
            frame_rgb_buffer: Vec::new(),
            autorun_state: None,
            buttons: 0,
        }
    }

    /// A checkpoint's state, packed: a GBA state is megabytes of JSON (nr-gghl.2).
    fn checkpoint_state(core: &Gba) -> Vec<u8> {
        core.save_state_bytes()
            .map(|state| pack_state(&state))
            .unwrap_or_default()
    }

    /// Runs one frame with the run around it: a replayed frame's buttons go on the pad first,
    /// and afterwards the frame is recorded, or its checkpoint checked, as the NES does.
    fn step_frame(&mut self) {
        let replayed = self.autorun_state.as_mut().and_then(|state| {
            state.begin_frame();
            if state.is_replaying() {
                state.next_playback_frame()
            } else {
                None
            }
        });
        // A replayed frame drives the pad from the run; a recorded one from the player, so
        // once a Keep-recording replay ends the core lets go of the run's last buttons and runs
        // exactly what the file records.
        let pad = match replayed {
            Some(frame) => Some(gba_buttons_from_frame(frame.player1, frame.player2)),
            None if self.autorun_is_recording() => Some(self.buttons),
            None => None,
        };
        if let Some(pad) = pad {
            for id in 0..10u8 {
                self.web.core_mut().set_button(1, id, pad & (1 << id) != 0);
            }
        }

        self.web.run_until_frame_ready();

        let Some(state) = self.autorun_state.as_mut() else {
            return;
        };
        let core = self.web.core();
        let screen_crc = core.screen_crc32();
        if state.should_record_frame() {
            let (player1, player2) = gba_frame_from_buttons(self.buttons);
            if state.record_frame(player1, player2) {
                state.record_checkpoint(screen_crc, Self::checkpoint_state(core));
            }
        } else {
            state.check_playback_checkpoint(screen_crc);
        }
    }

    fn required_rgba_len() -> usize {
        (Gba::SCREEN_WIDTH * Gba::SCREEN_HEIGHT * 4) as usize
    }

    fn ensure_rgba_buffer(&mut self) {
        let required = Self::required_rgba_len();
        if self.frame_rgba_buffer.len() != required {
            self.frame_rgba_buffer.resize(required, 0xFF);
            for alpha in self.frame_rgba_buffer.iter_mut().skip(3).step_by(4) {
                *alpha = 0xFF;
            }
        }
    }

    fn required_rgb_len() -> usize {
        (Gba::SCREEN_WIDTH * Gba::SCREEN_HEIGHT * 3) as usize
    }

    fn fill_black_rgb_frame(&mut self) {
        let required = Self::required_rgb_len();
        if self.frame_rgb_buffer.len() != required {
            self.frame_rgb_buffer.resize(required, 0);
        } else {
            self.frame_rgb_buffer.fill(0);
        }
    }

    fn fill_opaque_black_frame(&mut self) {
        self.ensure_rgba_buffer();
        self.frame_rgba_buffer.fill(0);
        for alpha in self.frame_rgba_buffer.iter_mut().skip(3).step_by(4) {
            *alpha = 0xFF;
        }
    }

    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn joypad_button_states_for_test(&self) -> u8 {
        self.web.core().get_joypad_button_states(1)
    }

    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmGba {
        Self::create_with_skip_bios_intro(false)
    }

    #[wasm_bindgen]
    pub fn new_with_skip_bios_intro(skip_bios_intro: bool) -> WasmGba {
        Self::create_with_skip_bios_intro(skip_bios_intro)
    }

    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        self.web
            .load_rom(rom, rom_name)
            .map_err(|err| JsValue::from_str(&err))?;
        web_sys::console::log_1(&JsValue::from_str("GBA ROM loaded successfully"));
        Ok(())
    }

    /// The Colors button's label: the colour correction's state in the words
    /// of its corner message.
    #[wasm_bindgen]
    pub fn color_label(&self) -> String {
        self.web.core().color_correction_label()
    }

    /// Whether the GBA LCD colour correction is on.
    #[wasm_bindgen]
    pub fn color_correction(&self) -> bool {
        self.web.core().color_correction()
    }

    /// Turn the GBA LCD colour correction on or off, e.g. to carry the page's
    /// choice into a new instance. Kept for any game later loaded into it.
    #[wasm_bindgen]
    pub fn set_color_correction(&mut self, enabled: bool) {
        self.web.core_mut().set_color_correction(enabled);
    }

    /// Step the emulator until a full frame is ready and return the pixel buffer (RGBA8888).
    ///
    /// Returns a `Uint8Array` of `240 × 160 × 4` bytes.
    /// When no ROM is loaded, returns an opaque black frame.
    ///
    /// # Safety
    ///
    /// The returned `Uint8Array` is a zero-copy view into `self.frame_rgba_buffer` in WASM
    /// linear memory. The caller must consume it before invoking another WASM function that could
    /// grow linear memory.
    #[wasm_bindgen]
    pub fn render_frame_rgba(&mut self) -> js_sys::Uint8Array {
        if !self.web.rom_loaded() {
            self.fill_opaque_black_frame();
            return unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) };
        }

        self.step_frame();
        self.ensure_rgba_buffer();
        let rgb = self.web.core().framebuffer_rgb();
        for (rgba, rgb) in self
            .frame_rgba_buffer
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(rgb.as_chunks::<3>().0)
        {
            rgba[0] = rgb[0];
            rgba[1] = rgb[1];
            rgba[2] = rgb[2];
            rgba[3] = 0xFF;
        }
        unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) }
    }

    /// Step the emulator until a full frame is ready and return the native RGB888 pixel buffer.
    ///
    /// Returns a `Uint8Array` of `240 × 160 × 3` bytes.
    /// When no ROM is loaded, returns a black frame.
    ///
    /// # Safety
    ///
    /// The returned `Uint8Array` is a zero-copy view into WASM linear memory. The caller must
    /// consume it before invoking another WASM function that could grow linear memory.
    #[wasm_bindgen]
    pub fn render_frame_rgb(&mut self) -> js_sys::Uint8Array {
        if !self.web.rom_loaded() {
            self.fill_black_rgb_frame();
            return unsafe { js_sys::Uint8Array::view(&self.frame_rgb_buffer) };
        }

        self.step_frame();
        unsafe { js_sys::Uint8Array::view(self.web.core().framebuffer_rgb()) }
    }

    #[wasm_bindgen]
    pub fn screen_width(&self) -> u32 {
        Gba::SCREEN_WIDTH
    }

    #[wasm_bindgen]
    pub fn screen_height(&self) -> u32 {
        Gba::SCREEN_HEIGHT
    }

    #[wasm_bindgen]
    pub fn frame_rate_hz(&self) -> f64 {
        16_777_216.0 / 280_896.0
    }

    /// Collect all pending stereo audio samples, interleaved left/right; empty while muted.
    #[wasm_bindgen]
    pub fn get_audio_samples_stereo(&mut self) -> Vec<f32> {
        self.web.audio_samples_stereo()
    }

    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        if controller == 1 {
            if button < 10 {
                let bit = 1u16 << button;
                self.buttons = if pressed {
                    self.buttons | bit
                } else {
                    self.buttons & !bit
                };
            }
            self.web.core_mut().set_button(controller, button, pressed);
        }
    }

    /// Start recording a run. Call before `load_rom`, so its first frame is power-on.
    #[wasm_bindgen]
    pub fn start_autorun_recording(&mut self) {
        self.autorun_state = Some(WasmAutorunState::new_recording());
    }

    /// Load a run to replay, as `WasmNes::load_autorun_playback` does: `checkpoint_idx` -1 is
    /// power-on, `extend` records on after the run. Returns the state the caller restores with
    /// `load_state_bytes` before the first frame, or nothing.
    #[wasm_bindgen]
    pub fn load_autorun_playback(
        &mut self,
        bytes: &[u8],
        checkpoint_idx: i32,
        extend: bool,
    ) -> Result<Vec<u8>, JsValue> {
        let checkpoint = u32::try_from(checkpoint_idx).ok();
        let (state, pending) = WasmAutorunState::new_playback(bytes, checkpoint, extend)
            .map_err(|e| JsValue::from_str(&e))?;
        self.autorun_state = Some(state);
        Ok(pending.unwrap_or_default())
    }

    /// Finish a recording with a last checkpoint and return the run file's bytes, clearing the
    /// run; empty when nothing records.
    #[wasm_bindgen]
    pub fn stop_autorun(&mut self) -> Vec<u8> {
        let Some(mut state) = self.autorun_state.take() else {
            return Vec::new();
        };
        if !state.is_recording() {
            return Vec::new();
        }
        let core = self.web.core();
        state.finalize_recording(core.screen_crc32(), Self::checkpoint_state(core))
    }

    /// Restore a save state, such as a run's checkpoint.
    #[wasm_bindgen]
    pub fn load_state_bytes(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.web
            .core_mut()
            .load_state_bytes(bytes)
            .map_err(|e| JsValue::from_str(&e))
    }

    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
    }
}

#[cfg(test)]
mod tests {
    //! The GBA's run on the web (nr-gghl.2), driven on the host through `step_frame`: the frame
    //! the page renders, without the js_sys views that only exist in the browser.
    use super::*;
    use crate::wasm_autorun::recorded_system;
    use std::sync::OnceLock;

    const FRAMES: usize = 650;
    const L: u16 = 1 << 8;
    const R: u16 = 1 << 9;
    const A: u16 = 1;

    fn rom() -> Vec<u8> {
        std::fs::read("roms/gba/automated_tests/armwrestler/armwrestler.gba").expect("test ROM")
    }

    fn loaded() -> WasmGba {
        let mut shell = WasmGba::new();
        shell
            .web
            .load_rom(&rom(), "armwrestler.gba")
            .expect("ROM loads");
        shell
    }

    /// What the player holds on frame `f` of the recording.
    fn held(f: usize) -> u16 {
        match f {
            100..140 => L,
            200..240 => R,
            300..320 => A,
            _ => 0,
        }
    }

    fn press(shell: &mut WasmGba, buttons: u16) {
        for id in 0..10u8 {
            shell.set_button(1, id, buttons & (1 << id) != 0);
        }
    }

    /// One recording, made once and shared: from power-on, pressing L, R and A.
    fn recording() -> &'static [u8] {
        static RUN: OnceLock<Vec<u8>> = OnceLock::new();
        RUN.get_or_init(|| {
            let mut shell = WasmGba::new();
            shell.start_autorun_recording();
            shell
                .web
                .load_rom(&rom(), "armwrestler.gba")
                .expect("ROM loads");
            for f in 0..FRAMES {
                press(&mut shell, held(f));
                shell.step_frame();
            }
            shell.stop_autorun()
        })
    }

    fn run_json(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice(bytes).expect("a run file")
    }

    /// Plays the loaded run to its end, checking the pad on each replayed frame.
    fn play_to_end(shell: &mut WasmGba) -> (usize, usize) {
        while !shell.autorun_playback_finished() {
            let f = shell.autorun_frame_index() as usize;
            shell.step_frame();
            // KEYINPUT is active-low, A in bit 0, R in bit 8 and L in bit 9.
            let pressed = !shell.web.core().bus().keypad.read_keyinput() & 0x0301;
            let h = held(f);
            let expected =
                u16::from(h & A != 0) | (u16::from(h & R != 0) << 8) | (u16::from(h & L != 0) << 9);
            assert_eq!(pressed, expected, "frame {f}");
        }
        let state = shell.autorun_state.as_ref().expect("the run");
        (state.crc_mismatches(), state.total_checkpoints_verified())
    }

    #[test]
    fn gba_records_a_run_with_checkpoints_and_the_shoulder_buttons() {
        let file = run_json(recording());
        let frames: usize = file["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["repeat"].as_u64().unwrap() as usize)
            .sum();
        assert_eq!(frames, FRAMES);
        assert!(
            file["checkpoints"].as_array().unwrap().len() >= 3,
            "two interval checkpoints and a last one"
        );
        let shoulders: Vec<u64> = file["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["player2"].as_u64().unwrap())
            .filter(|&p2| p2 != 0)
            .collect();
        assert_eq!(
            shoulders,
            [0b01, 0b10],
            "L, then R, in the second player's byte"
        );
        assert_eq!(
            recorded_system(recording()),
            Some(crate::platform::emulator::SystemType::Gba)
        );
    }

    #[test]
    fn a_gba_run_keeps_its_checkpoint_states_small() {
        // Unpacked, each GBA checkpoint was about 17.7 MB of JSON (review of PR #3418).
        assert!(recording().len() < 3_000_000, "{} bytes", recording().len());
    }

    #[test]
    fn gba_replays_a_run_from_power_on_without_divergence() {
        let mut shell = loaded();
        shell.load_autorun_playback(recording(), -1, false).unwrap();
        let (mismatches, verified) = play_to_end(&mut shell);
        assert_eq!(mismatches, 0);
        assert!(verified >= 2, "the interval checkpoints were compared");
    }

    #[test]
    fn gba_replays_a_run_from_a_checkpoint() {
        let mut shell = loaded();
        let pending = shell.load_autorun_playback(recording(), 0, false).unwrap();
        assert!(!pending.is_empty(), "a checkpoint start restores its state");
        shell.load_state_bytes(&pending).unwrap();
        let (mismatches, verified) = play_to_end(&mut shell);
        assert_eq!(mismatches, 0);
        assert!(verified >= 1);
    }

    #[test]
    fn gba_keep_recording_lets_go_of_the_replayed_buttons_when_the_player_holds_none() {
        // A run ending with R held, extended while the player touches nothing: the core must
        // run what the file records after the replay, not the replay's last buttons.
        let mut shell = WasmGba::new();
        shell.start_autorun_recording();
        shell
            .web
            .load_rom(&rom(), "armwrestler.gba")
            .expect("ROM loads");
        for f in 0..320 {
            press(&mut shell, if f >= 310 { R } else { 0 });
            shell.step_frame();
        }
        let run = shell.stop_autorun();

        let mut shell = loaded();
        let pending = shell.load_autorun_playback(&run, 0, true).unwrap();
        shell.load_state_bytes(&pending).unwrap();
        while shell.autorun_is_replaying() {
            shell.step_frame();
        }
        for _ in 0..30 {
            shell.step_frame();
            let pressed = !shell.web.core().bus().keypad.read_keyinput() & 0x03FF;
            assert_eq!(pressed, 0, "nothing held after the replay");
        }
        let last = run_json(&shell.stop_autorun())["frames"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(
            (last["player2"].as_u64(), last["repeat"].as_u64()),
            (Some(0), Some(30))
        );
    }

    #[test]
    fn gba_keep_recording_records_on_after_the_replay() {
        let mut shell = loaded();
        let pending = shell.load_autorun_playback(recording(), 0, true).unwrap();
        shell.load_state_bytes(&pending).unwrap();
        while shell.autorun_is_replaying() {
            shell.step_frame();
        }
        press(&mut shell, R);
        for _ in 0..30 {
            shell.step_frame();
        }
        let extended = run_json(&shell.stop_autorun());
        let original = run_json(recording());
        let count = |v: &serde_json::Value| -> u64 {
            v["frames"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["repeat"].as_u64().unwrap())
                .sum()
        };
        assert_eq!(count(&extended), count(&original) + 30);
        let last = extended["frames"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(
            (last["player2"].as_u64(), last["repeat"].as_u64()),
            (Some(0b10), Some(30))
        );
    }
}
