use crate::nes::cartridge::Cartridge;
use crate::nes::console::{Config, Nes, SaveState, log_hardware_selection};
use crate::nes::debugging::DebuggerViewState;
use crate::nes::debugging::ppu_viewer::{
    PpuViewerSnapshot, render_nametables_rgba, render_pattern_tables_rgba,
};
use crate::nes::frontend_toasts::{
    emulator_timing_toast_message, hardware_mode_toast_message, palette_toast_message,
};
use crate::nes::input::{Button, ControllerType, SnesButton};
use crate::platform::app_context::{AppContext, SharedAppContext};
use crate::platform::autorun::crc32;
use crate::platform::frontend_toasts::gamepad_init_toast_message as shared_gamepad_init_toast_message;
use crate::platform::rom_extensions::{ROM_EXTENSIONS, console_key};
use crate::wasm_autorun::WasmAutorunState;
use crate::web_console::{WebConsole, web_console_bindings};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Provides a minimal WASM bridge for running the emulator in the browser.
#[wasm_bindgen]
pub struct WasmNes {
    web: WebConsole<Nes>,
    app_context: SharedAppContext,
    /// True while the debugger is open and the emulator is paused.
    debugger_paused: bool,
    /// Stateful debugger view state for disassembly window persistence.
    debugger_view_state: DebuggerViewState,
    /// Current autorun recording or playback state.
    autorun_state: Option<WasmAutorunState>,
    /// Bitmask of currently pressed buttons on controller 1 (for autorun recording).
    controller1_buttons: u8,
    /// Bitmask of currently pressed buttons on controller 2 (for autorun recording).
    controller2_buttons: u8,
    /// Pre-allocated RGBA frame buffer; reused every frame to avoid per-frame heap allocation.
    frame_rgba_buffer: Vec<u8>,
}

web_console_bindings!(WasmNes);

impl Default for WasmNes {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmNes {
    fn run_until_frame_ready(&mut self) {
        if self.debugger_paused {
            return;
        }
        self.web.core_mut().run_one_frame();
    }

    fn overscan(&self) -> (u32, u32) {
        let cfg = self.app_context.borrow();
        let config = cfg.config();
        (
            config.nes.horizontal_overscan as u32,
            config.nes.vertical_overscan as u32,
        )
    }

    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmNes {
        console_error_panic_hook::set_once();
        let app_context = Rc::new(RefCell::new(AppContext::new_with_config(Config::default())));
        WasmNes {
            web: WebConsole::new(Nes::new(app_context.clone())),
            app_context,
            debugger_paused: false,
            debugger_view_state: DebuggerViewState::default(),
            autorun_state: None,
            controller1_buttons: 0,
            controller2_buttons: 0,
            frame_rgba_buffer: Vec::new(),
        }
    }

    /// Load a ROM from raw bytes.
    #[wasm_bindgen]
    pub fn load_rom(&mut self, rom: &[u8], rom_name: &str) -> Result<(), JsValue> {
        let app_context = self.app_context.clone();
        {
            *app_context.borrow_mut().config_mut() = Config::default();
        }
        let cart = match Cartridge::load_from_file(rom, rom_name, Some(self.web.core().rom_db())) {
            Ok(cart) => cart,
            Err(err) => {
                let _ = self.web.record_load(rom_name, Err(err.to_string()));
                return Err(JsValue::from_str(&err.to_string()));
            }
        };

        let rom_timing_mode = cart.rom_timing_mode();
        let applied = app_context
            .borrow_mut()
            .config_mut()
            .apply_rom_timing_mode(rom_timing_mode);
        *self.web.core_mut() = Nes::new(app_context.clone());
        self.web.core_mut().load_cartridge(cart);
        log_hardware_selection(&app_context, applied);
        self.debugger_view_state = DebuggerViewState::default();
        let _ = self.web.record_load(rom_name, Ok(()));
        let config = app_context.borrow().config().clone();
        self.web.push_toast(emulator_timing_toast_message(
            config.nes.hardware_model.timing_mode(),
        ));
        self.web.push_toast(hardware_mode_toast_message(
            config.nes.hardware_mode,
            config.nes.hardware_model,
            config.nes.expansion_port,
            config.nes.four_score_enabled,
        ));
        web_sys::console::log_1(&JsValue::from_str("ROM loaded successfully"));
        Ok(())
    }

    /// The palette in use, as the Palette button names it ("Palette: <name>",
    /// the toast's words).
    #[wasm_bindgen]
    pub fn palette_label(&self) -> String {
        palette_toast_message(self.web.core().current_palette())
    }

    /// Reset the emulator without ejecting the cartridge.
    ///
    /// `soft_reset = true` performs a soft reset.
    /// `soft_reset = false` performs a hard reset.
    #[wasm_bindgen]
    pub fn reset(&mut self, soft_reset: bool) {
        self.web.core_mut().reset(soft_reset);
        self.debugger_view_state = DebuggerViewState::default();
    }

    /// Step the emulator until a full frame is ready and return the pixel buffer (RGB888).
    ///
    /// Returns a Uint8Array with the cropped frame after overscan removal.
    /// Width = 256 - 2*horizontal_overscan, Height = 240 - 2*vertical_overscan.
    ///
    /// When the debugger is open (`is_debugger_open()` returns true), the emulator
    /// is paused and the last rendered frame is returned without advancing.
    #[wasm_bindgen]
    pub fn render_frame(&mut self) -> Vec<u8> {
        if !self.web.rom_loaded() {
            let pixel_count = self.screen_width() as usize * self.screen_height() as usize;
            return vec![0u8; pixel_count * 3];
        }
        let (h, v) = self.overscan();
        self.run_until_frame_ready();
        self.web.core().get_screen_buffer().cropped_snapshot(h, v)
    }

    /// Step the emulator until a full frame is ready and return the pixel buffer (RGBA8888).
    ///
    /// Returns a Uint8Array with the cropped frame after overscan removal.
    /// Width = 256 - 2*horizontal_overscan, Height = 240 - 2*vertical_overscan.
    ///
    /// When the debugger is open (`is_debugger_open()` returns true), the emulator
    /// is paused and the last rendered frame is returned without advancing.
    ///
    /// # Safety
    ///
    /// The returned `Uint8Array` is a zero-copy view into `self.frame_rgba_buffer` in WASM
    /// linear memory.  The caller **must not** invoke any WASM function (which could trigger a
    /// heap growth) between receiving this value and reading from it.  In the browser render
    /// loop the view is consumed synchronously by `texSubImage2D` before the next WASM call,
    /// so this invariant is satisfied.
    #[wasm_bindgen]
    pub fn render_frame_rgba(&mut self) -> js_sys::Uint8Array {
        let (h, v) = self.overscan();
        let dst_w = (256u32 - 2 * h) as usize;
        let dst_h = (240u32 - 2 * v) as usize;
        let required = dst_w * dst_h * 4;

        if self.frame_rgba_buffer.len() != required {
            // Resize and pre-fill alpha; happens only on first call or overscan config change.
            self.frame_rgba_buffer.resize(required, 0xFF);
            for chunk in self.frame_rgba_buffer.as_chunks_mut::<4>().0 {
                chunk[3] = 0xFF;
            }
        }

        if !self.web.rom_loaded() {
            self.frame_rgba_buffer.fill(0);
            for chunk in self.frame_rgba_buffer.as_chunks_mut::<4>().0 {
                chunk[3] = 0xFF;
            }
            // SAFETY: see doc comment above.
            return unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) };
        }

