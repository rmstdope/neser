//! Platform-facing SNES wrapper for the `Console` enum.
//!
//! `Snes` provides the platform interface for SNES emulation, implementing the
//! [`Emulator`] trait so frontends can drive it through [`Console`].
//!
//! [`Emulator`]: crate::platform::emulator::Emulator
//! [`Console`]: crate::platform::emulator::Console

use crate::platform::app_context::{IntoSharedAppContext, SharedAppContext};
use crate::platform::config::RamInitMode;
use crate::platform::debugging::log_info;
use crate::platform::emulator::{Emulator, NO_PROGRESS_TICKS, SystemType};
#[cfg(test)]
use crate::snes::bus::SnesBus;
use crate::snes::bus::{ResetKind, SnesBusOptions, SnesSystemBus};
use crate::snes::cartridge::{Cartridge, EnhancementChip};
use crate::snes::console::config::SnesHardware;
use crate::snes::console::save_state::SnesSaveState;
use crate::snes::cpu::Cpu;

mod debug_probe;
mod spc_stops;
use crate::snes::dsp::{self, DspChip, DspModel, FIRMWARE_FILES, FirmwareTable, ImageProblem};
use crate::snes::input::InputPorts;
use crate::snes::ppu::SnesVideoRegion;
use crate::snes::upd77c25::Upd77c25Firmware;
pub use debug_probe::SnesDebugProbe;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// SNES display width in pixels (standard NTSC mode).
const SCREEN_WIDTH: u32 = 256;
/// SNES display height in pixels (standard NTSC mode).
const SCREEN_HEIGHT: u32 = 224;

/// SNES frame duration (~60.098 Hz refresh rate).
/// Master clock: 21.477272 MHz, 357366 cycles per frame → 16.639 ms per frame.
const FRAME_DURATION_NANOS: u64 = 16_639_000;
/// SNES PAL frame duration (~50.007 Hz refresh rate).
/// Master clock: 21.28137 MHz, 425568 cycles per frame (341*312*4).
const FRAME_DURATION_PAL_NANOS: u64 = 19_997_209;

/// Super Nintendo Entertainment System emulator wrapper.
///
/// This struct wraps the SNES emulation core and provides the [`Emulator`] trait
/// implementation for platform integration.
pub struct Snes {
    app_context: SharedAppContext,
    cpu: Option<Cpu<SnesSystemBus>>,
    rom_path: Option<PathBuf>,
    /// Completed frames not yet consumed by the frontend. A count rather than
    /// a bool: a DMA longer than a frame completes more than one vblank inside
    /// a single CPU step, and each must be rendered/counted separately so
    /// frame numbering matches hardware and Mesen2 (issue #2990).
    pending_render_frames: u32,
    /// Frames completed since the game was loaded, for the debugger. Not machine state.
    frames: u64,
    active_hardware: SnesHardware,
    /// DSP-1 firmware handed over by a frontend (the browser version), used before the
    /// `snes-firmware-dir` folder is looked at.
    supplied_dsp_firmware: Option<(DspChip, Rc<Upd77c25Firmware>)>,
    /// The firmware NESER recognises as genuine: [`FIRMWARE_FILES`], or a test's own table.
    firmware_table: FirmwareTable,
}

impl Snes {
    /// SNES display width in pixels.
    pub const SCREEN_WIDTH: u32 = SCREEN_WIDTH;
    /// SNES display height in pixels.
    pub const SCREEN_HEIGHT: u32 = SCREEN_HEIGHT;

    /// What F8 does: nothing yet on the Super Nintendo, so no corner message.
    /// Kept so every frontend asks each console the same question.
    pub fn f8_action(&mut self) -> Option<String> {
        None
    }

    /// Snapshot the visible frame as opaque RGBA8888 in the current screen dimensions.
    /// With no cartridge loaded, returns an opaque black frame.
    #[cfg(test)]
    pub(crate) fn screen_snapshot_rgba(&self) -> Vec<u8> {
        match &self.cpu {
            Some(cpu) => cpu.screen_snapshot_rgba(),
            None => [0, 0, 0, 255].repeat((SCREEN_WIDTH * SCREEN_HEIGHT) as usize),
        }
    }

    /// [`Self::screen_snapshot_rgba`] written into `out`, reusing its allocation.
    pub fn write_rgba_into(&self, out: &mut Vec<u8>) {
        match &self.cpu {
            Some(cpu) => cpu.bus().ppu_write_rgba_into(out),
            None => {
                out.clear();
                out.resize((SCREEN_WIDTH * SCREEN_HEIGHT * 4) as usize, 0);
                for pixel in out.as_chunks_mut::<4>().0 {
                    pixel[3] = 255;
                }
            }
        }
    }

    /// Create a new SNES emulator instance.
    pub fn new(app_context: impl IntoSharedAppContext) -> Self {
        Self {
            app_context: app_context.into_shared(),
            cpu: None,
            rom_path: None,
            pending_render_frames: 0,
            frames: 0,
            active_hardware: SnesHardware::Ntsc,
            supplied_dsp_firmware: None,
            firmware_table: FIRMWARE_FILES,
        }
    }

    /// Supplies `chip`'s firmware image for the next game using that chip, instead of the
    /// firmware folder. Refuses an image that is not 8192 bytes or not a genuine dump.
    pub fn set_dsp_firmware(&mut self, chip: DspChip, image: &[u8]) -> Result<(), ImageProblem> {
        let firmware = chip.check(image, self.firmware_table)?;
        self.supplied_dsp_firmware = Some((chip, Rc::new(firmware)));
        Ok(())
    }

    /// Replaces the table of genuine dumps, so tests can run synthetic firmware.
    #[cfg(test)]
    pub(crate) fn set_firmware_table_for_test(&mut self, table: FirmwareTable) {
        self.firmware_table = table;
    }

    /// The firmware for `model`: the supplied image when it is for this chip, else the
    /// firmware folder read fresh. `Err` carries the words a player reads when it cannot be
    /// found.
    fn resolve_dsp_firmware(
        &self,
        model: DspModel,
        name: &str,
    ) -> Result<Rc<Upd77c25Firmware>, String> {
        if let Some((chip, firmware)) = &self.supplied_dsp_firmware
            && *chip == model.chip()
        {
            return Ok(Rc::clone(firmware));
        }
        let game = crate::platform::rom_loader::game_name(name);
        // The browser version supplies the firmware above; there is no folder there, so a
        // missing image is reported as missing.
        let dir = self
            .app_context
            .borrow()
            .config()
            .snes
            .resolved_firmware_dir();
        dsp::load_from_dir(&dir, model, self.firmware_table)
            .map(Rc::new)
            .map_err(|problem| problem.cli_message(&game))
    }

    /// Whether the header's `$FFD9` destination code implies 50 Hz PAL timing.
    ///
    /// fullsnes "Country (also implies PAL/NTSC) (FFD9h)" lists, in order:
    /// `00h` Japan and `01h` USA/Canada as NTSC; `02h..0Ch`
    /// (Europe/Scandinavia/Finland/Denmark/France/Holland/Spain/Germany/Italy/
    /// China/Indonesia) as PAL -- France is SECAM but still 50 Hz; `0Dh` South
    /// Korea and `0Fh` Canada as NTSC; `10h` Brazil as PAL-M, which is 60 Hz
    /// and therefore NTSC *timing*; and `11h` Australia as PAL.
    ///
    /// Every remaining code is marked "(?)" by fullsnes -- `0Eh` "Common" and
    /// `12h`-`14h` "Other variation" -- so they fall through to the NTSC
    /// default rather than being guessed at. (Mesen2 additionally treats `12h`
    /// as PAL and ares treats every non-NTSC code as PAL; neither is
    /// spec-supported, and no real cartridge is known to use those codes.)
    fn country_implies_pal(country: u8) -> bool {
        matches!(country, 0x02..=0x0C | 0x11)
    }

    fn resolve_hardware_mode(
        config_override: Option<SnesHardware>,
        cartridge_country: u8,
    ) -> SnesHardware {
        config_override.unwrap_or_else(|| {
            if Self::country_implies_pal(cartridge_country) {
                SnesHardware::Pal
            } else {
                SnesHardware::Ntsc
            }
        })
    }

    /// Returns the file path where save-state data should be stored.
    pub fn state_path(&self) -> Option<PathBuf> {
        self.rom_path.as_ref().map(|path| {
            let mut state_path = path.clone();
            state_path.set_extension("state");
            state_path
        })
    }

    /// Returns the file path where battery-backed SRAM should be stored.
    #[cfg(not(target_arch = "wasm32"))]
    fn sav_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension("sav"))
    }

    /// The configured power-on RAM pattern (`ram_init_mode`), read fresh from
    /// the app context so a mid-session change applies to the next power-on or
    /// hard reset. Generic rather than SNES-prefixed: it is the same setting the
    /// NES core uses (`FrontendConfig::ram_init_mode`).
    fn ram_init_mode(&self) -> RamInitMode {
        self.app_context.borrow().config().frontend.ram_init_mode
    }

    #[cfg(test)]
    pub(crate) fn cpu_pc_for_tests(&self) -> Option<u16> {
        self.cpu.as_ref().map(|cpu| cpu.read_pc())
    }

    /// Returns the PPU's SETINI overscan bit, or `None` if no ROM is loaded. Unlike
    /// `screen_dimensions`/`screen_width`/`screen_height`, this reflects overscan
    /// directly rather than being cropped away by `screen_snapshot_rgb`.
    #[cfg(test)]
    pub(crate) fn overscan_239_enabled_for_tests(&self) -> Option<bool> {
        self.cpu
            .as_ref()
            .map(|cpu| cpu.bus().ppu_overscan_239_enabled_for_tests())
    }

    /// The bus's master clock, for tests that pin when the CPU starts.
    #[cfg(test)]
    pub(crate) fn master_clock_for_tests(&self) -> Option<u64> {
        use crate::snes::bus::SnesBus as _;
        self.cpu.as_ref().map(|cpu| cpu.bus().master_clock())
    }

    #[cfg(test)]
    pub(crate) fn bus_for_tests(&self) -> Option<&SnesSystemBus> {
        self.cpu.as_ref().map(|cpu| cpu.bus())
    }

    #[cfg(test)]
    pub(crate) fn bus_mut_for_tests(&mut self) -> Option<&mut SnesSystemBus> {
        self.cpu.as_mut().map(|cpu| cpu.bus_mut())
    }

    #[cfg(test)]
    pub(crate) fn read_bus_for_debugger_for_tests(&self, addr: u32) -> Option<u8> {
        self.cpu
            .as_ref()
            .map(|cpu| cpu.bus().read_for_debugger(addr))
    }

    /// Returns the SA-1 CPU's program counter, or `None` if no ROM is loaded or the loaded
    /// cartridge isn't SA-1-chipped.
    #[cfg(test)]
    pub(crate) fn sa1_cpu_pc_for_tests(&self) -> Option<u16> {
        self.cpu
            .as_ref()
            .and_then(|cpu| cpu.bus().sa1_cpu_pc_for_tests())
    }

    /// Returns the SA-1 CPU's accumulator, or `None` if no ROM is loaded or the loaded
    /// cartridge isn't SA-1-chipped.
    #[cfg(test)]
    pub(crate) fn sa1_cpu_a_for_tests(&self) -> Option<u16> {
        self.cpu
            .as_ref()
            .and_then(|cpu| cpu.bus().sa1_cpu_a_for_tests())
    }

    /// Load battery-backed cartridge SRAM from a `.sav` file if one exists.
    #[cfg(not(target_arch = "wasm32"))]
    fn load_save_ram_from_disk(&mut self) {
        let Some(sav_path) = self.sav_path() else {
            return;
        };

        let Some(cpu) = self.cpu.as_mut() else {
            return;
        };

        if !cpu.has_battery() {
            return;
        }

        if !sav_path.exists() {
            return;
        }

        match std::fs::read(&sav_path) {
            Ok(data) => {
                let expected_len = cpu.sram_size();
                if data.len() != expected_len {
                    crate::platform::debugging::log_info(format!(
                        "Warning: ignoring save file {} due to size mismatch (expected {}, got {})",
                        sav_path.display(),
                        expected_len,
                        data.len()
                    ));
                    return;
                }
                cpu.restore_sram(&data);
            }
            Err(e) => {
                crate::platform::debugging::log_info(format!(
                    "Warning: failed to read save file {}: {e}",
                    sav_path.display()
                ));
            }
        }
    }

    /// WASM stub: no filesystem operations on WASM.
    #[cfg(target_arch = "wasm32")]
    fn load_save_ram_from_disk(&mut self) {
        // No-op on WASM
    }

    /// Save battery-backed cartridge RAM to a `.sav` file.
    ///
    /// Uses a temp file + rename for atomic writes to prevent corruption.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_ram_to_disk(&self) -> Result<(), String> {
        let Some(cpu) = self.cpu.as_ref() else {
            return Ok(());
        };

        if !cpu.has_battery() {
            return Ok(());
        }

        let Some(sav_path) = self.sav_path() else {
            return Ok(());
        };

        // Read current SRAM from the CPU
        let data = cpu.sram_snapshot();
        if data.is_empty() {
            return Ok(());
        }

        // Atomic write: temp file → rename
        let mut temp_path = sav_path.clone();
        temp_path.set_extension(format!("sav.tmp.{}", std::process::id()));

        if let Some(parent) = sav_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
        }

        std::fs::write(&temp_path, &data)
            .map_err(|e| format!("failed to write {}: {e}", temp_path.display()))?;

        if sav_path.exists() {
            let _ = std::fs::remove_file(&sav_path);
        }

        std::fs::rename(&temp_path, &sav_path)
            .map_err(|e| format!("failed to rename to {}: {e}", sav_path.display()))
    }

    /// WASM stub: no filesystem operations on WASM.
    #[cfg(target_arch = "wasm32")]
    fn save_ram_to_disk(&self) -> Result<(), String> {
        Ok(())
    }

    /// The controller ports of the loaded game, or `None` when no game is loaded. Every
    /// frontend-facing input query (what is plugged in, a peripheral's state) is an
    /// `InputPorts` method reached through here, so a new one is written once, in `InputPorts`.
    /// The returned `Ref` borrows the ports' `RefCell`, which the CPU's joypad reads borrow
    /// mutably: drop it before `run_tick`, or the next `$4016`/`$4218` read panics.
    pub fn input_ports(&self) -> Option<std::cell::Ref<'_, InputPorts>> {
        self.cpu.as_ref().map(|cpu| cpu.bus().input_ports())
    }

    /// The controller ports of the loaded game, for plugging devices in and feeding them input,
    /// or `None` when no game is loaded.
    pub fn input_ports_mut(&mut self) -> Option<&mut InputPorts> {
        self.cpu.as_mut().map(|cpu| cpu.bus_mut().input_ports_mut())
    }
}

