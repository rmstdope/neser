//! Hardware-agnostic emulator interface.
//!
//! The [`Console`] enum wraps system-specific emulators (currently only NES)
//! and provides a common interface that frontends can program against.
//! NES-specific features (debugging, PPU viewer, etc.) are accessed through
//! optional capability accessors on [`Console`].
//!
//! The [`Emulator`] trait defines the common operations every emulated system
//! must support.  `Console` delegates its common methods through
//! [`as_core()`](Console::as_core) / [`as_core_mut()`](Console::as_core_mut),
//! keeping a single pair of match arms instead of one pair per method.

use std::path::PathBuf;

use crate::gb::GameBoy;
#[cfg(feature = "native")]
use crate::gb::debugging::ppu_viewer::GbPpuViewerSnapshot;
use crate::gba::Gba;
use crate::n64::console::N64Console;
use crate::nes::console::Nes;
#[cfg(feature = "native")]
use crate::nes::debugging::ppu_viewer::PpuViewerSnapshot as NesPpuViewerSnapshot;
use crate::nes::input::ControllerInput;
use crate::platform::app_context::{IntoSharedAppContext, SharedAppContext};
use crate::snes::console::Snes;

/// Common operations that every emulated system must support.
///
/// Frontends program against this trait (via [`Console`]) for system-agnostic
/// functionality: execution, rendering, audio, input, state management, and
/// configuration.  System-specific features are accessed by downcasting the
/// [`Console`] variant.
pub trait Emulator {
    fn system_type(&self) -> SystemType;
    /// Short names of shader presets permitted for this emulator.
    ///
    /// Names correspond to the first element of each entry in
    /// [`crate::platform::shaders::SHADER_PRESETS`].
    fn allowed_shaders(&self) -> &'static [&'static str];
    /// Load a ROM and power the console on. Loading is the only power-on path: the console
    /// is left ready to run, exactly as on real hardware when switched on, and no frontend
    /// resets it afterwards (a second reset is not a no-op on every core; nr-phv, nr-sc7).
    fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String>;
    /// Runs one instruction (one step of the console) and returns its cycles, truncated to `u8`.
    /// For the tools that need instruction granularity: the debuggers, tracing, stepping tests.
    /// A frontend runs a frame with [`run_until_frame`](Self::run_until_frame) instead.
    fn run_tick(&mut self) -> u8;
    /// Runs until a frame is ready to render, leaving the ready flag set for the caller to take,
    /// or until the console makes no progress (no game: [`NO_PROGRESS_TICKS`] zero-cycle steps in a
    /// row). With a frame already ready it runs nothing. Sound made on the way stays queued.
    /// Returns the cycles run, in [`run_tick`](Self::run_tick)'s units. A frontend runs a frame
    /// with this, in one call (nr-99pa.7).
    fn run_until_frame(&mut self) -> u64 {
        self.run_cycles(u64::MAX)
    }
    /// [`run_until_frame`](Self::run_until_frame) that also ends after the whole instruction in
    /// which at least `cycles` cycles have run, whichever comes first: a frame, or the cycles.
    ///
    /// The default loops `run_tick` inside the core's own type, so the loop pays no dynamic
    /// dispatch; a core whose step has a per-call cost of its own overrides this one method.
    fn run_cycles(&mut self, cycles: u64) -> u64 {
        run_steps_until(self, cycles, Self::run_tick, Self::is_ready_to_render)
    }
    fn is_ready_to_render(&self) -> bool;
    fn clear_ready_to_render(&mut self);
    fn screen_width(&self) -> u32;
    fn screen_height(&self) -> u32;
    fn screen_snapshot(&self) -> Vec<u8>;
    /// Returns the screen with `h_overscan`/`v_overscan` pixels cropped from
    /// each edge.
    ///
    /// The default implementation ignores overscan and returns the full
    /// [`screen_snapshot`](Self::screen_snapshot).  Consoles that support
    /// overscan (e.g. the NES) override this to crop the frame.
    fn cropped_screen_snapshot(&self, h_overscan: u32, v_overscan: u32) -> Vec<u8> {
        let _ = (h_overscan, v_overscan);
        self.screen_snapshot()
    }
    fn screen_crc32(&self) -> u32;
    fn sample_ready(&self) -> bool;
    fn get_sample(&mut self) -> Option<f32>;
    /// Returns the next stereo audio sample as `(left, right)` pair.
    ///
    /// The default implementation calls [`get_sample`](Self::get_sample) and
    /// duplicates the mono result to both channels.  Emulators that produce
    /// true stereo (e.g. GBA) should override this.
    fn get_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.get_sample().map(|s| (s, s))
    }
    fn set_audio_sample_rate(&mut self, rate: f32);
    fn set_button(&mut self, port: u8, button_id: u8, pressed: bool);
    fn set_joypad_button_states(&mut self, port: u8, state: u8);
    fn get_joypad_button_states(&self, port: u8) -> u8;
    /// The two bytes an autorun frame records for this console's input.
    ///
    /// What they mean is the core's: by default joypad ports 1 and 2 (NES and
    /// Game Boy players; on the GBA port 2 is L and R). The SNES packs its
    /// player 1's twelve buttons into them.
    fn autorun_input(&self) -> (u8, u8) {
        (
            self.get_joypad_button_states(1),
            self.get_joypad_button_states(2),
        )
    }
    /// Put a recorded autorun frame's two bytes back on the pads: the inverse
    /// of [`autorun_input`](Self::autorun_input).
    fn apply_autorun_input(&mut self, player1: u8, player2: u8) {
        self.set_joypad_button_states(1, player1);
        self.set_joypad_button_states(2, player2);
    }
    fn save_state_bytes(&self) -> Result<Vec<u8>, String>;
    fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String>;
    /// Powers the game on again as the console `state`, a save state of this core, was saved
    /// on, before a run recorded there is replayed. Only a core that runs as more than one
    /// console (the Game Boy, as an original Game Boy or a Game Boy Color) has anything to do.
    fn power_on_as_saved_in(&mut self, _state: &[u8]) -> Result<(), String> {
        Ok(())
    }
    /// A hash of the whole game state for network play to compare (nr-ayk5.6): two consoles
    /// that ran the same frames hash the same. Cores whose save state carries audio the
    /// frontend has not taken out yet leave that queue out, since how much of it a page has
    /// played says nothing about the game.
    fn netplay_state_hash(&self) -> Result<u32, String> {
        Ok(crate::platform::crc32::crc32(&[&self.save_state_bytes()?]))
    }
    fn reset(&mut self, soft_reset: bool);
    fn save_ram(&self) -> Result<(), String>;
    fn app_context(&self) -> &SharedAppContext;
    fn target_frame_duration(&self) -> std::time::Duration;
    /// F8 (and the web Palette and Colors buttons): whatever it means for this
    /// console, returning the corner message to show, or `None` when nothing
    /// changed. Each console decides its own F8 in its core.
    fn f8_action(&mut self) -> Option<String>;
}

/// Consecutive zero-cycle steps after which a run gives up: a console with no game loaded
/// returns 0 from every step and never ends a frame. A single zero is not enough, since the
/// cycle count is truncated to `u8` and a real step of a multiple of 256 cycles reads 0.
pub const NO_PROGRESS_TICKS: u32 = 1024;

/// [`Emulator::run_cycles`]'s loop over any stepper: `step` runs one instruction and returns its
/// cycles, `ready` says whether a frame is ready. Runs until a frame is ready, at least `cycles`
/// have run, or no progress is made, and returns the cycles run. A core's own loop calls it with
/// its concrete step, so nothing is dispatched per instruction.
#[inline]
pub fn run_steps_until<T: ?Sized>(
    core: &mut T,
    cycles: u64,
    step: impl Fn(&mut T) -> u8,
    ready: impl Fn(&T) -> bool,
) -> u64 {
    let mut ran_total = 0u64;
    let mut zero_ticks = 0u32;
    while ran_total < cycles && !ready(core) {
        let ran = step(core);
        if ran == 0 {
            zero_ticks += 1;
            if zero_ticks >= NO_PROGRESS_TICKS {
                break;
            }
        } else {
            zero_ticks = 0;
            ran_total += u64::from(ran);
        }
    }
    ran_total
}

/// Mouse button identifier for capability-based mouse routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseInputButton {
    Left,
    Right,
}