        // ── Autorun pre-frame: extract pre-recorded input (borrow dropped before injection) ──
        if let Some(ref mut state) = self.autorun_state {
            state.begin_frame();
        }
        let prerecorded = if let Some(ref mut state) = self.autorun_state {
            if state.is_replaying() {
                state.next_playback_frame()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(frame) = prerecorded {
            // Borrow is released now; we can call self methods freely.
            self.inject_autorun_buttons(frame.player1, frame.player2);
        }

        self.run_until_frame_ready();

        if self.autorun_state.is_some() {
            // Autorun path: compute CRC from RGB for compatibility with existing recordings.
            let rgb = self.web.core().get_screen_buffer().cropped_snapshot(h, v);
            let screen_crc = crc32(&rgb);

            // ── Autorun post-frame: record or verify ─────────────────────────────────────────
            // Phase 1: record the frame or check the CRC; capture whether a checkpoint is needed.
            let needs_checkpoint = if let Some(ref mut state) = self.autorun_state {
                if state.should_record_frame() {
                    let p1 = self.controller1_buttons;
                    let p2 = self.controller2_buttons;
                    state.record_frame(p1, p2)
                } else {
                    state.check_playback_checkpoint(screen_crc);
                    false
                }
            } else {
                false
            };

            // Phase 2: if a checkpoint is needed, gather NES state and store it.
            if needs_checkpoint {
                let state_bytes = self.web.core().save_state().to_bytes().unwrap_or_default();
                if let Some(ref mut state) = self.autorun_state {
                    state.record_checkpoint(screen_crc, state_bytes);
                }
            }

            // Fill pre-alloc buffer from the already-computed RGB snapshot.
            Self::fill_rgba_buffer_from_rgb(&rgb, &mut self.frame_rgba_buffer);
        } else {
            // Fast path: write crop + RGB→RGBA directly into the pre-alloc buffer.
            // No intermediate Vec is allocated.
            self.web.core().get_screen_buffer().write_cropped_rgba_into(
                h,
                v,
                &mut self.frame_rgba_buffer,
            );
        }

        // SAFETY: see doc comment on this function.
        unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) }
    }

    /// Fill `out` with RGBA8888 data derived from a packed RGB888 slice.
    /// `out` is resized to `rgb.len() / 3 * 4` bytes.  Alpha is always `0xFF`.
    fn fill_rgba_buffer_from_rgb(rgb: &[u8], out: &mut Vec<u8>) {
        let pixel_count = rgb.len() / 3;
        let required = pixel_count * 4;
        if out.len() != required {
            out.resize(required, 0xFF);
        }
        for i in 0..pixel_count {
            let src = i * 3;
            let dst = i * 4;
            out[dst] = rgb[src];
            out[dst + 1] = rgb[src + 1];
            out[dst + 2] = rgb[src + 2];
            out[dst + 3] = 0xFF;
        }
    }

    /// Inject controller buttons directly into the NES without affecting tracking bitmasks.
    fn inject_autorun_buttons(&mut self, controller1: u8, controller2: u8) {
        for bit in 0..8u8 {
            let btn = match bit {
                0 => Button::A,
                1 => Button::B,
                2 => Button::Select,
                3 => Button::Start,
                4 => Button::Up,
                5 => Button::Down,
                6 => Button::Left,
                _ => Button::Right,
            };
            self.web
                .core_mut()
                .set_button(1, btn, controller1 & (1 << bit) != 0);
            self.web
                .core_mut()
                .set_button(2, btn, controller2 & (1 << bit) != 0);
        }
    }

    /// Start autorun recording mode.
    ///
    /// Call before `load_rom`.  Every subsequent frame rendered by `render_frame_rgba`
    /// will be recorded.  Retrieve the recording with `stop_autorun`.
    #[wasm_bindgen]
    pub fn start_autorun_recording(&mut self) {
        self.autorun_state = Some(WasmAutorunState::new_recording());
    }

    /// Load an autorun file for playback (or extend-recording).
    ///
    /// # Arguments
    /// * `bytes`          – JSON-serialized AutorunFile bytes.
    /// * `checkpoint_idx` – 0-based checkpoint to seek to, or -1 for "from beginning".
    /// * `extend`         – `true` to play back and then continue recording.
    ///
    /// Returns the save-state bytes that the caller must restore before running the
    /// first frame.  Returns an empty slice when no restore is needed.
    #[wasm_bindgen]
    pub fn load_autorun_playback(
        &mut self,
        bytes: &[u8],
        checkpoint_idx: i32,
        extend: bool,
    ) -> Result<Vec<u8>, JsValue> {
        let cp_idx = if checkpoint_idx < 0 {
            None
        } else {
            Some(checkpoint_idx as u32)
        };
        let (state, pending) = WasmAutorunState::new_playback(bytes, cp_idx, extend)
            .map_err(|e| JsValue::from_str(&e))?;
        self.autorun_state = Some(state);
        Ok(pending.unwrap_or_default())
    }

    /// Finalize autorun recording and return the serialized file bytes.
    ///
    /// Appends a final checkpoint with the current screen CRC and emulator state,
    /// then clears the autorun state.  The returned bytes can be offered to the user
    /// as a browser download.
    ///
    /// Returns an empty `Vec` if no recording is active.
    #[wasm_bindgen]
    pub fn stop_autorun(&mut self) -> Vec<u8> {
        if self
            .autorun_state
            .as_ref()
            .map(|s| !s.is_recording())
            .unwrap_or(true)
        {
            self.autorun_state = None;
            return Vec::new();
        }
        // Compute screen CRC and save state before borrowing autorun_state mutably.
        let screen_crc = {
            let (h, v) = self.overscan();
            let rgb = self.web.core().get_screen_buffer().cropped_snapshot(h, v);
            crc32(&rgb)
        };
        let save_state_bytes = self.web.core().save_state().to_bytes().unwrap_or_default();
        let bytes = if let Some(ref mut state) = self.autorun_state {
            state.finalize_recording(screen_crc, save_state_bytes)
        } else {
            Vec::new()
        };
        self.autorun_state = None;
        bytes
    }

    /// Clear any active autorun state without finalizing a recording.
    #[wasm_bindgen]
    pub fn clear_autorun(&mut self) {
        self.autorun_state = None;
    }

    /// Returns `true` if an autorun (recording or playback) is currently active.
    #[wasm_bindgen]
    pub fn is_autorun_active(&self) -> bool {
        self.autorun_state.is_some()
    }

    /// Returns `true` if the emulator is currently recording an autorun.
    #[wasm_bindgen]
    pub fn autorun_is_recording(&self) -> bool {
        self.autorun_state
            .as_ref()
            .map(|s| s.is_recording())
            .unwrap_or(false)
    }

    /// Returns `true` if the emulator is currently playing back an autorun.
    #[wasm_bindgen]
    pub fn autorun_is_playback(&self) -> bool {
        self.autorun_state
            .as_ref()
            .map(|s| s.is_playback())
            .unwrap_or(false)
    }

    /// Returns `true` when pure playback has exhausted all recorded frames.
    ///
    /// The JavaScript layer should call this after each `render_frame_rgba` and
    /// stop emulation when it returns `true`.
    #[wasm_bindgen]
    pub fn autorun_playback_finished(&self) -> bool {
        self.autorun_state
            .as_ref()
            .map(|s| s.is_playback_finished())
            .unwrap_or(false)
    }

    /// Returns the current recording frame index (0 when not recording).
    ///
    /// Used by the web frontend to display a "REC : MM:SS" overlay.
    #[wasm_bindgen]
    pub fn autorun_recording_frame_count(&self) -> u32 {
        self.autorun_state
            .as_ref()
            .filter(|s| s.is_recording())
            .map(|s| s.current_frame_index() as u32)
            .unwrap_or(0)
    }

    /// Returns `true` while the run's own input is being played: pure playback, or an
    /// extend still inside the recorded part. The web Record chip says Replaying exactly then.
    #[wasm_bindgen]
    pub fn autorun_is_replaying(&self) -> bool {
        self.autorun_state
            .as_ref()
            .map(|s| s.is_replaying())
            .unwrap_or(false)
    }

    /// Frames of the run played or recorded so far, in any mode (0 with no run).
    #[wasm_bindgen]
    pub fn autorun_frame_index(&self) -> u32 {
        self.autorun_state
            .as_ref()
            .map(|s| s.current_frame_index() as u32)
            .unwrap_or(0)
    }

    /// The run's length in frames: what was recorded so far, or the loaded run's length.
    #[wasm_bindgen]
    pub fn autorun_total_frames(&self) -> u32 {
        self.autorun_state
            .as_ref()
            .map(|s| s.total_frames() as u32)
            .unwrap_or(0)
    }

    /// Returns the display width in pixels after overscan removal.
    #[wasm_bindgen]
    pub fn screen_width(&self) -> u32 {
        let (h, _) = self.overscan();
        256 - 2 * h
    }

    /// Returns the display height in pixels after overscan removal.
    #[wasm_bindgen]
    pub fn screen_height(&self) -> u32 {
        let (_, v) = self.overscan();
        240 - 2 * v
    }

    /// Set button state for a controller.
    ///
    /// # Arguments
    /// * `controller` - Controller number (1-4 when Four Score is enabled, otherwise 1-2)
    /// * `button` - Button number (0=A, 1=B, 2=Select, 3=Start, 4=Up, 5=Down, 6=Left, 7=Right)
    /// * `pressed` - true if pressed, false if released
    #[wasm_bindgen]
    pub fn set_button(&mut self, controller: u8, button: u8, pressed: bool) {
        let nes_button = match button {
            0 => Button::A,
            1 => Button::B,
            2 => Button::Select,
            3 => Button::Start,
            4 => Button::Up,
            5 => Button::Down,
            6 => Button::Left,
            7 => Button::Right,
            _ => return, // Invalid button, ignore
        };
        self.web
            .core_mut()
            .set_button(controller, nes_button, pressed);

        // Track button state bitmask for autorun recording
        let bitmask = match controller {
            1 => &mut self.controller1_buttons,
            2 => &mut self.controller2_buttons,
            _ => return,
        };
        if pressed {
            *bitmask |= 1 << button;
        } else {
            *bitmask &= !(1 << button);
        }
    }

    /// Insert a coin into VS System coin slot 0 or 1: the coin line pulses for four
    /// frames however long the key is held (see `Bus::insert_vs_coin`).
    #[wasm_bindgen]
    pub fn insert_vs_coin(&mut self, slot: u8) {
        self.web.core().insert_vs_coin(slot);
    }

    /// Set SNES button state for a controller.
    ///
    /// # Arguments
    /// * `controller` - Controller number (1-2)
    /// * `button` - SNES button number
    ///   (0=B, 1=Y, 2=Select, 3=Start, 4=Up, 5=Down, 6=Left, 7=Right, 8=A, 9=X, 10=L, 11=R)
    /// * `pressed` - true if pressed, false if released
    ///
    /// # Returns
    /// `true` if the active controller on the port supports SNES button input,
    /// `false` otherwise.
    #[wasm_bindgen]
    pub fn set_snes_button(&mut self, controller: u8, button: u8, pressed: bool) -> bool {
        let snes_button = match button {
            0 => SnesButton::B,
            1 => SnesButton::Y,
            2 => SnesButton::Select,
            3 => SnesButton::Start,
            4 => SnesButton::Up,
            5 => SnesButton::Down,
            6 => SnesButton::Left,
            7 => SnesButton::Right,
            8 => SnesButton::A,
            9 => SnesButton::X,
            10 => SnesButton::L,
            11 => SnesButton::R,
            _ => return false,
        };

        self.web
            .core_mut()
            .set_snes_button(controller, snes_button, pressed)
    }

    #[wasm_bindgen]
    pub fn is_four_score_enabled(&self) -> bool {
        self.web
            .core()
            .app_context()
            .borrow()
            .config()
            .nes
            .four_score_enabled
    }

    /// Set the controller type for a port.
    ///
    /// # Arguments
    /// * `port` - Controller port (1 or 2)
    /// * `controller_type` - "joypad" or "arkanoid"
    #[wasm_bindgen]
    pub fn set_controller_type(&mut self, port: u8, controller_type: &str) -> Result<(), JsValue> {
        let controller_type = ControllerType::parse(controller_type)
            .ok_or_else(|| JsValue::from_str("invalid controller type"))?;
        self.web
            .core()
            .bus()
            .borrow_mut()
            .set_controller_type(port, controller_type);
        Ok(())
    }

    /// Set the hardware mode: "nes-ntsc", "nes-pal", or "famicom".
    ///
    /// This updates the configuration and controller modes only; it does not
    /// retroactively change the timing or PPU behavior of the currently
    /// running emulator instance. The new hardware mode will take effect
    /// on the next ROM load or emulator reset that re-initializes the core.
    #[wasm_bindgen]
    pub fn set_hardware_mode(&mut self, mode: &str) -> Result<(), JsValue> {
        let app_context = self.app_context.clone();
        {
            let mut ctx = app_context.borrow_mut();
            ctx.config_mut()
                .nes
                .apply_hardware_value(mode)
                .map_err(|e| JsValue::from_str(&e))?;
        }
        self.web
            .core()
            .bus()
            .borrow_mut()
            .sync_controller_modes_from_config();

        // Inform the frontend that the hardware mode was updated in the
        // configuration, and that it will apply on the next ROM load.
        {
            let config = app_context.borrow().config().clone();
            self.web.push_toast(hardware_mode_toast_message(
                config.nes.hardware_mode,
                config.nes.hardware_model,
                config.nes.expansion_port,
                config.nes.four_score_enabled,
            ));
        }

        Ok(())
    }

    /// Set the expansion port: "none", "famicom-four-players", "arkanoid", "zapper", or "power-pad".
    #[wasm_bindgen]
    pub fn set_expansion_port(&mut self, port: &str) -> Result<(), JsValue> {
        let app_context = self.app_context.clone();
        {
            let mut ctx = app_context.borrow_mut();
            ctx.config_mut()
                .nes
                .apply_expansion_port_value(port)
                .map_err(|e| JsValue::from_str(&e))?;
        }
        self.web
            .core()
            .bus()
            .borrow_mut()
            .sync_controller_modes_from_config();
        Ok(())
    }

    /// Get the current hardware mode as a string.
    #[wasm_bindgen]
    pub fn get_hardware_mode(&self) -> String {
        let config = self.app_context.borrow().config().clone();
        match config.nes.hardware_mode {
            crate::nes::console::HardwareMode::Nes => {
                config.nes.hardware_model.as_str().to_string()
            }
            crate::nes::console::HardwareMode::Famicom => "famicom".to_string(),
        }
    }

    /// Get the current expansion port as a string.
    #[wasm_bindgen]
    pub fn get_expansion_port(&self) -> String {
        match self.app_context.borrow().config().nes.expansion_port {
            crate::nes::console::ExpansionPort::None => "none".to_string(),
            crate::nes::console::ExpansionPort::FamicomFourPlayers => {
                "famicom-four-players".to_string()
            }
            crate::nes::console::ExpansionPort::ArkanoidFamicom => "arkanoid".to_string(),
            crate::nes::console::ExpansionPort::ZapperFamicom => "zapper".to_string(),
            crate::nes::console::ExpansionPort::PowerPadFamicom => "power-pad".to_string(),
            crate::nes::console::ExpansionPort::VsSystem => "vs-system".to_string(),
            crate::nes::console::ExpansionPort::Playchoice10 => "playchoice10".to_string(),
        }
    }

    /// Check if mouse-emulated controller input is enabled on a port.
    /// Returns true if a mouse-emulated controller is active on the specified port.
    /// This is used by the JavaScript frontend to determine whether to suppress joypad input for that port.
    #[wasm_bindgen]
    pub fn is_mouse_emulated_controller(&self, port: u8) -> bool {
        self.web.core().controller_input_type(port)
            == Some(crate::nes::input::ControllerInput::Mouse)
    }

    /// Check if a Super NES mouse is active on a specific port.
    #[wasm_bindgen]
    pub fn is_snes_mouse_active(&self, port: u8) -> bool {
        (1..=2).contains(&port) && self.web.core().has_snes_mouse()
    }

    /// Check if the expansion port has a mouse-controlled device (e.g. Famicom Arkanoid).
    #[wasm_bindgen]
    pub fn has_expansion_mouse_controller(&self) -> bool {
        self.web.core().has_expansion_mouse_controller()
    }

    /// Check if a Zapper light gun is active on the specified port.
    /// Returns true if a Zapper is connected to the port.
    /// This is used by the JavaScript frontend to show/hide the crosshair cursor.
    #[wasm_bindgen]
    pub fn is_zapper_active(&self, port: u8) -> bool {
        self.web.core().is_zapper_active(port)
    }

    /// Set the mouse X position for any mouse-emulated controller.
    ///
    /// # Arguments
    /// * `position` - The mouse-emulated controller position value (0..=255)
    #[wasm_bindgen]
    pub fn set_mouse_x_position(&mut self, position: u8) {
        self.web.core_mut().set_mouse_x_position(position);
    }

    /// Set the mouse Y position for any mouse-emulated controller.
    ///
    /// The NES has 240 visible scanlines, so the meaningful Y range on screen is 0..=239.
    /// Values in this range will be within the visible area; values >= 240 are forwarded
    /// to the backend but are outside the visible region and will not cause the Zapper
    /// to detect light.
    ///
    /// # Arguments
    /// * `position` - The mouse-emulated controller position value (useful range 0..=239)
    #[wasm_bindgen]
    pub fn set_mouse_y_position(&mut self, position: u8) {
        self.web.core_mut().set_mouse_y_position(position);
    }

    /// Set the mouse left button state for any mouse-emulated controller.
    ///
    /// # Arguments
    /// * `pressed` - true if pressed, false if released
    #[wasm_bindgen]
    pub fn set_mouse_left_button(&mut self, pressed: bool) {
        self.web.core_mut().set_mouse_left_button(pressed);
    }

    /// Set the mouse right button state for any mouse-emulated controller.
    #[wasm_bindgen]
    pub fn set_mouse_right_button(&mut self, pressed: bool) {
        self.web.core_mut().set_mouse_right_button(pressed);
    }

    /// Get the nominal TV-system refresh rate in Hz for the loaded ROM or system default (if not ROM loaded).
    #[wasm_bindgen]
    pub fn frame_rate_hz(&self) -> f64 {
        self.web
            .core()
            .app_context()
            .borrow()
            .config()
            .nes
            .hardware_model
            .timing_mode()
            .frame_rate_hz()
    }

    /// Serialize the current emulator state to JSON bytes.
    #[wasm_bindgen]
    pub fn save_state_bytes(&self) -> Vec<u8> {
        self.web.core().save_state().to_bytes().unwrap_or_default()
    }

    /// Load a previously saved emulator state from JSON bytes.
    #[wasm_bindgen]
    pub fn load_state_bytes(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        let state = SaveState::from_bytes(bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.web
            .core_mut()
            .load_state(&state)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    // --- Debugger API ---

    /// Returns true if the debugger is currently open (emulator paused).
    #[wasm_bindgen]
    pub fn is_debugger_open(&self) -> bool {
        self.debugger_paused
    }

    /// Open the debugger: pause the emulator.
    #[wasm_bindgen]
    pub fn debugger_open(&mut self) {
        self.web.core_mut().set_cpu_trace_enabled(true);
        self.debugger_paused = true;
    }

    /// Continue execution: close the debugger and resume the emulator.
    #[wasm_bindgen]
    pub fn debugger_continue(&mut self) {
        self.web.core_mut().set_cpu_trace_enabled(false);
        self.debugger_paused = false;
    }

    /// Step into: execute one CPU instruction and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_step_into(&mut self) {
        self.debugger_paused = true;
        self.web.core_mut().run_cpu_tick();
    }

    /// Step over: like step into, but treats JSR as a single unit (runs until the return address).
    #[wasm_bindgen]
    pub fn debugger_step_over(&mut self) {
        self.debugger_paused = true;
        step_over_instruction(self.web.core_mut());
    }

    /// Run until the next frame boundary is crossed and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_next_frame(&mut self) {
        self.debugger_paused = true;
        self.web.core_mut().run_to_next_frame();
    }

    /// Run until the scanline changes and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_next_scanline(&mut self) {
        self.debugger_paused = true;
        self.web.core_mut().run_to_next_scanline();
    }

    /// Run until the next NMI handler entry and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_nmi(&mut self) {
        self.debugger_paused = true;
        self.web
            .core_mut()
            .run_to_interrupt_entry(0xFFFA, crate::nes::cpu::InterruptKind::Nmi);
    }

    /// Run until the next IRQ handler entry and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_irq(&mut self) {
        self.debugger_paused = true;
        self.web
            .core_mut()
            .run_to_interrupt_entry(0xFFFE, crate::nes::cpu::InterruptKind::Irq);
    }

    /// Returns the current CPU program counter value (useful for testing step behaviour).
    #[wasm_bindgen]
    pub fn debugger_cpu_pc(&self) -> u16 {
        self.web.core().cpu_ref().pc()
    }

    /// Take a snapshot of the current CPU/PPU/APU state and return it as a JSON string.
    ///
    /// Fields: `pc`, `a`, `x`, `y`, `sp`, `p`, `cycles`, `scanline`, `pixel`,
    /// `frame_count`, `interrupt` (null | "nmi" | "irq"),
    /// `nmi_vector`, `reset_vector`, `irq_vector`,
    /// `prg_hexdump_base`, `prg_hexdump_bytes`, `oam` (256-element array).
    #[wasm_bindgen]
    pub fn debugger_snapshot_json(&mut self) -> String {
        let snap = self.debugger_view_state.snapshot(self.web.core());
        serialize_debugger_snapshot_json(&snap)
    }

    /// Move the PRG-ROM hexdump base 16 bytes backward.
    #[wasm_bindgen]
    pub fn debugger_hexdump_prev_16(&mut self) {
        let visible_base = self
            .debugger_view_state
            .snapshot(self.web.core())
            .prg_hexdump_base;
        self.debugger_view_state
            .nudge_prg_hexdump_base_by_bytes_from(visible_base, -16);
    }

    /// Move the PRG-ROM hexdump base 16 bytes forward.
    #[wasm_bindgen]
    pub fn debugger_hexdump_next_16(&mut self) {
        let visible_base = self
            .debugger_view_state
            .snapshot(self.web.core())
            .prg_hexdump_base;
        self.debugger_view_state
            .nudge_prg_hexdump_base_by_bytes_from(visible_base, 16);
    }

    /// Jump the PRG-ROM hexdump to a specific base address.
    #[wasm_bindgen]
    pub fn debugger_hexdump_set_base(&mut self, base: u16) {
        self.debugger_view_state.set_prg_hexdump_base(base);
    }

    /// Add a CPU memory address to the debugger watch list.
    #[wasm_bindgen]
    pub fn debugger_watch_add(&mut self, address: u16) {
        self.debugger_view_state.add_watch_address(address);
    }

    /// Remove a watch entry by index.
    #[wasm_bindgen]
    pub fn debugger_watch_remove(&mut self, index: usize) {
        self.debugger_view_state.remove_watch_address(index);
    }

    /// Update a watch entry address by index.
    #[wasm_bindgen]
    pub fn debugger_watch_update(&mut self, index: usize, address: u16) {
        self.debugger_view_state
            .update_watch_address(index, address);
    }

    /// Returns a JSON array of disassembly lines around the current PC.
    ///
    /// Each element is `{"addr":<u16>,"bytes":[<u8>...],"text":"<str>","is_current":<bool>}`.
    #[wasm_bindgen]
    pub fn debugger_disasm_json(&mut self) -> String {
        let snap = self.debugger_view_state.snapshot(self.web.core());
        let mut json = String::from('[');
        for (i, line) in snap.cpu_disasm.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&disasm_line_to_json_object(
                line.addr,
                &line.bytes,
                &line.text,
                line.is_current,
            ));
        }
        json.push(']');
        json
    }

    /// Returns true if the PPU viewer is currently visible inside the debugger.
    #[wasm_bindgen]
    pub fn debugger_is_ppu_viewer_open(&self) -> bool {
        self.debugger_view_state.is_ppu_viewer_visible()
    }

    /// Toggle PPU viewer visibility in the debugger.
    #[wasm_bindgen]
    pub fn debugger_toggle_ppu_viewer(&mut self) {
        self.debugger_view_state.toggle_ppu_viewer();
    }

    fn ppu_viewer_snapshot(&self) -> PpuViewerSnapshot {
        PpuViewerSnapshot::from_nes(self.web.core())
    }

    /// Returns the PPU pattern table viewer image as RGBA bytes.
    #[wasm_bindgen]
    pub fn debugger_ppu_pattern_tables_rgba(&mut self) -> Vec<u8> {
        let snapshot = self.ppu_viewer_snapshot();
        render_pattern_tables_rgba(&snapshot.chr, &snapshot.palette, snapshot.system_palette)
    }

    /// Returns the PPU nametable viewer image as RGBA bytes.
    #[wasm_bindgen]
    pub fn debugger_ppu_nametables_rgba(&mut self) -> Vec<u8> {
        let snapshot = self.ppu_viewer_snapshot();
        render_nametables_rgba(
            &snapshot.chr,
            &snapshot.nametables,
            &snapshot.palette,
            snapshot.bg_pattern_table,
            snapshot.system_palette,
        )
    }

    /// Returns PPU scroll in nametable space as JSON: {"scroll_x":<u16>,"scroll_y":<u16>}.
    #[wasm_bindgen]
    pub fn debugger_ppu_scroll_json(&mut self) -> String {
        let snapshot = self.ppu_viewer_snapshot();
        format!(
            r#"{{"scroll_x":{},"scroll_y":{}}}"#,
            snapshot.scroll.0, snapshot.scroll.1
        )
    }

    // --- End Debugger API ---

    #[cfg(test)]
    #[wasm_bindgen]
    pub fn push_audio_sample_for_test(&mut self, sample: f32) {
        self.web
            .core()
            .apu()
            .borrow_mut()
            .push_sample_for_test(sample);
    }
}

