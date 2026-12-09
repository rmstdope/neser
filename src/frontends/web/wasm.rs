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
use crate::platform::frontend_toasts::gamepad_init_toast_message as shared_gamepad_init_toast_message;
use crate::platform::rom_extensions::{ROM_EXTENSIONS, console_key};
use crate::platform::rom_loader::load_nes_cartridge;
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
    /// A step over or run-to ended since the page last asked.
    debugger_just_stopped: bool,
    /// Stateful debugger view state for disassembly window persistence.
    debugger_view_state: DebuggerViewState,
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
    /// Runs one frame, unless the debugger holds the game: a held frame is neither run nor
    /// replayed nor recorded.
    fn run_until_frame_ready(&mut self) {
        if self.debugger_paused {
            return;
        }
        self.web.run_frame_with(|nes| nes.run_one_frame());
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
            debugger_just_stopped: false,
            debugger_view_state: DebuggerViewState::default(),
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
        let mut nes = Nes::new(app_context.clone());
        let applied = match load_nes_cartridge(&app_context, &mut nes, rom, rom_name) {
            Ok(applied) => applied,
            Err(err) => {
                self.web.record_refusal();
                return Err(JsValue::from_str(&err));
            }
        };
        *self.web.core_mut() = nes;
        log_hardware_selection(&app_context, applied);
        self.debugger_just_stopped = false;
        self.debugger_view_state = DebuggerViewState::default();
        self.web.record_load(rom_name);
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

        self.run_until_frame_ready();
        self.web.core().get_screen_buffer().write_cropped_rgba_into(
            h,
            v,
            &mut self.frame_rgba_buffer,
        );

        // SAFETY: see doc comment on this function.
        unsafe { js_sys::Uint8Array::view(&self.frame_rgba_buffer) }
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
            .with_player_pads(|nes| nes.set_button(controller, nes_button, pressed));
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

        let mut supported = false;
        self.web.with_player_pads(|nes| {
            supported = nes.set_snes_button(controller, snes_button, pressed);
        });
        supported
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
        self.debugger_just_stopped = false;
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
        if step_over_instruction(self.web.core_mut()) {
            self.debugger_just_stopped = true;
        }
    }

    /// Run until the next frame boundary is crossed and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_next_frame(&mut self) {
        self.debugger_paused = true;
        self.web.core_mut().run_to_next_frame();
        self.debugger_just_stopped = true;
    }

    /// Run until the scanline changes and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_next_scanline(&mut self) {
        self.debugger_paused = true;
        self.web.core_mut().run_to_next_scanline();
        self.debugger_just_stopped = true;
    }

    /// Run until the next NMI handler entry and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_nmi(&mut self) {
        self.debugger_paused = true;
        self.web
            .core_mut()
            .run_to_interrupt_entry(0xFFFA, crate::nes::cpu::InterruptKind::Nmi);
        self.debugger_just_stopped = true;
    }

    /// Run until the next IRQ handler entry and keep the debugger open.
    #[wasm_bindgen]
    pub fn debugger_run_to_irq(&mut self) {
        self.debugger_paused = true;
        self.web
            .core_mut()
            .run_to_interrupt_entry(0xFFFE, crate::nes::cpu::InterruptKind::Irq);
        self.debugger_just_stopped = true;
    }

    /// Whether the game stopped since the last call, as the GBA and SNES cores report it: the
    /// end of a step over a JSR or of a run-to. The NES core here has no breakpoints, and these
    /// finish within their own call; pausing and single instruction steps are not reported.
    #[wasm_bindgen]
    pub fn debugger_take_stop(&mut self) -> bool {
        std::mem::take(&mut self.debugger_just_stopped)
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
    /// The web console kind: `nes`, `gb`, `gba`, `snes` or `n64`.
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
                Input::N64Pad(button) => ("pad", 1, button.id()),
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

/// Each web console's joypad keys as the page shows them, one `"\n"`-joined text per keyboard
/// player (`W/A/S/D: D-Pad\nR: B\n…`), rendered from `platform::key_bindings::KEY_BINDINGS`.
pub fn web_player_key_texts() -> Vec<(&'static str, Vec<String>)> {
    use crate::platform::emulator::SystemType;
    use crate::platform::key_bindings::{Shell, pad_key_lines, pad_players};
    let mut tables: Vec<_> = [
        SystemType::Nes,
        SystemType::GameBoy,
        SystemType::Gba,
        SystemType::Snes,
    ]
    .into_iter()
    .map(|console| {
        let texts = pad_players(Shell::Web, console)
            .into_iter()
            .map(|player| pad_key_lines(Shell::Web, console, player).join("\n"))
            .collect();
        (console_key(console), texts)
    })
    .collect();
    // The Nintendo 64 has one player and its own lines (stick, C buttons, Z).
    tables.push((
        console_key(SystemType::N64),
        vec![crate::platform::key_bindings::n64_key_lines(Shell::Web).join("\n")],
    ));
    tables
}

/// Every web console's key texts, as `[consoleKind, [player1Text, ...]]` arrays: what the
/// Keys and controls panel and the Controls tab print.
#[wasm_bindgen]
pub fn player_key_table() -> js_sys::Array {
    web_player_key_texts()
        .into_iter()
        .map(|(console, texts)| {
            let texts: js_sys::Array = texts.iter().map(|text| JsValue::from_str(text)).collect();
            js_sys::Array::of2(&JsValue::from_str(console), &texts)
        })
        .collect()
}

#[wasm_bindgen]
pub fn gamepad_init_toast_message(gamepads_enabled: bool, detected_controllers: usize) -> String {
    shared_gamepad_init_toast_message(gamepads_enabled, detected_controllers)
}

/// The waiting card's title and first line for the web debugger's Run to `event` (`frame`,
/// `scanline`, `vblank`, `stat`, `hblank`, `timer` or `irq`), as JSON `{title, first, amberFirst}`;
/// empty for an unknown key. The web writes its own last line (nr-63z9.4).
#[wasm_bindgen]
pub fn run_to_wait_words(event: &str, irq_timer_off: bool) -> String {
    use crate::platform::debugging::run_to_wait::{RunToEvent, card_words};
    let Some(event) = RunToEvent::from_key(event) else {
        return String::new();
    };
    let words = card_words(event, false, irq_timer_off);
    serde_json::json!({
        "title": words.title,
        "first": words.lines[0],
        "amberFirst": words.amber_first,
    })
    .to_string()
}

/// Execute a single step-over operation on the NES CPU.
///
/// If the current instruction is a JSR ($20), runs until the instruction at
/// the return address (PC + 3) is reached; otherwise executes one CPU tick.
/// Returns whether it stepped over a JSR, also when it gave up before the return.
fn step_over_instruction(nes: &mut Nes) -> bool {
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
    opcode == JSR_OPCODE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::Cartridge;
    use crate::nes::debugging::snapshot;
    use crate::platform::app_context::AppContext;

    // ── The debugger's stop signal (nr-m2ea.1) ───────────────────────────────

    /// 8000: JSR $8006; JMP $8000
    /// 8006: RTS
    /// Every vector points to $8000. `load_rom` reports to the page and cannot run on the host,
    /// so the cartridge is inserted directly.
    fn jsr_loop_game() -> WasmNes {
        let mut rom = vec![0u8; 16 + 16384 + 8192];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[16..23].copy_from_slice(&[0x20, 0x06, 0x80, 0x4C, 0x00, 0x80, 0x60]);
        for vector in [0x3FFA, 0x3FFC, 0x3FFE] {
            rom[16 + vector..16 + vector + 2].copy_from_slice(&[0x00, 0x80]);
        }
        let mut wasm = WasmNes::new();
        let cart = Cartridge::load_from_file(&rom, "jsr.nes", None).expect("the ROM loads");
        wasm.web.core_mut().insert_cartridge(cart);
        wasm.web.core_mut().reset(false);
        wasm
    }

    #[test]
    fn each_run_to_is_a_stop_taken_once() {
        let run_tos: [fn(&mut WasmNes); 4] = [
            WasmNes::debugger_run_to_next_frame,
            WasmNes::debugger_run_to_next_scanline,
            WasmNes::debugger_run_to_nmi,
            WasmNes::debugger_run_to_irq,
        ];
        let mut wasm = jsr_loop_game();
        assert!(!wasm.debugger_take_stop(), "nothing has stopped yet");
        wasm.debugger_open();
        for run_to in run_tos {
            run_to(&mut wasm);
            assert!(wasm.debugger_take_stop());
            assert!(!wasm.debugger_take_stop());
        }
    }

    #[test]
    fn a_step_over_a_jsr_is_a_stop_and_a_single_instruction_step_is_not() {
        let mut wasm = jsr_loop_game();
        wasm.debugger_open();
        assert!(
            !wasm.debugger_take_stop(),
            "pausing is the page's own doing"
        );
        assert_eq!(wasm.debugger_cpu_pc(), 0x8000);
        wasm.debugger_step_over();
        assert_eq!(wasm.debugger_cpu_pc(), 0x8003);
        assert!(wasm.debugger_take_stop());
        assert!(!wasm.debugger_take_stop());
        wasm.debugger_step_over(); // over the JMP: one instruction
        assert!(!wasm.debugger_take_stop());
        wasm.debugger_step_into();
        assert!(!wasm.debugger_take_stop());
    }

    #[test]
    fn continue_drops_a_stop_nobody_took() {
        let mut wasm = jsr_loop_game();
        wasm.debugger_open();
        wasm.debugger_run_to_next_frame();
        wasm.debugger_continue();
        assert!(!wasm.debugger_take_stop());
    }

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
        assert_eq!(row("e", "gba", "pad")[0].button, 9); // R
        // WasmNes::set_snes_button takes its own order: 0=B, 1=Y, …, 8=A, 9=X, 10=L, 11=R.
        assert_eq!(row("r", "nes", "snesPad")[0].button, 0); // B
        assert_eq!(row("t", "nes", "snesPad")[0].button, 8); // A
        assert_eq!(row("q", "nes", "snesPad")[0].button, 10); // L
        // WasmN64::set_button takes `n64::console::button_id`, the one controller as player 1.
        use crate::n64::console::button_id as n64;
        for (key, id) in [
            ("t", n64::A),
            ("w", n64::STICK_UP),
            ("l", n64::C_RIGHT),
            ("arrowdown", n64::D_DOWN),
            ("q", n64::Z),
        ] {
            let rows = row(key, "n64", "pad");
            assert_eq!(rows.len(), 1, "{key}");
            assert_eq!((rows[0].button, rows[0].player), (id, 1), "{key}");
        }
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

    // ── The key texts the page shows, from the key table (nr-063h) ─────────────────

    /// The page's Keys and controls panel and Controls tab print these, one text per player:
    /// the web lines `platform::key_bindings` renders (whose tests pin the texts), for every
    /// web console, NES and SNES with a second keyboard player, the Nintendo 64 with its own lines.
    #[test]
    fn web_player_key_texts_are_the_key_tables_web_lines_per_player() {
        use crate::platform::emulator::SystemType;
        use crate::platform::key_bindings::{Player, Shell, pad_key_lines};
        let web = |console, player| pad_key_lines(Shell::Web, console, player).join("\n");
        let expected = vec![
            (
                "nes",
                vec![
                    web(SystemType::Nes, Player::One),
                    web(SystemType::Nes, Player::Two),
                ],
            ),
            ("gb", vec![web(SystemType::GameBoy, Player::One)]),
            ("gba", vec![web(SystemType::Gba, Player::One)]),
            (
                "snes",
                vec![
                    web(SystemType::Snes, Player::One),
                    web(SystemType::Snes, Player::Two),
                ],
            ),
            (
                "n64",
                vec![crate::platform::key_bindings::n64_key_lines(Shell::Web).join("\n")],
            ),
        ];
        assert_eq!(web_player_key_texts(), expected);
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

    /// nr-r1ki: a frame the debugger holds does not run, so a run neither replays nor records
    /// it; before, each held frame still took a frame of the replay and recorded one.
    #[test]
    fn a_frame_the_debugger_holds_is_not_part_of_the_run() {
        let mut rom = vec![0u8; 16 + 16384 + 8192];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        let mut wasm = WasmNes::new();
        let cart = Cartridge::load_from_file(&rom, "nrom.nes", None).expect("the ROM loads");
        wasm.web.core_mut().insert_cartridge(cart);
        wasm.web.core_mut().reset(true);
        wasm.web.start_autorun_recording();

        wasm.debugger_open();
        wasm.run_until_frame_ready();
        assert_eq!(wasm.web.autorun_frame_index(), 0, "held: nothing recorded");
        wasm.debugger_continue();
        wasm.run_until_frame_ready();
        assert_eq!(wasm.web.autorun_frame_index(), 1);

        let run = wasm.web.stop_autorun();
        wasm.web.core_mut().reset(true);
        wasm.web
            .load_autorun_playback(&run, None, false)
            .expect("plays");
        wasm.debugger_open();
        wasm.run_until_frame_ready();
        assert_eq!(wasm.web.autorun_frame_index(), 0, "held: nothing replayed");
        wasm.debugger_continue();
        wasm.run_until_frame_ready();
        assert!(wasm.web.autorun_playback_finished());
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