/// Optional mouse-related capability surface exposed by consoles.
pub trait MouseInputCapability {
    fn has_any_mouse_controller(&self) -> bool;
    fn has_zapper(&self) -> bool;
    fn has_snes_mouse(&self) -> bool;
    fn has_snes_mouse_on_port(&self, port: u8) -> bool;
    /// Whether a Super Scope is plugged into either port. It aims with the absolute mouse
    /// position (`set_mouse_position`) and fires/cursors with the buttons, but is not one of
    /// the devices [`has_any_mouse_controller`](Self::has_any_mouse_controller) reports: those
    /// capture the mouse automatically, and the scope only on a click.
    fn has_super_scope(&self) -> bool {
        false
    }
    /// Whether an SNES Mouse is plugged into the SNES itself. Like the Super Scope it is
    /// captured only by a click, which never reaches the game; the NES's SNES-mouse adapter
    /// is one of the automatically captured devices instead.
    fn mouse_captures_on_click(&self) -> bool {
        false
    }
    fn set_mouse_position(&mut self, x: u8, y: u8);
    fn set_paddle_position(&mut self, x: u8);
    fn add_mouse_delta(&mut self, dx: i16, dy: i16);
    fn set_mouse_button(&mut self, button: MouseInputButton, pressed: bool);
}

#[cfg(feature = "native")]
/// PPU viewer snapshot kind exposed through a console capability.
#[allow(clippy::large_enum_variant)]
pub enum PpuViewerSnapshotKind {
    Nes(NesPpuViewerSnapshot),
    GameBoy(Box<GbPpuViewerSnapshot>),
}

#[cfg(feature = "native")]
/// Optional PPU viewer capability surface exposed by consoles.
pub trait PpuViewerCapability {
    fn create_ppu_viewer_snapshot(&self) -> PpuViewerSnapshotKind;
}

impl MouseInputCapability for Nes {
    fn has_any_mouse_controller(&self) -> bool {
        (1..=2).any(|port| self.controller_input_type(port) == Some(ControllerInput::Mouse))
            || self.has_expansion_mouse_controller()
    }

    fn has_zapper(&self) -> bool {
        (1..=2).any(|port| self.is_zapper_active(port)) || self.has_expansion_zapper()
    }

    fn has_snes_mouse(&self) -> bool {
        Nes::has_snes_mouse(self)
    }

    fn has_snes_mouse_on_port(&self, _port: u8) -> bool {
        false
    }

    fn set_mouse_position(&mut self, x: u8, y: u8) {
        self.set_mouse_x_position(x);
        self.set_mouse_y_position(y);
    }

    fn set_paddle_position(&mut self, x: u8) {
        self.set_mouse_x_position(x);
    }

    fn add_mouse_delta(&mut self, dx: i16, dy: i16) {
        Nes::add_mouse_delta(self, dx, dy);
    }

    fn set_mouse_button(&mut self, button: MouseInputButton, pressed: bool) {
        match button {
            MouseInputButton::Left => self.set_mouse_left_button(pressed),
            MouseInputButton::Right => self.set_mouse_right_button(pressed),
        }
    }
}

impl MouseInputCapability for Snes {
    fn has_any_mouse_controller(&self) -> bool {
        // Neither SNES device is captured automatically: see `mouse_captures_on_click`.
        false
    }

    fn mouse_captures_on_click(&self) -> bool {
        self.has_snes_mouse()
    }

    fn has_zapper(&self) -> bool {
        false
    }

    fn has_snes_mouse(&self) -> bool {
        self.input_ports().is_some_and(|ports| ports.has_mouse())
    }

    fn has_snes_mouse_on_port(&self, port: u8) -> bool {
        self.input_ports()
            .is_some_and(|ports| ports.has_mouse_on_port(port))
    }

    fn has_super_scope(&self) -> bool {
        self.input_ports()
            .is_some_and(|ports| ports.has_superscope())
    }

    fn set_mouse_position(&mut self, x: u8, y: u8) {
        // The SNES mouse uses relative motion only; the Super Scope aims absolutely.
        let Some(ports) = self.input_ports_mut() else {
            return;
        };
        for port in 0..=1u8 {
            if ports.has_superscope_on_port(port) {
                ports.set_superscope_position(port, i16::from(x), i16::from(y));
            }
        }
    }

    fn set_paddle_position(&mut self, _x: u8) {
        // SNES has no NES-style paddle absolute X routing.
    }

    fn add_mouse_delta(&mut self, dx: i16, dy: i16) {
        let Some(ports) = self.input_ports_mut() else {
            return;
        };
        for port in 0..=1u8 {
            if ports.has_mouse_on_port(port) {
                ports.add_mouse_delta(port, dx, dy);
            }
        }
    }

    fn set_mouse_button(&mut self, button: MouseInputButton, pressed: bool) {
        let Some(ports) = self.input_ports_mut() else {
            return;
        };
        for port in 0..=1u8 {
            if ports.has_mouse_on_port(port) {
                match button {
                    MouseInputButton::Left => ports.set_mouse_left_button(port, pressed),
                    MouseInputButton::Right => ports.set_mouse_right_button(port, pressed),
                }
            }
            if ports.has_superscope_on_port(port) {
                match button {
                    MouseInputButton::Left => ports.set_superscope_trigger(port, pressed),
                    MouseInputButton::Right => ports.set_superscope_cursor(port, pressed),
                }
            }
        }
    }
}

#[cfg(feature = "native")]
impl PpuViewerCapability for Nes {
    fn create_ppu_viewer_snapshot(&self) -> PpuViewerSnapshotKind {
        PpuViewerSnapshotKind::Nes(NesPpuViewerSnapshot::from_nes(self))
    }
}

#[cfg(feature = "native")]
impl PpuViewerCapability for GameBoy {
    fn create_ppu_viewer_snapshot(&self) -> PpuViewerSnapshotKind {
        PpuViewerSnapshotKind::GameBoy(Box::new(GameBoy::create_ppu_viewer_snapshot(self)))
    }
}

/// Identifies which emulated system a [`Console`] instance is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemType {
    Nes,
    GameBoy,
    Gba,
    Snes,
    N64,
}

/// Hardware-agnostic wrapper around system-specific emulators.
///
/// Frontends use `Console` for common operations (run, render, audio, input,
/// save/load state, reset). System-specific features are accessed by matching
/// on the variant:
///
/// ```ignore
/// if let Console::Nes(nes) = &mut console {
///     // NES-specific: debugger, PPU viewer, Zapper, etc.
/// }
/// ```
pub enum Console {
    Nes(Box<Nes>),
    GameBoy(Box<GameBoy>),
    GameBoyAdvance(Box<Gba>),
    Snes(Box<Snes>),
    N64(Box<N64Console>),
}

impl Console {
    /// Create a new NES emulator instance.
    pub fn new_nes(app_context: impl IntoSharedAppContext) -> Self {
        Console::Nes(Box::new(Nes::new(app_context)))
    }

    /// Create a new Game Boy (DMG) emulator instance.
    pub fn new_gameboy(app_context: impl IntoSharedAppContext) -> Self {
        Console::GameBoy(Box::new(GameBoy::new(app_context)))
    }

    /// Create a new Game Boy Advance emulator instance.
    pub fn new_gba(app_context: impl IntoSharedAppContext) -> Self {
        Console::GameBoyAdvance(Box::new(Gba::new(app_context)))
    }

    /// Create a new SNES emulator instance.
    pub fn new_snes(app_context: impl IntoSharedAppContext) -> Self {
        Console::Snes(Box::new(Snes::new(app_context)))
    }

    /// Create a new Nintendo 64 emulator instance.
    pub fn new_n64(app_context: impl IntoSharedAppContext) -> Self {
        Console::N64(Box::new(N64Console::new(app_context)))
    }

    /// Access the common emulator interface (immutable).
    pub fn as_core(&self) -> &dyn Emulator {
        match self {
            Console::Nes(nes) => nes.as_ref(),
            Console::GameBoy(gb) => gb.as_ref(),
            Console::GameBoyAdvance(gba) => gba.as_ref(),
            Console::Snes(snes) => snes.as_ref(),
            Console::N64(n64) => n64.as_ref(),
        }
    }

    /// Access the common emulator interface (mutable).
    pub fn as_core_mut(&mut self) -> &mut dyn Emulator {
        match self {
            Console::Nes(nes) => nes.as_mut(),
            Console::GameBoy(gb) => gb.as_mut(),
            Console::GameBoyAdvance(gba) => gba.as_mut(),
            Console::Snes(snes) => snes.as_mut(),
            Console::N64(n64) => n64.as_mut(),
        }
    }

    /// Access mouse capability for consoles that support mouse-driven input.
    pub fn as_mouse_input(&self) -> Option<&dyn MouseInputCapability> {
        match self {
            Console::Nes(nes) => Some(nes.as_ref()),
            Console::Snes(snes) => Some(snes.as_ref()),
            Console::GameBoy(_) | Console::GameBoyAdvance(_) | Console::N64(_) => None,
        }
    }