/// Returns the JSON representation of an `Option<InterruptKind>` value.
///
/// Produces `null`, `"nmi"`, or `"irq"` — ready to embed verbatim in a JSON string.
fn interrupt_to_json_str(interrupt: Option<crate::nes::cpu::InterruptKind>) -> &'static str {
    use crate::nes::cpu::InterruptKind;
    match interrupt {
        None => "null",
        Some(InterruptKind::Nmi) => "\"nmi\"",
        Some(InterruptKind::Irq) => "\"irq\"",
    }
}

/// Serialises the CPU register state from a [`DebuggerSnapshot`] to a JSON object string
/// without pulling in serde.
///
/// The snapshot is accepted (rather than the inner `cpu_regs` directly) because
/// `CpuRegsSnapshot` is a private type.
fn serialize_debugger_snapshot_json(snap: &crate::nes::debugging::DebuggerSnapshot) -> String {
    let r = snap.cpu_regs;
    let interrupt = interrupt_to_json_str(r.interrupt);
    let prg_hexdump_bytes = bytes_to_json_array(&snap.prg_hexdump_bytes);
    let oam = bytes_to_json_array(&snap.oam);
    let watch_values = watch_values_to_json_array(snap);
    let recent_trace = recent_trace_to_json_array(snap);
    format!(
        r#"{{"pc":{pc},"a":{a},"x":{x},"y":{y},"sp":{sp},"p":{p},"cycles":{cycles},"scanline":{scanline},"pixel":{pixel},"frame_count":{frame_count},"interrupt":{interrupt},"nmi_vector":{nmi_vector},"reset_vector":{reset_vector},"irq_vector":{irq_vector},"prg_hexdump_base":{prg_hexdump_base},"prg_hexdump_bytes":{prg_hexdump_bytes},"oam":{oam},"watch_values":{watch_values},"recent_trace":{recent_trace}}}"#,
        pc = r.pc,
        a = r.a,
        x = r.x,
        y = r.y,
        sp = r.sp,
        p = r.p,
        cycles = r.cycles,
        scanline = r.scanline,
        pixel = r.pixel,
        frame_count = r.frame_count,
        interrupt = interrupt,
        nmi_vector = r.nmi_vector,
        reset_vector = r.reset_vector,
        irq_vector = r.irq_vector,
        prg_hexdump_base = snap.prg_hexdump_base,
        prg_hexdump_bytes = prg_hexdump_bytes,
        oam = oam,
        watch_values = watch_values,
        recent_trace = recent_trace,
    )
}