/// With no game loaded every reading is 0, and `run_tick` does nothing, so a trace of an
/// empty console stalls into the trace's own hang guard.
impl crate::platform::timing_trace::TimingProbe for Snes {
    fn trace_pc(&self) -> u32 {
        self.cpu.as_ref().map_or(0, |cpu| {
            (u32::from(cpu.read_pbr()) << 16) | u32::from(cpu.read_pc())
        })
    }

    fn trace_clock(&self) -> u64 {
        use crate::snes::bus::SnesBus as _;
        self.cpu.as_ref().map_or(0, |cpu| cpu.bus().master_clock())
    }

    fn nmis_taken(&self) -> u64 {
        self.cpu.as_ref().map_or(0, |cpu| cpu.nmis_taken())
    }

    fn instructions_executed(&self) -> u64 {
        self.cpu
            .as_ref()
            .map_or(0, |cpu| cpu.instructions_executed())
    }
}

impl Snes {
    /// The run-until loop (nr-99pa.7): takes the CPU once and steps it, counting the frames it
    /// completes as `run_tick` does, until `done(cycles run, frames pending)` or no progress.
    fn run_steps_until(&mut self, done: impl Fn(u64, u32) -> bool) -> u64 {
        let Some(cpu) = self.cpu.as_mut() else {
            return 0;
        };
        let mut cycles = 0u64;
        let mut zero_steps = 0u32;
        while !done(cycles, self.pending_render_frames) {
            let ran = cpu.step();
            let completed = cpu.take_completed_frames();
            self.frames += u64::from(completed);
            self.pending_render_frames = self.pending_render_frames.saturating_add(completed);
            if ran == 0 {
                zero_steps += 1;
                if zero_steps >= NO_PROGRESS_TICKS {
                    break;
                }
            } else {
                zero_steps = 0;
                cycles += u64::from(ran);
            }
        }
        cycles
    }
}

impl Emulator for Snes {
    fn system_type(&self) -> SystemType {
        SystemType::Snes
    }