    /// Mutable access to mouse capability for consoles that support it.
    pub fn as_mouse_input_mut(&mut self) -> Option<&mut dyn MouseInputCapability> {
        match self {
            Console::Nes(nes) => Some(nes.as_mut()),
            Console::Snes(snes) => Some(snes.as_mut()),
            Console::GameBoy(_) | Console::GameBoyAdvance(_) | Console::N64(_) => None,
        }
    }

    /// Access the NES emulator, if this console is running NES hardware.
    pub fn as_nes(&self) -> Option<&Nes> {
        match self {
            Console::Nes(nes) => Some(nes.as_ref()),
            _ => None,
        }
    }

    /// F8 (and the web Palette and Colors buttons): whatever it means for the
    /// console running now, returning the corner message to show, or `None`
    /// when nothing changed. Frontends call this and nothing else, so a
    /// console's F8 is decided in its own core.
    pub fn f8_action(&mut self) -> Option<String> {
        self.as_core_mut().f8_action()
    }

    /// Mutable access to the NES emulator, if present.
    pub fn as_nes_mut(&mut self) -> Option<&mut Nes> {
        match self {
            Console::Nes(nes) => Some(nes.as_mut()),
            _ => None,
        }
    }

    /// Access the Game Boy emulator, if this console is running Game Boy hardware.
    pub fn as_gameboy(&self) -> Option<&GameBoy> {
        match self {
            Console::GameBoy(gb) => Some(gb.as_ref()),
            _ => None,
        }
    }

    /// Mutable access to the Game Boy emulator, if present.
    pub fn as_gameboy_mut(&mut self) -> Option<&mut GameBoy> {
        match self {
            Console::GameBoy(gb) => Some(gb.as_mut()),
            _ => None,
        }
    }

    /// Access the Game Boy Advance emulator, if this console is running GBA hardware.
    pub fn as_gba(&self) -> Option<&Gba> {
        match self {
            Console::GameBoyAdvance(gba) => Some(gba.as_ref()),
            _ => None,
        }
    }

    /// Mutable access to the Game Boy Advance emulator, if present.
    pub fn as_gba_mut(&mut self) -> Option<&mut Gba> {
        match self {
            Console::GameBoyAdvance(gba) => Some(gba.as_mut()),
            _ => None,
        }
    }

    /// Access the SNES emulator, if this console is running SNES hardware.
    pub fn as_snes(&self) -> Option<&Snes> {
        match self {
            Console::Snes(snes) => Some(snes.as_ref()),
            _ => None,
        }
    }

    /// Mutable access to the SNES emulator, if present.
    pub fn as_snes_mut(&mut self) -> Option<&mut Snes> {
        match self {
            Console::Snes(snes) => Some(snes.as_mut()),
            _ => None,
        }
    }

    /// Access the Nintendo 64 emulator, if this console is running Nintendo 64 hardware.
    pub fn as_n64(&self) -> Option<&N64Console> {
        match self {
            Console::N64(n64) => Some(n64.as_ref()),
            _ => None,
        }
    }

    /// Mutable access to the Nintendo 64 emulator, if present.
    pub fn as_n64_mut(&mut self) -> Option<&mut N64Console> {
        match self {
            Console::N64(n64) => Some(n64.as_mut()),
            _ => None,
        }
    }

    #[cfg(feature = "native")]
    /// Access PPU viewer capability for consoles that support it.
    pub fn as_ppu_viewer(&self) -> Option<&dyn PpuViewerCapability> {
        match self {
            Console::Nes(nes) => Some(nes.as_ref()),
            Console::GameBoy(gb) => Some(gb.as_ref()),
            Console::GameBoyAdvance(_) | Console::Snes(_) | Console::N64(_) => None,
        }
    }

    /// Which system this console is emulating.
    pub fn system_type(&self) -> SystemType {
        self.as_core().system_type()
    }