fn watch_values_to_json_array(snap: &crate::nes::debugging::DebuggerSnapshot) -> String {
    let mut json = String::from("[");
    for (index, entry) in snap.watch_values.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&format!(
            r#"{{"address":{},"value":{}}}"#,
            entry.address, entry.value
        ));
    }
    json.push(']');
    json
}

fn recent_trace_to_json_array(snap: &crate::nes::debugging::DebuggerSnapshot) -> String {
    let mut json = String::from("[");
    for (index, entry) in snap.recent_trace.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&format!(
            r#"{{"addr":{},"bytes":{},"text":"{}"}}"#,
            entry.addr,
            bytes_to_json_array(&entry.bytes),
            entry.text.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    json.push(']');
    json
}

/// Formats a byte slice as a JSON array string, e.g. `[1,2,3]`.
fn bytes_to_json_array(bytes: &[u8]) -> String {
    let mut b = String::from('[');
    for (j, byte) in bytes.iter().enumerate() {
        if j > 0 {
            b.push(',');
        }
        b.push_str(&byte.to_string());
    }
    b.push(']');
    b
}

/// Formats one disassembly line as a JSON object string.
fn disasm_line_to_json_object(addr: u16, bytes: &[u8], text: &str, is_current: bool) -> String {
    let bytes_json = bytes_to_json_array(bytes);
    let escaped_text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"{{"addr":{},"bytes":{},"text":"{}","is_current":{}}}"#,
        addr, bytes_json, escaped_text, is_current
    )
}

