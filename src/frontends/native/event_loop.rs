//! Native event loop for the NES emulator.
//!
//! Uses winit's `ApplicationHandler` to drive the emulation loop
//! with rendering via `NativeGlWrapper` and audio via `NativeAudio`.

use crate::frontends::native::app_state::NativeAppState;
use crate::frontends::native::audio::NativeAudio;
use crate::frontends::native::frame_runner::{
    DebuggerControllers, DebuggerControllersMut, NativeFrameRunner,
};
use crate::frontends::native::gamepad::{GamepadChange, GamepadManager};
use crate::frontends::native::gl_wrapper::NativeGlWrapper;
use crate::frontends::native::keyboard::{self, KeyOutcome};
use crate::frontends::native::mouse;
use crate::frontends::native::sleep_inhibitor::SleepInhibitor;
use crate::gb::debugging::control::GbDebuggerController;
use crate::gba::debugging::GbaDebuggerController;
use crate::gba::debugging::ppu_viewer::GbaPpuViewerSnapshot;
use crate::nes::debugging::control::DebuggerController;
use crate::platform::app_context::SharedAppContext;
use crate::platform::audio::EmulatorAudio;
use crate::platform::autorun::state::AutorunState;
use crate::platform::autorun::{AutorunMode, pack_state};
use crate::platform::debugging::Tracing;
use crate::platform::debugging::run_to_wait::{RunToWait, next_wait};
use crate::platform::emulator::{Console, SystemType};
use crate::platform::frontend_toasts::{
    gamepad_connected_toast_message, gamepad_disconnected_toast_message, gamepad_init_toast_message,
};
use crate::snes::debugging::controller::{SnesDebuggerController, SnesDebuggerUiAction};

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::WindowId;

use std::time::{Duration, Instant};

/// Native event loop that runs the NES emulator using winit + glutin.
pub struct NativeEventLoop {
    app_context: SharedAppContext,
    console: Console,
    audio: Option<NativeAudio>,
    tracing: Tracing,
    state: NativeAppState,
    debugger_controller: DebuggerController,
    gb_debugger_controller: GbDebuggerController,
    gba_debugger_controller: GbaDebuggerController,
    snes_debugger_controller: SnesDebuggerController,
    frame_runner: NativeFrameRunner,
    /// Whether the user had manually paused before the debugger opened,
    /// so we can restore pause state when the debugger closes.
    paused_before_debugger: bool,
    /// A GB, GBA or SNES run-to on its way (nr-8q1n): the window stays up over the stop it was pressed
    /// at, and after half a second a card says what it waits for.
    run_to_wait: Option<RunToWait>,
    /// Whether the user had manually paused before the cart-switch dialog opened.
    paused_before_cart_switch: bool,
    gamepad: Option<GamepadManager>,
    gamepads_enabled: bool,
    gamepad_init_toast_shown: bool,
    gamepad_init_failed: bool,
    sleep_inhibitor: Option<SleepInhibitor>,

    // Initialized on resume (when the window is ready)
    gl_wrapper: Option<NativeGlWrapper>,
    #[cfg(feature = "wry-ui")]
    wry_ui: Option<crate::frontends::native::wry_ui::WryUi>,
    last_audio_stats_print: Instant,
    initialized: bool,

    autorun_state: Option<AutorunState>,
    /// Set when autorun playback completes; the exit string is propagated on next redraw.
    autorun_exit: Option<String>,
    /// Whether to run without a window (headless autorun mode).
    headless: bool,
    /// Whether VSync is enabled (glutin swap interval handles timing).
    vsync_enabled: bool,
    /// Deadline for the next frame, used for manual frame limiting when VSync is off.
    next_frame_deadline: Instant,
    /// Time of the last executed emulation frame, used to guard against
    /// OS-triggered redraws arriving faster than our WaitUntil deadline
    /// (e.g. macOS ProMotion delivering RedrawRequested at 120 Hz).
    last_frame_rendered: Instant,
    /// Ring buffer of recent frame timestamps for FPS calculation.
    frame_timestamps: std::collections::VecDeque<Instant>,
}

impl NativeEventLoop {
    pub fn new(
        app_context: SharedAppContext,
        console: Console,
        audio: Option<NativeAudio>,
        tracing: Tracing,
        headless: bool,
    ) -> Self {
        let (
            gamepads_enabled,
            four_score,
            fullscreen,
            vsync_enabled,
            debugger_controller,
            gb_debugger_controller,
        ) = {
            let config = app_context.borrow().config().clone();
            let dc = DebuggerController::new(
                &config.frontend.breakpoints,
                config.frontend.debugger_enabled,
            );
            let gb_dc = GbDebuggerController::new(
                &config.frontend.breakpoints,
                config.frontend.debugger_enabled,
            );
            (
                config.frontend.gamepads_enabled,
                config.nes.four_score_enabled,
                config.frontend.fullscreen,
                config.frontend.vsync_enabled,
                dc,
                gb_dc,
            )
        };
        let gba_debugger_controller =
            GbaDebuggerController::new(app_context.borrow().config().frontend.debugger_enabled);
        let snes_debugger_controller =
            SnesDebuggerController::new(app_context.borrow().config().frontend.debugger_enabled);
        let frame_runner = NativeFrameRunner::new();

        let (gamepad, gamepad_init_failed) = if gamepads_enabled {
            match GamepadManager::new(four_score) {
                Ok(gp) => (Some(gp), false),
                Err(e) => {
                    crate::platform::debugging::log_info(format!("Gamepad init failed: {e}"));
                    (None, true)
                }
            }
        } else {
            (None, false)
        };

        let sleep_inhibitor = match SleepInhibitor::new() {
            Ok(si) => Some(si),
            Err(e) => {
                crate::platform::debugging::log_info(format!("Sleep inhibitor init failed: {e}"));
                None
            }
        };

        Self {
            app_context,
            console,
            audio,
            tracing,
            state: NativeAppState {
                fullscreen,
                four_score_enabled: four_score,
                window_focused: true,
                ..NativeAppState::default()
            },
            debugger_controller,
            gb_debugger_controller,
            gba_debugger_controller,
            snes_debugger_controller,
            frame_runner,
            paused_before_debugger: false,
            run_to_wait: None,
            paused_before_cart_switch: false,
            gamepad,
            gamepads_enabled,
            gamepad_init_toast_shown: false,
            gamepad_init_failed,
            sleep_inhibitor,
            gl_wrapper: None,
            #[cfg(feature = "wry-ui")]
            wry_ui: None,
            last_audio_stats_print: Instant::now(),
            initialized: false,
            autorun_state: None,
            autorun_exit: None,
            headless,
            vsync_enabled,
            next_frame_deadline: Instant::now(),
            last_frame_rendered: Instant::now(),
            frame_timestamps: std::collections::VecDeque::new(),
        }
    }

    pub fn run(self) -> Result<(), String> {
        if self.headless {
            return self.run_headless();
        }
        let mut event_loop = super::create_event_loop()?;
        self.run_with_event_loop(&mut event_loop)
    }

    /// Run with an externally-created event loop (used when transitioning from ROM browser).
    pub fn run_with_event_loop(mut self, event_loop: &mut EventLoop<()>) -> Result<(), String> {
        use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
        event_loop
            .run_app_on_demand(&mut self)
            .map_err(|e| format!("Event loop error: {e}"))?;
        // Propagate deferred autorun exit if set during the event loop.
        if let Some(exit_str) = self.autorun_exit.take() {
            return Err(exit_str);
        }
        Ok(())
    }

    fn initialize_audio(&mut self) {
        if let Some(ref mut audio) = self.audio {
            let startup_prime_samples = audio.startup_prime_samples();
            audio.prime_startup(startup_prime_samples);
            audio.resume();
        }
    }