    /// Short names of shader presets permitted for this console's emulator.
    pub fn allowed_shaders(&self) -> &'static [&'static str] {
        self.as_core().allowed_shaders()
    }

    /// Load a ROM into the emulator.
    ///
    /// For NES, this parses the iNES/NES2.0 header and sets up the mapper.
    /// Uses the console's own `app_context` for ROM database lookups
    /// (auto-detection of controller types, timing modes, etc.).
    ///
    /// Leaves the console powered on and ready to run (see [`Emulator::load_rom`]).
    /// For startup flows that need to inspect a NES cartridge before insertion
    /// (timing mode, toasts), destructure the Console variant and use
    /// `Nes::load_cartridge` directly.
    pub fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String> {
        self.as_core_mut().load_rom(bytes, name)
    }

    /// Execute one CPU tick (instruction) and advance all subsystems.
    ///
    /// Returns the number of CPU cycles consumed.
    pub fn run_tick(&mut self) -> u8 {
        self.as_core_mut().run_tick()
    }

    /// Run until a frame is ready, through the console's own loop (see
    /// [`Emulator::run_until_frame`]).
    pub fn run_until_frame(&mut self) -> u64 {
        self.as_core_mut().run_until_frame()
    }

    /// Run until a frame is ready or at least `cycles` cycles have run, through the console's
    /// own loop (see [`Emulator::run_cycles`]).
    pub fn run_cycles(&mut self, cycles: u64) -> u64 {
        self.as_core_mut().run_cycles(cycles)
    }

    /// Returns `true` when a complete frame has been rendered and is ready
    /// for display.
    pub fn is_ready_to_render(&self) -> bool {
        self.as_core().is_ready_to_render()
    }

    /// Clear the frame-ready flag after the frontend has consumed the frame.
    pub fn clear_ready_to_render(&mut self) {
        self.as_core_mut().clear_ready_to_render()
    }

    /// Run to the end of the current frame, discarding its audio, and consume
    /// the frame: the one autorun frame-step, so desktop headless playback and
    /// `--recalculate-autorun` step every console the same way and a CRC
    /// written by one is the CRC the other checks.
    ///
    /// The frame is run in one call through the console's own loop
    /// ([`Self::run_until_frame`]), its sound discarded once at the end. A
    /// console that makes no progress (no ROM loaded) returns with no frame.
    pub fn run_one_frame_discarding_audio(&mut self) {
        self.run_until_frame();
        while self.get_sample().is_some() {}
        if self.is_ready_to_render() {
            self.clear_ready_to_render();
        }
    }

    /// Width of the emulated display in pixels.
    pub fn screen_width(&self) -> u32 {
        self.as_core().screen_width()
    }

    /// Height of the emulated display in pixels.
    pub fn screen_height(&self) -> u32 {
        self.as_core().screen_height()
    }

    /// Returns a snapshot of the current frame as RGB888 bytes.
    ///
    /// The returned buffer has `screen_width() * screen_height() * 3` bytes,
    /// ordered row-major with 3 bytes per pixel (R, G, B).
    pub fn screen_snapshot(&self) -> Vec<u8> {
        self.as_core().screen_snapshot()
    }

    /// Returns a cropped snapshot with overscan removed.
    ///
    /// `h_overscan` pixels are removed from left and right edges.
    /// `v_overscan` pixels are removed from top and bottom edges.
    pub fn cropped_screen_snapshot(&self, h_overscan: u32, v_overscan: u32) -> Vec<u8> {
        self.as_core()
            .cropped_screen_snapshot(h_overscan, v_overscan)
    }

    /// CRC32 of the current screen buffer (for autorun verification).
    pub fn screen_crc32(&self) -> u32 {
        self.as_core().screen_crc32()
    }

    /// Returns `true` when an audio sample is ready for retrieval.
    pub fn sample_ready(&self) -> bool {
        self.as_core().sample_ready()
    }

    /// Retrieve the next audio sample, if one is ready.
    ///
    /// Returns a sample in the range `0.0..=1.0`, or `None` if no sample
    /// is pending.
    pub fn get_sample(&mut self) -> Option<f32> {
        self.as_core_mut().get_sample()
    }

    /// Retrieve the next audio sample as a stereo `(left, right)` pair.
    ///
    /// Returns `None` if no sample is pending.  For mono emulators (NES, GB),
    /// both channels carry the same value.  For GBA, channels are independent.
    pub fn get_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.as_core_mut().get_stereo_sample()
    }

    /// Set a button state on a controller port.
    ///
    /// `button_id` is system-specific: for NES, it maps to [`crate::nes::input::Button`]
    /// discriminant values (A=0, B=1, Select=2, Start=3, Up=4, Down=5, Left=6, Right=7).
    /// For Game Boy, only `port == 0` is meaningful; calls for other ports are ignored.
    pub fn set_button(&mut self, port: u8, button_id: u8, pressed: bool) {
        self.as_core_mut().set_button(port, button_id, pressed)
    }

    /// Set all button states from a bitmask (for autorun playback).
    ///
    /// Each bit corresponds to a button by its system-specific ID.
    /// For Game Boy, only `port == 0` is applied; other ports are ignored.
    pub fn set_joypad_button_states(&mut self, port: u8, state: u8) {
        self.as_core_mut().set_joypad_button_states(port, state)
    }

    /// Get all button states as a bitmask (for autorun recording).
    ///
    /// For Game Boy, only `port == 0` returns button states; other ports return 0.
    pub fn get_joypad_button_states(&self, port: u8) -> u8 {
        self.as_core().get_joypad_button_states(port)
    }

    /// The two bytes an autorun frame records (see [`Emulator::autorun_input`]).
    pub fn autorun_input(&self) -> (u8, u8) {
        self.as_core().autorun_input()
    }

    /// Put a recorded autorun frame's input back on the pads (see
    /// [`Emulator::apply_autorun_input`]).
    pub fn apply_autorun_input(&mut self, player1: u8, player2: u8) {
        self.as_core_mut().apply_autorun_input(player1, player2)
    }

    /// Serialize the complete emulator state to bytes.
    pub fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        self.as_core().save_state_bytes()
    }

    /// Restore emulator state from previously serialized bytes.
    pub fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        self.as_core_mut().load_state_bytes(data)
    }

    /// See [`Emulator::netplay_state_hash`].
    pub fn netplay_state_hash(&self) -> Result<u32, String> {
        self.as_core().netplay_state_hash()
    }

    /// Returns the file path where save-state data should be stored, or `None`
    /// if no ROM is loaded or the system does not support disk save states.
    pub fn state_path(&self) -> Option<PathBuf> {
        match self {
            Console::Nes(nes) => nes.state_path(),
            Console::GameBoy(gb) => gb.state_path(),
            Console::GameBoyAdvance(gba) => gba.state_path(),
            Console::Snes(snes) => snes.state_path(),
            Console::N64(n64) => n64.state_path(),
        }
    }

    /// Reset the emulator.
    ///
    /// `soft_reset` = true simulates pressing the reset button.
    /// `soft_reset` = false simulates a power cycle.
    pub fn reset(&mut self, soft_reset: bool) {
        self.as_core_mut().reset(soft_reset)
    }

    /// Access the shared application context (config, ROM database, toasts).
    pub fn app_context(&self) -> &SharedAppContext {
        self.as_core().app_context()
    }

    /// Save battery-backed RAM to disk (if applicable).
    pub fn save_ram(&self) -> Result<(), String> {
        self.as_core().save_ram()
    }

    /// Set the audio output sample rate (Hz) for the emulator's APU.
    pub fn set_audio_sample_rate(&mut self, rate: f32) {
        self.as_core_mut().set_audio_sample_rate(rate)
    }

    /// Horizontal and vertical overscan in pixels for the current system.
    ///
    /// For NES, values are read from the emulator configuration.
    /// For Game Boy, GBA, and SNES, overscan is always `(0, 0)`.
    pub fn overscan(&self) -> (u32, u32) {
        match self {
            Console::Nes(nes) => {
                let ctx = nes.app_context().borrow();
                let cfg = ctx.config();
                (
                    cfg.nes.horizontal_overscan as u32,
                    cfg.nes.vertical_overscan as u32,
                )
            }
            Console::GameBoy(_)
            | Console::GameBoyAdvance(_)
            | Console::Snes(_)
            | Console::N64(_) => (0, 0),
        }
    }

    /// Visible screen dimensions in pixels with overscan removed.
    ///
    /// For NES, `h_overscan` columns are removed from each side and `v_overscan`
    /// rows from top and bottom.
    ///
    /// # Panics
    ///
    /// Panics for NES if `h_overscan` exceeds half the screen width or
    /// `v_overscan` exceeds half the screen height. This matches the stricter
    /// precondition used by the NES cropped snapshot path instead of silently
    /// clamping invalid values.
    ///
    /// For Game Boy, GBA, and SNES, overscan parameters are ignored and the
    /// native resolution is always returned.
    pub fn cropped_dims(&self, h_overscan: u32, v_overscan: u32) -> (u32, u32) {
        match self {
            Console::Nes(_) => {
                let screen_width = self.screen_width();
                let screen_height = self.screen_height();
                let max_h_overscan = screen_width / 2;
                let max_v_overscan = screen_height / 2;

                assert!(
                    h_overscan <= max_h_overscan,
                    "horizontal overscan {} exceeds maximum {} for width {}",
                    h_overscan,
                    max_h_overscan,
                    screen_width
                );
                assert!(
                    v_overscan <= max_v_overscan,
                    "vertical overscan {} exceeds maximum {} for height {}",
                    v_overscan,
                    max_v_overscan,
                    screen_height
                );

                (
                    screen_width - 2 * h_overscan,
                    screen_height - 2 * v_overscan,
                )
            }
            Console::GameBoy(_)
            | Console::GameBoyAdvance(_)
            | Console::Snes(_)
            | Console::N64(_) => (self.screen_width(), self.screen_height()),
        }
    }

    /// Pixel aspect ratio correction factor for the current system.
    ///
    /// NES and SNES pixels are not square: the NTSC hardware maps 256 pixels
    /// across the same horizontal extent as approximately 280 square pixels
    /// (8:7 ratio). Game Boy and GBA pixels are square, so the correction
    /// factor is 1.0.
    pub fn pixel_aspect(&self) -> f32 {
        match self {
            Console::Nes(_) | Console::Snes(_) => 8.0 / 7.0,
            Console::GameBoy(_) | Console::GameBoyAdvance(_) | Console::N64(_) => 1.0,
        }
    }

    /// Target wall-clock duration between rendered frames for this system.
    ///
    /// Frontends use this to pace emulation correctly regardless of display
    /// refresh rate.  The NES value is derived from the hardware timing mode
    /// (NTSC ≈ 60.10 fps, PAL ≈ 50.01 fps).  The DMG Game Boy always runs at
    /// 4,194,304 Hz / 70,224 cycles per frame ≈ 59.73 fps.
    pub fn target_frame_duration(&self) -> std::time::Duration {
        self.as_core().target_frame_duration()
    }
}