/// Every supported ROM extension paired with the web console that runs it, as
/// `[extension, consoleKind]` arrays in the order players read them: the web
/// page's copy of `platform::rom_extensions::ROM_EXTENSIONS`.
#[wasm_bindgen]
pub fn rom_extension_table() -> js_sys::Array {
    ROM_EXTENSIONS
        .iter()
        .map(|&(extension, platform)| {
            let key = console_key(platform.system_type());
            js_sys::Array::of2(&JsValue::from_str(extension), &JsValue::from_str(key))
        })
        .collect()
}

/// One row of the shared key table as the web page applies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebKeyBinding {
    /// The lower-cased `KeyboardEvent.key` the page matches.
    pub key: &'static str,
    /// The web console kind: `nes`, `gb`, `gba` or `snes`.
    pub console: &'static str,
    /// `pad`, `snesPad`, `vsCoin`, `scopeTurbo` or `scopePause`.
    pub input: &'static str,
    /// The keyboard player, 1 or 2.
    pub player: u8,
    /// The button id the wasm setter for `input` takes, or 0 for an input without one.
    pub button: u8,
}

/// The web rows of `platform::key_bindings::KEY_BINDINGS`, in the order the page tries them.
/// An input the page cannot apply (a Power Pad, the Vs. service button) has no name here,
/// so declaring such a row for the web leaves it out, and a test goes red.
pub fn web_key_binding_rows() -> Vec<WebKeyBinding> {
    use crate::platform::key_bindings::{Input, Player, Shell, bindings_of};
    bindings_of(Shell::Web)
        .filter_map(|b| {
            let player = |p| if p == Player::One { 1 } else { 2 };
            let (input, player, button) = match b.input {
                Input::Pad(p, button) => ("pad", player(p), button.id()),
                Input::SnesPadOnNes(p, button) => {
                    ("snesPad", player(p), button.on_nes_snes_pad() as u8)
                }
                Input::VsCoin => ("vsCoin", 1, 0),
                Input::SuperScopeTurbo => ("scopeTurbo", 1, 0),
                Input::SuperScopePause => ("scopePause", 1, 0),
                Input::PowerPad(..) | Input::VsService => return None,
            };
            Some(WebKeyBinding {
                key: b.key.web_key(),
                console: console_key(b.console),
                input,
                player,
                button,
            })
        })
        .collect()
}