    fn debugger_controllers(&self) -> DebuggerControllers<'_> {
        DebuggerControllers {
            nes: &self.debugger_controller,
            gb: &self.gb_debugger_controller,
            gba: &self.gba_debugger_controller,
            snes: &self.snes_debugger_controller,
        }
    }

    fn debugger_paused(&self) -> bool {
        self.frame_runner
            .debugger_paused(&self.console, &self.debugger_controllers())
    }

    fn debugger_open(&self) -> bool {
        self.frame_runner
            .debugger_open(&self.console, &self.debugger_controllers())
    }

    /// Write the NES, GBA and SNES debuggers' `.debug` files beside the game.
    fn save_debug_files(&self) {
        if let Some(nes) = self.console.as_nes() {
            let watches = self
                .gl_wrapper
                .as_ref()
                .map(|gl| gl.watch_addresses())
                .unwrap_or_default();
            self.debugger_controller
                .save_debug_state_to_file(nes, &watches);
        }
        if let Some(gba) = self.console.as_gba() {
            let watches = self
                .gl_wrapper
                .as_ref()
                .map(|gl| gl.gba_watches())
                .unwrap_or_default();
            self.gba_debugger_controller.save_debug_state(gba, &watches);
        }
        if let Some(snes) = self.console.as_snes() {
            let watches = self
                .gl_wrapper
                .as_ref()
                .map(|gl| gl.snes_watches())
                .unwrap_or_default();
            let watches = crate::snes::debugging::controller::SnesDebugWatches {
                cpu: watches,
                spc: self
                    .gl_wrapper
                    .as_ref()
                    .map(|gl| gl.spc_window().watches())
                    .unwrap_or_default(),
            };
            self.snes_debugger_controller
                .save_debug_state(snes, &watches);
        }
    }

    fn run_frame(&mut self) {
        let debugger_paused = self.debugger_paused();
        if self.state.paused && !debugger_paused {
            // Manually paused (not debugger) — skip frame
            return;
        }

        // Apply button states from autorun before emulation
        match self.handle_autorun_before_frame() {
            Ok(true) => {}
            Ok(false) => {
                let _ = self.finish_recording();
                return;
            }
            Err(exit_str) => {
                self.autorun_exit = Some(exit_str);
                return;
            }
        }

        // Record button states after input processing
        let autorun_checkpoint_due = self.handle_autorun_after_input();

        let audio = self.audio.take();
        let audio_cell = std::cell::RefCell::new(audio);
        self.frame_runner.run_frame(
            &mut self.console,
            &self.tracing,
            DebuggerControllersMut {
                nes: &mut self.debugger_controller,
                gb: &mut self.gb_debugger_controller,
                gba: &mut self.gba_debugger_controller,
                snes: &mut self.snes_debugger_controller,
            },
            &audio_cell,
        );
        if self.console.as_snes().is_some() {
            self.follow_snes_debugger(false);
        }
        self.audio = audio_cell.into_inner();
        self.sync_from_controller();
        self.console.clear_ready_to_render();

        self.handle_autorun_after_frame(autorun_checkpoint_due);

        // Log audio stats every second
        if let Some(ref audio) = self.audio
            && self.last_audio_stats_print.elapsed() >= Duration::from_secs(1)
        {
            let (received, dropped, underrun) = audio.take_and_reset_stats();
            if dropped != 0 || underrun != 0 {
                crate::platform::debugging::log_info(format!(
                    "Audio stats (last ~1s): received={received}, dropped={dropped}, underrun={underrun}"
                ));
            }
            self.last_audio_stats_print = Instant::now();
        }
    }

    /// Syncs the audio device's paused/playing state to match the current
    /// window focus and debugger state.  Should be called whenever either
    /// changes to avoid underruns while paused.
    fn sync_audio_state(&self) {
        if let Some(ref audio) = self.audio {
            if audio_should_be_paused(self.state.window_focused, self.debugger_paused()) {
                audio.pause();
            } else {
                audio.resume();
            }
        }
    }

    /// Whether the SNES SPC700 window is open and in front, so the keys step the SPC700.
    fn spc_window_has_focus(&self) -> bool {
        self.gl_wrapper
            .as_ref()
            .is_some_and(|gl| gl.spc_window().has_focus())
    }

    /// Keep the SNES SPC700 window in step with the debugger (see [`follow_snes_debugger`]).
    fn follow_snes_debugger(&mut self, continued: bool) {
        let spc_breakpoint_stop = self.snes_debugger_controller.take_spc_breakpoint_stop();
        if let Some(ref mut gl) = self.gl_wrapper {
            follow_snes_debugger(gl.spc_window_mut(), continued, spc_breakpoint_stop);
        }
    }

    /// Sync frontend state from the debugger controller.
    fn sync_from_controller(&mut self) {
        let debugger_open = self.debugger_open();

        if debugger_open {
            // Whatever stopped the game (the event, a breakpoint, a step) ends a run-to's wait.
            self.run_to_wait = None;
            if !self.state.debugger_open {
                // Debugger just opened — remember manual pause state.
                self.paused_before_debugger = self.state.paused;
            }
            self.state.paused = true;
            self.state.debugger_open = true;
        } else if self.state.debugger_open {
            // Debugger just closed — restore manual pause state.
            self.state.paused = self.paused_before_debugger;
            self.state.debugger_open = false;
        }
        self.sync_audio_state();
    }

    /// Synchronizes the actual mouse grab state with the desired state.
    ///
    /// Called once per frame to ensure grab/visibility stay in sync after
    /// cartridge switches, focus changes, or controller hot-swaps.
    fn sync_mouse_grab_state(&mut self) {
        let should_grab = mouse::desired_mouse_grab(
            mouse::has_any_mouse_controller(&self.console),
            mouse::has_super_scope(&self.console) || mouse::has_click_captured_mouse(&self.console),
            self.state.mouse_grabbed,
            self.state.window_focused,
            self.state.mouse_released_by_escape,
        );

        if self.state.mouse_grabbed != should_grab {
            if let Some(ref mut gl) = self.gl_wrapper {
                if should_grab {
                    // Use Locked for ALL controllers — on macOS, Confined is
                    // not supported, so the cursor would escape the window.
                    // Locked keeps the cursor pinned and we track position
                    // ourselves via DeviceEvent::MouseMotion deltas.
                    let _ = gl.set_mouse_grab_locked();
                    gl.window().set_cursor_visible(false);
                    // Centre virtual cursor and immediately sync NES coords so
                    // there is no stale position before the first delta arrives.
                    let (w, h) = gl.window_size();
                    let cx = w as f32 / 2.0;
                    let cy = h as f32 / 2.0;
                    self.state.virtual_cursor = (cx, cy);
                    self.state.last_zapper_position =
                        mouse::update_mouse_motion(&mut self.console, cx as i32, cy as i32, w, h);
                } else {
                    let _ = gl.set_mouse_grab(false);
                    gl.window().set_cursor_visible(true);
                }
            }
            self.state.mouse_grabbed = should_grab;
        }
    }

    // ── Cartridge switching ──────────────────────────────────────────────────

    /// Opens the cartridge-switch dialog, loading the catalog CSV first.
    fn open_cartridge_switch_dialog(&mut self) {
        self.paused_before_cart_switch = self.state.paused;
        self.state.cart_switch.open = true;
        self.state.cart_switch.filter.clear();
        self.state.cart_switch.selection = 0;

        if self.state.cart_switch.entries.is_empty() {
            self.load_catalog_entries();
        }

        self.state.paused = true;
    }

    /// Restores the pause state that was active before the dialog opened.
    fn restore_pause_after_cart_switch(&mut self) {
        self.state.paused = self.state.debugger_open || self.paused_before_cart_switch;
        self.paused_before_cart_switch = false;
    }

    /// Loads cartridge catalog entries from the default CSV path.
    fn load_catalog_entries(&mut self) {
        if let Some(home) = std::env::var_os("HOME") {
            let catalog_path = crate::nes::console::default_catalog_csv_path(
                std::path::PathBuf::from(home).as_path(),
            );
            if let Ok(content) = std::fs::read_to_string(&catalog_path) {
                self.state.cart_switch.entries = nes_catalog_lines(&content);
            }
        }
    }

    /// Loads a new cartridge from the given ROM path and resets the emulator.
    /// Keeps a Game Boy game's shade palette and the LCD filter in step: the
    /// console draws grey under the filter, and the filter draws the chosen
    /// palette. `starting` applies the filter's DMG Green starting palette.
    fn sync_gb_palette_with_filter(&mut self, starting: bool) {
        let (Some(gl), Some(gb)) = (self.gl_wrapper.as_mut(), self.console.as_gameboy_mut()) else {
            return;
        };
        let filter_on = gl.is_gb_lcd_filter();
        if starting {
            gb.start_lcd_filter(filter_on);
        } else {
            gb.set_lcd_filter_active(filter_on);
        }
        gl.set_gb_filter_colors(gb.lcd_filter_colors());
    }

    fn switch_to_cartridge(&mut self, rom_path: &str) {
        let Some(_) = self.console.as_nes() else {
            return;
        };
        let rom_bytes = match std::fs::read(rom_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                crate::platform::debugging::log_info(format!("Failed to read ROM: {err}"));
                return;
            }
        };

        let cartridge = {
            let Some(nes) = self.console.as_nes() else {
                unreachable!("console type checked above");
            };
            match crate::nes::cartridge::Cartridge::load_from_file(
                &rom_bytes,
                rom_path,
                Some(nes.rom_db()),
            ) {
                Ok(c) => c,
                Err(err) => {
                    crate::platform::debugging::log_info(format!(
                        "Failed to load ROM cartridge: {err}"
                    ));
                    return;
                }
            }
        };

        let applied = {
            let rom_timing = cartridge.rom_timing_mode();
            let app_context = self.console.app_context().clone();
            app_context
                .borrow_mut()
                .config_mut()
                .apply_rom_timing_mode(rom_timing)
        };

        if let Some(nes) = self.console.as_nes_mut() {
            nes.load_cartridge(cartridge);
        }
        crate::nes::console::log_hardware_selection(self.console.app_context(), applied);
    }

    // ── Autorun ──────────────────────────────────────────────────────────────

    /// Initialize autorun recording or playback.
    #[allow(clippy::too_many_arguments)]
    pub fn init_autorun(
        &mut self,
        mode: AutorunMode,
        rom_path: &str,
        overwrite: bool,
        extend: bool,
        from_checkpoint: Option<i64>,
        format: crate::platform::autorun::AutorunFormat,
    ) -> Result<(), String> {
        if mode != AutorunMode::None {
            let (state, pending) =
                AutorunState::new(mode, rom_path, overwrite, extend, from_checkpoint, format)?;
            if let Some(restore) = pending {
                // Each console reads its own checkpoint state format.
                self.console
                    .load_state_bytes(&restore.state_bytes)
                    .map_err(|e| format!("Failed to restore checkpoint state: {e}"))?;
            }
            self.autorun_state = Some(state);
        }
        Ok(())
    }

    /// Handle autorun logic before emulating a frame.
    ///
    /// In playback or extend mode, applies button states from the recording.
    /// Returns `Ok(true)` if emulation should continue, or `Err(exit_string)`
    /// when playback completes.
    fn handle_autorun_before_frame(&mut self) -> Result<bool, String> {
        let Some(ref mut autorun_state) = self.autorun_state else {
            return Ok(true);
        };

        autorun_state.begin_frame();

        if autorun_state.mode() == AutorunMode::Playback || autorun_state.is_extending_playback() {
            if let Some(frame) = autorun_state.next_playback_frame() {
                self.console
                    .apply_autorun_input(frame.player1, frame.player2);
                return Ok(true);
            }

            if autorun_state.mode() == AutorunMode::Playback {
                return self.finish_playback();
            }
        }

        Ok(true)
    }

    /// Handle autorun logic after processing input but before rendering.
    ///
    /// In record mode, captures current button states. Returns `true` if a
    /// checkpoint should be captured after the frame is fully rendered.
    fn handle_autorun_after_input(&mut self) -> bool {
        let Some(ref mut autorun_state) = self.autorun_state else {
            return false;
        };

        if autorun_state.mode() == AutorunMode::Record
            && !autorun_state.is_extending_playback()
            && !autorun_state.current_frame_was_prerecorded()
        {
            let (player1, player2) = self.console.autorun_input();
            return autorun_state.record_frame(player1, player2);
        }
        false
    }

    /// The console's state as a checkpoint stores it: a GBA state is deflated with
    /// [`pack_state`], as the web stores it (nr-gghl.2), since unpacked it is megabytes per
    /// checkpoint; every other console's state stays plain.
    fn checkpoint_state_bytes(&self) -> Vec<u8> {
        let state = self.console.save_state_bytes().unwrap_or_default();
        if self.console.system_type() == SystemType::Gba && !state.is_empty() {
            pack_state(&state)
        } else {
            state
        }
    }

    /// Handle autorun actions after a frame has been fully rendered.
    ///
    /// Captures checkpoints in record mode and verifies CRCs in playback mode.
    fn handle_autorun_after_frame(&mut self, checkpoint_due: bool) {
        if checkpoint_due {
            let crc = self.console.screen_crc32();
            let state_bytes = self.checkpoint_state_bytes();
            if let Some(ref mut autorun_state) = self.autorun_state {
                autorun_state.record_checkpoint(crc, state_bytes);
            }
        }

        if let Some(ref mut autorun_state) = self.autorun_state
            && (autorun_state.mode() == AutorunMode::Playback
                || autorun_state.is_extending_playback())
        {
            let crc = self.console.screen_crc32();
            if let Some(matched) = autorun_state.check_playback_checkpoint(crc) {
                let current_frame = autorun_state.current_frame_index();
                let total_frames = autorun_state.total_frames();
                let current_checkpoint = autorun_state.total_checkpoints_verified();
                let total_checkpoints = autorun_state.total_checkpoints();
                if matched {
                    crate::platform::debugging::log_info(format!(
                        "Autorun checkpoint CRC match (0x{crc:08X}) at frame {current_frame}/{total_frames}, checkpoint {current_checkpoint}/{total_checkpoints}",
                    ));
                } else {
                    crate::platform::debugging::log_info(format!(
                        "Autorun checkpoint CRC MISMATCH at frame {current_frame}/{total_frames}, checkpoint {current_checkpoint}/{total_checkpoints}: got 0x{crc:08X}",
                    ));
                }
            }
        }
    }

    /// Finish playback by reporting CRC verification results.
    fn finish_playback(&mut self) -> Result<bool, String> {
        let Some(ref autorun_state) = self.autorun_state else {
            return Ok(true);
        };

        let mismatches = autorun_state.crc_mismatches();
        let verified = autorun_state.total_checkpoints_verified();
        let crc = self.console.screen_crc32();

        if mismatches == 0 {
            crate::platform::debugging::log_info(format!(
                "Autorun playback successful: {verified} checkpoints verified, final CRC 0x{crc:08X}",
            ));
            Err("AUTORUN_EXIT:0".to_string())
        } else {
            crate::platform::debugging::log_info(format!(
                "Autorun playback failed: {mismatches}/{verified} CRC mismatches",
            ));
            Err("AUTORUN_EXIT:1".to_string())
        }
    }

    /// Finish recording by saving the autorun file with a final checkpoint.
    fn finish_recording(&mut self) -> Result<(), String> {
        if self.autorun_state.as_ref().map(AutorunState::mode) != Some(AutorunMode::Record) {
            return Ok(());
        }

        let crc = self.console.screen_crc32();
        let state_bytes = self.checkpoint_state_bytes();
        let Some(ref mut autorun_state) = self.autorun_state else {
            return Ok(());
        };

        autorun_state.save_with_final_checkpoint(crc, state_bytes)?;
        crate::platform::debugging::log_info(format!(
            "Autorun recording saved: {} frames, final CRC 0x{crc:08X}",
            autorun_state.total_frames(),
        ));

        Ok(())
    }

    /// Run in headless mode (no window, no GL, no audio). Returns when playback
    /// finishes or recording is interrupted.
    pub fn run_headless(mut self) -> Result<(), String> {
        self.run_headless_frames()
    }

    /// The headless loop itself, borrowing the loop so a test can read the
    /// autorun result once it returns.
    fn run_headless_frames(&mut self) -> Result<(), String> {
        loop {
            match self.handle_autorun_before_frame() {
                Ok(true) => {}
                Ok(false) => {
                    self.finish_recording()?;
                    return Ok(());
                }
                Err(exit_str) => return Err(exit_str),
            }

            let checkpoint_due = self.handle_autorun_after_input();

            self.console.run_one_frame_discarding_audio();

            self.handle_autorun_after_frame(checkpoint_due);
        }
    }
}