    fn allowed_shaders(&self) -> &'static [&'static str] {
        crate::snes::console::config::SNES_FILTER_NAMES
    }

    fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String> {
        let cartridge = Cartridge::from_bytes(bytes).map_err(|e| e.player_message(bytes.len()))?;
        // SA-1 (epic #2956), CX4 (nr-t7d), OBC1 (nr-ufb), the Super FX (nr-hab.1), the S-DD1
        // (nr-10g), the S-RTC (nr-06s), the SPC7110 (nr-vhd) and the DSP-1/2/3/4 (nr-auv, nr-608, nr-72o, nr-tfq) are emulated; other
        // enhancement chips remain header-detection-only. The header cannot tell a GSU-1 from a
        // GSU-2, so no Super FX cartridge warns.
        let dsp_model = dsp::identify(&cartridge);
        let dsp_firmware = match dsp_model {
            Some(model) if model.chip().is_emulated(self.firmware_table) => {
                Some(self.resolve_dsp_firmware(model, name)?)
            }
            _ => None,
        };
        if let Some(chip) = cartridge.enhancement_chip()
            && !matches!(
                chip,
                EnhancementChip::Sa1
                    | EnhancementChip::Cx4
                    | EnhancementChip::Obc1
                    | EnhancementChip::SuperFx
                    | EnhancementChip::Sdd1
                    | EnhancementChip::Srtc
                    | EnhancementChip::Spc7110
            )
            && dsp_firmware.is_none()
        {
            let warning = format!(
                "Warning: ROM requires SNES enhancement hardware ({chip}) which is not implemented yet; gameplay may be incorrect"
            );
            log_info(warning.clone());
            self.app_context.borrow_mut().add_toast(warning);
        }
        let config = self.app_context.borrow().config().snes.clone();
        let (port1, port2) = config.effective_controller_ports(
            crate::snes::input::GamePeripheral::of_title(cartridge.title_bytes()),
        );
        self.active_hardware = Self::resolve_hardware_mode(config.hardware, cartridge.country());

        let video_region = match self.active_hardware {
            SnesHardware::Ntsc => SnesVideoRegion::Ntsc,
            SnesHardware::Pal => SnesVideoRegion::Pal,
        };
        let bus = SnesSystemBus::new_with_options(
            cartridge,
            &SnesBusOptions {
                spc_ipl_path: config.spc_ipl_path,
                video_region,
                ram_init_mode: self.ram_init_mode(),
                dsp_firmware,
                rtc_start: crate::snes::srtc::host_time(),
            },
        );
        let mut cpu = Cpu::new(bus);
        cpu.bus_mut().input_ports_mut().configure(port1, port2);
        cpu.do_reset();
        self.cpu = Some(cpu);
        self.rom_path = Some(PathBuf::from(name));
        self.pending_render_frames = 0;
        self.frames = 0;

        // Load battery-backed save RAM from disk if a .sav file exists.
        self.load_save_ram_from_disk();

        // Both frontends show these: desktop draws the context's toasts, the web drains them.
        let (has_superscope, has_mouse) = self.input_ports().map_or((false, false), |ports| {
            (ports.has_superscope(), ports.has_mouse())
        });
        if has_superscope {
            self.app_context
                .borrow_mut()
                .add_toast(crate::snes::frontend_toasts::SUPER_SCOPE_CONNECTED);
        }
        if has_mouse {
            self.app_context
                .borrow_mut()
                .add_toast(crate::snes::frontend_toasts::SNES_MOUSE_CONNECTED);
        }

        Ok(())
    }

    fn run_tick(&mut self) -> u8 {
        let Some(cpu) = self.cpu.as_mut() else {
            return 0;
        };

        let cycles = cpu.step();
        let completed = cpu.take_completed_frames();
        self.frames += u64::from(completed);
        self.pending_render_frames = self.pending_render_frames.saturating_add(completed);
        cycles
    }

    fn run_until_frame(&mut self) -> u64 {
        self.run_steps_until(|_, pending_frames| pending_frames > 0)
    }

    fn run_cycles(&mut self, cycles: u64) -> u64 {
        self.run_steps_until(|ran, _| ran >= cycles)
    }

    fn is_ready_to_render(&self) -> bool {
        self.pending_render_frames > 0
    }

    fn clear_ready_to_render(&mut self) {
        self.pending_render_frames = self.pending_render_frames.saturating_sub(1);
    }

    fn screen_width(&self) -> u32 {
        self.cpu
            .as_ref()
            .map(|cpu| cpu.screen_dimensions().0)
            .unwrap_or(SCREEN_WIDTH)
    }

    fn screen_height(&self) -> u32 {
        self.cpu
            .as_ref()
            .map(|cpu| cpu.screen_dimensions().1)
            .unwrap_or(SCREEN_HEIGHT)
    }

    fn screen_snapshot(&self) -> Vec<u8> {
        match self.cpu.as_ref() {
            Some(cpu) => cpu.screen_snapshot(),
            None => vec![0; (SCREEN_WIDTH * SCREEN_HEIGHT * 3) as usize],
        }
    }

    fn screen_crc32(&self) -> u32 {
        let pixels = self.screen_snapshot();
        crate::platform::crc32::crc32(&[&pixels])
    }

    fn sample_ready(&self) -> bool {
        self.cpu
            .as_ref()
            .is_some_and(|cpu| cpu.bus().sample_ready())
    }

    fn get_sample(&mut self) -> Option<f32> {
        self.cpu
            .as_mut()
            .and_then(|cpu| cpu.bus_mut().take_sample())
    }

    fn get_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.cpu
            .as_mut()
            .and_then(|cpu| cpu.bus_mut().take_stereo_sample())
    }

    fn set_audio_sample_rate(&mut self, rate: f32) {
        if let Some(cpu) = self.cpu.as_mut() {
            cpu.bus_mut().set_audio_sample_rate(rate);
        }
    }

    fn set_button(&mut self, port: u8, button_id: u8, pressed: bool) {
        if let (Some(ports), Some(button)) = (
            self.input_ports_mut(),
            crate::snes::input::button_from_id(button_id),
        ) {
            ports.set_button(port, button, pressed);
        }
    }

    fn set_joypad_button_states(&mut self, port: u8, state: u8) {
        if let Some(ports) = self.input_ports_mut() {
            ports.set_joypad_button_states(port, state);
        }
    }

    fn get_joypad_button_states(&self, port: u8) -> u8 {
        self.input_ports()
            .map_or(0, |ports| ports.joypad_button_states(port))
    }

    fn autorun_input(&self) -> (u8, u8) {
        self.input_ports()
            .map_or((0, 0), |ports| ports.autorun_input())
    }

    fn apply_autorun_input(&mut self, player1: u8, player2: u8) {
        if let Some(ports) = self.input_ports_mut() {
            ports.apply_autorun_input(player1, player2);
        }
    }

    fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        let Some(cpu) = self.cpu.as_ref() else {
            return Err("No ROM loaded".to_string());
        };

        cpu.capture_save_state()
            .to_bytes()
            .map_err(|e| format!("save state serialization failed: {e}"))
    }

    fn netplay_state_hash(&self) -> Result<u32, String> {
        let Some(cpu) = self.cpu.as_ref() else {
            return Err("No ROM loaded".to_string());
        };
        let mut state = cpu.capture_save_state();
        // The output side of the audio (the resampler to the page's rate and its queue) says
        // nothing about the game, and a state load restarts the resampler without its input
        // queue (`native_samples` is transient), so a resynced console's would never match.
        let apu = &mut state.bus.apu;
        apu.pending_samples.clear();
        apu.resample_phase = 0.0;
        apu.sample_acc = 0.0;
        apu.cycles_per_sample = 0.0;
        let bytes = state
            .to_bytes()
            .map_err(|e| format!("save state serialization failed: {e}"))?;
        Ok(crate::platform::crc32::crc32(&[&bytes]))
    }

    fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        let Some(cpu) = self.cpu.as_mut() else {
            return Err("No ROM loaded".to_string());
        };

        let state = SnesSaveState::from_bytes(data)
            .map_err(|e| format!("save state deserialization failed: {e}"))?;
        cpu.restore_save_state(&state).map_err(|e| e.to_string())?;
        // The state carries its console's region and has already retuned the
        // PPU and APU to it; frame pacing must follow the same region.
        self.active_hardware = match cpu.bus().ppu_video_region() {
            SnesVideoRegion::Ntsc => SnesHardware::Ntsc,
            SnesVideoRegion::Pal => SnesHardware::Pal,
        };
        Ok(())
    }

    fn reset(&mut self, soft_reset: bool) {
        // A hard reset re-applies the configured power-on RAM pattern; a soft reset is the /RES
        // button and RAM survives it. Which components /RES reaches, and the decision about the
        // PPU and DMA registers, is `SnesSystemBus::reset`; the 65816 follows it.
        let kind = if soft_reset {
            ResetKind::Soft
        } else {
            ResetKind::Hard(self.ram_init_mode())
        };
        if let Some(cpu) = self.cpu.as_mut() {
            cpu.bus_mut().reset(kind);
            cpu.do_reset();
        }
        self.pending_render_frames = 0;
    }

    fn save_ram(&self) -> Result<(), String> {
        self.save_ram_to_disk()
    }

    fn app_context(&self) -> &SharedAppContext {
        &self.app_context
    }

    fn target_frame_duration(&self) -> Duration {
        match self.active_hardware {
            SnesHardware::Ntsc => Duration::from_nanos(FRAME_DURATION_NANOS),
            SnesHardware::Pal => Duration::from_nanos(FRAME_DURATION_PAL_NANOS),
        }
    }

    fn f8_action(&mut self) -> Option<String> {
        Snes::f8_action(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::app_context::AppContext;
    use crate::snes::cartridge::Mapping;
    use crate::snes::console::config::SnesHardware;
    use crate::snes::input::SnesControllerType;
    use crate::snes::test_support::{snes_test_app_context, snes_test_config};
    use std::time::Instant;

    #[test]
    fn write_rgba_into_without_a_cartridge_matches_the_black_snapshot() {
        let snes = Snes::new(snes_test_app_context());
        let mut out = vec![9; 3];
        snes.write_rgba_into(&mut out);
        assert_eq!(out, snes.screen_snapshot_rgba());
        assert_eq!(out.len(), 256 * 224 * 4);
    }

    #[test]
    fn test_f8_action_does_nothing() {
        let mut snes = Snes::new(snes_test_app_context());
        assert_eq!(snes.f8_action(), None);
    }

    fn valid_lorom_nop_rom() -> Vec<u8> {
        valid_lorom_nop_rom_with_country(0x00)
    }

    fn valid_lorom_nop_rom_with_country(country: u8) -> Vec<u8> {
        valid_lorom_nop_rom_with_header(country, 0x00)
    }

    fn valid_lorom_nop_rom_with_header(country: u8, chipset: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        let header = 0x7FC0;
        rom[header..header + 21].copy_from_slice(b"SNES TEST ROM        ");
        rom[header + 0x3C] = 0x00;
        rom[header + 0x3D] = 0x80;
        rom[header + 0x15] = 0x20;
        rom[header + 0x16] = chipset;
        rom[header + 0x17] = 0x07;
        rom[header + 0x18] = 0x00;
        rom[header + 0x19] = country;
        rom[header + 0x1C] = 0x34;
        rom[header + 0x1D] = 0x12;
        rom[header + 0x1E] = 0xCB;
        rom[header + 0x1F] = 0xED;
        rom[0x0000] = 0xEA; // NOP at $00:8000
        rom
    }

    fn make_snes() -> Snes {
        Snes::new(snes_test_app_context())
    }

    fn make_snes_with_hardware(hardware: Option<SnesHardware>) -> Snes {
        let mut config = snes_test_config();
        config.snes.hardware = hardware;
        let app_context = AppContext::new_with_config(config);
        Snes::new(app_context)
    }

    fn ticks_until_ready_to_render(snes: &mut Snes) -> u32 {
        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 2_000_000 {
            snes.run_tick();
            ticks += 1;
        }
        ticks
    }

    fn ticks_between_frame_completions(snes: &mut Snes) -> u32 {
        let _ = ticks_until_ready_to_render(snes);
        assert!(snes.is_ready_to_render());
        snes.clear_ready_to_render();

        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 2_000_000 {
            snes.run_tick();
            ticks += 1;
        }
        ticks
    }

    #[test]
    fn new_snes_constructs_successfully() {
        let _snes = make_snes();
    }

    #[test]
    fn no_cartridge_rgba_snapshot_is_opaque_black_256x224() {
        let snes = make_snes();
        let rgba = snes.screen_snapshot_rgba();
        assert_eq!(rgba.len(), 256 * 224 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
    }

    #[test]
    fn system_type_returns_snes() {
        let snes = make_snes();
        assert_eq!(snes.system_type(), SystemType::Snes);
    }

    #[test]
    fn allowed_shaders_match_native_snes_target_set() {
        let snes = make_snes();
        assert_eq!(
            snes.allowed_shaders(),
            ["none", "crt", "smooth", "ntsc", "pal"]
        );
    }

    #[test]
    fn screen_dimensions_are_256x224() {
        let snes = make_snes();
        assert_eq!(snes.screen_width(), 256);
        assert_eq!(snes.screen_height(), 224);
    }

    #[test]
    fn target_frame_duration_is_approximately_60hz() {
        let snes = make_snes();
        let duration = snes.target_frame_duration();
        // ~60.098 Hz = ~16.639 ms per frame
        let expected_nanos = 16_639_000u64;
        assert_eq!(duration.as_nanos(), expected_nanos as u128);
    }

    #[test]
    fn target_frame_duration_uses_pal_when_forced_by_config() {
        let mut config = snes_test_config();
        config.snes.hardware = Some(SnesHardware::Pal);
        let app_context = AppContext::new_with_config(config);
        let mut snes = Snes::new(app_context);
        snes.load_rom(&valid_lorom_nop_rom_with_country(0x01), "test.sfc")
            .unwrap();

        assert_eq!(
            snes.target_frame_duration(),
            Duration::from_nanos(FRAME_DURATION_PAL_NANOS)
        );
    }

    #[test]
    fn target_frame_duration_auto_detects_pal_from_header_country() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom_with_country(0x02), "test.sfc")
            .unwrap();

        assert_eq!(
            snes.target_frame_duration(),
            Duration::from_nanos(FRAME_DURATION_PAL_NANOS)
        );
    }

    /// The whole fullsnes `$FFD9` table, code by code, including both sides of
    /// every NTSC/PAL boundary. Brazil (`10h`) is PAL-M -- a 60 Hz variant --
    /// so it takes NTSC timing despite the "PAL" in its name, and Australia
    /// (`11h`) sits immediately after it on the PAL side.
    #[test]
    fn header_country_codes_follow_the_fullsnes_pal_ntsc_table() {
        for country in [0x00u8, 0x01, 0x0D, 0x0E, 0x0F, 0x10, 0x12, 0x13, 0x14, 0xFF] {
            assert!(
                !Snes::country_implies_pal(country),
                "country {country:#04X} should select NTSC timing"
            );
        }
        for country in [
            0x02u8, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x11,
        ] {
            assert!(
                Snes::country_implies_pal(country),
                "country {country:#04X} should select PAL timing"
            );
        }
    }

    #[test]
    fn target_frame_duration_auto_detects_pal_for_australia() {
        // fullsnes: "11h U Australia (PAL)". Sits one code past Brazil's
        // 60 Hz PAL-M, so it is the boundary the old 0x02..=0x0C range missed.
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom_with_country(0x11), "aus.sfc")
            .unwrap();

        assert_eq!(
            snes.target_frame_duration(),
            Duration::from_nanos(FRAME_DURATION_PAL_NANOS)
        );
    }

    #[test]
    fn target_frame_duration_keeps_ntsc_for_brazils_60hz_pal_m() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom_with_country(0x10), "bra.sfc")
            .unwrap();

        assert_eq!(
            snes.target_frame_duration(),
            Duration::from_nanos(FRAME_DURATION_NANOS)
        );
    }

    #[test]
    fn target_frame_duration_prefers_config_ntsc_over_pal_header_country() {
        let mut config = snes_test_config();
        config.snes.hardware = Some(SnesHardware::Ntsc);
        let app_context = AppContext::new_with_config(config);
        let mut snes = Snes::new(app_context);
        snes.load_rom(&valid_lorom_nop_rom_with_country(0x02), "test.sfc")
            .unwrap();

        assert_eq!(
            snes.target_frame_duration(),
            Duration::from_nanos(FRAME_DURATION_NANOS)
        );
    }

    #[test]
    fn state_path_returns_none_when_no_rom_loaded() {
        let snes = make_snes();
        assert_eq!(snes.state_path(), None);
    }

    #[test]
    fn state_path_returns_path_after_rom_loaded() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        let state_path = snes.state_path();
        assert!(state_path.is_some());
        assert_eq!(state_path.unwrap().to_string_lossy(), "test.state");
    }

    #[test]
    fn run_tick_returns_nonzero_cycles() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        let cycles = snes.run_tick();
        assert!(cycles > 0);
    }

    #[test]
    fn run_tick_returns_zero_when_no_rom_loaded() {
        let mut snes = make_snes();
        let cycles = snes.run_tick();
        assert_eq!(cycles, 0);
    }

    #[test]
    fn set_button_round_trips_through_joypad_states() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        // ids: 0=A, 4=Up.
        snes.set_button(0, 0, true);
        snes.set_button(0, 4, true);
        let states = snes.get_joypad_button_states(0);
        assert_ne!(states & 0x01, 0, "A pressed (bit 0)");
        assert_ne!(states & 0x10, 0, "Up pressed (bit 4)");

        snes.set_button(0, 0, false);
        assert_eq!(snes.get_joypad_button_states(0) & 0x01, 0, "A released");
    }

    #[test]
    fn bulk_joypad_states_round_trip() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        snes.set_joypad_button_states(1, 0b1010_0101);
        assert_eq!(snes.get_joypad_button_states(1), 0b1010_0101);
    }

    #[test]
    fn set_button_without_rom_is_a_no_op() {
        let mut snes = make_snes();
        snes.set_button(0, 0, true);
        assert_eq!(snes.get_joypad_button_states(0), 0);
    }

    // ── autorun input: player 1's twelve buttons in two bytes (nr-ughd.1) ──

    #[test]
    fn autorun_input_carries_all_twelve_player1_buttons() {
        // Platform ids 0..=7 are the NES-convention eight in the first byte;
        // 8..=11 (L, R, X, Y) are bits 0..=3 of the second.
        let expected: [(u8, (u8, u8)); 12] = [
            (0, (0x01, 0)),
            (1, (0x02, 0)),
            (2, (0x04, 0)),
            (3, (0x08, 0)),
            (4, (0x10, 0)),
            (5, (0x20, 0)),
            (6, (0x40, 0)),
            (7, (0x80, 0)),
            (8, (0, 0x01)),
            (9, (0, 0x02)),
            (10, (0, 0x04)),
            (11, (0, 0x08)),
        ];
        for (id, pair) in expected {
            let mut snes = make_snes();
            snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
            snes.set_button(0, id, true);
            assert_eq!(snes.autorun_input(), pair, "button id {id} alone");
        }
    }

    #[test]
    fn autorun_input_ignores_the_second_controller() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        snes.set_button(1, 0, true); // player 2's A
        snes.set_button(1, 8, true); // player 2's L
        assert_eq!(snes.autorun_input(), (0, 0));
    }

    #[test]
    fn apply_autorun_input_round_trips_and_releases_the_second_controller() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        snes.set_button(1, 3, true); // player 2 holds Start
        snes.set_button(1, 8, true); // and L
        snes.apply_autorun_input(0b1010_0101, 0b1111_1010);
        assert_eq!(
            snes.autorun_input(),
            (0b1010_0101, 0b0000_1010),
            "bits 4..=7 of the second byte mean nothing"
        );
        // A replay is deterministic only if a second pad's live input cannot
        // reach the game: the recording holds nothing for it, so it is released.
        snes.set_button(1, 3, true);
        snes.set_button(1, 8, true);
        snes.apply_autorun_input(0b1010_0101, 0b0000_1010);
        assert_eq!(snes.get_joypad_button_states(1), 0, "player 2 released");

        snes.apply_autorun_input(0, 0);
        assert_eq!(snes.autorun_input(), (0, 0), "every button released");
    }

    #[test]
    fn autorun_input_without_a_rom_is_empty() {
        let mut snes = make_snes();
        snes.apply_autorun_input(0xFF, 0x0F);
        assert_eq!(snes.autorun_input(), (0, 0));
    }

    #[test]
    fn has_mouse_reflects_controller_config() {
        let mut config = snes_test_config();
        config.snes.controller_port1 = SnesControllerType::Mouse;
        let app_context = AppContext::new_with_config(config);
        let mut snes = Snes::new(app_context);
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();

        assert!(snes.input_ports().is_some_and(|ports| ports.has_mouse()));
    }

    #[test]
    fn snes_eventually_produces_stereo_audio_after_execution_advances() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "audio.sfc")
            .expect("load ROM");
        snes.set_audio_sample_rate(32_000.0);

        let mut ticks = 0u32;
        while !snes.sample_ready() && ticks < 100_000 {
            let step_cycles = snes.run_tick();
            assert!(step_cycles > 0, "loaded SNES should keep running");
            ticks += 1;
        }

        assert!(
            snes.sample_ready(),
            "SNES should eventually expose a ready audio sample once emulation advances"
        );

        let stereo = snes.get_stereo_sample();
        assert!(
            stereo.is_some(),
            "SNES should provide a stereo sample instead of relying on the mono default"
        );
    }

    #[test]
    fn run_tick_sets_ready_to_render_after_a_full_frame() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        assert!(!snes.is_ready_to_render());

        // Run until the PPU completes a frame (a frame is ~357k master cycles).
        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 1_000_000 {
            snes.run_tick();
            ticks += 1;
        }

        assert!(
            snes.is_ready_to_render(),
            "a frame should complete within the cap"
        );
    }

    #[test]
    fn pal_hardware_mode_takes_more_ticks_per_frame_than_ntsc() {
        let mut ntsc = make_snes_with_hardware(Some(SnesHardware::Ntsc));
        ntsc.load_rom(&valid_lorom_nop_rom_with_country(0x00), "ntsc.sfc")
            .unwrap();
        let ntsc_ticks = ticks_between_frame_completions(&mut ntsc);
        assert!(ntsc.is_ready_to_render(), "NTSC frame should complete");

        let mut pal = make_snes_with_hardware(Some(SnesHardware::Pal));
        pal.load_rom(&valid_lorom_nop_rom_with_country(0x00), "pal.sfc")
            .unwrap();
        let pal_ticks = ticks_between_frame_completions(&mut pal);
        assert!(pal.is_ready_to_render(), "PAL frame should complete");

        assert!(
            pal_ticks > ntsc_ticks,
            "PAL should require more CPU steps per frame than NTSC"
        );
    }

    #[test]
    fn pal_country_auto_detect_takes_more_ticks_per_frame_than_ntsc_country() {
        let mut ntsc = make_snes_with_hardware(None);
        ntsc.load_rom(&valid_lorom_nop_rom_with_country(0x00), "ntsc-auto.sfc")
            .unwrap();
        let ntsc_ticks = ticks_between_frame_completions(&mut ntsc);
        assert!(ntsc.is_ready_to_render());

        let mut pal = make_snes_with_hardware(None);
        pal.load_rom(&valid_lorom_nop_rom_with_country(0x02), "pal-auto.sfc")
            .unwrap();
        let pal_ticks = ticks_between_frame_completions(&mut pal);
        assert!(pal.is_ready_to_render());

        assert!(
            pal_ticks > ntsc_ticks,
            "PAL auto-detect should produce longer frame timing than NTSC auto-detect"
        );
    }

    #[test]
    fn clear_ready_to_render_clears_flag() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();

        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 1_000_000 {
            snes.run_tick();
            ticks += 1;
        }
        assert!(snes.is_ready_to_render());

        snes.clear_ready_to_render();
        assert!(!snes.is_ready_to_render());
    }

    #[test]
    fn a_super_scope_game_loads_with_the_scope_on_port2() {
        let mut snes = make_snes();
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"METAL COMBAT"),
            "mc.sfc",
        )
        .expect("load ROM");

        assert!(
            snes.input_ports()
                .is_some_and(|ports| ports.has_superscope_on_port(1)),
            "scope plugged into port 2"
        );
        assert!(
            !snes
                .input_ports()
                .is_some_and(|ports| ports.has_superscope_on_port(0)),
            "port 1 stays a controller"
        );
        assert_eq!(
            snes.app_context.borrow().config().snes.controller_port2,
            SnesControllerType::Standard,
            "the player's settings are not changed"
        );
    }

    #[test]
    fn the_players_port2_choice_keeps_the_scope_out() {
        let mut config = snes_test_config();
        config
            .snes
            .apply_config_value("snes_controller_port2", "standard")
            .expect("config parse");
        let mut snes = Snes::new(AppContext::new_with_config(config));
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"METAL COMBAT"),
            "mc.sfc",
        )
        .expect("load ROM");

        assert!(
            !snes
                .input_ports()
                .is_some_and(|ports| ports.has_superscope())
        );
    }

    #[test]
    fn a_scope_chosen_in_settings_is_plugged_in_for_any_game() {
        let mut config = snes_test_config();
        config
            .snes
            .apply_config_value("snes_controller_port2", "superscope")
            .expect("config parse");
        let mut snes = Snes::new(AppContext::new_with_config(config));
        snes.load_rom(&valid_lorom_nop_rom(), "other.sfc")
            .expect("load ROM");

        assert!(
            snes.input_ports()
                .is_some_and(|ports| ports.has_superscope_on_port(1))
        );
    }

    #[test]
    fn loading_another_game_after_a_scope_game_unplugs_the_scope() {
        let mut snes = make_snes();
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"METAL COMBAT"),
            "mc.sfc",
        )
        .expect("load ROM");
        snes.input_ports_mut()
            .and_then(|ports| ports.toggle_superscope_turbo(1));
        snes.load_rom(&valid_lorom_nop_rom(), "other.sfc")
            .expect("load ROM");
        assert!(
            !snes
                .input_ports()
                .is_some_and(|ports| ports.has_superscope())
        );

        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"METAL COMBAT"),
            "mc.sfc",
        )
        .expect("load ROM");
        assert_eq!(
            snes.input_ports_mut()
                .and_then(|ports| ports.toggle_superscope_turbo(1)),
            Some(true),
            "Turbo starts off again on every load"
        );
    }

    #[test]
    fn input_ports_is_none_before_a_rom_is_loaded() {
        let mut snes = make_snes();
        assert!(snes.input_ports().is_none());
        assert!(snes.input_ports_mut().is_none());
    }

    #[test]
    fn input_ports_mut_reaches_the_loaded_games_ports() {
        let mut snes = make_snes();
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"MARIOPAINT"),
            "mp.sfc",
        )
        .expect("load ROM");

        snes.input_ports_mut()
            .expect("a game is loaded")
            .add_mouse_delta(0, 7, -3);

        let state = snes
            .input_ports()
            .and_then(|ports| ports.mouse_state(0))
            .expect("mouse on port 1");
        assert_eq!((state.mouse_accum_dx, state.mouse_accum_dy), (7, -3));
    }

    #[test]
    fn a_mouse_game_loads_with_the_mouse_on_port1() {
        let mut snes = make_snes();
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"MARIOPAINT"),
            "mp.sfc",
        )
        .expect("load ROM");

        assert!(
            snes.input_ports()
                .is_some_and(|ports| ports.has_mouse_on_port(0)),
            "mouse plugged into port 1"
        );
        assert!(
            !snes
                .input_ports()
                .is_some_and(|ports| ports.has_mouse_on_port(1)),
            "port 2 stays a controller"
        );
        assert_eq!(
            snes.app_context.borrow().config().snes.controller_port1,
            SnesControllerType::Standard,
            "the player's settings are not changed"
        );
    }

    #[test]
    fn the_players_port1_choice_keeps_the_mouse_out() {
        let mut config = snes_test_config();
        config
            .snes
            .apply_config_value("snes_controller_port1", "standard")
            .expect("config parse");
        let mut snes = Snes::new(AppContext::new_with_config(config));
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"Mario&Wario"),
            "mw.sfc",
        )
        .expect("load ROM");

        assert!(!snes.input_ports().is_some_and(|ports| ports.has_mouse()));
    }

    #[test]
    fn loading_another_game_after_a_mouse_game_unplugs_the_mouse() {
        let mut snes = make_snes();
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"MARIOPAINT"),
            "mp.sfc",
        )
        .expect("load ROM");
        snes.load_rom(&valid_lorom_nop_rom(), "other.sfc")
            .expect("load ROM");

        assert!(!snes.input_ports().is_some_and(|ports| ports.has_mouse()));
    }

    #[test]
    fn load_rom_rejects_invalid_snes_bytes() {
        let mut snes = make_snes();
        let result = snes.load_rom(&[0x00, 0x01, 0x02], "bad.sfc");
        assert!(result.is_err());
    }

    fn toasts_after_loading(title: &[u8]) -> Vec<String> {
        let mut snes = make_snes();
        snes.load_rom(&crate::snes::test_support::minimal_lorom(title), "game.sfc")
            .expect("load ROM");
        snes.app_context.borrow_mut().take_toasts()
    }

    #[test]
    fn load_rom_says_super_scope_connected() {
        assert_eq!(
            toasts_after_loading(b"METAL COMBAT"),
            [crate::snes::frontend_toasts::SUPER_SCOPE_CONNECTED]
        );
    }

    #[test]
    fn load_rom_says_snes_mouse_connected() {
        assert_eq!(
            toasts_after_loading(b"MARIOPAINT"),
            [crate::snes::frontend_toasts::SNES_MOUSE_CONNECTED]
        );
    }

    #[test]
    fn load_rom_says_nothing_of_a_scope_or_mouse_for_other_games() {
        assert!(toasts_after_loading(b"SNES TEST ROM").is_empty());
    }

    #[test]
    fn load_rom_adds_warning_toast_when_enhancement_chip_is_required() {
        // The Super Game Boy (chipset $E3) is not emulated yet and keeps the warning; every
        // DSP chip is emulated since nr-72o and the S-RTC since nr-06s.
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0xE3);

        snes.load_rom(&rom, "sgb.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            toasts
                .iter()
                .any(|t| t.contains("enhancement hardware (Super Game Boy)")),
            "expected unsupported enhancement warning toast, got: {toasts:?}"
        );
    }

    fn make_snes_with_firmware_dir(dir: &std::path::Path) -> Snes {
        let mut config = snes_test_config();
        config.snes.firmware_dir = Some(dir.to_string_lossy().into_owned());
        Snes::new(AppContext::new_with_config(config))
    }

    /// A table in which `image(0x1B)` is the genuine `dsp1b.rom`, `image(0x22)` the genuine
    /// `dsp2.rom`, `image(0x33)` the genuine `dsp3.rom` and `image(0x44)` the genuine
    /// `dsp4.rom`: tests cannot ship Nintendo's firmware.
    fn synthetic_table() -> FirmwareTable {
        dsp::test_table(&[
            (DspChip::Dsp1, dsp::DSP1B_FILE, &image(0x1B)),
            (DspChip::Dsp2, "dsp2.rom", &image(0x22)),
            (DspChip::Dsp3, "dsp3.rom", &image(0x33)),
            (DspChip::Dsp4, "dsp4.rom", &image(0x44)),
        ])
    }

    fn image(fill: u8) -> Vec<u8> {
        vec![fill; crate::snes::upd77c25::DSP_IMAGE_SIZE]
    }

    fn dsp_snes(dir: &std::path::Path) -> Snes {
        let mut snes = make_snes_with_firmware_dir(dir);
        snes.set_firmware_table_for_test(synthetic_table());
        snes
    }

    fn warned(snes: &Snes) -> bool {
        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        toasts.iter().any(|t| t.contains("enhancement hardware"))
    }

    #[test]
    fn dsp1_rom_without_firmware_fails_to_load_with_cli_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);

        let err = snes
            .load_rom(&rom, "/roms/Super Mario Kart (USA).sfc")
            .expect_err("no firmware, no start");
        assert_eq!(
            err,
            dsp::FirmwareProblem::Missing {
                chip: DspChip::Dsp1,
                folder: dir.path().to_path_buf()
            }
            .cli_message("Super Mario Kart (USA)")
        );
        assert!(snes.cpu.is_none(), "the game does not start");
    }

    #[test]
    fn dsp1_rom_with_firmware_in_folder_loads_without_warning_toast() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp1b.rom"), image(0x1B)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);

        snes.load_rom(&rom, "mk.sfc").expect("firmware found");

        assert!(!warned(&snes), "DSP-1 is emulated; no warning expected");
        assert_eq!(
            snes.cpu
                .as_ref()
                .unwrap()
                .bus()
                .dsp_port_for_test(0x30_C000),
            Some(true)
        );
    }

    #[test]
    fn dsp1_rom_with_non_genuine_folder_firmware_fails_with_not_genuine_words() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp1b.rom"), image(0x22)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);

        let err = snes
            .load_rom(&rom, "Super Mario Kart (USA).sfc")
            .unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: {} is not valid SNES DSP-1 firmware: it is not the DSP-1 firmware (it may be the firmware of a different chip).",
                dir.path().join("dsp1b.rom").display()
            )
        );
        assert!(snes.cpu.is_none());
    }

    #[test]
    fn the_real_table_refuses_a_synthetic_folder_firmware() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp1b.rom"), image(0x1B)).unwrap();
        let mut snes = make_snes_with_firmware_dir(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);
        assert!(
            snes.load_rom(&rom, "mk.sfc")
                .unwrap_err()
                .contains("is not the DSP-1 firmware")
        );
    }

    #[test]
    fn dsp2_rom_without_firmware_fails_with_dsp2_cli_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"DUNGEON MASTER", false);

        let err = snes
            .load_rom(&rom, "/roms/Dungeon Master (Japan).sfc")
            .unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: Dungeon Master (Japan) needs the SNES DSP-2 firmware, which was not found.\n\
                 Put dsp2.rom in {}, or point --snes-firmware-dir at the folder holding it.",
                dir.path().display()
            )
        );
        assert!(snes.cpu.is_none());
    }

    #[test]
    fn dsp2_rom_with_genuine_folder_firmware_loads_without_warning_toast() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp2.rom"), image(0x22)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"DUNGEON MASTER", false);

        snes.load_rom(&rom, "dm.sfc").expect("firmware found");

        assert!(!warned(&snes), "DSP-2 is emulated; no warning expected");
        // fullsnes: the DSP-2 board's ports start at bank $20.
        assert_eq!(
            snes.cpu
                .as_ref()
                .unwrap()
                .bus()
                .dsp_port_for_test(0x20_C000),
            Some(true)
        );
    }

    #[test]
    fn dsp1_rom_with_supplied_firmware_loads_even_without_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(&dir.path().join("absent"));
        assert_eq!(
            snes.set_dsp_firmware(DspChip::Dsp1, &[0u8; 100]),
            Err(ImageProblem::WrongSize(100))
        );
        assert_eq!(
            snes.set_dsp_firmware(DspChip::Dsp1, &image(0x22)),
            Err(ImageProblem::NotGenuine)
        );
        snes.set_dsp_firmware(DspChip::Dsp1, &image(0x1B))
            .expect("genuine");
        let rom = crate::snes::test_support::dsp_rom(b"PILOTWINGS", true);

        snes.load_rom(&rom, "pw.sfc")
            .expect("supplied firmware used");
        assert_eq!(
            snes.cpu
                .as_ref()
                .unwrap()
                .bus()
                .dsp_port_for_test(0x00_7000),
            Some(true)
        );
    }

    #[test]
    fn supplied_firmware_for_other_chip_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(dir.path());
        snes.set_dsp_firmware(DspChip::Dsp1, &image(0x1B)).unwrap();
        let rom = crate::snes::test_support::dsp_rom(b"DUNGEON MASTER", false);
        let err = snes.load_rom(&rom, "dm.sfc").unwrap_err();
        assert!(err.contains("needs the SNES DSP-2 firmware"), "{err}");
    }

    #[test]
    fn dsp_rom_whose_chip_has_no_firmware_row_loads_with_the_warning() {
        // A chip is emulated exactly when the firmware table has a row for it; without one the
        // game loads as before, with the "not implemented yet" toast.
        let dir = tempfile::tempdir().unwrap();
        let mut snes = make_snes_with_firmware_dir(dir.path());
        snes.set_firmware_table_for_test(dsp::test_table(&[(
            DspChip::Dsp1,
            dsp::DSP1B_FILE,
            &image(0x1B),
        )]));
        let rom = crate::snes::test_support::dsp_rom(DSP3_TITLE, false);
        snes.load_rom(&rom, "game.sfc")
            .expect("loads without its chip");
        assert!(warned(&snes), "no row, so it still warns");
    }

    /// SD Gundam GX's title, "SD Gundam GX" in half-width katakana.
    const DSP3_TITLE: &[u8] = b"SD\xB6\xDE\xDD\xC0\xDE\xD1GX";

    #[test]
    fn dsp3_rom_without_firmware_fails_with_dsp3_cli_words() {
        let dir = tempfile::tempdir().unwrap();
        // DSP-1 and DSP-2 firmware in the folder do not start a DSP-3 game.
        std::fs::write(dir.path().join("dsp1b.rom"), image(0x1B)).unwrap();
        std::fs::write(dir.path().join("dsp2.rom"), image(0x22)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(DSP3_TITLE, false);

        let err = snes
            .load_rom(&rom, "/roms/SD Gundam GX (Japan).sfc")
            .unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: SD Gundam GX (Japan) needs the SNES DSP-3 firmware, which was not found.\n\
                 Put dsp3.rom in {}, or point --snes-firmware-dir at the folder holding it.",
                dir.path().display()
            )
        );
        assert!(snes.cpu.is_none(), "the game does not start");
    }

    #[test]
    fn dsp3_rom_with_genuine_folder_firmware_loads_without_warning_toast() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp3.rom"), image(0x33)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(DSP3_TITLE, false);

        snes.load_rom(&rom, "gx.sfc").expect("firmware found");

        assert!(!warned(&snes), "DSP-3 is emulated; no warning expected");
        // fullsnes: the DSP-3 board (SHVC-1B3B-01) has its ports from bank $20.
        let bus = snes.cpu.as_ref().unwrap().bus();
        assert_eq!(bus.dsp_port_for_test(0x20_8000), Some(false));
        assert_eq!(bus.dsp_port_for_test(0x20_C000), Some(true));
    }

    #[test]
    fn dsp4_rom_without_firmware_fails_with_dsp4_cli_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"TOP GEAR 3000", false);

        let err = snes
            .load_rom(&rom, "/roms/Top Gear 3000 (USA).sfc")
            .unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: Top Gear 3000 (USA) needs the SNES DSP-4 firmware, which was not found.\n\
                 Put dsp4.rom in {}, or point --snes-firmware-dir at the folder holding it.",
                dir.path().display()
            )
        );
        assert!(snes.cpu.is_none(), "the game does not start");
    }

    #[test]
    fn dsp4_rom_with_other_chips_firmware_renamed_fails_with_not_genuine_words() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp4.rom"), image(0x1B)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"PLANETS CHAMP TG3000", false);

        let err = snes.load_rom(&rom, "tg.sfc").unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: {} is not valid SNES DSP-4 firmware: it is not the DSP-4 firmware (it may be the firmware of a different chip).",
                dir.path().join("dsp4.rom").display()
            )
        );
        assert!(snes.cpu.is_none());
    }

    #[test]
    fn dsp4_rom_with_genuine_folder_firmware_loads_without_warning_toast() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dsp4.rom"), image(0x44)).unwrap();
        let mut snes = dsp_snes(dir.path());
        let rom = crate::snes::test_support::dsp_rom(b"TOP GEAR 3000", false);

        snes.load_rom(&rom, "tg.sfc").expect("firmware found");

        assert!(!warned(&snes), "DSP-4 is emulated; no warning expected");
        // fullsnes: the DSP-4 board (SHVC-1B0N-01) has DR at 30-3F:8000-BFFF and SR at
        // 30-3F:C000-FFFF; bank $20 stays ROM, unlike the DSP-2/3 boards.
        let bus = snes.cpu.as_ref().unwrap().bus();
        assert_eq!(bus.dsp_port_for_test(0x30_8000), Some(false));
        assert_eq!(bus.dsp_port_for_test(0x3F_C000), Some(true));
        assert_eq!(bus.dsp_port_for_test(0x20_C000), None);
    }

    #[test]
    fn dsp4_rom_uses_supplied_dsp4_firmware_but_not_another_chips() {
        let dir = tempfile::tempdir().unwrap();
        let mut snes = dsp_snes(&dir.path().join("absent"));
        let rom = crate::snes::test_support::dsp_rom(b"TOP GEAR 3000", false);
        assert_eq!(
            snes.set_dsp_firmware(DspChip::Dsp4, &image(0x1B)),
            Err(ImageProblem::NotGenuine)
        );
        snes.set_dsp_firmware(DspChip::Dsp1, &image(0x1B)).unwrap();
        let err = snes.load_rom(&rom, "tg.sfc").unwrap_err();
        assert!(err.contains("needs the SNES DSP-4 firmware"), "{err}");

        snes.set_dsp_firmware(DspChip::Dsp4, &image(0x44))
            .expect("genuine");
        snes.load_rom(&rom, "tg.sfc")
            .expect("supplied firmware used");
        assert!(!warned(&snes));
    }

    #[test]
    fn load_rom_does_not_warn_for_sa1_which_is_implemented() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0x35); // SA-1 (epic #2956)

        snes.load_rom(&rom, "sa1.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "SA-1 is implemented; no warning expected, got: {toasts:?}"
        );
    }

    #[test]
    fn load_rom_does_not_warn_for_obc1_which_is_implemented() {
        let mut snes = make_snes();
        let mut rom = valid_lorom_nop_rom_with_header(0x00, 0x25);
        rom[0x7FD8] = 0x03; // 8 KiB SRAM, as Metal Combat: Falcon's Revenge (nr-ufb)

        snes.load_rom(&rom, "obc1.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "OBC1 is implemented; no warning expected, got: {toasts:?}"
        );
    }

    #[test]
    fn load_rom_does_not_warn_for_srtc_which_is_implemented() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0x55);

        snes.load_rom(&rom, "srtc.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "the S-RTC is implemented; no warning expected, got: {toasts:?}"
        );
    }

    #[test]
    fn load_rom_starts_an_srtc_clock_at_the_host_time() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0x55);
        snes.load_rom(&rom, "srtc.sfc").expect("load ROM");

        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        let digits: Vec<u32> = (0..15)
            .map(|_| u32::from(bus.read(0x00_2800) & 0x0F))
            .collect();
        // [15, sec lo, sec hi, ..., year lo (10th), year hi, century, weekday, 15]
        let century = digits[12];
        let year = century * 100 + digits[11] * 10 + digits[10];
        assert_eq!(digits[0], 15);
        assert!(century >= 10, "century digit {century} is before 2000");
        assert!(year >= 1000, "year {year} is not the host's year");
    }

    /// A 64 KiB HiROM image with an SPC7110 header (map mode `$3A`, custom subtype `$00`),
    /// as Far East of Eden Zero (`$F9`) and its sister games (`$F5`) declare it. The ROM
    /// size field is `$06` (fullsnes: 64 KiB = `1 SHL 6` KiB).
    fn spc7110_hirom_rom(chipset: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        let header = 0xFFC0;
        rom[header..header + 21].copy_from_slice(b"SNES TEST ROM        ");
        rom[header - 1] = 0x00;
        rom[header + 0x15] = 0x3A;
        rom[header + 0x16] = chipset;
        rom[header + 0x17] = 0x06;
        rom[header + 0x18] = 0x03;
        rom[header + 0x1C] = 0x34;
        rom[header + 0x1D] = 0x12;
        rom[header + 0x1E] = 0xCB;
        rom[header + 0x1F] = 0xED;
        rom[header + 0x3C] = 0x00;
        rom[header + 0x3D] = 0x80;
        rom
    }

    #[test]
    fn load_rom_does_not_warn_for_spc7110_which_is_implemented() {
        for chipset in [0xF5, 0xF9] {
            let mut snes = make_snes();
            snes.load_rom(&spc7110_hirom_rom(chipset), "spc7110.sfc")
                .expect("load ROM");

            let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
            assert!(
                !toasts.iter().any(|t| t.contains("enhancement hardware")),
                "the SPC7110 is implemented; no warning expected, got: {toasts:?}"
            );
        }
    }

    #[test]
    fn load_rom_starts_an_spc7110_rtc_at_the_host_time() {
        let mut snes = make_snes();
        snes.load_rom(&spc7110_hirom_rom(0xF9), "spc7110.sfc")
            .expect("load ROM");

        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        bus.write(0x00_4840, 1);
        bus.write(0x00_4841, 0x0C);
        bus.write(0x00_4841, 0x06); // index 6: day, month
        let nibbles: Vec<u32> = (0..4)
            .map(|_| u32::from(bus.read(0x00_4841) & 0x0F))
            .collect();
        let day = (nibbles[1] & 3) * 10 + nibbles[0];
        let month = (nibbles[3] & 1) * 10 + nibbles[2];
        assert!((1..=31).contains(&day), "day {day} is not a date");
        assert!((1..=12).contains(&month), "month {month} is not a date");
    }

    #[test]
    fn load_rom_does_not_warn_for_cx4_which_is_implemented() {
        let mut snes = make_snes();
        let mut rom = valid_lorom_nop_rom_with_header(0x00, 0xF3);
        rom[0x7FBF] = 0x10; // custom chip subtype: CX4 (nr-t7d)

        snes.load_rom(&rom, "cx4.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "CX4 is implemented; no warning expected, got: {toasts:?}"
        );
    }

    fn cx4_rom() -> Vec<u8> {
        let mut rom = valid_lorom_nop_rom_with_header(0x00, 0xF3);
        rom[0x7FBF] = 0x10; // custom chip subtype: CX4
        rom
    }

    /// The /RES button reaches the cartridge: a running CX4 stops, its data RAM survives.
    #[test]
    fn soft_reset_stops_the_cx4_and_keeps_its_data_ram() {
        let mut snes = make_snes();
        snes.load_rom(&cx4_rom(), "cx4.sfc").expect("load ROM");
        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        bus.write(0x00_6010, 0x5A);
        bus.write(0x00_7F4F, 0x00); // start: the chip begins filling its program cache
        assert_eq!(bus.read(0x00_7F5E) & 0x40, 0x40);

        snes.reset(true);

        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        assert_eq!(bus.read(0x00_7F5E) & 0x40, 0x00, "the CX4 is stopped");
        assert_eq!(bus.read(0x00_6010), 0x5A, "data RAM survives a soft reset");
    }

    #[test]
    fn load_rom_does_not_warn_for_sdd1_which_is_implemented() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0x43); // S-DD1 (nr-10g)

        snes.load_rom(&rom, "sdd1.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "S-DD1 is implemented; no warning expected, got: {toasts:?}"
        );
    }

    /// The /RES button reaches the S-DD1: its banks return to 0-3 and nothing stays armed.
    #[test]
    fn soft_reset_restores_the_sdd1_banks() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom_with_header(0x00, 0x43), "sdd1.sfc")
            .expect("load ROM");
        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        bus.write(0x00_4806, 0x09);
        bus.write(0x00_4801, 0x01);

        snes.reset(true);

        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        assert_eq!(bus.read(0x00_4806), 0x02);
        assert_eq!(bus.read(0x00_4801), 0x00);
    }

    /// /RES drives WRIO ($4201) back to $FF (fullsnes: reset value FFh), so the software latch
    /// $2137 works again after a game left bit 7 low. Far East of Eden Zero's self-test writes
    /// $00 there and its story code, after the reset the player does next, polls the V counter
    /// through $2137 without ever writing $4201 again (nr-vhd).
    #[test]
    fn reset_restores_wrio_so_the_slhv_latch_works_again() {
        for soft in [true, false] {
            let mut snes = make_snes();
            snes.load_rom(&valid_lorom_nop_rom(), "wrio.sfc")
                .expect("load ROM");
            let bus = snes.bus_mut_for_tests().expect("ROM loaded");
            bus.write(0x00_4201, 0x00);
            bus.read(0x00_213F); // clears the latch flag the 1-to-0 write raised
            assert_eq!(bus.read(0x00_4213) & 0x80, 0, "IO7 is low before the reset");

            snes.reset(soft);

            let bus = snes.bus_mut_for_tests().expect("ROM loaded");
            assert_eq!(
                bus.read(0x00_4213) & 0x80,
                0x80,
                "IO7 is high again (soft={soft})"
            );
            bus.read(0x00_2137);
            assert_eq!(
                bus.read(0x00_213F) & 0x40,
                0x40,
                "$2137 latches after the reset (soft={soft})"
            );
        }
    }

    /// CX4 cycles run while the bus advances `clocks` master clocks, with the clocks actually
    /// advanced (DRAM refresh can add a few).
    fn cx4_cycles_over(snes: &mut Snes, clocks: u64) -> (u64, u64) {
        let bus = snes.bus_mut_for_tests().expect("ROM loaded");
        let cycles = |bus: &SnesSystemBus| bus.capture_state().cx4.expect("CX4 cart").cycle_count;
        let (start_clock, start_cycles) = (bus.master_clock(), cycles(bus));
        while bus.master_clock() - start_clock < clocks {
            bus.tick();
        }
        (bus.master_clock() - start_clock, cycles(bus) - start_cycles)
    }

    /// A state carries its region; the CX4's 20 MHz must then be measured against that
    /// region's master clock, like the APU's.
    #[test]
    fn loading_a_pal_state_on_ntsc_hardware_retunes_the_cx4_clock() {
        let mut pal = make_snes_with_hardware(Some(SnesHardware::Pal));
        pal.load_rom(&cx4_rom(), "cx4.sfc").expect("load ROM");
        let state = pal.save_state_bytes().expect("save state");

        let mut snes = make_snes_with_hardware(Some(SnesHardware::Ntsc));
        snes.load_rom(&cx4_rom(), "cx4.sfc").expect("load ROM");
        snes.load_state_bytes(&state).expect("load state");

        let (clocks, cycles) = cx4_cycles_over(&mut snes, 2_128_137);
        let pal_expected = clocks * 20_000_000 / 21_281_370;
        assert!(
            cycles.abs_diff(pal_expected) <= 1,
            "{cycles} CX4 cycles in {clocks} master clocks; PAL rate gives {pal_expected}"
        );
    }

    #[test]
    fn load_rom_does_not_warn_for_super_fx_which_is_implemented() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom_with_header(0x00, 0x14); // Super FX (nr-hab.1)

        snes.load_rom(&rom, "gsu.sfc").expect("load ROM");

        let toasts = snes.app_context.borrow_mut().visible_toasts(Instant::now());
        assert!(
            !toasts.iter().any(|t| t.contains("enhancement hardware")),
            "the Super FX is implemented; no warning expected, got: {toasts:?}"
        );
    }

    #[test]
    fn reset_stops_a_running_super_fx() {
        // The cartridge /RESET line resets the GSU with the S-CPU, on a soft reset as well.
        for soft_reset in [true, false] {
            let mut snes = make_snes();
            let mut rom = valid_lorom_nop_rom_with_header(0x00, 0x14); // Super FX
            rom[..3].copy_from_slice(&[0x05, 0xFE, 0x01]); // GSU: BRA to itself
            snes.load_rom(&rom, "gsu.sfc").expect("load ROM");
            let bus = snes.bus_mut_for_tests().expect("bus");
            bus.write(0x00_303A, 0x18);
            bus.write(0x00_301E, 0x00);
            bus.write(0x00_301F, 0x80);
            assert_ne!(bus.read(0x00_3030) & 0x20, 0, "GSU started");

            snes.reset(soft_reset);

            let bus = snes.bus_mut_for_tests().expect("bus");
            assert_eq!(bus.read(0x00_3030) & 0x20, 0, "soft_reset = {soft_reset}");
        }
    }

    #[test]
    fn run_tick_after_rom_load_uses_cpu_step_cycles() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        let cycles = snes.run_tick();
        assert_ne!(cycles, 1);
    }

    #[test]
    fn load_rom_clears_ready_to_render_flag() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom();
        snes.load_rom(&rom, "test.sfc").unwrap();
        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 1_000_000 {
            snes.run_tick();
            ticks += 1;
        }
        assert!(snes.is_ready_to_render());
        snes.load_rom(&rom, "test.sfc").unwrap();
        assert!(!snes.is_ready_to_render());
    }

    /// Loading is the power-on: the first instruction starts 186 master clocks after it, as in
    /// Mesen2 (`SnesMemoryManager::IncMasterClockStartup`). A second startup delay leaves the
    /// CPU 186 clocks behind the PPU for the whole run (nr-phv).
    #[test]
    fn load_rom_starts_the_first_instruction_at_the_power_on_clock() {
        let mut snes = make_snes();

        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();

        assert_eq!(snes.master_clock_for_tests(), Some(186));
    }

    #[test]
    fn reset_clears_ready_to_render_flag() {
        let mut snes = make_snes();
        snes.load_rom(&valid_lorom_nop_rom(), "test.sfc").unwrap();
        let mut ticks = 0;
        while !snes.is_ready_to_render() && ticks < 1_000_000 {
            snes.run_tick();
            ticks += 1;
        }
        assert!(snes.is_ready_to_render());
        snes.reset(false);
        assert!(!snes.is_ready_to_render());
    }

    #[test]
    fn screen_crc32_matches_snapshot_crc() {
        let snes = make_snes();
        let pixels = snes.screen_snapshot();
        let expected = crate::platform::crc32::crc32(&[&pixels]);
        assert_eq!(snes.screen_crc32(), expected);
    }

    #[test]
    fn screen_snapshot_returns_correct_size_buffer() {
        let snes = make_snes();
        let snapshot = snes.screen_snapshot();
        assert_eq!(snapshot.len(), (256 * 224 * 3) as usize);
    }

    /// Builds a minimal battery-SRAM cartridge image for `mapping`, placing a
    /// valid internal header at that mapping's offset (LoROM `0x7FC0` / HiROM
    /// `0xFFC0` / ExHiROM `0x40FFC0`) with chipset `0x02` (ROM+RAM+battery, no
    /// enhancement chip). `ram_size_field` drives the decoded SRAM size. The
    /// checksum/complement sum to `0xFFFF` and the reset vector points at
    /// `$8000` so `detect_mapping` scores the intended mapping.
    fn rom_with_battery_sram(mapping: Mapping, ram_size_field: u8) -> Vec<u8> {
        let (size, header, map_mode, rom_size_field) = match mapping {
            Mapping::LoRom => (0x20000usize, 0x7FC0usize, 0x20u8, 0x07u8),
            Mapping::HiRom => (0x20000, 0xFFC0, 0x21, 0x07),
            // ExHiROM's header sits at 0x40FFC0, so the image must be >= 4 MiB.
            Mapping::ExHiRom => (0x41_0000, 0x40FFC0, 0x25, 0x0C),
        };
        let mut rom = vec![0u8; size];
        rom[header..header + 21].copy_from_slice(b"SNES BATTERY TEST    ");
        rom[header + 0x3C] = 0x00; // Reset vector -> $8000.
        rom[header + 0x3D] = 0x80;
        rom[header + 0x15] = map_mode;
        rom[header + 0x16] = 0x02; // ROM + RAM + battery (no enhancement chip).
        rom[header + 0x17] = rom_size_field;
        rom[header + 0x18] = ram_size_field;
        rom[header + 0x1C] = 0x34; // Complement + checksum sum to 0xFFFF.
        rom[header + 0x1D] = 0x12;
        rom[header + 0x1E] = 0xCB;
        rom[header + 0x1F] = 0xED;
        rom[0x0000] = 0xEA; // NOP.
        rom
    }

    fn lorom_rom_with_battery_sram(ram_size_field: u8) -> Vec<u8> {
        rom_with_battery_sram(Mapping::LoRom, ram_size_field)
    }

    #[test]
    fn save_ram_is_noop_for_non_battery_cartridge() {
        let mut snes = make_snes();
        let rom = valid_lorom_nop_rom(); // No battery
        snes.load_rom(&rom, "test.sfc").unwrap();

        // Should not fail
        let result = snes.save_ram();
        assert!(result.is_ok());
    }

    #[test]
    fn save_ram_returns_ok_when_no_rom_loaded() {
        let snes = make_snes();
        // save_ram should still return Ok even if no ROM is loaded
        let result = snes.save_ram();
        assert!(result.is_ok());
    }

    /// Loads a battery-SRAM cartridge of `mapping`, writes a marker pattern into
    /// SRAM, saves it to a `.sav`, then loads a fresh console from the same ROM
    /// path and asserts the SRAM auto-loaded byte-for-byte. Shared by the
    /// LoROM/HiROM/ExHiROM round-trip tests so all three mappings exercise the
    /// `.sav` persistence path.
    #[cfg(not(target_arch = "wasm32"))]
    fn assert_sram_round_trips_for_mapping(mapping: Mapping) {
        use std::fs;

        let temp_dir = tempfile::tempdir().expect("tempdir");
        let rom_path = temp_dir.path().join("test.sfc");
        let sav_path = temp_dir.path().join("test.sav");

        let rom = rom_with_battery_sram(mapping, 0x05); // 32 KB SRAM
        fs::write(&rom_path, &rom).expect("failed to write test ROM");

        let mut test_sram = vec![0u8; 32 * 1024];
        test_sram[0] = 0xAA;
        test_sram[1] = 0xBB;
        test_sram[2] = 0xCC;
        test_sram[100] = 0xDD;
        test_sram[1000] = 0xEE;

        // First console: load ROM, restore SRAM, save to disk.
        {
            let mut snes1 = Snes::new(snes_test_app_context());
            snes1
                .load_rom(&rom, rom_path.to_str().unwrap())
                .expect("failed to load ROM");
            if let Some(cpu) = snes1.cpu.as_mut() {
                cpu.restore_sram(&test_sram);
            }
            snes1.save_ram().expect("failed to save RAM");
        }

        assert!(sav_path.exists(), ".sav file should be created");

        let saved_data = fs::read(&sav_path).expect("failed to read saved .sav file");
        assert_eq!(
            saved_data.len(),
            32 * 1024,
            "saved SRAM size for {mapping:?}"
        );
        assert_eq!(saved_data[0], 0xAA);
        assert_eq!(saved_data[1], 0xBB);
        assert_eq!(saved_data[2], 0xCC);
        assert_eq!(saved_data[100], 0xDD);
        assert_eq!(saved_data[1000], 0xEE);

        // Second console: load ROM (auto-loads SRAM from .sav), verify contents.
        {
            let mut snes2 = Snes::new(snes_test_app_context());
            snes2
                .load_rom(&rom, rom_path.to_str().unwrap())
                .expect("failed to load ROM");
            if let Some(cpu) = snes2.cpu.as_ref() {
                let snapshot = cpu.sram_snapshot();
                assert_eq!(snapshot[0], 0xAA, "SRAM byte 0 should be restored");
                assert_eq!(snapshot[1], 0xBB, "SRAM byte 1 should be restored");
                assert_eq!(snapshot[2], 0xCC, "SRAM byte 2 should be restored");
                assert_eq!(snapshot[100], 0xDD, "SRAM byte 100 should be restored");
                assert_eq!(snapshot[1000], 0xEE, "SRAM byte 1000 should be restored");
            }
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn sram_round_trip_preserves_contents() {
        assert_sram_round_trips_for_mapping(Mapping::LoRom);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn sram_round_trip_preserves_contents_hirom() {
        assert_sram_round_trips_for_mapping(Mapping::HiRom);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn sram_round_trip_preserves_contents_exhirom() {
        assert_sram_round_trips_for_mapping(Mapping::ExHiRom);
    }

    /// A `.sav` whose length does not match the cartridge's SRAM size must be
    /// ignored entirely (exact-length validation in `load_save_ram_from_disk`).
    /// Shared by the LoROM/HiROM/ExHiROM variants.
    #[cfg(not(target_arch = "wasm32"))]
    fn assert_incompatible_sav_ignored_for_mapping(mapping: Mapping) {
        use std::fs;

        let temp = tempfile::tempdir().expect("tempdir");
        let rom_path = temp.path().join("test.sfc");
        let sav_path = temp.path().join("test.sav");

        let rom = rom_with_battery_sram(mapping, 0x05); // 32 KB SRAM
        fs::write(&rom_path, &rom).expect("write rom");

        // Wrong size (should be 32 KB), must be ignored.
        fs::write(&sav_path, vec![0xAB; 64]).expect("write mismatched sav");

        let mut snes = Snes::new(snes_test_app_context());
        snes.load_rom(&rom, rom_path.to_str().expect("rom path utf8"))
            .expect("load rom");

        let snapshot = snes.cpu.as_ref().expect("cpu present").sram_snapshot();
        assert_eq!(snapshot.len(), 32 * 1024);
        assert_eq!(
            snapshot[0], 0x00,
            "mismatched save file should be ignored entirely"
        );
        assert_eq!(snapshot[63], 0x00);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn load_rom_ignores_incompatible_sav_size() {
        assert_incompatible_sav_ignored_for_mapping(Mapping::LoRom);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn load_rom_ignores_incompatible_sav_size_hirom() {
        assert_incompatible_sav_ignored_for_mapping(Mapping::HiRom);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn load_rom_ignores_incompatible_sav_size_exhirom() {
        assert_incompatible_sav_ignored_for_mapping(Mapping::ExHiRom);
    }

    fn dirty_cpu_for_save_state(cpu: &mut Cpu<SnesSystemBus>) {
        cpu.load_state_for_processor_test(
            0xA1B2, 0xC3D4, 0xE5F6, 0x1234, 0x56, 0x78, 0x9ABC, 0xDEF0, 0x2D, false,
        );
        cpu.set_nmi(true);
        cpu.set_irq(true);
        cpu.set_abort(true);
        cpu.restore_sram(&[0x11, 0x22, 0x33, 0x44, 0x55]);
    }

    #[test]
    fn save_state_bytes_round_trips_cpu_and_sram() {
        let rom = lorom_rom_with_battery_sram(0x05);

        let mut source = make_snes();
        source
            .load_rom(&rom, "roundtrip_source.sfc")
            .expect("load source ROM");
        dirty_cpu_for_save_state(source.cpu.as_mut().expect("cpu present"));
        let original_pc = source.cpu.as_ref().expect("cpu present").read_pc();
        let original_sram = source.cpu.as_ref().expect("cpu present").sram_snapshot();

        let bytes = source
            .save_state_bytes()
            .expect("save state serialization should work");

        let mut restored = make_snes();
        restored
            .load_rom(&rom, "roundtrip_restored.sfc")
            .expect("load restore ROM");
        dirty_cpu_for_save_state(restored.cpu.as_mut().expect("cpu present"));

        restored
            .load_state_bytes(&bytes)
            .expect("restore from bytes should work");

        let restored_cpu = restored.cpu.as_ref().expect("cpu present");
        assert_eq!(restored_cpu.read_pc(), original_pc);
        assert_eq!(restored_cpu.sram_snapshot(), original_sram);
        assert!(!restored_cpu.emulation_mode());
        assert_eq!(restored_cpu.read_a(), 0xA1B2);
        assert_eq!(restored_cpu.read_x(), 0xC3D4);
        assert_eq!(restored_cpu.read_y(), 0xE5F6);
    }

    #[test]
    fn save_state_bytes_requires_rom_loaded() {
        let snes = make_snes();
        let result = snes.save_state_bytes();
        assert!(matches!(result, Err(msg) if msg.contains("No ROM loaded")));
    }

    #[test]
    fn save_state_round_trips_ppu_state() {
        let rom = lorom_rom_with_battery_sram(0x05);

        // Source: run a while so the PPU advances past its power-on state, then save.
        let mut source = make_snes();
        source
            .load_rom(&rom, "ppu_source.sfc")
            .expect("load source ROM");
        for _ in 0..5000 {
            source.run_tick();
        }
        let bytes = source.save_state_bytes().expect("save state");

        // Restore into a fresh SNES and re-save. If PPU state (position, VRAM/CGRAM/OAM, flags)
        // were not part of the round-trip, the re-saved bytes would differ from the originals.
        let mut restored = make_snes();
        restored
            .load_rom(&rom, "ppu_restore.sfc")
            .expect("load restore ROM");
        restored.load_state_bytes(&bytes).expect("restore");
        let bytes2 = restored.save_state_bytes().expect("re-save state");

        assert_eq!(bytes, bytes2, "PPU state survives the save/load round-trip");
    }

    /// A save state carries the console region, and the APU's clock ratio and
    /// audio pacing are derived from it. Restoring a PAL state into an
    /// emulator configured for NTSC (the `snes-hardware` override changed
    /// between save and load) must land on the PAL ratio *and* keep the audio
    /// pipeline the state carried: the pacing values in the state were
    /// computed against PAL's master clock, so the region has to be retuned
    /// before the APU state is applied, not after.
    #[test]
    fn cross_region_state_restore_keeps_pal_pacing_and_the_audio_pipeline() {
        const OUTPUT_RATE: f32 = 48_000.0;
        let rom = valid_lorom_nop_rom_with_country(0x00); // Japan: NTSC by header

        let mut source = make_snes_with_hardware(Some(SnesHardware::Pal));
        source
            .load_rom(&rom, "pal_source.sfc")
            .expect("load source");
        source
            .cpu
            .as_mut()
            .expect("cpu")
            .bus_mut()
            .set_audio_sample_rate(OUTPUT_RATE);
        for _ in 0..20_000 {
            source.run_tick();
        }
        let saved_pending = source
            .cpu
            .as_ref()
            .expect("cpu")
            .bus()
            .apu_pending_sample_count_for_test();
        assert!(saved_pending > 0, "the source should have queued samples");
        let bytes = source.save_state_bytes().expect("save state");

        // Load it on a console configured for NTSC.
        let mut restored = make_snes_with_hardware(Some(SnesHardware::Ntsc));
        restored
            .load_rom(&rom, "ntsc_restore.sfc")
            .expect("load restore");
        restored
            .cpu
            .as_mut()
            .expect("cpu")
            .bus_mut()
            .set_audio_sample_rate(OUTPUT_RATE);
        restored.load_state_bytes(&bytes).expect("restore");

        let bus = restored.cpu.as_ref().expect("cpu").bus();
        assert_eq!(
            bus.apu_pending_sample_count_for_test(),
            saved_pending,
            "the restored output-sample queue must survive the region retune"
        );
        assert_eq!(
            bus.apu_output_sample_rate_for_test(),
            OUTPUT_RATE,
            "the output rate must still be {OUTPUT_RATE} Hz after restoring a \
             PAL state onto an NTSC-configured console"
        );
    }

    /// Audio pitch and tempo on a PAL console. The DSP runs off the APU's own
    /// 24.576 MHz crystal at 32 kHz in both regions (fullsnes "SNES Timing
    /// Oscillators", APU Timings), and the frontend presents one frame per
    /// `target_frame_duration()`. So the samples produced across N frames must
    /// equal N x that duration x the output rate: fewer and the frontend's
    /// buffer under-runs (and the music runs slow), more and it backs up.
    #[test]
    fn audio_output_keeps_pace_with_the_frame_rate_in_both_regions() {
        const OUTPUT_RATE: f32 = 48_000.0;
        const FRAMES: u32 = 300;
        for hardware in [SnesHardware::Ntsc, SnesHardware::Pal] {
            let mut snes = make_snes_with_hardware(Some(hardware));
            snes.load_rom(&valid_lorom_nop_rom(), "audio_pace.sfc")
                .expect("load ROM");
            snes.set_audio_sample_rate(OUTPUT_RATE);

            // Let the first frame settle, then count whole frames only.
            let _ = ticks_until_ready_to_render(&mut snes);
            snes.clear_ready_to_render();
            while snes.get_stereo_sample().is_some() {}

            let mut samples = 0u64;
            let mut frames = 0;
            while frames < FRAMES {
                snes.run_tick();
                while snes.get_stereo_sample().is_some() {
                    samples += 1;
                }
                if snes.is_ready_to_render() {
                    snes.clear_ready_to_render();
                    frames += 1;
                }
            }

            let expected = f64::from(FRAMES)
                * snes.target_frame_duration().as_secs_f64()
                * f64::from(OUTPUT_RATE);
            let error = (samples as f64 - expected).abs() / expected;
            assert!(
                error < 0.005,
                "{hardware:?}: {FRAMES} frames produced {samples} samples at \
                 {OUTPUT_RATE} Hz, expected {expected:.0} ({:.3}% off)",
                error * 100.0
            );
        }
    }

    /// The frontend paces frames by `target_frame_duration()`, so after a
    /// state restore it must follow the region the *state* carries, exactly as
    /// the PPU's scanline count and the APU's clock ratio already do. Otherwise
    /// a PAL state restored on an NTSC-configured console runs 312-line frames
    /// at 60 Hz (20% fast), and an NTSC state on a PAL-configured one runs
    /// 262-line frames at 50 Hz.
    #[test]
    fn cross_region_state_restore_adopts_the_saved_regions_frame_pacing() {
        let rom = valid_lorom_nop_rom_with_country(0x00);
        let cases = [
            (SnesHardware::Pal, SnesHardware::Ntsc),
            (SnesHardware::Ntsc, SnesHardware::Pal),
        ];
        for (saved_on, restored_on) in cases {
            let mut source = make_snes_with_hardware(Some(saved_on));
            source.load_rom(&rom, "source.sfc").expect("load source");
            for _ in 0..1_000 {
                source.run_tick();
            }
            let expected = source.target_frame_duration();
            let bytes = source.save_state_bytes().expect("save state");

            let mut restored = make_snes_with_hardware(Some(restored_on));
            restored
                .load_rom(&rom, "restored.sfc")
                .expect("load restore");
            assert_ne!(restored.target_frame_duration(), expected);
            restored.load_state_bytes(&bytes).expect("restore");

            assert_eq!(
                restored.target_frame_duration(),
                expected,
                "a {saved_on:?} state restored on a {restored_on:?}-configured console \
                 must be paced at the {saved_on:?} frame rate"
            );
        }
    }

    #[test]
    fn load_state_bytes_rejects_version_mismatch() {
        let rom = lorom_rom_with_battery_sram(0x05);
        let mut snes = make_snes();
        snes.load_rom(&rom, "version_check.sfc").expect("load ROM");

        let result = snes.load_state_bytes(br#"{"version":9999}"#);
        assert!(matches!(result, Err(msg) if msg.contains("incompatible")));
    }

    #[test]
    fn load_state_bytes_rejects_rom_mismatch() {
        let mut source = make_snes();
        let source_rom = lorom_rom_with_battery_sram(0x05);
        source
            .load_rom(&source_rom, "source.sfc")
            .expect("load source ROM");
        let bytes = source
            .save_state_bytes()
            .expect("serialize source save state");

        let mut other = make_snes();
        let mut other_rom = lorom_rom_with_battery_sram(0x05);
        other_rom[0x0000] = 0xEB;
        other
            .load_rom(&other_rom, "other.sfc")
            .expect("load other ROM");

        let result = other.load_state_bytes(&bytes);
        assert!(matches!(result, Err(msg) if msg.contains("ROM mismatch")));
    }

    #[test]
    fn save_state_from_bytes_allows_missing_newer_fields() {
        let rom = lorom_rom_with_battery_sram(0x05);
        let mut snes = make_snes();
        snes.load_rom(&rom, "compat.sfc").expect("load ROM");

        let save = snes.cpu.as_ref().expect("cpu present").capture_save_state();
        let mut json = serde_json::to_value(&save).expect("serialize save state");
        json["bus"]
            .as_object_mut()
            .expect("bus object")
            .get_mut("dma")
            .expect("dma object")
            .as_object_mut()
            .expect("dma map")
            .remove("hdma_do_transfer");
        {
            let bus = json["bus"].as_object_mut().expect("bus object");
            bus.remove("pending_gpdma");
            bus.remove("pending_hdma");
        }
        let ppu = json["ppu"].as_object_mut().expect("ppu object");
        ppu.remove("irq_mode");
        ppu.remove("htime");
        ppu.remove("vtime");
        ppu.remove("timeup_flag");
        ppu.remove("irq_line");

        let bytes = serde_json::to_vec(&json).expect("serialize compat state");
        let loaded = SnesSaveState::from_bytes(&bytes).expect("compat state should load");
        let mut restored = make_snes();
        restored
            .load_rom(&rom, "compat_restore.sfc")
            .expect("load ROM");
        restored
            .cpu
            .as_mut()
            .expect("cpu present")
            .restore_save_state(&loaded)
            .expect("restore should succeed");

        assert_eq!(
            loaded.version,
            crate::snes::console::save_state::SNES_SAVESTATE_VERSION
        );
        assert_eq!(loaded.bus.dma.hdma_do_transfer, vec![false; 8]);
        assert!(loaded.bus.pending_gpdma.is_none());
        assert!(loaded.bus.pending_hdma.is_none());
        assert_eq!(loaded.ppu.irq_mode, 0);
        assert_eq!(loaded.ppu.htime, 0);
        assert_eq!(loaded.ppu.vtime, 0);
        assert!(!loaded.ppu.timeup_flag);
        assert!(!loaded.ppu.irq_line);
    }

    /// Regenerates the committed golden save-state fixture used by
    /// `test_golden_save_state_v2_loads`.
    ///
    /// Appropriate only when `SNES_SAVESTATE_VERSION` is bumped -- at which
    /// point the old fixture fails that test's version assertion anyway.
    /// Regenerating at an unchanged version is destructive, and this fixture is
    /// the clearest example in the repo: the committed file predates the
    /// `nmi_arm_counter` / `irq_line_shadow` / `waiting` / `irq_i_shadow` CPU
    /// fields added by #2985 and #3049, all of which arrived without a version
    /// bump (as did #3081's later *removal* of #2918's `irq_lock_step` field).
    /// It is the only fixture still proving that a genuinely older v2 file
    /// loads. Overwrite it and that evidence is gone, behind an opaque `.gz`
    /// diff.
    ///
    /// Writing is therefore opt-in, so `cargo test -- --include-ignored` cannot
    /// clobber the fixture (#3107):
    /// `NESER_REGENERATE_FIXTURES=1 cargo test --no-default-features --lib \
    ///   snes::console::snes::tests::regenerate_golden_save_state_fixture -- --ignored`
    #[test]
    #[ignore = "regenerates a committed fixture; run manually with NESER_REGENERATE_FIXTURES=1"]
    fn regenerate_golden_save_state_fixture() {
        let rom = lorom_rom_with_battery_sram(0x05);
        let mut snes = make_snes();
        snes.load_rom(&rom, "golden.sfc").expect("load ROM");
        let bytes = snes
            .cpu
            .as_ref()
            .expect("cpu present")
            .capture_save_state()
            .to_bytes()
            .expect("serialize save state");
        let compressed = crate::platform::save_state::gzip_compress(&bytes);
        if !crate::platform::save_state::fixture_regeneration_enabled() {
            return;
        }
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/snes/console/testdata");
        std::fs::create_dir_all(&dir).expect("create testdata dir");
        std::fs::write(dir.join("savestate_golden_v2.json.gz"), compressed).expect("write fixture");
    }

    #[test]
    fn test_golden_save_state_v2_loads() {
        // A save-state captured from a previous build must still load, proving
        // the on-disk format stayed backward-compatible across the
        // shared-helper refactor. Do not regenerate the fixture to "refresh"
        // it: it is meaningful precisely because an older build produced it,
        // predating several CPU fields that current code emits.
        let compressed = include_bytes!("testdata/savestate_golden_v2.json.gz");
        let bytes = crate::platform::save_state::gzip_decompress(compressed);

        // The fixture still carries `bbus_ports`, a DMA field removed in
        // #3061. That is the whole reason it proves unknown-field tolerance,
        // so assert it explicitly: regenerating the fixture would silently
        // drop the key and leave this test proving nothing.
        assert!(
            String::from_utf8_lossy(&bytes).contains("\"bbus_ports\""),
            "golden must predate the #3061 field removal to prove old states still load"
        );

        let state =
            SnesSaveState::from_bytes(&bytes).expect("golden save state should deserialize");
        assert_eq!(
            state.version,
            crate::snes::console::save_state::SNES_SAVESTATE_VERSION
        );

        let rom = lorom_rom_with_battery_sram(0x05);
        let mut snes = make_snes();
        snes.load_rom(&rom, "golden_restore.sfc").expect("load ROM");
        snes.cpu
            .as_mut()
            .expect("cpu present")
            .restore_save_state(&state)
            .expect("golden save state should load");
    }

    #[test]
    fn save_state_from_bytes_allows_partial_apu_echo_state_and_normalizes_it_on_restore() {
        let rom = lorom_rom_with_battery_sram(0x05);
        let mut snes = make_snes();
        snes.load_rom(&rom, "apu_echo_compat.sfc")
            .expect("load ROM");

        let save = snes.cpu.as_ref().expect("cpu present").capture_save_state();
        let mut json = serde_json::to_value(&save).expect("serialize save state");
        json["bus"]["apu"]["dsp"]["echo_state"] = serde_json::json!({
            "ring_index": 9,
            "ring_size": 0
        });

        let bytes = serde_json::to_vec(&json).expect("serialize compatibility payload");
        let loaded = SnesSaveState::from_bytes(&bytes).expect("compat state should load");

        let mut restored = make_snes();
        restored
            .load_rom(&rom, "apu_echo_compat_restore.sfc")
            .expect("load ROM");
        restored
            .cpu
            .as_mut()
            .expect("cpu present")
            .restore_save_state(&loaded)
            .expect("restore should succeed");

        let restored_bytes = restored.save_state_bytes().expect("re-save state");
        let restored_json: serde_json::Value =
            serde_json::from_slice(&restored_bytes).expect("parse re-saved state");
        assert_eq!(
            restored_json["bus"]["apu"]["dsp"]["echo_state"]["ring_size"],
            1
        );
        assert_eq!(
            restored_json["bus"]["apu"]["dsp"]["echo_state"]["ring_index"],
            0
        );
    }
}