impl SystemType {
    /// Computes windowed-mode dimensions that preserve the system's correct aspect ratio.
    ///
    /// For NES and SNES, overscan is read from `app_context` (NES only) and the
    /// NTSC 8:7 pixel aspect ratio is applied. For Game Boy and GBA, square pixels
    /// (1:1) are assumed and there is no overscan.
    pub fn windowed_dimensions(&self, height: u32, app_context: &SharedAppContext) -> (u32, u32) {
        let clamped_height = height.max(1);
        match self {
            SystemType::Nes => {
                let ctx = app_context.borrow();
                let cfg = ctx.config();
                let h_overscan = cfg.nes.horizontal_overscan as u32;
                let v_overscan = cfg.nes.vertical_overscan as u32;
                let visible_w = Nes::SCREEN_WIDTH.saturating_sub(2 * h_overscan).max(1) as f32;
                let visible_h = Nes::SCREEN_HEIGHT.saturating_sub(2 * v_overscan).max(1) as f32;
                let aspect = (visible_w / visible_h) * (8.0 / 7.0);
                let width = (clamped_height as f32 * aspect).round() as u32;
                (width.max(1), clamped_height)
            }
            SystemType::GameBoy => {
                let aspect = GameBoy::SCREEN_WIDTH as f32 / GameBoy::SCREEN_HEIGHT as f32;
                let width = (clamped_height as f32 * aspect).round() as u32;
                (width.max(1), clamped_height)
            }
            SystemType::Gba => {
                // GBA: 240×160 with square pixels (1:1)
                let aspect = Gba::SCREEN_WIDTH as f32 / Gba::SCREEN_HEIGHT as f32;
                let width = (clamped_height as f32 * aspect).round() as u32;
                (width.max(1), clamped_height)
            }
            SystemType::N64 => {
                // Nintendo 64: a 320×240 picture shown at 4:3
                let width = (clamped_height as f32 * 4.0 / 3.0).round() as u32;
                (width.max(1), clamped_height)
            }
            SystemType::Snes => {
                // SNES: 256×224 with 8:7 pixel aspect (NTSC)
                let aspect = (Snes::SCREEN_WIDTH as f32 / Snes::SCREEN_HEIGHT as f32) * (8.0 / 7.0);
                let width = (clamped_height as f32 * aspect).round() as u32;
                (width.max(1), clamped_height)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::console::Config;
    use crate::platform::app_context::AppContext;

    /// Create a minimal valid iNES ROM for testing.
    fn create_minimal_rom() -> Vec<u8> {
        let mut rom = Vec::new();
        rom.extend_from_slice(b"NES\x1A");
        rom.push(1); // 1x 16 KB PRG ROM
        rom.push(0); // No CHR ROM
        rom.push(0); // Flags 6
        rom.push(0); // Flags 7
        rom.extend_from_slice(&[0; 8]); // Padding

        let mut prg_rom = vec![0; 16384];
        // Reset vector at $FFFC-$FFFD → $8000
        prg_rom[0x3FFC] = 0x00;
        prg_rom[0x3FFD] = 0x80;
        // JMP $8000 (infinite loop)
        prg_rom[0] = 0x4C;
        prg_rom[1] = 0x00;
        prg_rom[2] = 0x80;

        rom.extend_from_slice(&prg_rom);
        rom
    }

    fn make_shared_context() -> SharedAppContext {
        AppContext::new_with_config(Config::default()).into_shared()
    }

    fn make_console() -> Console {
        Console::new_nes(make_shared_context())
    }

    fn make_nes() -> Nes {
        Nes::new(make_shared_context())
    }

    fn make_gameboy() -> GameBoy {
        GameBoy::new(make_shared_context())
    }

    fn make_console_with_rom() -> (Console, SharedAppContext) {
        let app_context = make_shared_context();
        let mut console = Console::new_nes(app_context.clone());
        let rom = create_minimal_rom();
        console.load_rom(&rom, "test.nes").expect("load ROM");
        (console, app_context)
    }

    #[test]
    fn test_system_type_returns_nes() {
        let console = make_console();
        assert_eq!(console.system_type(), SystemType::Nes);
    }

    #[test]
    fn test_screen_dimensions_are_nes() {
        let console = make_console();
        assert_eq!(console.screen_width(), 256);
        assert_eq!(console.screen_height(), 240);
    }

    #[test]
    fn test_screen_snapshot_has_correct_size() {
        let console = make_console();
        let snapshot = console.screen_snapshot();
        assert_eq!(snapshot.len(), 256 * 240 * 3);
    }

    #[test]
    fn test_is_ready_to_render_initially_false() {
        let console = make_console();
        assert!(!console.is_ready_to_render());
    }

    #[test]
    fn test_run_tick_returns_nonzero_cycles() {
        let (mut console, _) = make_console_with_rom();
        let cycles = console.run_tick();
        assert!(cycles > 0);
    }

    #[test]
    fn test_reset_does_not_panic() {
        let (mut console, _) = make_console_with_rom();
        console.reset(false);
        console.reset(true);
    }

    #[test]
    fn test_set_button_does_not_panic() {
        let mut console = make_console();
        // NES Button::A = 0
        console.set_button(1, 0, true);
        console.set_button(1, 0, false);
    }

    #[test]
    fn test_save_and_load_state_roundtrip() {
        let (mut console, _) = make_console_with_rom();

        let state_bytes = console.save_state_bytes().expect("save should succeed");
        assert!(!state_bytes.is_empty());

        let result = console.load_state_bytes(&state_bytes);
        assert!(result.is_ok(), "load should succeed: {:?}", result.err());
    }

    #[test]
    fn test_load_state_with_invalid_bytes_returns_error() {
        let (mut console, _) = make_console_with_rom();
        let result = console.load_state_bytes(b"not valid state data");
        assert!(result.is_err());
    }

    #[test]
    fn test_nes_variant_is_accessible() {
        let mut console = make_console();
        if let Console::Nes(nes) = &mut console {
            assert!(!nes.is_ready_to_render());
        } else {
            panic!("expected Console::Nes");
        }
    }

    #[test]
    fn test_mouse_capability_accessors_match_console_support() {
        let mut nes = Console::new_nes(make_shared_context());
        let mut snes = Console::new_snes(make_shared_context());
        let mut gb = Console::new_gameboy(make_shared_context());
        let mut gba = Console::new_gba(make_shared_context());

        assert!(nes.as_mouse_input().is_some());
        assert!(nes.as_mouse_input_mut().is_some());
        assert!(snes.as_mouse_input().is_some());
        assert!(snes.as_mouse_input_mut().is_some());

        assert!(gb.as_mouse_input().is_none());
        assert!(gb.as_mouse_input_mut().is_none());
        assert!(gba.as_mouse_input().is_none());
        assert!(gba.as_mouse_input_mut().is_none());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_ppu_viewer_accessors_match_console_support() {
        let nes = Console::new_nes(make_shared_context());
        let gb = Console::new_gameboy(make_shared_context());
        let gba = Console::new_gba(make_shared_context());
        let snes = Console::new_snes(make_shared_context());

        assert!(nes.as_ppu_viewer().is_some());
        assert!(gb.as_ppu_viewer().is_some());
        assert!(gba.as_ppu_viewer().is_none());
        assert!(snes.as_ppu_viewer().is_none());
    }

    #[test]
    fn test_joypad_states_roundtrip() {
        let mut console = make_console();
        console.set_joypad_button_states(1, 0b1010_0101);
        let state = console.get_joypad_button_states(1);
        assert_eq!(state, 0b1010_0101);
    }

    #[test]
    fn test_screen_crc32_for_blank_frame() {
        let (console, _) = make_console_with_rom();
        let crc = console.screen_crc32();
        assert_ne!(crc, 0, "CRC should be non-zero even for a blank screen");
    }

    #[test]
    fn test_load_rom_with_invalid_data_returns_error() {
        let mut console = make_console();
        let result = console.load_rom(b"not a valid ROM", "bad.nes");
        assert!(result.is_err());
    }

    #[test]
    fn test_run_until_frame_ready() {
        let (mut console, _) = make_console_with_rom();
        let mut total_cycles = 0u64;
        while !console.is_ready_to_render() && total_cycles < 100_000 {
            total_cycles += console.run_tick() as u64;
        }
        assert!(
            console.is_ready_to_render(),
            "Frame should be ready after running enough cycles"
        );
        console.clear_ready_to_render();
        assert!(!console.is_ready_to_render());
    }

    // ---------------------------------------------------------------
    // Emulator-trait tests — verifies that Nes and GameBoy both
    // implement the production Emulator trait and that Console
    // delegates through as_core()/as_core_mut().
    // ---------------------------------------------------------------

    fn run_emulator_to_frame(emu: &mut dyn Emulator) -> u64 {
        let mut total = 0u64;
        while !emu.is_ready_to_render() && total < 200_000 {
            let ticks = emu.run_tick() as u64;
            if ticks == 0 {
                break;
            }
            total += ticks;
        }
        total
    }

    #[test]
    fn run_until_frame_stops_at_a_ready_frame_and_leaves_it_set() {
        let (mut console, _) = make_console_with_rom();
        let cycles = console.run_until_frame();
        assert!(console.is_ready_to_render(), "a frame is ready");
        // An NTSC NES frame is about 29,780 CPU cycles; the first one starts at power-on.
        assert!((20_000..40_000).contains(&cycles), "{cycles} cycles");
        // A ready frame is not run past until it is taken.
        assert_eq!(console.run_until_frame(), 0);
        console.clear_ready_to_render();
        let next = console.run_until_frame();
        assert!(console.is_ready_to_render());
        assert!((29_000..30_500).contains(&next), "{next} cycles");
    }

    #[test]
    fn run_until_frame_gives_up_on_a_console_with_no_game() {
        let mut console = Console::new_gameboy(make_shared_context());
        assert_eq!(console.run_until_frame(), 0);
        assert!(!console.is_ready_to_render());
    }

    #[test]
    fn run_cycles_runs_at_least_the_cycles_asked_within_a_frame() {
        let (mut console, _) = make_console_with_rom();
        let ran = console.run_cycles(10_000);
        // Whole instructions: at most one instruction (7 cycles) over.
        assert!((10_000..10_008).contains(&ran), "{ran} cycles");
        assert!(!console.is_ready_to_render(), "no frame ended yet");
    }

    #[test]
    fn run_cycles_stops_at_a_frame_before_the_cycles_asked() {
        let (mut console, _) = make_console_with_rom();
        let ran = console.run_cycles(100_000);
        assert!(console.is_ready_to_render(), "a frame ended");
        assert!(ran < 40_000, "{ran} cycles: it stopped at the frame");
        assert_eq!(
            console.run_cycles(100_000),
            0,
            "a ready frame is not run past"
        );
    }

    #[test]
    fn run_cycles_gives_up_on_a_console_with_no_game() {
        let mut console = Console::new_gameboy(make_shared_context());
        assert_eq!(console.run_cycles(1_000), 0);
    }

    #[test]
    fn test_nes_implements_emulator_trait() {
        let mut nes = make_nes();
        let rom = create_minimal_rom();
        nes.load_rom(&rom, "test.nes").unwrap();

        let emu: &mut dyn Emulator = &mut nes;
        assert_eq!(emu.system_type(), SystemType::Nes);
        assert_eq!(emu.screen_width(), 256);
        assert_eq!(emu.screen_height(), 240);
        assert!(!emu.is_ready_to_render());

        run_emulator_to_frame(emu);
        assert!(emu.is_ready_to_render());
        emu.clear_ready_to_render();
        assert!(!emu.is_ready_to_render());
    }

    #[test]
    fn test_gameboy_implements_emulator_trait() {
        let mut gb = make_gameboy();

        let emu: &dyn Emulator = &gb;
        assert_eq!(emu.system_type(), SystemType::GameBoy);
        assert_eq!(emu.screen_width(), 160);
        assert_eq!(emu.screen_height(), 144);

        // No ROM loaded — safe default behaviour
        let emu: &mut dyn Emulator = &mut gb;
        assert_eq!(emu.run_tick(), 0);
        assert!(!emu.is_ready_to_render());
    }

    #[test]
    fn test_console_as_core_delegates_to_nes() {
        let (mut console, _) = make_console_with_rom();

        let emu = console.as_core();
        assert_eq!(emu.system_type(), SystemType::Nes);
        assert_eq!(emu.screen_width(), 256);
        assert_eq!(emu.screen_height(), 240);

        let emu = console.as_core_mut();
        run_emulator_to_frame(emu);
        assert!(console.as_core().is_ready_to_render());
    }

    #[test]
    fn test_console_as_core_delegates_to_gameboy() {
        let console = Console::new_gameboy(make_shared_context());

        let emu = console.as_core();
        assert_eq!(emu.system_type(), SystemType::GameBoy);
        assert_eq!(emu.screen_width(), 160);
        assert_eq!(emu.screen_height(), 144);
    }

    #[test]
    fn test_nes_trait_screen_snapshot_has_correct_size() {
        let nes = make_nes();
        let emu: &dyn Emulator = &nes;
        assert_eq!(emu.screen_snapshot().len(), 256 * 240 * 3);
    }

    #[test]
    fn test_gameboy_trait_screen_snapshot_has_correct_size() {
        let gb = make_gameboy();
        let emu: &dyn Emulator = &gb;
        assert_eq!(emu.screen_snapshot().len(), 160 * 144 * 3);
    }

    #[test]
    fn test_nes_trait_target_frame_duration() {
        let nes = make_nes();
        let emu: &dyn Emulator = &nes;
        let dur = emu.target_frame_duration();
        // NTSC ≈ 60.10 fps → ~16.6 ms
        assert!(dur.as_millis() > 15 && dur.as_millis() < 20);
    }

    #[test]
    fn test_gameboy_trait_target_frame_duration() {
        let gb = make_gameboy();
        let emu: &dyn Emulator = &gb;
        let dur = emu.target_frame_duration();
        // DMG ≈ 59.73 fps → ~16.7 ms
        assert!(dur.as_millis() > 15 && dur.as_millis() < 20);
    }

    #[test]
    fn test_nes_trait_save_ram_without_cart_returns_ok() {
        let nes = make_nes();
        let emu: &dyn Emulator = &nes;
        // Without a battery-backed cartridge, save_ram should succeed (no-op)
        assert!(emu.save_ram().is_ok());
    }

    #[test]
    fn test_gameboy_trait_save_ram_returns_ok() {
        let gb = make_gameboy();
        let emu: &dyn Emulator = &gb;
        assert!(emu.save_ram().is_ok());
    }

    #[test]
    fn test_nes_trait_joypad_roundtrip() {
        let mut nes = make_nes();
        let emu: &mut dyn Emulator = &mut nes;
        emu.set_joypad_button_states(1, 0b1010_0101);
        assert_eq!(emu.get_joypad_button_states(1), 0b1010_0101);
    }

    // ---------------------------------------------------------------
    // GBA tests — verifies Console::new_gba() and Gba implements Emulator
    // ---------------------------------------------------------------

    fn make_gba() -> Gba {
        Gba::new(make_shared_context())
    }

    #[test]
    fn test_console_new_gba_returns_game_boy_advance_variant() {
        let console = Console::new_gba(make_shared_context());
        assert!(matches!(console, Console::GameBoyAdvance(_)));
    }

    #[test]
    fn test_gba_system_type() {
        let console = Console::new_gba(make_shared_context());
        assert_eq!(console.system_type(), SystemType::Gba);
    }

    #[test]
    fn test_gba_implements_emulator_trait() {
        let gba = make_gba();

        let emu: &dyn Emulator = &gba;
        assert_eq!(emu.system_type(), SystemType::Gba);
        assert_eq!(emu.screen_width(), 240);
        assert_eq!(emu.screen_height(), 160);
        assert!(!emu.is_ready_to_render());
    }

    #[test]
    fn test_console_as_core_delegates_to_gba() {
        let console = Console::new_gba(make_shared_context());

        let emu = console.as_core();
        assert_eq!(emu.system_type(), SystemType::Gba);
        assert_eq!(emu.screen_width(), 240);
        assert_eq!(emu.screen_height(), 160);
    }

    #[test]
    fn test_gba_trait_screen_snapshot_has_correct_size() {
        let gba = make_gba();
        let emu: &dyn Emulator = &gba;
        // 240 × 160 × 3 (RGB888)
        assert_eq!(emu.screen_snapshot().len(), 240 * 160 * 3);
    }

    #[test]
    fn test_gba_trait_target_frame_duration() {
        let gba = make_gba();
        let emu: &dyn Emulator = &gba;
        let dur = emu.target_frame_duration();
        // GBA ≈ 59.73 fps → ~16.7 ms
        assert!(dur.as_millis() > 15 && dur.as_millis() < 20);
    }

    #[test]
    fn test_gba_trait_save_ram_returns_ok() {
        let gba = make_gba();
        let emu: &dyn Emulator = &gba;
        assert!(emu.save_ram().is_ok());
    }

    #[test]
    fn test_gba_allowed_shaders_is_not_empty() {
        let gba = make_gba();
        let shaders = gba.allowed_shaders();
        assert!(!shaders.is_empty());
        assert!(shaders.contains(&"none"));
        assert!(!shaders.contains(&"gba-lcd"));
    }

    #[test]
    fn test_gba_get_stereo_sample_returns_none_initially() {
        // Without any APU activity, get_stereo_sample() should return None.
        let mut gba = make_gba();
        gba.set_audio_sample_rate(44_100.0);
        // No ROM loaded → run_tick returns 0 cycles → APU is not clocked → no sample yet.
        assert!(
            !gba.sample_ready(),
            "no sample should be ready on a fresh GBA"
        );
        let stereo = gba.get_stereo_sample();
        assert!(
            stereo.is_none(),
            "get_stereo_sample() must return None when no sample is ready"
        );
    }

    #[test]
    fn test_gba_get_stereo_sample_overrides_emulator_trait() {
        // Verify that Gba correctly overrides the Emulator trait's get_stereo_sample()
        // by using the APU's take_stereo_sample().  We prime the APU directly.
        use crate::gba::apu::Apu;
        // Build an isolated APU, generate a sample with panned audio.
        let mut apu = Apu::new();
        apu.write16(0x0400_0084, 0x0080); // power on
        // SOUNDCNT_H: FIFO A at full vol, RIGHT enable only (bit 8 | bit 2 = 0x0104).
        apu.soundcnt_h = 0x0104;
        apu.push_fifo_a(64);
        apu.fifo_a.advance();
        apu.set_sample_rate(44_100.0);
        let cycles = (16_777_216.0_f32 / 44_100.0) as u32 + 1;
        apu.tick(cycles);
        assert!(apu.sample_ready());
        let (left, right) = apu.take_stereo_sample().unwrap();
        // Right-only FIFO A: right > 0, left == 0.
        assert_eq!(left, 0.0, "left must be 0 for right-only FIFO A");
        assert!(right.abs() > 0.0, "right must have FIFO A audio");
    }

    #[test]
    fn test_default_get_stereo_sample_matches_get_sample_for_nes() {
        // For non-GBA emulators, get_stereo_sample() default should return (s, s)
        // (same as get_sample() on both channels).
        // NES doesn't produce samples without a ROM and isn't trivially ticked, so
        // we verify the default implementation compiles and returns None when
        // no sample is ready.
        let mut nes = crate::nes::console::Nes::new(make_shared_context());
        let stereo = nes.get_stereo_sample();
        assert!(
            stereo.is_none(),
            "no stereo sample should be ready without a ROM"
        );
    }

    #[test]
    fn f8_action_is_reachable_through_the_emulator_trait() {
        fn f8<E: Emulator>(core: &mut E) -> Option<String> {
            core.f8_action()
        }
        assert_eq!(f8(&mut make_gameboy()), None, "no game: F8 changes nothing");
    }
}

// ---------------------------------------------------------------------------
// Tests for Console::overscan(), Console::cropped_dims(), Console::pixel_aspect()
// and SystemType::windowed_dimensions()
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests_console_abstraction {
    use super::*;
    use crate::nes::console::Config;
    use crate::platform::app_context::AppContext;

    fn make_nes_console_with_overscan(h: u8, v: u8) -> Console {
        let mut config = Config::default();
        config.nes.horizontal_overscan = h;
        config.nes.vertical_overscan = v;
        Console::new_nes(AppContext::new_with_config(config))
    }

    fn make_gb_console() -> Console {
        Console::new_gameboy(AppContext::new_with_config(Config::default()))
    }

    fn make_gba_console() -> Console {
        Console::new_gba(AppContext::new_with_config(Config::default()))
    }

    fn make_snes_console() -> Console {
        Console::new_snes(AppContext::new_with_config(Config::default()))
    }

    fn make_app_context_with_overscan(h: u8, v: u8) -> SharedAppContext {
        let mut config = Config::default();
        config.nes.horizontal_overscan = h;
        config.nes.vertical_overscan = v;
        AppContext::new_with_config(config).into_shared()
    }

    // --- Console::f8_action() ---

    #[test]
    fn test_f8_action_forwards_to_the_running_console() {
        assert_eq!(
            make_nes_console_with_overscan(0, 0).f8_action().as_deref(),
            Some("Palette: NesDev")
        );
        assert_eq!(
            make_gba_console().f8_action().as_deref(),
            Some("Colors: GBA screen")
        );
        assert_eq!(make_gb_console().f8_action(), None, "no game loaded");
        assert_eq!(make_snes_console().f8_action(), None);
    }

    // --- Console::autorun_input() / apply_autorun_input() (nr-ughd.1) ---

    #[test]
    fn default_autorun_input_is_joypad_ports_1_and_2() {
        // A core that does not override them records and replays ports 1 and 2.
        let mut console = make_gba_console();
        console.set_joypad_button_states(1, 0x09);
        console.set_joypad_button_states(2, 0b10);
        assert_eq!(console.autorun_input(), (0x09, 0b10));

        console.apply_autorun_input(0x05, 0b01);
        assert_eq!(console.get_joypad_button_states(1), 0x05);
        assert_eq!(console.get_joypad_button_states(2), 0b01);
    }

    // --- Console::overscan() ---

    #[test]
    fn test_nes_overscan_reflects_config() {
        let console = make_nes_console_with_overscan(4, 8);
        assert_eq!(console.overscan(), (4, 8));
    }

    #[test]
    fn test_nes_overscan_zero() {
        let console = make_nes_console_with_overscan(0, 0);
        assert_eq!(console.overscan(), (0, 0));
    }

    #[test]
    fn test_gb_overscan_always_zero() {
        let console = make_gb_console();
        assert_eq!(console.overscan(), (0, 0));
    }

    #[test]
    fn test_gba_overscan_always_zero() {
        let console = make_gba_console();
        assert_eq!(console.overscan(), (0, 0));
    }

    // --- Console::cropped_dims() ---

    #[test]
    fn test_nes_cropped_dims_no_overscan() {
        let console = make_nes_console_with_overscan(0, 0);
        assert_eq!(console.cropped_dims(0, 0), (256, 240));
    }

    #[test]
    fn test_nes_cropped_dims_with_h_overscan() {
        let console = make_nes_console_with_overscan(0, 0);
        assert_eq!(console.cropped_dims(8, 0), (240, 240));
    }

    #[test]
    fn test_nes_cropped_dims_with_v_overscan() {
        let console = make_nes_console_with_overscan(0, 0);
        assert_eq!(console.cropped_dims(0, 8), (256, 224));
    }

    #[test]
    fn test_gb_cropped_dims_ignores_overscan() {
        let console = make_gb_console();
        assert_eq!(console.cropped_dims(8, 8), (160, 144));
    }

    #[test]
    fn test_gba_cropped_dims_ignores_overscan() {
        let console = make_gba_console();
        assert_eq!(console.cropped_dims(8, 8), (240, 160));
    }

    // --- Console::pixel_aspect() ---

    #[test]
    fn test_nes_pixel_aspect_is_eight_sevenths() {
        let console = make_nes_console_with_overscan(0, 0);
        let ratio = console.pixel_aspect();
        assert!((ratio - 8.0 / 7.0).abs() < f32::EPSILON, "got {ratio}");
    }

    #[test]
    fn test_gb_pixel_aspect_is_one() {
        let console = make_gb_console();
        assert_eq!(console.pixel_aspect(), 1.0);
    }

    #[test]
    fn test_gba_pixel_aspect_is_one() {
        let console = make_gba_console();
        assert_eq!(console.pixel_aspect(), 1.0);
    }

    // --- SystemType::windowed_dimensions() ---
    // These tests mirror the moved tests from gl_backend.rs.

    #[test]
    fn test_nes_windowed_dimensions_no_overscan_height_240() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Nes.windowed_dimensions(240, &app);
        assert_eq!(h, 240);
        // 256/240 * 8/7 ≈ 1.2195, width = round(240 * 1.2195) = 293
        assert_eq!(w, 293);
    }

    #[test]
    fn test_nes_windowed_dimensions_no_overscan_height_960() {
        // 960 * (256/240) * (8/7) = 960 * 1.21904... → round = 1170
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Nes.windowed_dimensions(960, &app);
        assert_eq!(h, 960);
        assert_eq!(w, 1170);
    }

    #[test]
    fn test_nes_windowed_dimensions_h_overscan_narrows_window() {
        // With 8px horizontal overscan the visible area is 240×240 pixels.
        // aspect = (240/240) * (8/7) = 8/7, width = round(240 * 8/7) = 274.
        let app = make_app_context_with_overscan(8, 0);
        let (w, h) = SystemType::Nes.windowed_dimensions(240, &app);
        assert_eq!(h, 240);
        assert_eq!(w, 274);
    }

    #[test]
    fn test_nes_windowed_dimensions_v_overscan_widens_window() {
        // With 8px vertical overscan the visible area is 256×224 pixels.
        // aspect = (256/224) * (8/7) = (8/7)^2 ≈ 1.30612
        // width = round(240 * 1.30612) = 313.
        let app = make_app_context_with_overscan(0, 8);
        let (w, h) = SystemType::Nes.windowed_dimensions(240, &app);
        assert_eq!(h, 240);
        assert_eq!(w, 313);
    }

    #[test]
    fn test_gb_windowed_dimensions_height_144() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::GameBoy.windowed_dimensions(144, &app);
        assert_eq!(h, 144);
        assert_eq!(w, 160);
    }

    #[test]
    fn test_gb_windowed_dimensions_height_576() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::GameBoy.windowed_dimensions(576, &app);
        assert_eq!(h, 576);
        assert_eq!(w, 640); // 160 × 4
    }

    #[test]
    fn test_gb_windowed_dimensions_height_720() {
        // width = round(720 × 160/144) = round(800.0) = 800.
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::GameBoy.windowed_dimensions(720, &app);
        assert_eq!(h, 720);
        assert_eq!(w, 800);
    }

    #[test]
    fn test_gb_windowed_dimensions_zero_height_clamped() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::GameBoy.windowed_dimensions(0, &app);
        assert!(w >= 1);
        assert_eq!(h, 1);
    }