impl ApplicationHandler for NativeEventLoop {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl_wrapper.is_some() {
            return;
        }

        match NativeGlWrapper::new(
            event_loop,
            self.app_context.clone(),
            self.console.system_type(),
            self.console.allowed_shaders(),
        ) {
            Ok(gl) => {
                #[cfg(feature = "wry-ui")]
                {
                    let w = gl.winit_window();
                    let sz = w.inner_size().to_logical::<u32>(w.scale_factor());
                    match crate::frontends::native::wry_ui::WryUi::new(w, sz.width, sz.height) {
                        Ok(u) => self.wry_ui = Some(u),
                        Err(e) => eprintln!("wry ui failed: {e}"),
                    }
                    // WebKitGTK init leaves another GL context current; rebind ours.
                    gl.make_current();
                }
                self.gl_wrapper = Some(gl);
                self.sync_gb_palette_with_filter(true);
                if !self.initialized {
                    self.initialize_audio();
                    self.sync_audio_state();
                    if let Some(nes) = self.console.as_nes() {
                        let watches = self.debugger_controller.load_debug_state_from_file(nes);
                        if let Some(ref mut gl) = self.gl_wrapper {
                            gl.set_watch_addresses(watches);
                        }
                    }
                    if let Some(gba) = self.console.as_gba() {
                        let watches = self.gba_debugger_controller.load_debug_state(gba);
                        if let Some(ref mut gl) = self.gl_wrapper {
                            gl.set_gba_watches(watches);
                        }
                    }
                    if let Some(snes) = self.console.as_snes() {
                        let watches = self.snes_debugger_controller.load_debug_state(snes);
                        if let Some(ref mut gl) = self.gl_wrapper {
                            gl.set_snes_watches(watches.cpu);
                            gl.spc_window_mut().set_watches(watches.spc);
                        }
                    }
                    self.initialized = true;
                }
            }
            Err(e) => {
                eprintln!("Failed to create GL wrapper: {e}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                if let Err(e) = self.finish_recording() {
                    eprintln!("Failed to finish recording on window close: {e}");
                }
                self.save_debug_files();
                if let Err(e) = self.console.save_ram() {
                    eprintln!("Failed to save battery-backed RAM on exit: {e}");
                }
                event_loop.exit();
            }

            // Resize the glutin surface whenever the physical window size changes.
            // This covers both manual window resizes and fullscreen transitions.
            // Without this, the GL surface stays at the original windowed size and
            // the rendered image is clipped instead of filling the display.
            WindowEvent::Resized(physical_size) => {
                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.notify_resize(physical_size.width, physical_size.height);
                }
            }

            WindowEvent::Focused(focused) => {
                self.state.window_focused = focused;
                self.sync_audio_state();
                if !focused {
                    // A captured Super Scope or SNES Mouse treats focus loss like Escape:
                    // the next click recaptures without reaching the game, and the player
                    // is told how. (Neither is captured automatically, so macOS's start-up
                    // Focused(false) cannot reach this: it needs a capture.)
                    if let Some(toast) = mouse::mouse_release_toast(
                        mouse::has_super_scope(&self.console),
                        mouse::has_click_captured_mouse(&self.console),
                        self.state.mouse_grabbed,
                    ) {
                        self.state.mouse_released_by_escape = true;
                        self.console.app_context().borrow_mut().add_toast(toast);
                    }
                    mouse::release_captured_buttons(&mut self.console);
                    // For the NES-style devices, release grab on focus loss but do NOT
                    // set mouse_released_by_escape — for them that flag is only for
                    // explicit Escape key presses. Keeping it clear means
                    // auto-grab resumes when focus returns, which is the
                    // right behaviour. (On macOS, Focused(false) also fires
                    // briefly during window initialisation, so setting the
                    // flag here would permanently block auto-grab.)
                    self.state.mouse_grabbed = false;
                    if let Some(ref mut gl) = self.gl_wrapper {
                        let _ = gl.set_mouse_grab(false);
                        gl.window().set_cursor_visible(true);
                    }
                }
            }