/// Every keyboard binding of the web shell, as `{key, console, input, player, button}`
/// objects: the page's copy of `platform::key_bindings::KEY_BINDINGS`.
#[wasm_bindgen]
pub fn key_binding_table() -> js_sys::Array {
    web_key_binding_rows()
        .into_iter()
        .map(|row| {
            let object = js_sys::Object::new();
            let set = |name: &str, value: JsValue| {
                js_sys::Reflect::set(&object, &JsValue::from_str(name), &value)
                    .expect("setting a field on a fresh object");
            };
            set("key", JsValue::from_str(row.key));
            set("console", JsValue::from_str(row.console));
            set("input", JsValue::from_str(row.input));
            set("player", JsValue::from(row.player));
            set("button", JsValue::from(row.button));
            JsValue::from(object)
        })
        .collect()
}

#[wasm_bindgen]
pub fn gamepad_init_toast_message(gamepads_enabled: bool, detected_controllers: usize) -> String {
    shared_gamepad_init_toast_message(gamepads_enabled, detected_controllers)
}

/// Execute a single step-over operation on the NES CPU.
///
/// If the current instruction is a JSR ($20), runs until the instruction at
/// the return address (PC + 3) is reached; otherwise executes one CPU tick.
fn step_over_instruction(nes: &mut Nes) {
    const JSR_OPCODE: u8 = 0x20;
    const MAX_STEPS: usize = 1_000_000;

    let pc = nes.cpu_ref().pc();
    let opcode = nes.bus().borrow().read_cpu_for_debugger(pc);

    if opcode == JSR_OPCODE {
        let next_pc = pc.wrapping_add(3);
        nes.run_cpu_tick(); // enter the subroutine
        for _ in 0..MAX_STEPS {
            if nes.cpu_ref().pc() == next_pc || nes.cpu_ref().is_halted() {
                break;
            }
            nes.run_cpu_tick();
        }
    } else {
        nes.run_cpu_tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::debugging::snapshot;
    use crate::platform::app_context::AppContext;

    // ── The shared key table (nr-tlf) ─────────────────────────────────────────

    use crate::platform::key_bindings::{Shell, bindings_of};

    fn row(key: &str, console: &str, input: &str) -> Vec<WebKeyBinding> {
        web_key_binding_rows()
            .into_iter()
            .filter(|r| r.key == key && r.console == console && r.input == input)
            .collect()
    }

    /// A row the web shell cannot apply would be a binding missing on the web with nothing
    /// red to say so: every web row must have an input the page handles.
    #[test]
    fn every_web_row_reaches_the_page() {
        assert_eq!(
            web_key_binding_rows().len(),
            bindings_of(Shell::Web).count()
        );
    }

    #[test]
    fn web_rows_carry_the_id_their_wasm_setter_takes() {
        // WasmNes::set_button and the GB/GBA/SNES set_button take platform ids.
        assert_eq!(row("w", "nes", "pad")[0].button, 4);
        assert_eq!(row("y", "snes", "pad")[0].button, 10); // X
        assert_eq!(row("b", "gba", "pad")[0].button, 9); // R
        // WasmNes::set_snes_button takes its own order: 0=B, 1=Y, …, 8=A, 9=X, 10=L, 11=R.
        assert_eq!(row("r", "nes", "snesPad")[0].button, 0); // B
        assert_eq!(row("t", "nes", "snesPad")[0].button, 8); // A
        assert_eq!(row("q", "nes", "snesPad")[0].button, 10); // L
    }

    #[test]
    fn web_rows_keep_the_order_a_shell_tries_them() {
        let w: Vec<_> = web_key_binding_rows()
            .into_iter()
            .filter(|r| r.key == "w" && r.console == "nes")
            .map(|r| r.input)
            .collect();
        assert_eq!(w, ["snesPad", "pad"]);
        assert_eq!(row("6", "nes", "vsCoin").len(), 1);
        assert_eq!(row("i", "snes", "pad")[0].player, 2);
        assert_eq!(row("4", "snes", "scopeTurbo").len(), 1);
        assert_eq!(row("5", "snes", "scopePause").len(), 1);
    }

    // ── The Keys and controls panel against the key table (nr-ubcv) ──────────────

    /// The text of the file whose `playerKeyBindings` the web Keys and controls panel prints.
    /// Read at run time, not embedded: the file is not part of the published crate.
    fn consoles_ts() -> String {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web/src/console/consoles.ts");
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
    }

    /// Where the panel's strings and `key_binding_table()` disagree, one line per difference;
    /// empty when they agree. Only joypad (`pad`) rows are compared: they are what the panel
    /// lists. A panel line or console entry this cannot read is a difference too, so a
    /// reshaped consoles.ts fails here instead of passing with nothing compared.
    fn panel_mismatches(source: &str, rows: &[WebKeyBinding]) -> Vec<String> {
        // Indexed by `PadButton::id()`.
        const BUTTONS: [&str; 12] = [
            "A", "B", "Select", "Start", "Up", "Down", "Left", "Right", "L", "R", "X", "Y",
        ];
        // `W/A/S/D: D-Pad` names up, left, down and right, in that order.
        const D_PAD: [u8; 4] = [4, 6, 5, 7];
        let strings: std::collections::HashMap<&str, String> = source
            .lines()
            .filter_map(|line| {
                let (name, value) = line.strip_prefix("const ")?.split_once(" = \"")?;
                Some((name, value.strip_suffix("\";")?.replace("\\n", "\n")))
            })
            .collect();
        let mut out = Vec::new();
        for console in ["nes", "gb", "gba", "snes"] {
            let header = format!("    {console}: {{");
            let names: Vec<&str> = source
                .lines()
                .skip_while(|line| *line != header)
                .take_while(|line| *line != "    },")
                .find_map(|line| {
                    line.trim()
                        .strip_prefix("playerKeyBindings: [")?
                        .strip_suffix("],")
                })
                .map(|list| list.split(", ").collect())
                .unwrap_or_default();
            if names.is_empty() {
                out.push(format!(
                    "{console}: cannot find playerKeyBindings on one line in its block of consoles.ts"
                ));
                continue;
            }
            let players = rows
                .iter()
                .filter(|r| r.console == console && r.input == "pad")
                .map(|r| r.player as usize)
                .max()
                .unwrap_or(0);
            if names.len() != players {
                out.push(format!(
                    "{console}: the panel lists {} player(s), but key_binding_table() binds \
                     joypad keys for {players}",
                    names.len()
                ));
            }
            for (index, name) in names.iter().enumerate() {
                let who = format!("{console} player {}", index + 1);
                let Some(text) = strings.get(name) else {
                    out.push(format!("{who}: cannot find the panel string `{name}`"));
                    continue;
                };
                let bound: Vec<(&str, u8)> = rows
                    .iter()
                    .filter(|r| {
                        r.console == console && r.input == "pad" && r.player as usize == index + 1
                    })
                    .map(|r| (r.key, r.button))
                    .collect();
                let mut shown: Vec<(String, u8)> = Vec::new();
                for line in text.lines() {
                    let pairs: Option<Vec<(String, u8)>> =
                        line.split_once(": ").and_then(|(keys, button)| {
                            let keys: Vec<String> =
                                keys.split('/').map(str::to_lowercase).collect();
                            if button == "D-Pad" && keys.len() == 4 {
                                Some(keys.into_iter().zip(D_PAD).collect())
                            } else {
                                let id = BUTTONS.iter().position(|b| *b == button)? as u8;
                                (keys.len() == 1).then(|| vec![(keys[0].clone(), id)])
                            }
                        });
                    let Some(pairs) = pairs else {
                        out.push(format!("{who}: cannot read the panel line `{line}`"));
                        continue;
                    };
                    for (key, id) in pairs {
                        if !bound.contains(&(key.as_str(), id)) {
                            let actual: Vec<&str> = bound
                                .iter()
                                .filter(|(k, _)| *k == key)
                                .map(|(_, b)| BUTTONS[*b as usize])
                                .collect();
                            let does = if actual.is_empty() {
                                "binds nothing to it".to_string()
                            } else {
                                format!("binds it to {}", actual.join(", "))
                            };
                            out.push(format!(
                                "{who}: the panel shows `{line}` for key {key}, but \
                                 key_binding_table() {does}"
                            ));
                        }
                        shown.push((key, id));
                    }
                }
                for (key, id) in bound {
                    if !shown.iter().any(|(k, i)| k == key && *i == id) {
                        let button = BUTTONS[id as usize];
                        out.push(format!(
                            "{who}: key_binding_table() binds key {key} to {button}, but the \
                             panel does not show `{}: {button}`",
                            key.to_uppercase()
                        ));
                    }
                }
            }
        }
        out
    }

    /// The panel and the keys the page applies are written in two places; this keeps them
    /// in step. A change on one side only lands here, naming what differs.
    #[test]
    fn the_keys_panel_matches_the_core_key_table() {
        let mismatches = panel_mismatches(&consoles_ts(), &web_key_binding_rows());
        assert!(
            mismatches.is_empty(),
            "web/src/console/consoles.ts (the Keys and controls panel) and \
             platform::key_bindings (what key_binding_table() gives the page) disagree:\n{}",
            mismatches.join("\n")
        );
    }

    #[test]
    fn a_panel_key_changed_only_in_consoles_ts_is_named() {
        let source = consoles_ts();
        let doctored = source.replacen("R: A\\nT: B", "R: B\\nT: A", 1);
        assert_ne!(doctored, source, "the NES player 1 string moved");
        let report = panel_mismatches(&doctored, &web_key_binding_rows()).join("\n");
        assert!(report.contains("nes player 1"), "{report}");
        assert!(report.contains("`R: B`"), "{report}");
    }

    #[test]
    fn a_binding_missing_from_the_panel_is_named() {
        let rows: Vec<_> = web_key_binding_rows()
            .into_iter()
            .filter(|r| !(r.console == "snes" && r.key == "y"))
            .collect();
        let report = panel_mismatches(&consoles_ts(), &rows).join("\n");
        assert!(report.contains("snes player 1"), "{report}");
        assert!(report.contains("`Y: X`"), "{report}");
    }

    #[test]
    fn a_console_list_this_cannot_read_is_named_for_its_own_console() {
        let source = consoles_ts();
        let doctored = source.replacen(
            "playerKeyBindings: [PLAYER_1_KEYS],",
            "playerKeyBindings: [\n            PLAYER_1_KEYS,\n        ],",
            1,
        );
        assert_ne!(doctored, source, "gb's list moved");
        let report = panel_mismatches(&doctored, &web_key_binding_rows()).join("\n");
        assert!(
            report.contains("gb: cannot find playerKeyBindings"),
            "{report}"
        );
        assert!(!report.contains("gb player 1"), "{report}");
    }

    #[test]
    fn an_unreadable_panel_line_is_reported() {
        let source = consoles_ts();
        let doctored = source.replacen("\\n4: Select", "\\n4 Select", 1);
        assert_ne!(doctored, source);
        let report = panel_mismatches(&doctored, &web_key_binding_rows()).join("\n");
        assert!(report.contains("`4 Select`"), "{report}");
    }

    #[test]
    fn test_serialize_debugger_snapshot_json_includes_oam_field() {
        let nes = Nes::new(AppContext::new_with_config(Config::default()));
        let snap = snapshot(&nes);
        let json = serialize_debugger_snapshot_json(&snap);
        assert!(json.contains("\"oam\""), "JSON should include oam field");
    }

    #[test]
    fn test_serialize_debugger_snapshot_json_includes_watch_values_field() {
        let mut wasm = WasmNes::new();
        wasm.debugger_watch_add(0x0010);
        let json = wasm.debugger_snapshot_json();
        assert!(
            json.contains("\"watch_values\""),
            "JSON should include watch_values field"
        );
    }

    #[test]
    fn test_serialize_debugger_snapshot_json_includes_recent_trace_field() {
        let mut wasm = WasmNes::new();
        let json = wasm.debugger_snapshot_json();
        assert!(
            json.contains("\"recent_trace\""),
            "JSON should include recent_trace field"
        );
    }

    #[test]
    fn test_get_expansion_port_reports_playchoice10() {
        let wasm = WasmNes::new();
        wasm.app_context
            .borrow_mut()
            .config_mut()
            .nes
            .expansion_port = crate::nes::console::ExpansionPort::Playchoice10;
        assert_eq!(wasm.get_expansion_port(), "playchoice10");
    }

    /// nr-use, failed on web: Vs. Duck Hunt needs a coin, and key 6 inserts one on desktop.
    /// The web shell reaches the core only through `WasmNes`, so it must offer the same
    /// coin insert: one call pulses coin slot 1 ($4016 bit 5) for four frames, as Mesen2.
    #[test]
    fn test_insert_vs_coin_pulses_the_coin_line_for_four_frames() {
        let mut rom = vec![0u8; 16 + 16384 + 8192];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[7] = 0x01; // Flags 7: Vs. UniSystem
        // `load_rom` reports to the page and cannot run on the host, so insert directly.
        let mut wasm = WasmNes::new();
        let cart = Cartridge::load_from_file(&rom, "vs.nes", None).expect("the Vs. ROM loads");
        wasm.web.core_mut().insert_cartridge(cart);
        wasm.web.core_mut().reset(true);
        assert_eq!(wasm.get_expansion_port(), "vs-system", "precondition");

        wasm.insert_vs_coin(0);
        let mut frames_with_coin = 0;
        for _ in 0..30 {
            if wasm.web.core().bus().borrow_mut().read(0x4016, false) & 0x20 != 0 {
                frames_with_coin += 1;
            }
            wasm.run_until_frame_ready(); // what `render_frame` runs per frame
        }
        assert_eq!(frames_with_coin, 4);
    }
}