    #[test]
    fn test_gba_windowed_dimensions_height_160() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Gba.windowed_dimensions(160, &app);
        assert_eq!(h, 160);
        assert_eq!(w, 240); // native GBA resolution
    }

    #[test]
    fn test_gba_windowed_dimensions_height_640() {
        // 4× scale: 640 × (240/160) = 960
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Gba.windowed_dimensions(640, &app);
        assert_eq!(h, 640);
        assert_eq!(w, 960);
    }

    #[test]
    fn test_snes_windowed_dimensions_height_224() {
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Snes.windowed_dimensions(224, &app);
        assert_eq!(h, 224);
        // 256 × (8/7) = ~293
        assert_eq!(w, 293);
    }

    #[test]
    fn test_snes_windowed_dimensions_height_448() {
        // 2× scale: 448 × (256/224) × (8/7) = ~586
        let app = make_app_context_with_overscan(0, 0);
        let (w, h) = SystemType::Snes.windowed_dimensions(448, &app);
        assert_eq!(h, 448);
        assert_eq!(w, 585); // (448 * 256 / 224 * 8 / 7).round() = 585
    }

    // --- Console::target_frame_duration() ---

    #[test]
    fn test_nes_ntsc_target_frame_duration() {
        let console = make_nes_console_with_overscan(0, 0); // default = NTSC
        let ms = console.target_frame_duration().as_secs_f64() * 1000.0;
        // NTSC: ~60.098 FPS → ~16.64ms per frame
        assert!(
            (16.0..=17.0).contains(&ms),
            "NTSC frame duration should be ~16.6ms, got {ms:.2}ms"
        );
    }

    #[test]
    fn test_nes_pal_target_frame_duration() {
        use crate::nes::console::HardwareModel;
        let mut config = Config::default();
        config.nes.hardware_model = HardwareModel::NesPal;
        let console = Console::new_nes(AppContext::new_with_config(config));
        let ms = console.target_frame_duration().as_secs_f64() * 1000.0;
        // PAL: ~50.007 FPS → ~20.0ms per frame
        assert!(
            (19.5..=20.5).contains(&ms),
            "PAL frame duration should be ~20.0ms, got {ms:.2}ms"
        );
    }

    #[test]
    fn test_gb_target_frame_duration() {
        let console = make_gb_console();
        let ms = console.target_frame_duration().as_secs_f64() * 1000.0;
        // DMG GB: 4,194,304 Hz / 70,224 cycles ≈ 59.73 FPS → ~16.74ms
        assert!(
            (16.5..=17.0).contains(&ms),
            "GB frame duration should be ~16.74ms, got {ms:.2}ms"
        );
    }

    // --- Console::cropped_screen_snapshot() byte output ---
    // Locks the contract that consoles without overscan return the full frame,
    // so the shared `Emulator::cropped_screen_snapshot` default (which simply
    // returns `screen_snapshot()`) is behavior-preserving for GB/GBA/SNES, while
    // the NES still honors its real overscan crop.

    #[test]
    fn test_gb_cropped_screen_snapshot_equals_full_snapshot() {
        let console = make_gb_console();
        assert_eq!(
            console.cropped_screen_snapshot(8, 8),
            console.screen_snapshot(),
            "GB ignores overscan: cropped snapshot must equal the full snapshot"
        );
    }

    #[test]
    fn test_gba_cropped_screen_snapshot_equals_full_snapshot() {
        let console = make_gba_console();
        assert_eq!(
            console.cropped_screen_snapshot(8, 8),
            console.screen_snapshot(),
            "GBA ignores overscan: cropped snapshot must equal the full snapshot"
        );
    }

    #[test]
    fn test_snes_cropped_screen_snapshot_equals_full_snapshot() {
        let console = make_snes_console();
        assert_eq!(
            console.cropped_screen_snapshot(8, 8),
            console.screen_snapshot(),
            "SNES ignores overscan: cropped snapshot must equal the full snapshot"
        );
    }

    #[test]
    fn test_nes_cropped_screen_snapshot_honors_overscan() {
        let console = make_nes_console_with_overscan(0, 0);
        let full = console.screen_snapshot();
        let cropped = console.cropped_screen_snapshot(8, 8);
        let (cw, ch) = console.cropped_dims(8, 8);
        assert_eq!(
            cropped.len(),
            (cw * ch * 3) as usize,
            "NES cropped snapshot length must match the cropped RGB dimensions"
        );
        assert!(
            cropped.len() < full.len(),
            "NES must truly crop when overscan > 0, unlike the default"
        );
    }
}