            WindowEvent::ModifiersChanged(mods) => {
                let state = mods.state();
                self.state.modifiers = state;
                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.handle_modifiers_changed(state);
                }
            }

            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return;
                }

                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.handle_key_event(&event);
                    // Forward character text to UI debugger input fields
                    // (breakpoint address, memory-watch).  Without this, typing
                    // in debugger text fields has no effect (#1859).
                    if self.state.keyboard_captured_by_ui()
                        && let Some(ref text) = event.text
                    {
                        gl.handle_text_input(text.to_string());
                    }
                }

                let PhysicalKey::Code(key_code) = event.physical_key else {
                    return;
                };

                let mouse_grabbed_before = self.state.mouse_grabbed;

                if event.state == ElementState::Pressed {
                    let fullscreen_before = self.state.fullscreen;
                    let audio_ref: Option<&dyn EmulatorAudio> =
                        self.audio.as_ref().map(|a| a as &dyn EmulatorAudio);
                    let outcome = keyboard::handle_key_pressed(
                        &mut self.console,
                        key_code,
                        &mut self.state,
                        audio_ref,
                    );
                    match outcome {
                        KeyOutcome::Quit => {
                            if let Err(e) = self.finish_recording() {
                                eprintln!("Failed to finish recording on quit: {e}");
                            }
                            self.save_debug_files();
                            if let Err(e) = self.console.save_ram() {
                                eprintln!("Failed to save battery-backed RAM on quit: {e}");
                            }
                            event_loop.exit();
                        }
                        KeyOutcome::CycleShader => {
                            if let Some(ref mut gl) = self.gl_wrapper {
                                let preset_name = gl.cycle_shader();
                                let toast =
                                    crate::frontends::native::gl_backend::shader_toast_message(
                                        preset_name.as_deref(),
                                    );
                                self.console.app_context().borrow_mut().add_toast(toast);
                            }
                            self.sync_gb_palette_with_filter(false);
                        }
                        KeyOutcome::ToggleDebugger if self.run_to_wait.is_some() => {
                            // F5 while a run-to waits is Continue, as the card says: the window
                            // closes and the game runs on freely.
                            self.run_to_wait = None;
                            if let Some(gb) = self.console.as_gameboy_mut() {
                                gb.apply_ui_action_with_controller(
                                    &mut self.gb_debugger_controller,
                                    crate::gb::debugging::ui::GbDebuggerUiAction {
                                        continue_run: true,
                                        ..Default::default()
                                    },
                                );
                            } else if let Some(gba) = self.console.as_gba_mut() {
                                self.gba_debugger_controller.apply_ui_action(
                                    gba,
                                    crate::gba::debugging::GbaDebuggerUiAction {
                                        continue_run: true,
                                        ..Default::default()
                                    },
                                );
                            } else if let Some(snes) = self.console.as_snes_mut() {
                                self.snes_debugger_controller.apply_ui_action(
                                    snes,
                                    SnesDebuggerUiAction {
                                        continue_run: true,
                                        ..Default::default()
                                    },
                                );
                                self.follow_snes_debugger(true);
                            }
                            self.sync_from_controller();
                        }
                        KeyOutcome::ToggleDebugger => {
                            if let Some(nes) = self.console.as_nes_mut() {
                                self.debugger_controller.toggle_debugger(nes);
                            } else if let Some(gb) = self.console.as_gameboy_mut() {
                                gb.toggle_debugger_with_controller(
                                    &mut self.gb_debugger_controller,
                                );
                            } else if let Some(gba) = self.console.as_gba() {
                                self.gba_debugger_controller.toggle_debugger(gba);
                            } else if let Some(snes) = self.console.as_snes_mut() {
                                self.snes_debugger_controller.toggle_debugger(snes);
                                let closed = !self.snes_debugger_controller.is_debugger_open();
                                self.follow_snes_debugger(closed);
                            }
                            self.sync_from_controller();
                        }
                        KeyOutcome::StepOver => {
                            // A step takes over from a run-to on its way.
                            self.run_to_wait = None;
                            let spc_focus = self.spc_window_has_focus();
                            if let Some(nes) = self.console.as_nes_mut() {
                                self.debugger_controller.step_over(nes);
                            } else if let Some(gb) = self.console.as_gameboy_mut() {
                                gb.step_over_with_controller(&mut self.gb_debugger_controller);
                            } else if let Some(gba) = self.console.as_gba_mut() {
                                self.gba_debugger_controller.step_over(gba);
                            } else if let Some(snes) = self.console.as_snes_mut() {
                                step_snes(
                                    &mut self.snes_debugger_controller,
                                    snes,
                                    spc_focus,
                                    true,
                                );
                            }
                            self.sync_from_controller();
                        }
                        KeyOutcome::StepInto => {
                            self.run_to_wait = None;
                            let spc_focus = self.spc_window_has_focus();
                            if let Some(nes) = self.console.as_nes_mut() {
                                self.debugger_controller.step_into(nes);
                            } else if let Some(gb) = self.console.as_gameboy_mut() {
                                gb.step_into_with_controller(&mut self.gb_debugger_controller);
                            } else if let Some(gba) = self.console.as_gba_mut() {
                                self.gba_debugger_controller.step_into(gba);
                            } else if let Some(snes) = self.console.as_snes_mut() {
                                step_snes(
                                    &mut self.snes_debugger_controller,
                                    snes,
                                    spc_focus,
                                    false,
                                );
                            }
                            self.sync_from_controller();
                        }
                        KeyOutcome::SwitchCartridge(path) => {
                            self.switch_to_cartridge(&path);
                            self.restore_pause_after_cart_switch();
                        }
                        KeyOutcome::OpenCartridgeSwitch => {
                            self.open_cartridge_switch_dialog();
                        }
                        KeyOutcome::CloseCartridgeSwitch => {
                            self.restore_pause_after_cart_switch();
                        }
                        KeyOutcome::Continue => {
                            if self.state.fullscreen != fullscreen_before
                                && let Some(ref mut gl) = self.gl_wrapper
                            {
                                let _ = gl.set_fullscreen(self.state.fullscreen);
                            }
                        }
                        KeyOutcome::ToggleFps => {
                            self.state.show_fps = !self.state.show_fps;
                        }
                        KeyOutcome::CyclePalette => {
                            if let Some(toast) = self.console.f8_action() {
                                self.console.app_context().borrow_mut().add_toast(&toast);
                                self.sync_gb_palette_with_filter(false);
                            }
                        }
                    }
                } else {
                    keyboard::handle_key_released(
                        &mut self.console,
                        key_code,
                        self.state.gamepad_count,
                        self.state.four_score_enabled,
                    );
                }

                // If keyboard handler released the mouse grab (Escape), apply it.
                if mouse_grabbed_before && !self.state.mouse_grabbed {
                    mouse::release_captured_buttons(&mut self.console);
                    if let Some(toast) = mouse::mouse_release_toast(
                        mouse::has_super_scope(&self.console),
                        mouse::has_click_captured_mouse(&self.console),
                        true,
                    ) {
                        self.console.app_context().borrow_mut().add_toast(toast);
                    }
                    if let Some(ref mut gl) = self.gl_wrapper {
                        let _ = gl.set_mouse_grab(false);
                        gl.window().set_cursor_visible(true);
                    }
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                // Forward to the UI layer always.
                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.handle_cursor_moved(position);
                }
                // When grabbed, all position input comes via DeviceEvent::MouseMotion
                // (accumulated into virtual_cursor). CursorMoved is unreliable in
                // Locked grab mode — the reported position is always the lock point.
                // Before a capture it is where the player sees the pointer, which is
                // where a Super Scope's capturing shot lands.
                if !self.state.mouse_grabbed
                    && let Some(ref gl) = self.gl_wrapper
                {
                    // Physical pixels in; the virtual cursor works in logical ones.
                    let logical = position.to_logical::<f32>(gl.window().scale_factor());
                    self.state.pointer_position = Some((logical.x, logical.y));
                }
            }

            WindowEvent::MouseInput { button, state, .. } => {
                // Forward to the UI layer.
                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.handle_mouse_button(button, state);
                }

                let has_mouse = mouse::has_any_mouse_controller(&self.console);
                let has_scope = mouse::has_super_scope(&self.console);
                let click_captured_mouse = mouse::has_click_captured_mouse(&self.console);
                let captures_on_click = has_scope || click_captured_mouse;
                let clicked = match button {
                    winit::event::MouseButton::Left => Some(mouse::MouseButton::Left),
                    winit::event::MouseButton::Right => Some(mouse::MouseButton::Right),
                    _ => None,
                };

                // Left-click grabs immediately so the same click is also forwarded
                // as a button press (unlike deferring to the next frame, which
                // would swallow Zapper shots and Arkanoid trigger presses).
                // Exception: if the mouse was released by Escape, the click only
                // re-grabs and must NOT be forwarded to the NES controller.
                let mut should_discard_grab_click = false;
                if !self.state.mouse_grabbed
                    && state == ElementState::Pressed
                    && clicked
                        .is_some_and(|btn| mouse::click_captures(has_mouse, captures_on_click, btn))
                {
                    let was_released_by_escape = self.state.mouse_released_by_escape;
                    self.state.mouse_released_by_escape = false;
                    let should_grab = crate::nes::input::mouse_mapping::should_grab_mouse_input(
                        true,
                        self.state.window_focused,
                        false,
                    );
                    if should_grab {
                        if let Some(ref mut gl) = self.gl_wrapper {
                            let _ = gl.set_mouse_grab_locked();
                            gl.window().set_cursor_visible(false);
                            // Centre virtual cursor and immediately sync NES coords.
                            // A Super Scope starts where the player saw the pointer.
                            let (w, h) = gl.window_size();
                            let (cx, cy) = self
                                .state
                                .pointer_position
                                .filter(|_| has_scope)
                                .unwrap_or((w as f32 / 2.0, h as f32 / 2.0));
                            self.state.virtual_cursor = (cx, cy);
                            self.state.last_zapper_position = mouse::update_mouse_motion(
                                &mut self.console,
                                cx as i32,
                                cy as i32,
                                w,
                                h,
                            );
                        }
                        self.state.mouse_grabbed = true;
                        if !mouse::forwards_capturing_click(
                            has_scope,
                            click_captured_mouse,
                            was_released_by_escape,
                        ) {
                            should_discard_grab_click = true;
                        }
                    }
                }

                // Route button to NES controller if grabbed (but not for the
                // re-grab click itself, which is silently discarded).
                if (has_mouse || captures_on_click)
                    && self.state.mouse_grabbed
                    && !should_discard_grab_click
                    && let Some(btn) = clicked
                {
                    mouse::update_mouse_button(
                        &mut self.console,
                        btn,
                        state == ElementState::Pressed,
                    );
                }
            }

            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(ref mut gl) = self.gl_wrapper {
                    gl.handle_mouse_wheel(delta);
                }
            }

            WindowEvent::RedrawRequested => {
                // If autorun signalled exit during the last frame, exit now.
                if self.autorun_exit.is_some() {
                    event_loop.exit();
                    return;
                }

                // When using manual frame throttle (vsync off or window unfocused),
                // the OS (e.g. macOS ProMotion at 120 Hz) may deliver RedrawRequested
                // more frequently than our WaitUntil deadline. Guard against double-
                // stepping the emulator by skipping emulation if not enough time has
                // elapsed since the last frame.
                let using_manual_throttle =
                    should_use_manual_frame_throttle(self.vsync_enabled, self.state.window_focused);
                // The Game Boy has no audio output, so there is no ring-buffer
                // back-pressure to limit the frame rate in vsync+focused mode.
                // Likewise, when the NES runs with audio disabled (--no-audio),
                // there is no ring-buffer back-pressure either.
                // Apply the same elapsed-time guard in both cases.
                let is_game_boy = self.console.system_type() == SystemType::GameBoy;
                let audio_disabled = self.audio.is_none();
                let frame_guard =
                    needs_frame_guard(using_manual_throttle, is_game_boy, audio_disabled);
                let skip_emulation = if frame_guard {
                    let target = self.console.target_frame_duration();
                    // Allow a small tolerance (half a frame) to avoid skipping
                    // frames when the deadline fires slightly early.
                    self.last_frame_rendered.elapsed() < target / 2
                } else {
                    false
                };

                if !skip_emulation {
                    // Run one frame of emulation
                    self.run_frame();
                    self.last_frame_rendered = Instant::now();
                    // Record timestamp for FPS counter (only real emulation frames).
                    self.frame_timestamps.push_back(self.last_frame_rendered);
                    let window = std::time::Duration::from_secs(1);
                    while self.frame_timestamps.front().is_some_and(|t| {
                        self.last_frame_rendered.saturating_duration_since(*t) > window
                    }) {
                        self.frame_timestamps.pop_front();
                    }
                }

                // If autorun signalled exit during this frame, exit now.
                if self.autorun_exit.is_some() {
                    event_loop.exit();
                    return;
                }

                // Sync mouse grab state each frame.
                self.sync_mouse_grab_state();

                // Render and apply debugger UI actions
                let action = if let Some(ref mut gl) = self.gl_wrapper {
                    if self.console.as_nes().is_some() {
                        gl.update_breakpoints(self.debugger_controller.breakpoints());
                    } else if self.console.as_gameboy().is_some() {
                        gl.update_gb_breakpoints(self.gb_debugger_controller.breakpoints());
                    } else if let Some(gba) = self.console.as_gba_mut() {
                        gl.update_gba_breakpoints(self.gba_debugger_controller.breakpoints());
                        if self.state.debugger_open {
                            let snapshot = gl
                                .gba_debugger_view()
                                .snapshot(gba, self.gba_debugger_controller.trace());
                            gl.set_gba_debugger_snapshot(snapshot);
                        }
                        if (self.state.debugger_open || self.run_to_wait.is_some())
                            && gl.is_gba_ppu_viewer_visible()
                        {
                            gl.set_gba_ppu_viewer_snapshot(GbaPpuViewerSnapshot::capture(gba));
                        }
                    } else if let Some(snes) = self.console.as_snes() {
                        gl.update_snes_breakpoints(self.snes_debugger_controller.breakpoints());
                        if self.state.debugger_open
                            && let Some(snapshot) = gl
                                .snes_debugger_view()
                                .snapshot(snes, self.snes_debugger_controller.trace())
                        {
                            gl.set_snes_debugger_snapshot(snapshot);
                        }
                        let spc = gl.spc_window_mut();
                        spc.set_breakpoints(self.snes_debugger_controller.spc_breakpoints());
                        if self.state.debugger_open
                            && spc.is_open()
                            && let Some(snapshot) = spc
                                .view()
                                .snapshot(snes, self.snes_debugger_controller.spc_trace())
                        {
                            spc.set_snapshot(snapshot);
                        }
                        if (self.state.debugger_open || self.run_to_wait.is_some())
                            && gl.is_snes_ppu_viewer_visible()
                            && let Some(clock) = snes.debug_probe().map(|p| p.master_clock)
                            && let Some(snapshot) = crate::snes::debugging::ppu_viewer::capture(
                                snes,
                                gl.snes_ppu_viewer_needs_screens(clock),
                            )
                        {
                            gl.set_snes_ppu_viewer_snapshot(snapshot, clock);
                        }
                    }
                    let now = Instant::now();
                    gl.set_run_to_wait(self.run_to_wait.map(|wait| {
                        let irq_timer_off = self
                            .console
                            .as_snes()
                            .is_some_and(crate::snes::debugging::controller::irq_timer_off);
                        wait.card(now, self.state.paused, irq_timer_off)
                    }));
                    let crosshair =
                        mouse::zapper_crosshair(&self.console, self.state.last_zapper_position)
                            .or_else(|| {
                                mouse::super_scope_sight(
                                    &self.console,
                                    self.state.mouse_grabbed,
                                    self.state.last_zapper_position,
                                )
                            });
                    let overlay = self
                        .state
                        .overlay_text(&self.console, self.autorun_state.as_ref());

                    let fps = self.frame_timestamps.len();

                    gl.render(
                        &self.console,
                        self.state.debugger_open,
                        overlay.as_deref(),
                        false,
                        crosshair,
                        if self.state.show_fps { Some(fps) } else { None },
                    )
                } else {
                    Default::default()
                };
                if let Some(nes) = self.console.as_nes_mut() {
                    self.debugger_controller.apply_ui_action(nes, action);
                }
                // What a GB, GBA or SNES window asked for: a run-to begins a wait, any other command
                // (a step, Continue, Run to next scanline) ends one.
                let mut begun = None;
                let mut other_command = false;
                if let Some(gb) = self.console.as_gameboy_mut()
                    && let Some(ref mut gl) = self.gl_wrapper
                {
                    let gb_action = gl.take_gb_debugger_action();
                    begun = crate::gb::debugging::ui::run_to_event(&gb_action);
                    other_command = gb_action.step_over
                        || gb_action.step_into
                        || gb_action.continue_run
                        || gb_action.run_to_next_scanline;
                    gb.apply_ui_action_with_controller(&mut self.gb_debugger_controller, gb_action);
                } else if let Some(gba) = self.console.as_gba_mut()
                    && let Some(ref mut gl) = self.gl_wrapper
                {
                    let gba_action = gl.take_gba_debugger_action();
                    begun = crate::gba::debugging::ui::run_to_event(&gba_action);
                    other_command = gba_action.step_over
                        || gba_action.step_into
                        || gba_action.continue_run
                        || gba_action.run_to_next_scanline;
                    self.gba_debugger_controller
                        .apply_ui_action(gba, gba_action);
                } else if let Some(snes) = self.console.as_snes_mut()
                    && let Some(ref mut gl) = self.gl_wrapper
                {
                    let snes_action = gl.take_snes_debugger_action();
                    let spc_action = gl.spc_window_mut().take_action();
                    begun = crate::snes::debugging::ui::run_to_event(&snes_action)
                        .or_else(|| crate::snes::debugging::spc_ui::spc_run_to_event(&spc_action));
                    other_command = snes_action.step_over
                        || snes_action.step_into
                        || snes_action.continue_run
                        || snes_action.run_to_next_scanline
                        || spc_action.step_over
                        || spc_action.step_into
                        || spc_action.continue_run
                        || spc_action.run_to_next_scanline;
                    self.snes_debugger_controller
                        .apply_ui_action(snes, snes_action);
                    self.snes_debugger_controller
                        .apply_spc_ui_action(snes, spc_action);
                    follow_snes_debugger(
                        gl.spc_window_mut(),
                        snes_action.continue_run || spc_action.continue_run,
                        self.snes_debugger_controller.take_spc_breakpoint_stop(),
                    );
                }
                self.sync_from_controller();
                self.run_to_wait = next_wait(
                    self.run_to_wait,
                    begun,
                    other_command,
                    self.debugger_open(),
                    Instant::now(),
                );
            }

            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        // DeviceEvent::MouseMotion delivers raw deltas regardless of whether
        // the cursor is inside the window — this is the winit equivalent of
        // SDL2's SDL_CaptureMouse(true) + SDL_SetRelativeMouseMode(false).
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if !self.state.mouse_grabbed {
                return;
            }

            let (w, h) = self
                .gl_wrapper
                .as_ref()
                .map(|gl| gl.window_size())
                .unwrap_or((320, 240));

            let click_captured_mouse = mouse::has_click_captured_mouse(&self.console);
            if click_captured_mouse {
                // The SNES's SNES Mouse: crossing the picture crosses the game screen.
                let (picture_w, picture_h) = mouse::picture_size(&self.console, w, h);
                mouse::apply_snes_console_mouse_motion(
                    &mut self.console,
                    &mut self.state.snes_mouse_motion,
                    dx as f32,
                    dy as f32,
                    picture_w,
                    picture_h,
                );
            }
            if !mouse::virtual_cursor_aims(
                click_captured_mouse,
                mouse::has_super_scope(&self.console),
            ) {
                return;
            }
            if !click_captured_mouse
                && mouse::has_snes_mouse(&self.console)
                && !mouse::has_zapper(&self.console)
            {
                // SNES Mouse: pass raw deltas directly.
                // Zapper takes precedence — if a Zapper is also connected,
                // fall through to the virtual-cursor path (matching SDL logic).
                mouse::apply_snes_mouse_relative_motion(
                    &mut self.console,
                    dx as i32,
                    dy as i32,
                    w,
                    h,
                );
            } else {
                // Zapper / Arkanoid: accumulate deltas into a virtual cursor
                // position clamped to the window, then map to NES coordinates.
                // This replicates SDL2's behaviour where absolute x,y was still
                // available because SDL2 synthesised it from deltas internally.
                let (new_vx, new_vy) = mouse::accumulate_virtual_cursor(
                    self.state.virtual_cursor,
                    dx as f32,
                    dy as f32,
                    w,
                    h,
                );
                self.state.virtual_cursor = (new_vx, new_vy);

                self.state.last_zapper_position = mouse::update_mouse_motion(
                    &mut self.console,
                    new_vx as i32,
                    new_vy as i32,
                    w,
                    h,
                );
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(feature = "wry-ui")]
        if let Some(ui) = &self.wry_ui {
            static TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n % 600 == 300 {
                self.app_context
                    .borrow_mut()
                    .add_toast(format!("Hello from TypeScript in a webview ({n})"));
            }
            let t = self.app_context.borrow_mut().take_toasts();
            ui.pump();
            ui.push_toasts(&t);
            if let Some(gl) = &self.gl_wrapper {
                gl.make_current();
                let w = gl.winit_window();
                let sz = w.inner_size().to_logical::<u32>(w.scale_factor());
                ui.resize(sz.width, sz.height);
            }
        }
        // Poll gamepad events before requesting redraw.
        if let Some(ref mut gp) = self.gamepad {
            let changes = gp.process_events(&mut self.console);
            self.state.gamepad_count = gp.connected_count();

            if self.gamepad_init_toast_shown {
                // Show hot-plug toasts. The init toast guard avoids
                // double-toasting the startup connections on macOS where
                // IOKit enumerates asynchronously.
                for change in changes {
                    let toast = match change {
                        GamepadChange::Connected(p) => gamepad_connected_toast_message(p),
                        GamepadChange::Disconnected(p) => gamepad_disconnected_toast_message(p),
                    };
                    self.app_context.borrow_mut().add_toast(&toast);
                }
            } else {
                // Show the one-shot init toast on the first process_events() call.
                self.gamepad_init_toast_shown = true;
                let toast = if self.gamepad_init_failed {
                    "Gamepad init failed: using keyboard controls".to_string()
                } else {
                    gamepad_init_toast_message(self.gamepads_enabled, gp.connected_count())
                };
                self.app_context.borrow_mut().add_toast(&toast);
            }
        }

        if let Some(ref gl) = self.gl_wrapper {
            if self.state.paused {
                // Throttle to ~20fps while paused to avoid spinning the CPU/GPU.
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(50),
                ));
                // Allow display to sleep when paused.
                if let Some(ref mut si) = self.sleep_inhibitor {
                    si.deactivate();
                }
            } else if should_use_manual_frame_throttle(
                self.vsync_enabled,
                self.state.window_focused,
            ) || self.console.as_gameboy().is_some()
            {
                // Manual frame limiting: advance deadline by target interval.
                // The GameBoy branch is included here because it has no audio
                // back-pressure to naturally throttle the frame rate; without
                // an explicit WaitUntil the event loop would Poll at the
                // display's full refresh rate (e.g. 120 Hz on ProMotion Macs).
                let target = self.console.target_frame_duration();
                self.next_frame_deadline += target;
                // Clamp to at least now to avoid spinning on past deadlines.
                let now = Instant::now();
                if self.next_frame_deadline < now {
                    self.next_frame_deadline = now;
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame_deadline));
                // Prevent display from sleeping while emulating.
                if let Some(ref mut si) = self.sleep_inhibitor {
                    si.activate();
                }
            } else {
                event_loop.set_control_flow(ControlFlow::Poll);
                // Prevent display from sleeping while emulating.
                if let Some(ref mut si) = self.sleep_inhibitor {
                    si.activate();
                }
            }
            gl.window().request_redraw();
        }
    }
}

