use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::dsp::{self, DspChip, ImageProblem};
use crate::snes::input::InputPorts;
use crate::wasm_snes_debugger::{RunToButton, SnesWebDebugger};
use crate::wasm_snes_ppu_viewer::{PpuChoices, SnesWebPpuViewer};
use crate::web_console::{WebConsole, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Every firmware chip the browser can ask a player to supply, serialized as
/// `[{ "key", "label", "file" }]` from the Rust-owned DSP metadata table.
#[wasm_bindgen]
pub fn snes_firmware_chips_json() -> String {
    serde_json::to_string(&dsp::web_firmware_chips()).expect("firmware chip metadata serializes")
}

/// The key (`"dsp1"` to `"dsp4"`) of the DSP chip whose firmware a SNES ROM image needs before
/// it can start (see [`WasmSnes::set_dsp_firmware`]), or `None` when it needs none that NESER
/// emulates.
#[wasm_bindgen]
pub fn snes_rom_dsp_chip(rom: &[u8]) -> Option<String> {
    dsp::identify_rom(rom)
        .map(|model| model.chip())
        .filter(|chip| chip.is_emulated(dsp::FIRMWARE_FILES))
        .map(|chip| chip.key().to_string())
}

/// Whether `image` is a genuine dump of the chip `chip` (a key such as `"dsp2"`): exactly
/// 8192 bytes and one of the dumps NESER recognises.
#[wasm_bindgen]
pub fn snes_dsp_firmware_is_genuine(chip: &str, image: &[u8]) -> bool {
    is_genuine(chip, image, dsp::FIRMWARE_FILES)
}

fn is_genuine(chip: &str, image: &[u8], table: dsp::FirmwareTable) -> bool {
    DspChip::from_key(chip).is_some_and(|chip| chip.check(image, table).is_ok())
}

#[cfg(all(test, target_arch = "wasm32"))]
pub(crate) fn is_genuine_in(chip: &str, image: &[u8], table: dsp::FirmwareTable) -> bool {
    is_genuine(chip, image, table)
}

/// Provides a minimal WASM bridge for running the Super Nintendo emulator in the browser.
#[wasm_bindgen]
pub struct WasmSnes {
    web: WebConsole<Snes>,
    /// Carries the fractions of SNES Mouse movement between pointer events; fresh per game.
    mouse_motion: crate::snes::input::mouse_motion::MouseMotionScale,
    /// The debugger of the game loaded; a new game starts with a closed one.
    debugger: SnesWebDebugger,
    /// The PPU Viewer's copy of the video state it was last drawn from.
    ppu_viewer: SnesWebPpuViewer,
    /// The one RGBA frame buffer `render_frame_rgba` writes into and returns a view of.
    frame_rgba_buffer: Vec<u8>,
}

web_console_bindings!(WasmSnes);

impl Default for WasmSnes {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmSnes {
    /// Map the 1-based JavaScript controller/mouse port numbers to the SNES core's
    /// 0-based physical ports.
    fn physical_port(port: u8) -> Option<u8> {
        match port {
            1 => Some(0),
            2 => Some(1),
            _ => None,
        }
    }

    /// The loaded game's controller ports with the 1-based JavaScript `port` mapped to its
    /// 0-based physical port; `None` for an invalid port or when no game is loaded.
    fn ports_at(&mut self, port: u8) -> Option<(&mut InputPorts, u8)> {
        let port = Self::physical_port(port)?;
        Some((self.web.core_mut().input_ports_mut()?, port))
    }

    /// Asks `query` about the 1-based JavaScript `port`; `false` for an invalid port or when
    /// no game is loaded.
    fn port_hosts(&self, port: u8, query: impl FnOnce(&InputPorts, u8) -> bool) -> bool {
        match (Self::physical_port(port), self.web.core().input_ports()) {
            (Some(port), Some(ports)) => query(&ports, port),
            _ => false,
        }
    }

    /// Convert an RGB888 snapshot into a fixed-size RGBA8888 frame for the WASM API.
    ///
    /// A source that is a whole multiple of the destination along an axis (the PPU's
    /// 512-wide high-resolution and 448-high interlaced frames against 256x224) is shown
    /// whole: each destination pixel is the average of its block of source pixels. Any
    /// other excess is cropped, and destination area beyond the source is opaque black.
    fn rgba_frame_from_snapshot(
        rgb: &[u8],
        src_width: u32,
        src_height: u32,
        dst_width: u32,
        dst_height: u32,
    ) -> Vec<u8> {
        let mut rgba = vec![0u8; (dst_width * dst_height * 4) as usize];
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = 0xFF;
        }

        let block_width = (src_width / dst_width).max(1) as usize;
        let block_height = (src_height / dst_height).max(1) as usize;
        let copy_width = (src_width as usize / block_width).min(dst_width as usize);
        let copy_height = (src_height as usize / block_height).min(dst_height as usize);
        let src_width = src_width as usize;
        let dst_width = dst_width as usize;
        let samples = (block_width * block_height) as u32;

        for y in 0..copy_height {
            for x in 0..copy_width {
                let mut sum = [0u32; 3];
                for by in 0..block_height {
                    for bx in 0..block_width {
                        let src_index =
                            ((y * block_height + by) * src_width + x * block_width + bx) * 3;
                        for (total, value) in sum.iter_mut().zip(&rgb[src_index..src_index + 3]) {
                            *total += u32::from(*value);
                        }
                    }
                }
                let dst_index = (y * dst_width + x) * 4;
                for (out, total) in rgba[dst_index..dst_index + 3].iter_mut().zip(sum) {
                    *out = (total / samples) as u8;
                }
            }
        }

        rgba
    }

    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn joypad_button_states_for_test(&self) -> u8 {
        self.web.core().get_joypad_button_states(0)
    }

    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmSnes {
        console_error_panic_hook::set_once();
        let app_context: SharedAppContext = Rc::new(RefCell::new(AppContext::new_with_config(
            Default::default(),
        )));
        WasmSnes {
            web: WebConsole::new(Snes::new(app_context)),
            mouse_motion: crate::snes::input::mouse_motion::MouseMotionScale::default(),
            debugger: SnesWebDebugger::default(),
            ppu_viewer: SnesWebPpuViewer::default(),
            frame_rgba_buffer: Vec::new(),
        }
    }

    /// Runs one frame through the debugger, which stops it at a breakpoint;
    /// a paused game is neither run nor replayed nor recorded.
    fn run_until_frame_ready(&mut self) {
        if self.debugger.is_paused() {
            return;
        }
        let debugger = &mut self.debugger;
        self.web.run_frame_with(|snes| debugger.run_frame(snes));
    }

    /// Supplies the firmware of the chip `chip` (a key such as `"dsp2"`) for the next game
    /// using that chip. Fails unless the key names a chip and the image is a genuine dump.
    #[wasm_bindgen]
    pub fn set_dsp_firmware(&mut self, chip: &str, image: &[u8]) -> Result<(), JsValue> {
        let dsp_chip = DspChip::from_key(chip)
            .ok_or_else(|| JsValue::from_str(&format!("Unknown SNES firmware chip {chip:?}")))?;
        self.web
            .core_mut()
            .set_dsp_firmware(dsp_chip, image)
            .map_err(|problem| match problem {
                ImageProblem::WrongSize(size) => JsValue::from_str(&format!(
                    "{} firmware must be exactly 8192 bytes, not {size}",
                    dsp_chip.label()
                )),
                ImageProblem::NotGenuine => {
                    JsValue::from_str(&format!("This is not the {} firmware", dsp_chip.label()))
                }
            })
    }

    /// The SNES Mouse's accumulated, not yet reported motion on port 1.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn mouse_motion_for_test(&self) -> (i16, i16) {
        self.web
            .core()
            .input_ports()
            .and_then(|ports| ports.mouse_state(0))
            .map_or((0, 0), |state| (state.mouse_accum_dx, state.mouse_accum_dy))
    }

    /// Replaces the table of genuine dumps, so tests can run synthetic firmware.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn set_firmware_table_for_test(&mut self, table: dsp::FirmwareTable) {
        self.web.core_mut().set_firmware_table_for_test(table);
    }

    /// Load a SNES ROM from raw bytes.
    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        self.mouse_motion = crate::snes::input::mouse_motion::MouseMotionScale::default();
        self.web
            .load_rom(rom, rom_name)
            .map_err(|err| JsValue::from_str(&err))?;
        self.debugger = SnesWebDebugger::default();
        self.ppu_viewer = SnesWebPpuViewer::default();
        web_sys::console::log_1(&JsValue::from_str("SNES ROM loaded successfully"));
        Ok(())
    }

    /// Step the emulator until a full frame is ready and return the pixel buffer (RGBA8888).
    ///
    /// Returns a `Uint8Array` of `256 × 224 × 4` bytes.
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
            // Black whatever the core holds: a load that failed leaves the old game in it.
            self.frame_rgba_buffer.clear();
            self.frame_rgba_buffer
                .resize((Snes::SCREEN_WIDTH * Snes::SCREEN_HEIGHT * 4) as usize, 0);
            for chunk in self.frame_rgba_buffer.as_chunks_mut::<4>().0 {
                chunk[3] = 0xFF;
            }
            return unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) };
        }
        self.run_until_frame_ready();
        let screen_width = self.web.core().screen_width();
        let screen_height = self.web.core().screen_height();
        if (screen_width, screen_height) == (Snes::SCREEN_WIDTH, Snes::SCREEN_HEIGHT) {
            self.web.core().write_rgba_into(&mut self.frame_rgba_buffer);
        } else {
            let rgb = self.web.core().screen_snapshot();
            self.frame_rgba_buffer = Self::rgba_frame_from_snapshot(
                &rgb,
                screen_width,
                screen_height,
                Snes::SCREEN_WIDTH,
                Snes::SCREEN_HEIGHT,
            );
        }
        unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) }
    }

    /// Returns the display width in pixels (always 256 for SNES).
    #[wasm_bindgen]
    pub fn screen_width(&self) -> u32 {
        Snes::SCREEN_WIDTH
    }

    /// Returns the display height in pixels (always 224 for SNES NTSC).
    #[wasm_bindgen]
    pub fn screen_height(&self) -> u32 {
        Snes::SCREEN_HEIGHT
    }

    /// Returns the nominal SNES NTSC refresh rate in Hz.
    ///
    /// Master clock: 21.477272 MHz, 357,366 cycles per frame ≈ 60.098 Hz.
    #[wasm_bindgen]
    pub fn frame_rate_hz(&self) -> f64 {
        21_477_272.0 / 357_366.0
    }

    /// Collect all pending stereo audio samples from the APU.
    ///
    /// Returns interleaved left/right `Float32Array`. Call after each `render_frame_rgba`.
    #[wasm_bindgen]
    pub fn get_audio_samples_stereo(&mut self) -> Vec<f32> {
        self.web.audio_samples_stereo()
    }

    /// Set button state for a SNES controller.
    ///
    /// `controller` is the 1-based port number (1 or 2).
    /// `button` uses the IDs defined by `crate::snes::input::button_from_id`.
    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        if let Some(port) = Self::physical_port(controller) {
            self.web
                .with_player_pads(|snes| snes.set_button(port, button, pressed));
        }
    }

    /// Reset the emulator. An open debugger holds the restarted game on its first instruction.
    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.reset(soft_reset);
        self.debugger.game_reset(self.web.core_mut());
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

    /// Returns `true` if a SNES mouse peripheral is attached on any port.
    #[wasm_bindgen]
    pub fn has_mouse(&self) -> bool {
        self.web
            .core()
            .input_ports()
            .is_some_and(|ports| ports.has_mouse())
    }

    /// Returns `true` if a SNES mouse peripheral is attached on the given 1-based port.
    #[wasm_bindgen]
    pub fn has_mouse_on_port(&self, port: u8) -> bool {
        self.port_hosts(port, InputPorts::has_mouse_on_port)
    }

    /// Report mouse movement delta to the SNES mouse peripheral on the given 1-based port.
    #[wasm_bindgen]
    pub fn add_mouse_delta(&mut self, port: u8, dx: i16, dy: i16) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.add_mouse_delta(port, dx, dy);
        }
    }

    /// Move every SNES Mouse by a pointer movement of (`dx`, `dy`) CSS pixels over a picture
    /// drawn `picture_width` × `picture_height` CSS pixels large: crossing the picture
    /// crosses the game screen, whatever its size. Fractions carry to the next movement.
    #[wasm_bindgen]
    pub fn add_mouse_motion(&mut self, dx: f32, dy: f32, picture_width: f32, picture_height: f32) {
        let (counts_x, counts_y) = self
            .mouse_motion
            .counts(dx, dy, picture_width, picture_height);
        if counts_x == 0 && counts_y == 0 {
            return;
        }
        let Some(ports) = self.web.core_mut().input_ports_mut() else {
            return;
        };
        for port in 0..=1u8 {
            if ports.has_mouse_on_port(port) {
                ports.add_mouse_delta(port, counts_x, counts_y);
            }
        }
    }

    /// Set the left mouse button state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_mouse_left_button(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_mouse_left_button(port, pressed);
        }
    }

    /// Set the right mouse button state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_mouse_right_button(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_mouse_right_button(port, pressed);
        }
    }

    /// Returns `true` if a Super Scope peripheral is attached on any port.
    #[wasm_bindgen]
    pub fn has_superscope(&self) -> bool {
        self.web
            .core()
            .input_ports()
            .is_some_and(|ports| ports.has_superscope())
    }

    /// Returns `true` if a Super Scope peripheral is attached on the given 1-based port.
    #[wasm_bindgen]
    pub fn has_superscope_on_port(&self, port: u8) -> bool {
        self.port_hosts(port, InputPorts::has_superscope_on_port)
    }

    /// Flip the Turbo switch of the Super Scope on the given 1-based port and return its new
    /// position (`true` = on), or `undefined` when that port has no Super Scope.
    #[wasm_bindgen]
    pub fn toggle_superscope_turbo(&mut self, port: u8) -> Option<bool> {
        self.ports_at(port)
            .and_then(|(ports, port)| ports.toggle_superscope_turbo(port))
    }

    /// Set the Super Scope aiming coordinates for the given 1-based port.
    ///
    /// `x` and `y` are SNES screen coordinates (0–255 and 0–223 respectively).
    #[wasm_bindgen]
    pub fn set_superscope_position(&mut self, port: u8, x: i16, y: i16) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_superscope_position(port, x, y);
        }
    }

    /// Set the Super Scope trigger button state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_superscope_trigger(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_superscope_trigger(port, pressed);
        }
    }

    /// Set the Super Scope cursor button state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_superscope_cursor(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_superscope_cursor(port, pressed);
        }
    }

    /// Set the Super Scope turbo switch state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_superscope_turbo(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_superscope_turbo(port, pressed);
        }
    }

    /// Set the Super Scope pause button state for the given 1-based port.
    #[wasm_bindgen]
    pub fn set_superscope_pause(&mut self, port: u8, pressed: bool) {
        if let Some((ports, port)) = self.ports_at(port) {
            ports.set_superscope_pause(port, pressed);
        }
    }

    /// Returns `true` if the given 1-based port currently hosts a multitap.
    #[wasm_bindgen]
    pub fn is_multitap_on_port(&self, port: u8) -> bool {
        self.port_hosts(port, InputPorts::is_multitap_on_port)
    }

    // ── The debugger panel (nr-hhfy.3) ─────────────────────────────────

    #[wasm_bindgen]
    pub fn is_debugger_open(&self) -> bool {
        self.debugger.is_open()
    }

    /// F5 or the bug button: pause and open the debugger.
    #[wasm_bindgen]
    pub fn debugger_open(&mut self) {
        self.debugger.open(self.web.core_mut());
    }

    /// The panel's `SPC700` button: every other `debugger_*` call then acts
    /// on the audio processor (`true`) or the 65816 (nr-hhfy.6).
    #[wasm_bindgen]
    pub fn debugger_show_spc700(&mut self, shown: bool) {
        self.debugger.show_spc700(shown);
    }

    /// Continue: close the debugger and run on.
    #[wasm_bindgen]
    pub fn debugger_continue(&mut self) {
        self.debugger.continue_run(self.web.core_mut());
    }

    #[wasm_bindgen]
    pub fn debugger_step_into(&mut self) {
        self.debugger.step_into(self.web.core_mut());
    }

    #[wasm_bindgen]
    pub fn debugger_step_over(&mut self) {
        self.debugger.step_over(self.web.core_mut());
    }

    /// A run-to button by its place in the lower row: 0 next frame, 1 next
    /// scanline, 2 VBlank, 3 HBlank, 4 IRQ.
    #[wasm_bindgen]
    pub fn debugger_run_to(&mut self, button: u8) {
        if let Some(button) = RunToButton::from_index(button) {
            self.debugger.run_to(self.web.core_mut(), button);
        }
    }

    /// Whether the game has the H/V timer interrupt turned off, which the
    /// Run to IRQ waiting card says.
    #[wasm_bindgen]
    pub fn debugger_irq_timer_off(&self) -> bool {
        self.debugger.irq_timer_off(self.web.core())
    }

    /// Whether the game stopped since the last call (a breakpoint, or the end
    /// of a step over or run-to): the page opens or redraws the panel.
    #[wasm_bindgen]
    pub fn debugger_take_stop(&mut self) -> bool {
        self.debugger.take_stop()
    }

    /// Everything the panel shows, as JSON in the desktop's words; `null`
    /// with no game.
    #[wasm_bindgen]
    pub fn debugger_snapshot_json(&self) -> String {
        self.debugger.snapshot_json(self.web.core())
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

    /// Pick a Memory region: 0 WRAM, 1 Cartridge, 2 Save RAM, 3 I/O.
    #[wasm_bindgen]
    pub fn debugger_memory_pick_region(&mut self, index: usize) {
        self.debugger.memory_pick_region(index, self.web.core());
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

    // ── The PPU Viewer (nr-hhfy.4) ─────────────────────────────────────

    /// Copy the video state and return everything the viewer's five tabs
    /// read, as JSON in the desktop's words; `null` with no game. `format`
    /// is a colour format button's place (0 = 4 … 3 = Mode 7). The screens
    /// are composed only `with_screens` (the Screen tab). The pictures and
    /// colour read-outs below read this copy.
    #[wasm_bindgen]
    pub fn debugger_ppu_json(
        &mut self,
        format: u8,
        palette: u8,
        layer: usize,
        sprite: usize,
        with_screens: bool,
    ) -> String {
        let choices = PpuChoices {
            format,
            palette,
            layer,
            sprite,
        };
        self.ppu_viewer
            .refresh_json(self.web.core(), choices, with_screens)
    }

    /// All of video memory, RGBA, of the `tiles_size` the JSON names.
    #[wasm_bindgen]
    pub fn debugger_ppu_tiles_rgba(&self, format: u8, palette: u8) -> Vec<u8> {
        self.ppu_viewer.tiles_rgba(format, palette)
    }

    /// The shown layer's whole map, RGBA, of the `layer_size` the JSON names.
    #[wasm_bindgen]
    pub fn debugger_ppu_layer_rgba(&self, layer: usize) -> Vec<u8> {
        self.ppu_viewer.layer_rgba(layer)
    }

    /// The 16 × 8 sprite squares, 1024×512 RGBA.
    #[wasm_bindgen]
    pub fn debugger_ppu_sprites_rgba(&self) -> Vec<u8> {
        self.ppu_viewer.sprite_grid_rgba()
    }

    /// The main (0) or sub (1) screen, RGBA; empty unless composed.
    #[wasm_bindgen]
    pub fn debugger_ppu_screen_rgba(&self, side: u8) -> Vec<u8> {
        self.ppu_viewer.screen_rgba(side)
    }

    /// The Tiles read-out for pixel (x, y) of the picture.
    #[wasm_bindgen]
    pub fn debugger_ppu_tile_readout(&self, format: u8, x: usize, y: usize) -> String {
        self.ppu_viewer.tile_readout(format, x, y)
    }

    /// The Palettes read-out for colour memory entry `index`.
    #[wasm_bindgen]
    pub fn debugger_ppu_colour_readout(&self, index: usize) -> String {
        self.ppu_viewer.colour_readout(index)
    }
}

#[cfg(test)]
mod tests {
    use super::WasmSnes;

    #[test]
    fn js_ports_map_to_physical_snes_ports() {
        assert_eq!(WasmSnes::physical_port(1), Some(0));
        assert_eq!(WasmSnes::physical_port(2), Some(1));
        assert_eq!(WasmSnes::physical_port(0), None);
        assert_eq!(WasmSnes::physical_port(3), None);
    }

    #[test]
    fn rgba_frame_from_snapshot_crops_and_pads_to_target_size() {
        let rgb = vec![
            1, 2, 3, 4, 5, 6, 7, 8, 9, //
            10, 11, 12, 13, 14, 15, 16, 17, 18,
        ];

        let rgba = WasmSnes::rgba_frame_from_snapshot(&rgb, 3, 2, 2, 3);

        assert_eq!(
            rgba,
            vec![
                1, 2, 3, 0xFF, 4, 5, 6, 0xFF, //
                10, 11, 12, 0xFF, 13, 14, 15, 0xFF, //
                0, 0, 0, 0xFF, 0, 0, 0, 0xFF,
            ]
        );
    }

    #[test]
    fn rgba_frame_from_snapshot_shows_whole_high_res_frame_downscaled() {
        // A 4x4 frame (twice the 2x2 target in both directions, like 512x448 -> 256x224):
        // each target pixel is the average of its 2x2 block, not the top-left source pixel.
        let mut rgb = Vec::new();
        for y in 0..4u8 {
            for x in 0..4u8 {
                let v = if (x / 2 + y / 2) % 2 == 0 { 100 } else { 200 };
                let v = v + (x % 2) * 2 + (y % 2) * 4; // 0, 2, 4, 6 within a block: mean 3
                rgb.extend_from_slice(&[v, v, v]);
            }
        }

        let rgba = WasmSnes::rgba_frame_from_snapshot(&rgb, 4, 4, 2, 2);

        assert_eq!(
            rgba,
            vec![
                103, 103, 103, 0xFF, 203, 203, 203, 0xFF, //
                203, 203, 203, 0xFF, 103, 103, 103, 0xFF,
            ]
        );
    }

    #[test]
    fn rgba_frame_from_snapshot_downscales_only_the_doubled_axis() {
        // Hi-res without interlace is 512x224: twice as wide, as tall as the target.
        let rgb = vec![10, 20, 30, 30, 40, 50, 1, 1, 1, 3, 3, 3];

        let rgba = WasmSnes::rgba_frame_from_snapshot(&rgb, 2, 2, 1, 2);

        assert_eq!(rgba, vec![20, 30, 40, 0xFF, 2, 2, 2, 0xFF]);
    }

    #[test]
    fn has_superscope_returns_false_without_rom() {
        let snes = WasmSnes::new();
        assert!(!snes.has_superscope());
        assert!(!snes.has_superscope_on_port(1));
        assert!(!snes.has_superscope_on_port(2));
    }

    #[test]
    fn has_superscope_on_port_rejects_invalid_ports() {
        let snes = WasmSnes::new();
        assert!(!snes.has_superscope_on_port(0));
        assert!(!snes.has_superscope_on_port(3));
    }

    #[test]
    fn is_multitap_on_port_returns_false_without_rom() {
        let snes = WasmSnes::new();
        assert!(!snes.is_multitap_on_port(1));
        assert!(!snes.is_multitap_on_port(2));
    }

    #[test]
    fn is_multitap_on_port_rejects_invalid_ports() {
        let snes = WasmSnes::new();
        assert!(!snes.is_multitap_on_port(0));
        assert!(!snes.is_multitap_on_port(3));
    }
}
