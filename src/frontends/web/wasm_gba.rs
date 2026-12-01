use crate::gba::Gba;
use crate::gba::debugging::ppu_viewer::GbaPpuViewerSnapshot;
use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::platform::emulator::Emulator;
use crate::wasm_gba_debugger::{GbaWebDebugger, RunToButton};
use crate::wasm_gba_ppu_viewer::{self as ppu_viewer, PpuChoices};
use crate::web_console::{WebConsole, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Provides a minimal WASM bridge for running the Game Boy Advance emulator in the browser.
#[wasm_bindgen]
pub struct WasmGba {
    web: WebConsole<Gba>,
    /// The debugger of the game loaded; a new game starts with a closed one.
    debugger: GbaWebDebugger,
    frame_rgba_buffer: Vec<u8>,
    frame_rgb_buffer: Vec<u8>,
}

web_console_bindings!(WasmGba);

impl Default for WasmGba {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmGba {
    /// Test access to the shared web console, e.g. to read the pads.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn web_console(&self) -> &WebConsole<Gba> {
        &self.web
    }

    fn create_with_skip_bios_intro(skip_bios_intro: bool) -> WasmGba {
        console_error_panic_hook::set_once();
        let mut config = crate::platform::config::Config::default();
        config.gba.skip_bios_intro = skip_bios_intro;
        let app_context: SharedAppContext =
            Rc::new(RefCell::new(AppContext::new_with_config(config)));
        WasmGba {
            // A GBA save state is megabytes of JSON, so its runs keep it deflated (nr-gghl.2).
            web: WebConsole::new(Gba::new(app_context)).pack_checkpoint_states(),
            debugger: GbaWebDebugger::default(),
            frame_rgba_buffer: Vec::new(),
            frame_rgb_buffer: Vec::new(),
        }
    }

    /// Runs one frame through the debugger, which stops it at a breakpoint;
    /// a paused game is neither run nor replayed nor recorded.
    fn run_until_frame_ready(&mut self) {
        if self.debugger.is_paused() {
            return;
        }
        let debugger = &mut self.debugger;
        self.web.run_frame_with(|gba| debugger.run_frame(gba));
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
        self.debugger = GbaWebDebugger::default();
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

        self.run_until_frame_ready();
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

        self.run_until_frame_ready();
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

    /// While the debugger holds the game the change waits until the game next runs: a press
    /// can raise the keypad interrupt at once, so one let go again meanwhile must not reach it.
    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        if controller != 1 {
            return;
        }
        if self.debugger.is_paused() {
            self.web.defer_button(button, pressed);
        } else {
            self.apply_button(button, pressed);
        }
    }

    fn apply_button(&mut self, button: u8, pressed: bool) {
        self.web
            .with_player_pads(|gba| gba.set_button(1, button, pressed));
    }

    /// The game is about to run: it gets the keys the player changed while it was held.
    fn apply_deferred_buttons(&mut self) {
        for (button, pressed) in self.web.take_deferred_buttons() {
            self.apply_button(button, pressed);
        }
    }

    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
    }

    // ── The debugger panel (nr-f5at.3) ─────────────────────────────────

    #[wasm_bindgen]
    pub fn is_debugger_open(&self) -> bool {
        self.debugger.is_open()
    }

    /// F5 or the bug button: pause and open the debugger.
    #[wasm_bindgen]
    pub fn debugger_open(&mut self) {
        self.debugger.open(self.web.core());
    }

    /// Continue: close the debugger and run on.
    #[wasm_bindgen]
    pub fn debugger_continue(&mut self) {
        self.apply_deferred_buttons();
        self.debugger.continue_run(self.web.core());
    }

    #[wasm_bindgen]
    pub fn debugger_step_into(&mut self) {
        self.apply_deferred_buttons();
        self.debugger.step_into(self.web.core_mut());
    }

    #[wasm_bindgen]
    pub fn debugger_step_over(&mut self) {
        self.apply_deferred_buttons();
        self.debugger.step_over(self.web.core_mut());
    }

    /// A run-to button by its place in the lower row: 0 next frame, 1 next
    /// scanline, 2 VBlank, 3 HBlank, 4 Timer.
    #[wasm_bindgen]
    pub fn debugger_run_to(&mut self, button: u8) {
        if let Some(button) = RunToButton::from_index(button) {
            self.apply_deferred_buttons();
            self.debugger.run_to(self.web.core_mut(), button);
        }
    }

    /// Whether the game stopped since the last call (a breakpoint, or the end
    /// of a step over or run-to): the page opens or redraws the panel.
    #[wasm_bindgen]
    pub fn debugger_take_stop(&mut self) -> bool {
        self.debugger.take_stop()
    }

    /// Everything the panel shows, as JSON in the desktop's words.
    #[wasm_bindgen]
    pub fn debugger_snapshot_json(&mut self) -> String {
        self.debugger.snapshot_json(self.web.core_mut())
    }

    /// Add a breakpoint of the picker's kind (0 PC, 1 Cycle, 2 Write,
    /// 3 Frame); false when the value is not one.
    #[wasm_bindgen]
    pub fn debugger_add_breakpoint(&mut self, kind: usize, value: &str) -> bool {
        self.debugger.add_breakpoint(kind, value)
    }

    #[wasm_bindgen]
    pub fn debugger_remove_breakpoint(&mut self, index: usize) {
        self.debugger.remove_breakpoint(index);
    }

    #[wasm_bindgen]
    pub fn debugger_set_breakpoint_enabled(&mut self, index: usize, enabled: bool) {
        self.debugger.set_breakpoint_enabled(index, enabled);
    }

    #[wasm_bindgen]
    pub fn debugger_memory_go(&mut self, address: &str) -> bool {
        self.debugger.memory_go(address)
    }

    #[wasm_bindgen]
    pub fn debugger_memory_nudge(&mut self, delta: i32) {
        self.debugger.memory_nudge(delta);
    }

    #[wasm_bindgen]
    pub fn debugger_memory_pick_region(&mut self, index: usize) {
        self.debugger.memory_pick_region(index);
    }

    #[wasm_bindgen]
    pub fn debugger_watch_add(&mut self, address: &str, bits: u8) -> bool {
        self.debugger.watch_add(address, bits)
    }

    #[wasm_bindgen]
    pub fn debugger_watch_update(&mut self, index: usize, address: &str) -> bool {
        self.debugger.watch_update(index, address)
    }

    #[wasm_bindgen]
    pub fn debugger_watch_set_size(&mut self, index: usize, bits: u8) {
        self.debugger.watch_set_size(index, bits);
    }

    #[wasm_bindgen]
    pub fn debugger_watch_remove(&mut self, index: usize) {
        self.debugger.watch_remove(index);
    }

    /// The breakpoints and watches to keep for this game; empty when none.
    #[wasm_bindgen]
    pub fn debugger_saved_text(&self) -> String {
        self.debugger.saved_text()
    }

    /// Bring back the breakpoints and watches kept for this game.
    #[wasm_bindgen]
    pub fn debugger_restore_text(&mut self, text: &str) {
        self.debugger.restore_text(text);
    }

    // ── The PPU Viewer (nr-f5at.4): the page keeps its choices ─────────

    fn ppu_snapshot(&self) -> GbaPpuViewerSnapshot {
        GbaPpuViewerSnapshot::capture(self.web.core())
    }

    /// Everything the viewer's four tabs read, as JSON in the desktop's words.
    #[wasm_bindgen]
    pub fn debugger_ppu_json(
        &self,
        layer: usize,
        frame: u8,
        sprite: usize,
        colours_256: bool,
        palette: u8,
    ) -> String {
        let choices = PpuChoices {
            layer,
            frame,
            sprite,
            colours_256,
            palette,
        };
        ppu_viewer::viewer_json(&self.ppu_snapshot(), &choices)
    }

    /// One half of the Tiles tab (0 = blocks 0–3, 1 = blocks 4–5), RGBA, of
    /// the size `debugger_ppu_json` names.
    #[wasm_bindgen]
    pub fn debugger_ppu_tiles_rgba(&self, half: u8, colours_256: bool, palette: u8) -> Vec<u8> {
        ppu_viewer::tiles_rgba(&self.ppu_snapshot(), half, colours_256, palette)
    }

    /// The layer Backgrounds shows, RGBA; empty where the mode has none.
    #[wasm_bindgen]
    pub fn debugger_ppu_layer_rgba(&self, layer: usize, frame: u8) -> Vec<u8> {
        ppu_viewer::layer_rgba(&self.ppu_snapshot(), layer, frame)
    }

    /// The 16 × 8 sprite squares, 1024×512 RGBA.
    #[wasm_bindgen]
    pub fn debugger_ppu_sprites_rgba(&self) -> Vec<u8> {
        ppu_viewer::sprite_grid_rgba(&self.ppu_snapshot())
    }

    /// The Tiles read-out for pixel (x, y) of a half's picture.
    #[wasm_bindgen]
    pub fn debugger_ppu_tile_readout(
        &self,
        colours_256: bool,
        half: u8,
        x: usize,
        y: usize,
    ) -> String {
        ppu_viewer::tile_readout(colours_256, half, x, y)
    }

    /// The Palettes read-out for a square (bank 0 = Backgrounds, 1 = Sprites).
    #[wasm_bindgen]
    pub fn debugger_ppu_colour_readout(&self, bank: u8, palette: usize, colour: usize) -> String {
        ppu_viewer::colour_readout(&self.ppu_snapshot(), bank, palette, colour)
    }
}