/// Returns true when the audio device should be paused (cpal callback outputs
/// silence without counting underruns).
///
/// Audio must be paused both when the window loses focus (existing behaviour)
/// and when the emulator is paused in the debugger.  Without the debugger
/// guard, starting with `--debugger` resumes the audio device immediately but
/// never produces samples, causing continuous underrun warnings.
fn audio_should_be_paused(window_focused: bool, debugger_paused: bool) -> bool {
    !window_focused || debugger_paused
}

/// Returns true when frames must be throttled with a manual timer (WaitUntil)
/// rather than relying on vsync to pace the event loop.
///
/// When `vsync_enabled` is false the manual timer is always needed.  When the
/// window loses focus the OS may stop blocking on vsync (especially on macOS),
/// and the audio device is paused, removing the ring-buffer back-pressure that
/// would otherwise limit frame rate.  Using a manual WaitUntil deadline in that
/// case prevents the emulator from running at unconstrained speed.
pub fn should_use_manual_frame_throttle(vsync_enabled: bool, window_focused: bool) -> bool {
    !vsync_enabled || !window_focused
}

/// Returns true when an elapsed-time frame guard is needed to prevent the
/// emulator from running faster than the target hardware frame rate.
///
/// The frame guard is required whenever there is no other mechanism providing
/// back-pressure:
/// - Manual throttle mode (vsync off or window unfocused): WaitUntil provides
///   the deadline but RedrawRequested can arrive early; the guard prevents
///   double-stepping.
/// - Game Boy: the GB has no audio output so there is no ring-buffer
///   back-pressure to pace the event loop in vsync+focused mode.
/// - Audio disabled (`--no-audio`): when the user runs with audio disabled,
///   the NES ring-buffer back-pressure is absent and the emulator would
///   otherwise run uncapped.
fn needs_frame_guard(using_manual_throttle: bool, is_game_boy: bool, audio_disabled: bool) -> bool {
    using_manual_throttle || is_game_boy || audio_disabled
}

/// Extracts the NES ROM paths from catalog CSV content, skipping the header.
///
/// The catalog CSV also lists Game Boy ROMs for the ROM browser, but the
/// in-emulator cartridge switch dialog can only load NES cartridges.
fn nes_catalog_lines(content: &str) -> Vec<String> {
    content
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| {
            std::path::Path::new(line)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("nes"))
        })
        .map(ToString::to_string)
        .collect()
}

/// The SPC700 window after the debugger acted: F5 or Continue from either
/// window means back to playing, so it closes with the CPU window; an SPC700
/// breakpoint (or step) that stopped the game opens it, with focus on it.
fn follow_snes_debugger(
    window: &mut crate::snes::debugging::spc_window::SpcWindowState,
    continued: bool,
    spc_breakpoint_stop: bool,
) {
    if spc_breakpoint_stop {
        window.open_with_focus();
    } else if continued {
        window.close();
    }
}