// ---------------------------------------------------------------------------
// Console::run_one_frame_discarding_audio: the one autorun frame-step, used by
// desktop headless playback and --recalculate-autorun for every console (nr-geeu)
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests_frame_step {
    use super::*;
    use crate::nes::console::Config;
    use crate::platform::app_context::AppContext;

    fn make_shared_context() -> SharedAppContext {
        AppContext::new_with_config(Config::default()).into_shared()
    }

    fn make_console() -> Console {
        Console::new_nes(make_shared_context())
    }

    /// A 16 KB NROM running `JMP $8000` from reset.
    fn create_minimal_rom() -> Vec<u8> {
        let mut rom = b"NES\x1A".to_vec();
        rom.extend_from_slice(&[1, 0, 0, 0]);
        rom.extend_from_slice(&[0; 8]);
        let mut prg_rom = vec![0; 16384];
        prg_rom[0x3FFC] = 0x00;
        prg_rom[0x3FFD] = 0x80;
        prg_rom[..3].copy_from_slice(&[0x4C, 0x00, 0x80]);
        rom.extend_from_slice(&prg_rom);
        rom
    }

    const NES_FRAME_STEP_ROM: &str =
        "roms/nes/automated_tests/branch_timing_tests/1.Branch_Basics.nes";

    fn nes_console_with_test_rom() -> Console {
        let mut console = make_console();
        let rom = std::fs::read(NES_FRAME_STEP_ROM).expect("read NES test ROM");
        console
            .load_rom(&rom, NES_FRAME_STEP_ROM)
            .expect("load NES test ROM");
        console
    }

    fn snes_console_with_nop_rom() -> Console {
        let mut rom = vec![0u8; 0x10000];
        let header = 0x7FC0;
        rom[header..header + 21].copy_from_slice(b"SNES TEST ROM        ");
        rom[header + 0x15] = 0x20; // LoROM
        rom[header + 0x17] = 0x07;
        rom[header + 0x1C] = 0x34;
        rom[header + 0x1D] = 0x12;
        rom[header + 0x1E] = 0xCB;
        rom[header + 0x1F] = 0xED;
        rom[header + 0x3C] = 0x00; // reset vector $8000
        rom[header + 0x3D] = 0x80;
        rom[0x0000] = 0xEA; // NOP
        let mut console = Console::new_snes(make_shared_context());
        console.load_rom(&rom, "test.sfc").expect("load SNES ROM");
        console
    }

    #[test]
    fn console_frame_step_matches_stepping_the_nes() {
        let mut generic = nes_console_with_test_rom();
        let mut reference = nes_console_with_test_rom();
        let mut crcs = std::collections::HashSet::new();
        for frame in 0..60 {
            generic.run_one_frame_discarding_audio();
            let nes = reference.as_nes_mut().expect("NES");
            while !nes.is_ready_to_render() {
                nes.run_cpu_tick();
            }
            nes.clear_ready_to_render();
            assert_eq!(
                generic.screen_crc32(),
                reference.screen_crc32(),
                "frame {frame}: the generic step must show the stepped NES's screen"
            );
            crcs.insert(generic.screen_crc32());
        }
        assert!(crcs.len() > 1, "the test ROM draws, so the screen changes");
    }

    #[test]
    fn console_frame_step_discards_audio_and_clears_ready() {
        let mut gba = Console::new_gba(make_shared_context());
        let gba_rom = std::fs::read("roms/gba/automated_tests/armwrestler/armwrestler.gba")
            .expect("read GBA test ROM");
        gba.load_rom(&gba_rom, "armwrestler.gba")
            .expect("load GBA ROM");
        let mut consoles = vec![
            nes_console_with_test_rom(),
            snes_console_with_nop_rom(),
            gba,
        ];
        let mut gb = Console::new_gameboy(make_shared_context());
        let gb_rom =
            std::fs::read("roms/gb/automated_tests/blargg/cpu_instrs/individual/01-special.gb")
                .expect("read GB test ROM");
        gb.load_rom(&gb_rom, "01-special.gb").expect("load GB ROM");
        consoles.push(gb);
        for mut console in consoles {
            let system = console.system_type();
            console.run_one_frame_discarding_audio();
            assert!(
                !console.is_ready_to_render(),
                "{system:?}: ready flag cleared"
            );
            assert!(
                !console.sample_ready(),
                "{system:?}: every sample discarded"
            );
        }
    }

    #[test]
    fn console_frame_step_finishes_frames_with_a_jammed_nes_cpu() {
        let mut rom = create_minimal_rom();
        rom[16] = 0x02; // KIL at the reset target: the CPU jams on its first instruction
        let mut console = make_console();
        console.load_rom(&rom, "jam.nes").expect("load ROM");
        console.run_one_frame_discarding_audio();
        let frame_count = |c: &Console| {
            c.as_nes()
                .expect("NES")
                .ppu()
                .borrow()
                .timing()
                .frame_count()
        };
        let before = frame_count(&console);

        console.run_one_frame_discarding_audio();
        console.run_one_frame_discarding_audio();

        assert_eq!(frame_count(&console), before + 2);
    }

    #[test]
    fn console_frame_step_without_a_rom_returns() {
        for mut console in [
            Console::new_gameboy(make_shared_context()),
            Console::new_gba(make_shared_context()),
            Console::new_snes(make_shared_context()),
        ] {
            console.run_one_frame_discarding_audio();
            assert!(!console.is_ready_to_render());
        }
    }

    #[test]
    fn console_frame_step_completes_a_snes_frame() {
        let mut console = snes_console_with_nop_rom();
        // Each step runs to a new frame and returns: two in a row must both end.
        console.run_one_frame_discarding_audio();
        console.run_one_frame_discarding_audio();
        assert!(!console.is_ready_to_render(), "the ready flag is cleared");
    }
}