/// F10 (`over`) or F11 on an SNES game: the keys act on the window in front,
/// so they step the SPC700 while its window has focus and the 65816 otherwise.
fn step_snes(
    controller: &mut SnesDebuggerController,
    snes: &mut crate::snes::console::Snes,
    spc_focus: bool,
    over: bool,
) {
    match (spc_focus, over) {
        (true, true) => controller.spc_step_over(snes),
        (true, false) => controller.spc_step_into(snes),
        (false, true) => controller.step_over(snes),
        (false, false) => controller.step_into(snes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_closes_the_spc700_window_and_an_spc700_breakpoint_opens_it_with_focus() {
        use crate::snes::debugging::spc_window::SpcWindowState;
        let mut window = SpcWindowState::default();
        follow_snes_debugger(&mut window, false, true);
        assert!(
            window.is_open() && window.has_focus(),
            "a breakpoint opens it"
        );
        follow_snes_debugger(&mut window, false, false);
        assert!(window.is_open(), "nothing happened, nothing changes");
        follow_snes_debugger(&mut window, true, false);
        assert!(!window.is_open(), "Continue closes it");
        follow_snes_debugger(&mut window, true, false);
        assert!(
            !window.is_open(),
            "and the next F5 opens the CPU window only"
        );
    }

    #[test]
    fn snes_step_keys_step_the_processor_whose_window_is_in_front() {
        use crate::snes::debugging::test_support::snes_running;
        for over in [false, true] {
            let mut snes = snes_running(&[0xEA, 0xEA, 0x80, 0xFE]);
            snes.load_spc_program_for_test(0x0200, &[0x00, 0x00, 0x2F, 0xFE]);
            let mut dbg = SnesDebuggerController::new(true);
            step_snes(&mut dbg, &mut snes, true, over);
            assert_eq!(
                snes.spc_debug_view().unwrap().pc,
                0x0201,
                "the SPC700 stepped"
            );
            assert_eq!(dbg.spc_trace().len(), 1);

            let mut snes = snes_running(&[0xEA, 0xEA, 0x80, 0xFE]);
            let mut dbg = SnesDebuggerController::new(true);
            step_snes(&mut dbg, &mut snes, false, over);
            assert_eq!(dbg.trace().len(), 1, "the 65816 stepped");
            assert_eq!(snes.debug_probe().unwrap().pc, 0x8001);
        }
    }

    /// A named check of one shared recording's bytes.
    type RecordingCheck = (&'static str, fn(&[u8]));

    /// Run each check on its own named thread against one shared recording, so a
    /// recording made once serves them all even where nextest gives every test its
    /// own process (nr-ps52). A failing check panics under its own name; this
    /// joins every thread, then fails naming each check that did.
    fn run_checks_in_parallel(recording: &[u8], checks: &[RecordingCheck]) {
        let failed: Vec<&str> = std::thread::scope(|scope| {
            let handles: Vec<_> = checks
                .iter()
                .map(|&(name, check)| {
                    let handle = std::thread::Builder::new()
                        .name(name.to_string())
                        .spawn_scoped(scope, move || check(recording))
                        .expect("spawn check thread");
                    (name, handle)
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|(name, handle)| handle.join().is_err().then_some(name))
                .collect()
        });
        assert!(failed.is_empty(), "failed checks: {failed:?}");
    }

    // ── GBA autorun record and replay (nr-gghl.1) ─────────────────────────────

    mod gba_autorun {
        use super::*;
        use crate::platform::app_context::AppContext;
        use crate::platform::autorun::{
            AutorunFormat, CHECKPOINT_INTERVAL_FRAMES, PACKED_STATE_MAGIC, autorun_path_for_rom,
            load_autorun_file, unpack_state,
        };
        use crate::platform::config::Config;
        use std::cell::RefCell;
        use std::path::{Path, PathBuf};
        use std::rc::Rc;

        const ROM: &str = "roms/gba/automated_tests/armwrestler/armwrestler.gba";
        /// Long enough for two interval checkpoints and the final one.
        const FRAMES: u32 = CHECKPOINT_INTERVAL_FRAMES * 2 + 40;
        const BUTTON_A: u8 = 0;
        const BUTTON_START: u8 = 3;
        const BUTTON_DOWN: u8 = 5;
        const BUTTON_L: u8 = 8;
        const BUTTON_R: u8 = 9;

        /// Copy the ROM into its own directory, since the recording lives beside it.
        fn rom_in_tempdir() -> (tempfile::TempDir, PathBuf) {
            let dir = tempfile::tempdir().expect("tempdir");
            let rom = dir.path().join("armwrestler.gba");
            std::fs::copy(ROM, &rom).expect("copy GBA ROM");
            (dir, rom)
        }

        /// Record the scripted run once and return the bytes of its `.autorun` file.
        fn scripted_recording() -> Vec<u8> {
            let (_dir, rom) = rom_in_tempdir();
            record(&rom);
            std::fs::read(autorun_path_for_rom(&rom)).expect("read recording")
        }

        /// A fresh directory holding the ROM and a copy of `recording` beside it.
        fn recorded_rom_in_tempdir(recording: &[u8]) -> (tempfile::TempDir, PathBuf) {
            let (dir, rom) = rom_in_tempdir();
            std::fs::write(autorun_path_for_rom(&rom), recording).expect("copy recording");
            (dir, rom)
        }

        fn event_loop_for(rom: &Path, headless: bool) -> NativeEventLoop {
            let mut config = Config::default();
            config.gba.bios_path = Some("embedded".to_string());
            config.gba.skip_bios_intro = true;
            config.frontend.gamepads_enabled = false;
            let app_context = Rc::new(RefCell::new(AppContext::new_with_config(config)));
            let console = crate::platform::rom_loader::load_console(
                &app_context,
                rom.to_str().expect("utf-8 path"),
            )
            .expect("load GBA console");
            assert_eq!(console.system_type(), SystemType::Gba);
            NativeEventLoop::new(app_context, console, None, Tracing::default(), headless)
        }

        /// The buttons a player holds on frame `frame`, L and R included.
        fn scripted_buttons(frame: u32) -> [(u8, bool); 5] {
            [
                (BUTTON_START, (20..24).contains(&frame)),
                (BUTTON_DOWN, frame % 60 < 4),
                (BUTTON_A, (400..404).contains(&frame)),
                (
                    BUTTON_L,
                    (100..160).contains(&frame) || (500..520).contains(&frame),
                ),
                (BUTTON_R, (200..260).contains(&frame)),
            ]
        }

        /// Record `FRAMES` frames of scripted play through the windowed frame path.
        fn record(rom: &Path) {
            let mut lp = event_loop_for(rom, false);
            lp.init_autorun(
                AutorunMode::Record,
                rom.to_str().unwrap(),
                false,
                false,
                None,
                AutorunFormat::Binary,
            )
            .expect("init recording");
            for frame in 0..FRAMES {
                for (button, pressed) in scripted_buttons(frame) {
                    lp.console.set_button(0, button, pressed);
                }
                lp.run_frame();
            }
            lp.finish_recording().expect("save recording");
        }

        fn play_headless(rom: &Path, from_checkpoint: Option<i64>) -> Result<(), String> {
            let mut lp = event_loop_for(rom, true);
            lp.init_autorun(
                AutorunMode::Playback,
                rom.to_str().unwrap(),
                false,
                false,
                from_checkpoint,
                AutorunFormat::Binary,
            )?;
            lp.run_headless()
        }

        fn gba_recording_keeps_l_and_r(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let file = load_autorun_file(&autorun_path_for_rom(&rom), None).expect("load");
            assert_eq!(file.frames.len(), FRAMES as usize);
            assert_eq!(file.frames[120].player2, 0b01, "L held on frame 120");
            assert_eq!(file.frames[220].player2, 0b10, "R held on frame 220");
            assert_eq!(
                file.frames[300].player2, 0,
                "no shoulder button on frame 300"
            );
            assert!(
                file.checkpoints.len() >= 3,
                "two interval checkpoints and a final one"
            );
        }

        fn gba_playback_presses_l_and_r_again(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let mut lp = event_loop_for(&rom, false);
            lp.init_autorun(
                AutorunMode::Playback,
                rom.to_str().unwrap(),
                false,
                false,
                None,
                AutorunFormat::Binary,
            )
            .expect("init playback");
            // Frames 0..=120 played: the input on the pad is frame 120's, where L is held.
            for _ in 0..=120 {
                lp.run_frame();
            }
            assert_eq!(lp.console.get_joypad_button_states(2), 0b01, "L held again");
            for _ in 121..=220 {
                lp.run_frame();
            }
            assert_eq!(lp.console.get_joypad_button_states(2), 0b10, "R held again");
        }

        fn gba_recording_replays_headless_with_checkpoints(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            assert_eq!(
                play_headless(&rom, None),
                Err("AUTORUN_EXIT:0".to_string()),
                "every checkpoint CRC must match"
            );
        }

        fn gba_recording_stores_packed_checkpoint_states(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let file = load_autorun_file(&autorun_path_for_rom(&rom), None).expect("load");
            assert!(file.checkpoints.len() >= 3);
            for (i, cp) in file.checkpoints.iter().enumerate() {
                assert!(
                    cp.state_bytes.starts_with(PACKED_STATE_MAGIC),
                    "checkpoint {i} is stored packed"
                );
                let mut console = event_loop_for(&rom, true).console;
                console
                    .load_state_bytes(&unpack_state(&cp.state_bytes).expect("unpacks"))
                    .unwrap_or_else(|e| panic!("checkpoint {i} loads into a GBA console: {e}"));
            }
        }

        /// The desktop packs with the web's own `pack_state`, so its recording is shaped like a
        /// web run: each packed checkpoint must restore and verify the rest.
        fn gba_recording_replays_headless_from_every_packed_checkpoint(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let checkpoints = load_autorun_file(&autorun_path_for_rom(&rom), None)
                .expect("load")
                .checkpoints;
            assert!(checkpoints.len() >= 3);
            for k in 0..checkpoints.len() as i64 {
                assert_eq!(
                    play_headless(&rom, Some(k)),
                    Err("AUTORUN_EXIT:0".to_string()),
                    "playback from packed checkpoint {k} must verify"
                );
            }
        }

        fn gba_recording_extends_from_its_checkpoints(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let mut lp = event_loop_for(&rom, false);
            lp.init_autorun(
                AutorunMode::Record,
                rom.to_str().unwrap(),
                false,
                true,
                None,
                AutorunFormat::Binary,
            )
            .expect("extend restores a GBA checkpoint");
            // Replay the stretch between the last two checkpoints, then record more.
            for _ in 0..(FRAMES + 60) {
                lp.run_frame();
            }
            let state = lp.autorun_state.as_ref().expect("autorun state");
            assert_eq!(
                state.crc_mismatches(),
                0,
                "the replayed stretch must not diverge"
            );
            assert!(
                state.total_frames() > FRAMES as usize,
                "new frames were recorded"
            );
            lp.finish_recording().expect("save extended recording");
            assert_eq!(
                play_headless(&rom, None),
                Err("AUTORUN_EXIT:0".to_string()),
                "the extended recording replays from the start"
            );
        }

        /// Every check of the scripted GBA recording, against one recording.
        #[test]
        fn gba_autorun_scripted_recording_checks() {
            run_checks_in_parallel(
                &scripted_recording(),
                &[
                    ("gba_recording_keeps_l_and_r", gba_recording_keeps_l_and_r),
                    (
                        "gba_playback_presses_l_and_r_again",
                        gba_playback_presses_l_and_r_again,
                    ),
                    (
                        "gba_recording_replays_headless_with_checkpoints",
                        gba_recording_replays_headless_with_checkpoints,
                    ),
                    (
                        "gba_recording_stores_packed_checkpoint_states",
                        gba_recording_stores_packed_checkpoint_states,
                    ),
                    (
                        "gba_recording_replays_headless_from_every_packed_checkpoint",
                        gba_recording_replays_headless_from_every_packed_checkpoint,
                    ),
                    (
                        "gba_recording_extends_from_its_checkpoints",
                        gba_recording_extends_from_its_checkpoints,
                    ),
                ],
            );
        }
    }

    // ── SNES autorun record and replay (nr-ughd.1) ────────────────────────────

    mod snes_autorun {
        use super::*;
        use crate::platform::app_context::AppContext;
        use crate::platform::autorun::{
            AutorunFormat, CHECKPOINT_INTERVAL_FRAMES, autorun_path_for_rom, load_autorun_file,
            recalculate_rom_checkpoint_crcs, save_autorun_file,
        };
        use crate::platform::config::Config;
        use std::cell::RefCell;
        use std::path::{Path, PathBuf};
        use std::rc::Rc;

        /// RotZoom reads A, B, L, R and the d-pad: L and R rotate the plane, so
        /// a lost shoulder button changes the screen and its checkpoint CRCs.
        const ROM: &str = "roms/snes/automated_tests/snes_test_roms/PeterLemon/SNES-PPU-Mode7/RotZoom/RotZoom.sfc";
        /// Long enough for two interval checkpoints and the final one.
        const FRAMES: u32 = CHECKPOINT_INTERVAL_FRAMES * 2 + 40;
        const BUTTON_A: u8 = 0;
        const BUTTON_START: u8 = 3;
        const BUTTON_UP: u8 = 4;
        const BUTTON_L: u8 = 8;
        const BUTTON_R: u8 = 9;
        const BUTTON_X: u8 = 10;
        const BUTTON_Y: u8 = 11;

        /// Copy the ROM into its own directory, since the recording lives beside it.
        fn rom_in_tempdir() -> (tempfile::TempDir, PathBuf) {
            let dir = tempfile::tempdir().expect("tempdir");
            let rom = dir.path().join("RotZoom.sfc");
            std::fs::copy(ROM, &rom).expect("copy SNES ROM");
            (dir, rom)
        }

        /// Record the scripted run once and return the bytes of its `.autorun` file.
        fn scripted_recording() -> Vec<u8> {
            let (_dir, rom) = rom_in_tempdir();
            record(&rom);
            std::fs::read(autorun_path_for_rom(&rom)).expect("read recording")
        }

        /// A fresh directory holding the ROM and a copy of `recording` beside it.
        fn recorded_rom_in_tempdir(recording: &[u8]) -> (tempfile::TempDir, PathBuf) {
            let (dir, rom) = rom_in_tempdir();
            std::fs::write(autorun_path_for_rom(&rom), recording).expect("copy recording");
            (dir, rom)
        }

        fn app_context() -> Rc<RefCell<AppContext>> {
            let mut config = Config::default();
            config.frontend.gamepads_enabled = false;
            Rc::new(RefCell::new(AppContext::new_with_config(config)))
        }

        fn event_loop_for(rom: &Path, headless: bool) -> NativeEventLoop {
            let app_context = app_context();
            let console = crate::platform::rom_loader::load_console(
                &app_context,
                rom.to_str().expect("utf-8 path"),
            )
            .expect("load SNES console");
            assert_eq!(console.system_type(), SystemType::Snes);
            NativeEventLoop::new(app_context, console, None, Tracing::default(), headless)
        }

        /// The buttons player 1 holds on frame `frame`, L, R, X and Y included.
        fn scripted_buttons(frame: u32) -> [(u8, bool); 7] {
            [
                (BUTTON_START, (20..24).contains(&frame)),
                (BUTTON_UP, frame % 60 < 4),
                (BUTTON_A, (400..404).contains(&frame)),
                (
                    BUTTON_L,
                    (100..160).contains(&frame) || (500..520).contains(&frame),
                ),
                (BUTTON_R, (200..260).contains(&frame)),
                (BUTTON_X, (300..310).contains(&frame)),
                (BUTTON_Y, (320..330).contains(&frame)),
            ]
        }

        /// Record `FRAMES` frames of scripted play through the windowed frame path.
        fn record(rom: &Path) {
            let mut lp = event_loop_for(rom, false);
            lp.init_autorun(
                AutorunMode::Record,
                rom.to_str().unwrap(),
                false,
                false,
                None,
                AutorunFormat::Binary,
            )
            .expect("init recording");
            for frame in 0..FRAMES {
                for (button, pressed) in scripted_buttons(frame) {
                    lp.console.set_button(0, button, pressed);
                }
                lp.run_frame();
            }
            lp.finish_recording().expect("save recording");
        }

        fn play_headless(rom: &Path, from_checkpoint: Option<i64>) -> Result<(), String> {
            let mut lp = event_loop_for(rom, true);
            lp.init_autorun(
                AutorunMode::Playback,
                rom.to_str().unwrap(),
                false,
                false,
                from_checkpoint,
                AutorunFormat::Binary,
            )?;
            lp.run_headless()
        }

        fn snes_recording_stores_plain_checkpoint_states(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let file = load_autorun_file(&autorun_path_for_rom(&rom), None).expect("load");
            assert!(!file.checkpoints.is_empty());
            for (i, cp) in file.checkpoints.iter().enumerate() {
                assert!(
                    !cp.state_bytes.is_empty()
                        && !cp
                            .state_bytes
                            .starts_with(crate::platform::autorun::PACKED_STATE_MAGIC),
                    "SNES checkpoint {i} stays plain"
                );
            }
        }

        fn snes_recording_keeps_player1s_twelve_buttons(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let file = load_autorun_file(&autorun_path_for_rom(&rom), None).expect("load");
            assert_eq!(file.frames.len(), FRAMES as usize);
            assert_eq!(file.frames[21].player1, 0x08, "Start held on frame 21");
            assert_eq!(file.frames[120].player2, 0b0001, "L held on frame 120");
            assert_eq!(file.frames[220].player2, 0b0010, "R held on frame 220");
            assert_eq!(file.frames[305].player2, 0b0100, "X held on frame 305");
            assert_eq!(file.frames[325].player2, 0b1000, "Y held on frame 325");
            assert_eq!(file.frames[290].player2, 0, "no L/R/X/Y on frame 290");
            assert!(
                file.checkpoints.len() >= 3,
                "two interval checkpoints and a final one"
            );
        }

        fn snes_playback_presses_x_y_l_r_again(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let mut lp = event_loop_for(&rom, false);
            lp.init_autorun(
                AutorunMode::Playback,
                rom.to_str().unwrap(),
                false,
                false,
                None,
                AutorunFormat::Binary,
            )
            .expect("init playback");
            // After frames 0..=n the input on the pad is frame n's.
            let mut played = 0;
            for (frame, expected) in [(120, 0b0001), (220, 0b0010), (305, 0b0100), (325, 0b1000)] {
                while played <= frame {
                    lp.run_frame();
                    played += 1;
                }
                assert_eq!(lp.console.autorun_input().1, expected, "frame {frame}");
            }
        }

        fn snes_recording_replays_headless_from_checkpoint(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            assert_eq!(
                play_headless(&rom, Some(1)),
                Err("AUTORUN_EXIT:0".to_string()),
                "playback restored from checkpoint 1 must match the rest"
            );
        }

        fn snes_recording_extends_from_its_checkpoints(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let mut lp = event_loop_for(&rom, false);
            lp.init_autorun(
                AutorunMode::Record,
                rom.to_str().unwrap(),
                false,
                true,
                None,
                AutorunFormat::Binary,
            )
            .expect("extend restores an SNES checkpoint");
            // Replay the stretch between the last two checkpoints, then record more.
            for _ in 0..(FRAMES + 60) {
                lp.run_frame();
            }
            let state = lp.autorun_state.as_ref().expect("autorun state");
            assert_eq!(
                state.crc_mismatches(),
                0,
                "the replayed stretch must not diverge"
            );
            assert!(
                state.total_frames() > FRAMES as usize,
                "new frames were recorded"
            );
            lp.finish_recording().expect("save extended recording");
            assert_eq!(
                play_headless(&rom, None),
                Err("AUTORUN_EXIT:0".to_string()),
                "the extended recording replays from the start"
            );
        }

        fn snes_recording_with_stale_crcs_verifies_after_recalculation(recording: &[u8]) {
            let (_dir, rom) = recorded_rom_in_tempdir(recording);
            let path = autorun_path_for_rom(&rom);
            let mut file = load_autorun_file(&path, None).expect("load");
            for checkpoint in &mut file.checkpoints {
                checkpoint.screen_crc ^= 0xFFFF_FFFF;
            }
            save_autorun_file(&path, &file, AutorunFormat::Binary, None).expect("spoil CRCs");
            assert_ne!(
                play_headless(&rom, None),
                Err("AUTORUN_EXIT:0".to_string()),
                "spoiled CRCs must fail playback"
            );

            let rewritten = recalculate_rom_checkpoint_crcs(
                &app_context(),
                rom.to_str().expect("utf-8 path"),
                &mut file,
                |_, _| {},
            )
            .expect("recalculate an SNES recording");
            assert_eq!(rewritten, file.checkpoints.len());

            // The CRCs depend on the recorded input, so a replay that dropped
            // it could not pass for this one.
            let mut no_input = file.clone();
            no_input
                .frames
                .fill(crate::platform::autorun::AutorunFrame {
                    player1: 0,
                    player2: 0,
                });
            recalculate_rom_checkpoint_crcs(
                &app_context(),
                rom.to_str().expect("utf-8 path"),
                &mut no_input,
                |_, _| {},
            )
            .expect("recalculate the same run with no input");
            let crcs = |f: &crate::platform::autorun::AutorunFile| {
                f.checkpoints
                    .iter()
                    .map(|cp| cp.screen_crc)
                    .collect::<Vec<_>>()
            };
            assert_ne!(crcs(&no_input), crcs(&file), "input changes the screen");
            save_autorun_file(&path, &file, AutorunFormat::Binary, None).expect("save");
            assert_eq!(
                play_headless(&rom, None),
                Err("AUTORUN_EXIT:0".to_string()),
                "every recalculated checkpoint verifies"
            );
        }

        /// Every check of the scripted SNES recording, against one recording.
        #[test]
        fn snes_autorun_scripted_recording_checks() {
            run_checks_in_parallel(
                &scripted_recording(),
                &[
                    (
                        "snes_recording_stores_plain_checkpoint_states",
                        snes_recording_stores_plain_checkpoint_states,
                    ),
                    (
                        "snes_recording_keeps_player1s_twelve_buttons",
                        snes_recording_keeps_player1s_twelve_buttons,
                    ),
                    (
                        "snes_playback_presses_x_y_l_r_again",
                        snes_playback_presses_x_y_l_r_again,
                    ),
                    (
                        "snes_recording_replays_headless_from_checkpoint",
                        snes_recording_replays_headless_from_checkpoint,
                    ),
                    (
                        "snes_recording_extends_from_its_checkpoints",
                        snes_recording_extends_from_its_checkpoints,
                    ),
                    (
                        "snes_recording_with_stale_crcs_verifies_after_recalculation",
                        snes_recording_with_stale_crcs_verifies_after_recalculation,
                    ),
                ],
            );
        }
    }

    // ── cartridge switch dialog catalog filter ────────────────────────────────

    #[test]
    fn cart_switch_catalog_lists_only_nes_entries() {
        // The catalog CSV also contains GB/GBC/GBA/SNES ROMs for the ROM
        // browser, but the in-emulator switch dialog only supports NES.
        let csv = "path\n/roms/a.nes\n/roms/b.gb\n/roms/c.gbc\n/roms/d.NES\n/roms/e.gba\n/roms/f.sfc\n/roms/g.smc\n";
        let entries = nes_catalog_lines(csv);
        assert_eq!(
            entries,
            vec!["/roms/a.nes".to_string(), "/roms/d.NES".to_string()]
        );
    }

    #[test]
    fn manual_throttle_required_when_vsync_enabled_but_unfocused() {
        // Regression: window unfocused → audio paused → no ring-buffer back-pressure.
        // vsync may not block on non-focused windows, so we must throttle manually.
        assert!(
            should_use_manual_frame_throttle(true, false),
            "vsync=true, focused=false must require manual throttle"
        );
    }

    #[test]
    fn manual_throttle_not_required_when_vsync_enabled_and_focused() {
        assert!(
            !should_use_manual_frame_throttle(true, true),
            "vsync=true, focused=true should let vsync drive timing"
        );
    }

    #[test]
    fn manual_throttle_required_when_vsync_disabled() {
        assert!(should_use_manual_frame_throttle(false, true));
        assert!(should_use_manual_frame_throttle(false, false));
    }

    // ── needs_frame_guard (issue #2142) ───────────────────────────────────────

    #[test]
    fn frame_guard_required_when_manual_throttle_active() {
        assert!(
            needs_frame_guard(true, false, false),
            "manual throttle active must require frame guard"
        );
    }

    #[test]
    fn frame_guard_required_for_game_boy() {
        assert!(
            needs_frame_guard(false, true, false),
            "Game Boy has no audio back-pressure, must require frame guard"
        );
    }

    #[test]
    fn frame_guard_required_for_nes_when_audio_disabled() {
        // Regression: when NES is launched with --no-audio, there is no
        // ring-buffer back-pressure, so the emulator would run uncapped
        // without a frame guard.
        assert!(
            needs_frame_guard(false, false, true),
            "NES with audio disabled must require frame guard (issue #2142)"
        );
    }

    #[test]
    fn frame_guard_not_required_for_nes_with_audio_enabled_and_vsync_focused() {
        // Normal NES use: vsync focused + audio enabled → ring-buffer provides
        // back-pressure; no additional frame guard needed.
        assert!(
            !needs_frame_guard(false, false, false),
            "NES with audio enabled and vsync+focused must not require frame guard"
        );
    }

    // ── audio_should_be_paused (#1858) ────────────────────────────────────────

    #[test]
    fn audio_paused_when_debugger_active_and_window_focused() {
        // Starting with --debugger keeps the emulator paused before the first
        // frame.  Audio must also be paused so the cpal callback outputs
        // silence rather than counting underruns.
        assert!(
            audio_should_be_paused(true, true),
            "audio must be paused when debugger is active, even if window is focused"
        );
    }

    #[test]
    fn audio_paused_when_debugger_active_and_window_unfocused() {
        assert!(
            audio_should_be_paused(false, true),
            "audio must be paused when debugger is active and window is unfocused"
        );
    }

    #[test]
    fn audio_paused_when_window_not_focused_and_not_debugging() {
        assert!(
            audio_should_be_paused(false, false),
            "audio must be paused when window lacks focus (existing behaviour)"
        );
    }

    #[test]
    fn audio_plays_when_focused_and_emulator_running() {
        assert!(
            !audio_should_be_paused(true, false),
            "audio must play when window is focused and emulator is running"
        );
    }

    // ── autorun on the Game Boy and Game Boy Color (nr-516e.1) ───────────────

    const AUTORUN_GB_ROM: &str =
        "roms/gb/automated_tests/blargg/cpu_instrs/individual/01-special.gb";
    /// Past the second 300-frame checkpoint, so a recording carries two
    /// periodic checkpoints and the final one.
    const AUTORUN_GB_FRAMES: usize = 650;

    /// A desktop loop for `rom_path` with deterministic RAM, no audio and no window.
    fn autorun_gb_loop(
        rom_path: &str,
        hardware: Option<crate::gb::model::GbHardware>,
    ) -> NativeEventLoop {
        use crate::platform::app_context::{AppContext, IntoSharedAppContext};
        use crate::platform::config::{Config, FrontendConfig, RamInitMode};

        let mut config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                gamepads_enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        config.gb.hardware = hardware;
        let app_context = AppContext::new_with_config(config).into_shared();
        let console = crate::platform::rom_loader::load_console(&app_context, rom_path)
            .expect("load Game Boy ROM");
        NativeEventLoop::new(app_context, console, None, Tracing::default(), true)
    }

    /// Record a run of the blargg ROM through the windowed frame path, pressing
    /// buttons as a player would. Returns the temp dir holding the ROM copy and
    /// its `.autorun`, the ROM's path and the recording.
    fn record_gb(
        hardware: Option<crate::gb::model::GbHardware>,
    ) -> (
        tempfile::TempDir,
        String,
        crate::platform::autorun::AutorunFile,
    ) {
        use crate::platform::autorun::{AutorunFormat, autorun_path_for_rom, load_autorun_file};

        let temp = tempfile::TempDir::new().expect("create temp dir");
        let rom_path = temp.path().join("01-special.gb");
        std::fs::copy(AUTORUN_GB_ROM, &rom_path).expect("copy ROM");
        let rom_path = rom_path.to_str().expect("utf-8 path").to_string();

        let mut recorder = autorun_gb_loop(&rom_path, hardware);
        recorder
            .init_autorun(
                AutorunMode::Record,
                &rom_path,
                true,
                false,
                None,
                AutorunFormat::default(),
            )
            .expect("start recording");
        for frame in 0..AUTORUN_GB_FRAMES {
            // A player holding Start for a while, then tapping A (the keyboard
            // writes port 0, as the desktop's key handler does).
            recorder
                .console
                .set_button(0, 3, (100..160).contains(&frame));
            recorder.console.set_button(0, 0, frame % 40 < 5);
            recorder.run_frame();
        }
        recorder.finish_recording().expect("save recording");

        let recording =
            load_autorun_file(&autorun_path_for_rom(std::path::Path::new(&rom_path)), None)
                .expect("load recording");
        assert_eq!(recording.frames.len(), AUTORUN_GB_FRAMES);
        assert_eq!(recording.checkpoints.len(), 3, "two periodic and the final");
        // The keyboard's presses reach the recording as player 1 (Start is bit 3, A bit 0).
        assert_eq!(recording.frames[130].player1, 0b1000, "Start held");
        assert_eq!(recording.frames[200].player1, 0b0001, "A tapped");
        assert_eq!(recording.frames[210].player1, 0, "nothing held");
        (temp, rom_path, recording)
    }

    /// A desktop loop that has started headless playback of `rom_path`'s recording.
    fn start_headless_playback_gb(
        rom_path: &str,
        hardware: Option<crate::gb::model::GbHardware>,
        from_checkpoint: Option<i64>,
    ) -> NativeEventLoop {
        let mut player = autorun_gb_loop(rom_path, hardware);
        player
            .init_autorun(
                AutorunMode::Playback,
                rom_path,
                false,
                false,
                from_checkpoint,
                crate::platform::autorun::AutorunFormat::default(),
            )
            .expect("start playback");
        player
    }

    /// Run a started headless playback to its end and return the exit string the
    /// desktop turns into its exit code, and how many checkpoints it verified.
    fn finish_headless_playback_gb(mut player: NativeEventLoop) -> (String, usize) {
        let exit = player
            .run_headless_frames()
            .expect_err("playback ends with an exit string");
        let verified = player
            .autorun_state
            .as_ref()
            .map_or(0, AutorunState::total_checkpoints_verified);
        (exit, verified)
    }

    /// Record a run, then replay it headless.
    fn record_then_replay_gb(
        hardware: Option<crate::gb::model::GbHardware>,
        from_checkpoint: Option<i64>,
    ) -> (String, usize) {
        let (_temp, rom_path, recording) = record_gb(hardware);
        let player = start_headless_playback_gb(&rom_path, hardware, from_checkpoint);
        if let Some(cp) = from_checkpoint {
            // The console now holds the checkpoint's state, not a fresh power-on:
            // a static screen after the checkpoint would otherwise hide a lost restore.
            // The CPU's registers and cycle count identify the moment exactly.
            let cpu_of = |bytes: &[u8]| {
                serde_json::from_slice::<serde_json::Value>(bytes).expect("GB state is JSON")["cpu"]
                    .clone()
            };
            let checkpoint = &recording.checkpoints[cp as usize];
            assert_eq!(
                cpu_of(&player.console.save_state_bytes().expect("save state")),
                cpu_of(&checkpoint.state_bytes),
                "playback starts from the restored checkpoint state"
            );
        }
        finish_headless_playback_gb(player)
    }

    /// Record a run, spoil every checkpoint CRC (as an emulation change would),
    /// check playback now fails, recalculate the CRCs the way
    /// `--recalculate-autorun` does, and return the replay afterwards.
    fn recalculate_stale_gb_recording(
        hardware: Option<crate::gb::model::GbHardware>,
    ) -> (String, usize) {
        use crate::platform::autorun::{
            AutorunFormat, autorun_path_for_rom, recalculate_console_checkpoint_crcs,
            save_autorun_file,
        };

        let (_temp, rom_path, mut file) = record_gb(hardware);
        let autorun_path = autorun_path_for_rom(std::path::Path::new(&rom_path));
        let recorded_crcs: Vec<u32> = file.checkpoints.iter().map(|cp| cp.screen_crc).collect();
        for checkpoint in &mut file.checkpoints {
            checkpoint.screen_crc ^= 0xFFFF_FFFF;
        }
        save_autorun_file(&autorun_path, &file, AutorunFormat::default(), None)
            .expect("save spoiled recording");
        assert_eq!(
            finish_headless_playback_gb(start_headless_playback_gb(&rom_path, hardware, None)).0,
            "AUTORUN_EXIT:1",
            "spoiled CRCs fail playback"
        );

        let mut console = autorun_gb_loop(&rom_path, hardware).console;
        let mut progress = Vec::new();
        let updated =
            recalculate_console_checkpoint_crcs(&mut console, &mut file, |done, total| {
                progress.push((done, total))
            });
        assert_eq!(updated, 3);
        assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!(
            file.checkpoints
                .iter()
                .map(|cp| cp.screen_crc)
                .collect::<Vec<_>>(),
            recorded_crcs,
            "recalculation reads each CRC at the frame the recording took it"
        );
        save_autorun_file(&autorun_path, &file, AutorunFormat::default(), None)
            .expect("save recalculated recording");

        finish_headless_playback_gb(start_headless_playback_gb(&rom_path, hardware, None))
    }

    #[test]
    fn gb_recording_with_stale_crcs_verifies_after_recalculation() {
        let (exit, verified) = recalculate_stale_gb_recording(None);
        assert_eq!(exit, "AUTORUN_EXIT:0");
        assert_eq!(verified, 3);
    }

    #[test]
    fn cgb_recording_with_stale_crcs_verifies_after_recalculation() {
        let (exit, verified) =
            recalculate_stale_gb_recording(Some(crate::gb::model::GbHardware::Cgb));
        assert_eq!(exit, "AUTORUN_EXIT:0");
        assert_eq!(verified, 3);
    }

    #[test]
    fn gb_recording_replays_headless_from_a_checkpoint() {
        let (exit, verified) = record_then_replay_gb(None, Some(0));
        assert_eq!(exit, "AUTORUN_EXIT:0");
        assert_eq!(verified, 2, "the checkpoints after the one restored");
    }

    #[test]
    fn cgb_recording_replays_headless_from_a_checkpoint() {
        let (exit, verified) =
            record_then_replay_gb(Some(crate::gb::model::GbHardware::Cgb), Some(0));
        assert_eq!(exit, "AUTORUN_EXIT:0");
        assert_eq!(verified, 2, "the checkpoints after the one restored");
    }
}
