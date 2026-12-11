//! Platform-facing Game Boy wrapper for the `Console` enum.
//!
//! `GameBoy` owns a [`GbConsole`] (created lazily on [`load_rom`]) and a
//! [`SharedAppContext`], providing the same interface that the NES side
//! exposes so that frontends can drive both systems through `Console`.
//!
//! On load, the bus type is determined by combining the `--gb-hardware` config
//! option with the ROM's CGB flag byte (0x0143): CGB-only (0xC0) and CGB-compat
//! (0x80) ROMs default to [`CgbBus`]; all others default to [`DmgBus`].

use crate::gb::bus::{CgbBus, DmgBus};
use crate::gb::cartridge::{GbCartridge, load_cartridge};
use crate::gb::compat_palettes::{GbcPalette, gbc_palette_toast_message};
use crate::gb::console::Gb;
use crate::gb::console::save_state::{GB_SAVESTATE_VERSION, GbBusType, GbSaveState};
use crate::gb::model::GbHardware;
use crate::gb::ppu::GbPalette;
use crate::platform::app_context::{IntoSharedAppContext, SharedAppContext};
use crate::platform::emulator::{Emulator, SystemType, run_cycles_with, run_until_frame_with};
use crate::platform::rom_extensions::{Platform, platform_for_path};
use crate::platform::save_state::Stateful;
use std::path::{Path, PathBuf};

/// Corner message for a change of Game Boy Color colour correction (F8, and
/// the web Colors button, whose labels read the same).
pub fn cgb_color_correction_toast_message(enabled: bool) -> String {
    if enabled {
        "Colors: GBC screen".to_string()
    } else {
        "Colors: Raw".to_string()
    }
}

/// Wraps either a DMG or CGB console, dispatching all platform operations.
enum GbConsole {
    Dmg(Box<Gb<DmgBus>>),
    Cgb(Box<Gb<CgbBus>>),
}

impl GbConsole {
    fn step(&mut self) -> u8 {
        match self {
            Self::Dmg(gb) => gb.step(),
            Self::Cgb(gb) => gb.step(),
        }
    }

    fn is_frame_ready(&self) -> bool {
        match self {
            Self::Dmg(gb) => gb.is_frame_ready(),
            Self::Cgb(gb) => gb.is_frame_ready(),
        }
    }

    fn clear_frame_ready(&mut self) {
        match self {
            Self::Dmg(gb) => gb.clear_frame_ready(),
            Self::Cgb(gb) => gb.clear_frame_ready(),
        }
    }

    fn screen_snapshot(&self) -> Vec<u8> {
        match self {
            Self::Dmg(gb) => gb.screen_snapshot(),
            Self::Cgb(gb) => gb.screen_snapshot(),
        }
    }

    fn screen_crc32(&self) -> u32 {
        match self {
            Self::Dmg(gb) => gb.screen_crc32(),
            Self::Cgb(gb) => gb.screen_crc32(),
        }
    }

    fn reset(&mut self, soft_reset: bool) {
        match self {
            Self::Dmg(gb) => gb.reset(),
            Self::Cgb(gb) => gb.reset(soft_reset),
        }
    }

    /// Sets the shades a DMG console draws; a CGB console keeps its colours.
    fn set_dmg_shades(&mut self, shades: [(u8, u8, u8); 4]) {
        if let Self::Dmg(gb) = self {
            gb.cpu.bus.ppu.set_dmg_shades(shades);
        }
    }

    fn set_joypad_button(&mut self, id: u8, pressed: bool) {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.set_joypad_button(id, pressed),
            Self::Cgb(gb) => gb.cpu.bus.set_joypad_button(id, pressed),
        }
    }

    fn get_joypad_button_states(&self) -> u8 {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.joypad.get_states(),
            Self::Cgb(gb) => gb.cpu.bus.joypad.get_states(),
        }
    }

    fn sample_ready(&self) -> bool {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.sample_ready(),
            Self::Cgb(gb) => gb.cpu.bus.sample_ready(),
        }
    }

    fn take_sample(&mut self) -> Option<f32> {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.take_sample(),
            Self::Cgb(gb) => gb.cpu.bus.take_sample(),
        }
    }

    fn set_audio_sample_rate(&mut self, rate: f32) {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.set_audio_sample_rate(rate),
            Self::Cgb(gb) => gb.cpu.bus.set_audio_sample_rate(rate),
        }
    }

    fn audio_sample_rate(&self) -> f32 {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.audio_sample_rate(),
            Self::Cgb(gb) => gb.cpu.bus.audio_sample_rate(),
        }
    }

    fn has_battery(&self) -> bool {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.has_battery(),
            Self::Cgb(gb) => gb.cpu.bus.has_battery(),
        }
    }

    fn cart_ram_snapshot(&self) -> Vec<u8> {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.cart_ram_snapshot(),
            Self::Cgb(gb) => gb.cpu.bus.cart_ram_snapshot(),
        }
    }

    fn restore_cart_ram(&mut self, data: &[u8]) {
        match self {
            Self::Dmg(gb) => gb.cpu.bus.restore_cart_ram(data),
            Self::Cgb(gb) => gb.cpu.bus.restore_cart_ram(data),
        }
    }

    fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        let state = match self {
            Self::Dmg(gb) => GbSaveState {
                version: GB_SAVESTATE_VERSION,
                cpu: gb.cpu.capture_state(),
                bus: Box::new(gb.cpu.bus.capture_bus_state()),
                cart_ram: gb.cpu.bus.cart_ram_snapshot(),
                mbc_state: gb.cpu.bus.mbc_state_snapshot(),
            },
            Self::Cgb(gb) => GbSaveState {
                version: GB_SAVESTATE_VERSION,
                cpu: gb.cpu.capture_state(),
                bus: Box::new(gb.cpu.bus.capture_bus_state()),
                cart_ram: gb.cpu.bus.cart_ram_snapshot(),
                mbc_state: gb.cpu.bus.mbc_state_snapshot(),
            },
        };
        state
            .to_bytes()
            .map_err(|e| format!("save state serialization failed: {e}"))
    }

    fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        let state = GbSaveState::from_bytes(data)
            .map_err(|e| format!("save state deserialization failed: {e}"))?;
        match self {
            Self::Dmg(gb) => {
                gb.cpu.restore_state(&state.cpu);
                gb.cpu.bus.restore_bus_state(&state.bus)?;
                gb.reconcile_stop_display_after_state_load();
                gb.cpu.bus.restore_cart_ram(&state.cart_ram);
                gb.cpu.bus.restore_mbc_state(&state.mbc_state);
                gb.cpu.bus.joypad.clear_buttons();
            }
            Self::Cgb(gb) => {
                gb.cpu.restore_state(&state.cpu);
                gb.cpu.bus.restore_bus_state(&state.bus)?;
                gb.reconcile_stop_display_after_state_load();
                gb.cpu.bus.restore_cart_ram(&state.cart_ram);
                gb.cpu.bus.restore_mbc_state(&state.mbc_state);
                gb.cpu.bus.joypad.clear_buttons();
            }
        }
        Ok(())
    }
}

/// Platform-facing Game Boy (DMG/CGB) console wrapper.
pub struct GameBoy {
    gb: Option<GbConsole>,
    app_context: SharedAppContext,
    /// Path of the currently loaded ROM; used for deriving the save-state path.
    rom_path: Option<PathBuf>,
    /// The loaded ROM's bytes, kept so a reset or a state load can power the
    /// game on again on the other console.
    rom: Option<Vec<u8>>,
    /// Shade palette chosen for an original Game Boy game. Held here, not in
    /// the PPU, because a hard reset rebuilds the PPU and a state load
    /// replaces it.
    palette: GbPalette,
    /// Colourisation chosen for an original Game Boy game on Game Boy Color
    /// hardware. Held here for the same reason as `palette`.
    gbc_palette: GbcPalette,
    /// Whether the frontend draws the Game Boy LCD filter, which colours a
    /// grey picture itself.
    lcd_filter_active: bool,
}

impl GameBoy {
    /// Screen width in pixels.
    pub const SCREEN_WIDTH: u32 = 160;
    /// Screen height in pixels.
    pub const SCREEN_HEIGHT: u32 = 144;

    /// Create a new Game Boy instance (no ROM loaded yet).
    pub fn new(app_context: impl IntoSharedAppContext) -> Self {
        Self {
            gb: None,
            app_context: app_context.into_shared(),
            rom_path: None,
            rom: None,
            palette: GbPalette::default(),
            gbc_palette: GbcPalette::default(),
            lcd_filter_active: false,
        }
    }

    /// Load a `.gb` or `.gbc` ROM image. Replaces any previously loaded ROM.
    ///
    /// Hardware mode selection combines the `--gb-hardware` config option with
    /// the ROM's CGB flag byte at 0x0143:
    /// - `None` (auto-detect): DMG-only ROMs use [`DmgBus`], dual/CGB-only use [`CgbBus`]
    /// - `Dmg`: Forces [`DmgBus`] for DMG/dual ROMs, errors on CGB-only
    /// - `Cgb`/`Gba`: Forces [`CgbBus`] for all ROMs
    pub fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String> {
        let cart = load_cartridge(bytes).map_err(|e| {
            // A `.gbc` or `.cgb` file is named as the console the player picked it for.
            let console = match platform_for_path(Path::new(name)) {
                Some(Platform::Gbc) => "Game Boy Color",
                _ => "Game Boy",
            };
            e.player_message(console, bytes.len())
        })?;
        let use_cgb_bus = self.wants_cgb_bus(cart.read(0x0143))?;
        self.gb = Some(self.build_console(cart, use_cgb_bus));
        self.rom = Some(bytes.to_vec());
        self.rom_path = Some(PathBuf::from(name));
        self.palette = self
            .app_context
            .borrow()
            .config()
            .gb
            .palette
            .unwrap_or_default();
        self.apply_palette();
        self.gbc_palette = self.app_context.borrow().config().gb.gbc_palette;
        self.apply_gbc_palette();

        // Load battery-backed save RAM from disk if a .sav file exists.
        self.load_save_ram_from_disk();

        Ok(())
    }

    /// Whether a cartridge with this CGB flag (header byte 0x0143) runs on
    /// the CGB bus under the configured hardware.
    fn wants_cgb_bus(&self, cgb_flag: u8) -> Result<bool, String> {
        let is_cgb_rom = matches!(cgb_flag, 0x80 | 0xC0);
        match self.app_context.borrow().config().gb.hardware {
            // Auto-detect: DMG-only ROMs use DmgBus, dual/CGB-only use CgbBus
            None => Ok(is_cgb_rom),
            Some(GbHardware::Dmg) => {
                // Force DMG: error on CGB-only, otherwise use DmgBus
                if cgb_flag == 0xC0 {
                    return Err(
                        "This CGB-only game requires --gb-hardware cgb or --gb-hardware gba"
                            .to_string(),
                    );
                }
                Ok(false)
            }
            // Force CGB/GBA: always use CgbBus
            Some(GbHardware::Cgb) | Some(GbHardware::Gba) => Ok(true),
        }
    }

    /// A console powered on with `cart` on the chosen bus.
    fn build_console(&self, cart: Box<dyn GbCartridge>, use_cgb_bus: bool) -> GbConsole {
        let config = self.app_context.borrow().config().gb.clone();
        if use_cgb_bus {
            let skip_boot_rom = !config.boot_animation;
            let mut gb = Gb::new(CgbBus::new(cart, config.cgb_variant, skip_boot_rom));
            if skip_boot_rom {
                // Only set registers if skipping boot ROM (boot ROM sets them otherwise)
                gb.cpu.reset_registers_cgb();
            }
            GbConsole::Cgb(Box::new(gb))
        } else {
            GbConsole::Dmg(Box::new(Gb::new(DmgBus::new(cart, config.dmg_variant))))
        }
    }

    /// Powers the loaded game on again on the other bus, as when a cartridge
    /// moves to another console: the battery RAM and the frontend's audio
    /// sample rate stay. The palettes are left as they are (a state load
    /// keeps them, as on the same console); a Reset starts them afresh.
    fn power_on_on(&mut self, use_cgb_bus: bool) {
        let Some(cart) = self.rom.as_deref().and_then(|rom| load_cartridge(rom).ok()) else {
            return;
        };
        let carried = self
            .gb
            .as_ref()
            .map(|gb| (gb.cart_ram_snapshot(), gb.audio_sample_rate()));
        let mut console = self.build_console(cart, use_cgb_bus);
        if let Some((ram, sample_rate)) = carried {
            console.restore_cart_ram(&ram);
            console.set_audio_sample_rate(sample_rate);
        }
        self.gb = Some(console);
        self.apply_palette();
        self.apply_gbc_palette();
    }

    /// The palettes as when the game starts on the console it now runs on
    /// (under the LCD filter too).
    fn start_palettes(&mut self) {
        let config = self.app_context.borrow().config().gb.clone();
        self.palette = config.palette.unwrap_or_default();
        self.gbc_palette = config.gbc_palette;
        self.start_lcd_filter(self.lcd_filter_active);
        self.apply_gbc_palette();
    }

    /// `true` when an original Game Boy game (neither a Game Boy Color nor a
    /// dual-mode game) is loaded, whichever console it runs on.
    pub fn is_original_game(&self) -> bool {
        self.gb.is_some()
            && self
                .cgb_flag()
                .is_some_and(|flag| !matches!(flag, 0x80 | 0xC0))
    }

    /// The loaded game's CGB flag, header byte 0x0143.
    fn cgb_flag(&self) -> Option<u8> {
        self.rom.as_deref().and_then(|rom| rom.get(0x0143)).copied()
    }

    /// Advance one CPU instruction. Returns the number of M-cycles consumed.
    pub fn run_tick(&mut self) -> u8 {
        match &mut self.gb {
            Some(gb) => gb.step(),
            None => 0,
        }
    }

    /// Returns `true` when the PPU has completed a full frame.
    pub fn is_frame_ready(&self) -> bool {
        self.gb.as_ref().is_some_and(|gb| gb.is_frame_ready())
    }

    /// Clear the frame-ready flag after the frontend has consumed the frame.
    pub fn clear_frame_ready(&mut self) {
        if let Some(gb) = &mut self.gb {
            gb.clear_frame_ready();
        }
    }

    /// Snapshot the current frame as a 160×144 RGB888 byte vector.
    ///
    /// This is the frame a person sees (window, screenshot, headless
    /// capture, web), so it carries the `cgb-color-correction` display
    /// setting when a game is shown in colour. The PPU's own buffer, the
    /// CRC and save states stay raw.
    pub fn screen_snapshot(&self) -> Vec<u8> {
        let Some(gb) = self.gb.as_ref() else {
            return vec![0u8; (Self::SCREEN_WIDTH * Self::SCREEN_HEIGHT * 3) as usize];
        };
        let mut rgb = gb.screen_snapshot();
        if self.is_cgb_mode() && self.app_context.borrow().config().gb.cgb_color_correction {
            crate::gb::ppu::rendering::apply_cgb_lcd_correction(&mut rgb);
        }
        rgb
    }

    /// CRC32 of the current screen buffer.
    pub fn screen_crc32(&self) -> u32 {
        self.gb.as_ref().map_or(0, |gb| gb.screen_crc32())
    }

    /// Set a single button state.
    ///
    /// Uses NES-convention IDs: A=0, B=1, Select=2, Start=3, Up=4, Down=5,
    /// Left=6, Right=7.
    pub fn set_button(&mut self, id: u8, pressed: bool) {
        if let Some(gb) = &mut self.gb {
            gb.set_joypad_button(id, pressed);
        }
    }

    /// Set all button states from a NES-convention bitmask.
    pub fn set_joypad_button_states(&mut self, state: u8) {
        for id in 0u8..8 {
            let pressed = state & (1 << id) != 0;
            self.set_button(id, pressed);
        }
    }

    /// Get all button states as a NES-convention bitmask.
    pub fn get_joypad_button_states(&self) -> u8 {
        self.gb
            .as_ref()
            .map_or(0, |gb| gb.get_joypad_button_states())
    }

    /// Serialize emulator state to bytes (JSON).
    pub fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        match &self.gb {
            Some(gb) => gb.save_state_bytes(),
            None => Err("No ROM loaded".into()),
        }
    }

    /// Restore emulator state from previously serialized bytes (JSON).
    pub fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        let result = match &mut self.gb {
            Some(gb) => gb.load_state_bytes(data),
            None => Err("No ROM loaded".into()),
        };
        self.apply_palette();
        self.apply_gbc_palette();
        result
    }

    /// Restores a state on the console it was saved on, switching console
    /// first when the game runs on the other one. A Game Boy Color-only game
    /// still refuses a state saved on the original Game Boy.
    pub fn load_state_bytes_as_saved(&mut self, data: &[u8]) -> Result<(), String> {
        self.power_on_console_saved_in(data)?;
        self.load_state_bytes(data)
    }

    /// Powers the game on again on the console `data`, a save state, was saved on, when it now
    /// runs on the other one; a Game Boy Color-only game stays on the Game Boy Color. A web replay
    /// from the beginning uses it so the run plays on the console it was recorded on (nr-516e.2).
    pub fn power_on_console_saved_in(&mut self, data: &[u8]) -> Result<(), String> {
        let state = GbSaveState::from_bytes(data)
            .map_err(|e| format!("save state deserialization failed: {e}"))?;
        let saved_on_cgb = state.bus.bus_type == GbBusType::Cgb;
        let cgb_only = self.cgb_flag() == Some(0xC0);
        if self.gb.is_some() && saved_on_cgb != self.is_cgb_mode() && (saved_on_cgb || !cgb_only) {
            self.power_on_on(saved_on_cgb);
        }
        Ok(())
    }

    /// Reset the console.
    ///
    /// - `soft_reset = true`: CPU registers only.
    /// - `soft_reset = false`: CPU registers + full bus state.
    ///
    /// When the configured hardware now puts the game on the other bus (the
    /// web's "Game Boy games run on" changed), the game starts over on it.
    pub fn reset(&mut self, soft_reset: bool) {
        let wanted = self.cgb_flag().and_then(|f| self.wants_cgb_bus(f).ok());
        if let Some(cgb) = wanted.filter(|&cgb| self.gb.is_some() && cgb != self.is_cgb_mode()) {
            self.power_on_on(cgb);
            self.start_palettes();
            return;
        }
        if let Some(gb) = &mut self.gb {
            gb.reset(soft_reset);
        }
        self.apply_palette();
        self.apply_gbc_palette();
    }

    /// The shade palette chosen for an original Game Boy game.
    pub fn palette(&self) -> GbPalette {
        self.palette
    }

    /// `true` when an original Game Boy (DMG) game is running on DMG hardware,
    /// the only case the shade palette applies to.
    pub fn is_dmg(&self) -> bool {
        matches!(self.gb, Some(GbConsole::Dmg(_)))
    }

    /// F8: moves to the next shade palette and returns it, or `None` when no
    /// original Game Boy game is running (nothing changes, no toast).
    pub fn cycle_palette(&mut self) -> Option<GbPalette> {
        if !self.is_dmg() {
            return None;
        }
        self.palette = self.palette.next();
        self.apply_palette();
        Some(self.palette)
    }

    /// Tells the console whether the frontend draws the LCD filter. The
    /// filter colours a grey picture in the chosen palette itself, so the
    /// console draws grey while it is on.
    pub fn set_lcd_filter_active(&mut self, active: bool) {
        self.lcd_filter_active = active;
        self.apply_palette();
    }

    /// Called once when the frontend starts a game: with the LCD filter on
    /// and no `gb-palette` configured, the game starts in DMG Green, the
    /// filter's own colour before palettes existed.
    pub fn start_lcd_filter(&mut self, active: bool) {
        let configured = self.app_context.borrow().config().gb.palette;
        if active && configured.is_none() && self.is_dmg() {
            self.palette = GbPalette::DmgGreen;
        }
        self.set_lcd_filter_active(active);
    }

    /// The `[background, foreground]` colours the LCD filter draws in: the
    /// chosen palette's in an original Game Boy game, the filter's own
    /// classic colours otherwise (Game Boy Color games are not affected).
    pub fn lcd_filter_colors(&self) -> [(u8, u8, u8); 2] {
        if self.is_dmg() {
            self.palette.lcd_filter_colors()
        } else {
            crate::gb::ppu::dmg_palette::CLASSIC_LCD_FILTER_COLORS
        }
    }

    /// The colourisation chosen for an original Game Boy game on Game Boy
    /// Color hardware.
    pub fn gbc_palette(&self) -> GbcPalette {
        self.gbc_palette
    }

    /// F8 in an original Game Boy game on Game Boy Color hardware: moves to
    /// the next colourisation, redraws at once and returns the toast text.
    /// `None` for any other game (nothing changes, no toast).
    pub fn cycle_gbc_palette(&mut self) -> Option<String> {
        let Some(GbConsole::Cgb(gb)) = &self.gb else {
            return None;
        };
        if !gb.cpu.bus.runs_dmg_game() {
            return None;
        }
        let header = gb.cpu.bus.cartridge_header();
        self.gbc_palette = self.gbc_palette.next();
        self.apply_gbc_palette();
        Some(gbc_palette_toast_message(self.gbc_palette, &header))
    }

    /// The palette in use, in the words F8's toast uses ("Palette: <name>"),
    /// or `None` where F8 cycles no palette (no original Game Boy game
    /// running; in a Game Boy Color game F8 switches colour correction).
    pub fn palette_label(&self) -> Option<String> {
        match &self.gb {
            Some(GbConsole::Dmg(_)) => Some(crate::gb::ppu::dmg_palette::palette_toast_message(
                self.palette,
            )),
            Some(GbConsole::Cgb(gb)) if gb.cpu.bus.runs_dmg_game() => Some(
                gbc_palette_toast_message(self.gbc_palette, &gb.cpu.bus.cartridge_header()),
            ),
            _ => None,
        }
    }

    /// What F8 (and the web Palette and Colors buttons) does in the game
    /// running now, returning the corner message, or `None` where it changes
    /// nothing (no game). An original Game Boy game cycles its shade palette
    /// on Game Boy hardware and its colourisation on Game Boy Color hardware;
    /// a Game Boy Color game switches the colour correction.
    pub fn f8_action(&mut self) -> Option<String> {
        if let Some(palette) = self.cycle_palette() {
            return Some(crate::gb::ppu::dmg_palette::palette_toast_message(palette));
        }
        self.cycle_gbc_palette().or_else(|| {
            self.toggle_cgb_color_correction()
                .map(cgb_color_correction_toast_message)
        })
    }

    /// The colour correction's state in the words of its corner message,
    /// which the web Colors button shows as its label.
    pub fn color_correction_label(&self) -> String {
        cgb_color_correction_toast_message(self.cgb_color_correction())
    }

    /// Whether the Game Boy Color LCD colour correction is on. It lives in the
    /// shared config, so a runtime choice lasts until the program quits.
    pub fn cgb_color_correction(&self) -> bool {
        self.app_context.borrow().config().gb.cgb_color_correction
    }

    /// F8 in a Game Boy Color game (on CGB or GBA hardware): switches the
    /// colour correction and returns the new state. `None` for any other
    /// game, including an original Game Boy game the Game Boy Color
    /// colourises (nothing changes, no toast). Never writes the settings file.
    pub fn toggle_cgb_color_correction(&mut self) -> Option<bool> {
        let Some(GbConsole::Cgb(gb)) = &self.gb else {
            return None;
        };
        if gb.cpu.bus.runs_dmg_game() {
            return None;
        }
        let mut ctx = self.app_context.borrow_mut();
        let gb_config = &mut ctx.config_mut().gb;
        gb_config.cgb_color_correction = !gb_config.cgb_color_correction;
        Some(gb_config.cgb_color_correction)
    }

    fn apply_gbc_palette(&mut self) {
        if let Some(GbConsole::Cgb(gb)) = &mut self.gb {
            gb.cpu.bus.set_gbc_palette(self.gbc_palette);
        }
    }

    #[cfg(test)]
    fn drawn_compat_bg0(&self) -> Option<[u16; 4]> {
        match &self.gb {
            Some(GbConsole::Cgb(gb)) => {
                let ram = gb.cpu.bus.ppu.bg_palette_ram;
                Some(std::array::from_fn(|i| {
                    u16::from_le_bytes([ram[i * 2], ram[i * 2 + 1]])
                }))
            }
            _ => None,
        }
    }

    fn apply_palette(&mut self) {
        let shades = if self.lcd_filter_active {
            GbPalette::Grey.shades()
        } else {
            self.palette.shades()
        };
        if let Some(gb) = &mut self.gb {
            gb.set_dmg_shades(shades);
        }
    }

    #[cfg(test)]
    fn drawn_dmg_shades(&self) -> Option<[(u8, u8, u8); 4]> {
        match &self.gb {
            Some(GbConsole::Dmg(gb)) => Some(gb.cpu.bus.ppu.dmg_shades()),
            _ => None,
        }
    }

    /// Returns `true` when the APU has a sample ready to retrieve.
    pub fn sample_ready(&self) -> bool {
        self.gb.as_ref().is_some_and(|gb| gb.sample_ready())
    }

    /// Retrieve the next APU audio sample, or `None` if not ready.
    pub fn get_sample(&mut self) -> Option<f32> {
        self.gb.as_mut().and_then(|gb| gb.take_sample())
    }

    /// Set the APU output sample rate in Hz.
    pub fn set_audio_sample_rate(&mut self, rate: f32) {
        if let Some(gb) = &mut self.gb {
            gb.set_audio_sample_rate(rate);
        }
    }

    /// Access the shared application context.
    pub fn app_context(&self) -> &SharedAppContext {
        &self.app_context
    }

    /// Returns the save-state file path (`{rom_path}.state`), or `None`
    /// if no ROM is loaded.
    pub fn state_path(&self) -> Option<PathBuf> {
        self.rom_path.as_ref().map(|p| p.with_extension("state"))
    }

    /// Returns `true` when the loaded cartridge has battery-backed RAM.
    pub fn has_battery(&self) -> bool {
        self.gb.as_ref().is_some_and(|gb| gb.has_battery())
    }

    /// Snapshot cartridge RAM contents (battery-backed SRAM).
    pub fn cart_ram_snapshot(&self) -> Vec<u8> {
        self.gb
            .as_ref()
            .map_or_else(Vec::new, |gb| gb.cart_ram_snapshot())
    }

    /// Returns the `.sav` path derived from the ROM path, or `None`.
    fn sav_path(&self) -> Option<PathBuf> {
        self.rom_path.as_ref().map(|p| p.with_extension("sav"))
    }

    /// Save battery-backed cartridge RAM to a `.sav` file.
    ///
    /// Uses a temp file + rename for atomic writes to prevent corruption.
    pub fn save_ram_to_disk(&self) -> Result<(), String> {
        if !self.has_battery() {
            return Ok(());
        }
        let Some(sav_path) = self.sav_path() else {
            return Ok(());
        };
        let data = self.cart_ram_snapshot();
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

    /// Load battery-backed cartridge RAM from a `.sav` file if one exists.
    fn load_save_ram_from_disk(&mut self) {
        if !self.has_battery() {
            return;
        }
        let Some(sav_path) = self.sav_path() else {
            return;
        };
        if !sav_path.exists() {
            return;
        }
        match std::fs::read(&sav_path) {
            Ok(data) => {
                if let Some(gb) = &mut self.gb {
                    gb.restore_cart_ram(&data);
                }
            }
            Err(e) => {
                crate::platform::debugging::log_info(format!(
                    "Warning: failed to read save file {}: {e}",
                    sav_path.display()
                ));
            }
        }
    }

    // ── Debugger support ───────────────────────────────────────────────

    /// Create a GB debugger snapshot from the current state.
    pub fn create_debugger_snapshot(
        &self,
        view_state: &mut crate::gb::debugging::GbDebuggerViewState,
    ) -> crate::gb::debugging::GbDebuggerSnapshot {
        self.gb.as_ref().map_or_else(
            || {
                // Return a default snapshot when no ROM is loaded
                // Use Default to avoid per-frame Vec allocations
                crate::gb::debugging::GbDebuggerSnapshot::default()
            },
            |gb_console| match gb_console {
                GbConsole::Dmg(gb) => view_state.snapshot(gb.as_ref()),
                GbConsole::Cgb(gb) => view_state.snapshot(gb.as_ref()),
            },
        )
    }

    /// Create a GB PPU viewer snapshot from the current state.
    pub fn create_ppu_viewer_snapshot(
        &self,
    ) -> crate::gb::debugging::ppu_viewer::GbPpuViewerSnapshot {
        use crate::gb::debugging::ppu_viewer::GbPpuViewerSnapshot;
        self.gb.as_ref().map_or_else(
            || {
                // Return a default snapshot when no ROM is loaded
                GbPpuViewerSnapshot {
                    vram: [0; 0x2000],
                    vram_bank1: [0; 0x2000],
                    oam: [0; 0xA0],
                    bg_palette_ram: [0; 64],
                    obj_palette_ram: [0; 64],
                    lcdc: 0,
                    scx: 0,
                    scy: 0,
                    wx: 0,
                    wy: 0,
                    bgp: 0,
                    obp0: 0,
                    obp1: 0,
                    cgb_mode: false,
                    dmg_compat: false,
                }
            },
            |gb_console| match gb_console {
                GbConsole::Dmg(gb) => GbPpuViewerSnapshot::from_gb(gb.as_ref()),
                GbConsole::Cgb(gb) => GbPpuViewerSnapshot::from_gb(gb.as_ref()),
            },
        )
    }

    /// Check if the emulator is running in CGB mode, i.e. showing its
    /// picture in colour (CGB games, and DMG games the CGB colourises).
    pub fn is_cgb_mode(&self) -> bool {
        self.gb
            .as_ref()
            .is_some_and(|gb_console| matches!(gb_console, GbConsole::Cgb(_)))
    }

    #[cfg(feature = "native")]
    /// Run one frame with the debugger controller.
    pub fn run_frame_with_debugger(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
        audio_cell: &std::cell::RefCell<Option<crate::frontends::native::NativeAudio>>,
    ) {
        use crate::platform::audio::EmulatorAudio;

        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => {
                    controller.run_frame(gb.as_mut(), &mut |gb| {
                        if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                            while gb.cpu.bus.sample_ready() {
                                if let Some(sample) = gb.cpu.bus.take_sample() {
                                    audio.queue_sample(sample);
                                }
                            }
                        }
                    });
                }
                GbConsole::Cgb(gb) => {
                    controller.run_frame(gb.as_mut(), &mut |gb| {
                        if let Some(ref mut audio) = *audio_cell.borrow_mut() {
                            while gb.cpu.bus.sample_ready() {
                                if let Some(sample) = gb.cpu.bus.take_sample() {
                                    audio.queue_sample(sample);
                                }
                            }
                        }
                    });
                }
            }
        }
    }

    /// Toggle the debugger open/closed.
    pub fn toggle_debugger_with_controller(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.toggle_debugger(gb.as_mut()),
                GbConsole::Cgb(gb) => controller.toggle_debugger(gb.as_mut()),
            }
        }
    }

    /// Step over the current instruction.
    pub fn step_over_with_controller(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.step_over(gb.as_mut()),
                GbConsole::Cgb(gb) => controller.step_over(gb.as_mut()),
            }
        }
    }

    /// Step into the current instruction.
    pub fn step_into_with_controller(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.step_into(gb.as_mut()),
                GbConsole::Cgb(gb) => controller.step_into(gb.as_mut()),
            }
        }
    }

    /// Carry out one debugger command on the running game; nothing without a game.
    pub fn with_debugger(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
        command: crate::gb::debugging::control::GbDebuggerCommand,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.apply_command(gb.as_mut(), command),
                GbConsole::Cgb(gb) => controller.apply_command(gb.as_mut(), command),
            }
        }
    }

    /// Run the game under the debugger's breakpoints until a frame is ready, a breakpoint
    /// stops it, or the controller's cycle budget runs out. The sound made stays queued for
    /// `get_sample`, as on a plain frame.
    pub fn run_frame_with_controller(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.run_frame(gb.as_mut(), &mut |_| {}),
                GbConsole::Cgb(gb) => controller.run_frame(gb.as_mut(), &mut |_| {}),
            }
        }
    }

    /// Whether a game is loaded.
    pub fn has_game(&self) -> bool {
        self.gb.is_some()
    }

    /// The byte the game would read at `addr`, read without side effects; FF without a game.
    pub fn read_for_debugger(&self, addr: u16) -> u8 {
        match self.gb.as_ref() {
            Some(GbConsole::Dmg(gb)) => gb.read_for_debugger(addr),
            Some(GbConsole::Cgb(gb)) => gb.read_for_debugger(addr),
            None => 0xFF,
        }
    }

    #[cfg(feature = "native")]
    /// Apply UI action from the debugger.
    pub fn apply_ui_action_with_controller(
        &mut self,
        controller: &mut crate::gb::debugging::control::GbDebuggerController,
        action: crate::gb::debugging::ui::GbDebuggerUiAction,
    ) {
        if let Some(gb_console) = self.gb.as_mut() {
            match gb_console {
                GbConsole::Dmg(gb) => controller.apply_ui_action(gb.as_mut(), action),
                GbConsole::Cgb(gb) => controller.apply_ui_action(gb.as_mut(), action),
            }
        }
    }
}

impl Emulator for GameBoy {
    fn system_type(&self) -> SystemType {
        SystemType::GameBoy
    }

    fn allowed_shaders(&self) -> &'static [&'static str] {
        crate::gb::console::config::GB_FILTER_NAMES
    }

    fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String> {
        GameBoy::load_rom(self, bytes, name)
    }

    fn run_tick(&mut self) -> u8 {
        GameBoy::run_tick(self)
    }

    /// Picks the original Game Boy or the Game Boy Color once, then loops its own step.
    fn run_until_frame(&mut self) -> u64 {
        match &mut self.gb {
            Some(GbConsole::Dmg(gb)) => {
                run_until_frame_with(gb.as_mut(), Gb::step, Gb::is_frame_ready)
            }
            Some(GbConsole::Cgb(gb)) => {
                run_until_frame_with(gb.as_mut(), Gb::step, Gb::is_frame_ready)
            }
            None => 0,
        }
    }

    fn run_cycles(&mut self, cycles: u64) -> u64 {
        match &mut self.gb {
            Some(GbConsole::Dmg(gb)) => run_cycles_with(gb.as_mut(), cycles, Gb::step),
            Some(GbConsole::Cgb(gb)) => run_cycles_with(gb.as_mut(), cycles, Gb::step),
            None => 0,
        }
    }

    fn is_ready_to_render(&self) -> bool {
        self.is_frame_ready()
    }

    fn clear_ready_to_render(&mut self) {
        self.clear_frame_ready()
    }

    fn screen_width(&self) -> u32 {
        GameBoy::SCREEN_WIDTH
    }

    fn screen_height(&self) -> u32 {
        GameBoy::SCREEN_HEIGHT
    }

    fn screen_snapshot(&self) -> Vec<u8> {
        GameBoy::screen_snapshot(self)
    }

    fn screen_crc32(&self) -> u32 {
        GameBoy::screen_crc32(self)
    }

    fn sample_ready(&self) -> bool {
        GameBoy::sample_ready(self)
    }

    fn get_sample(&mut self) -> Option<f32> {
        GameBoy::get_sample(self)
    }

    fn set_audio_sample_rate(&mut self, rate: f32) {
        GameBoy::set_audio_sample_rate(self, rate)
    }

    fn set_button(&mut self, port: u8, button_id: u8, pressed: bool) {
        if port == 0 || port == 1 {
            GameBoy::set_button(self, button_id, pressed);
        }
    }

    fn set_joypad_button_states(&mut self, port: u8, state: u8) {
        if port == 0 || port == 1 {
            GameBoy::set_joypad_button_states(self, state);
        }
    }

    fn get_joypad_button_states(&self, port: u8) -> u8 {
        if port == 0 || port == 1 {
            GameBoy::get_joypad_button_states(self)
        } else {
            0
        }
    }

    fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        GameBoy::save_state_bytes(self)
    }

    fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        GameBoy::load_state_bytes(self, data)
    }

    fn power_on_as_saved_in(&mut self, state: &[u8]) -> Result<(), String> {
        self.power_on_console_saved_in(state)
    }

    fn reset(&mut self, soft_reset: bool) {
        GameBoy::reset(self, soft_reset)
    }

    fn save_ram(&self) -> Result<(), String> {
        self.save_ram_to_disk()
    }

    fn app_context(&self) -> &SharedAppContext {
        GameBoy::app_context(self)
    }

    fn target_frame_duration(&self) -> std::time::Duration {
        // DMG: 4,194,304 Hz clock / 70,224 cycles per frame ≈ 59.7275 fps
        std::time::Duration::from_secs_f64(70_224.0 / 4_194_304.0)
    }

    fn f8_action(&mut self) -> Option<String> {
        GameBoy::f8_action(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gb::model::GbHardware;
    use crate::platform::app_context::AppContext;
    use crate::platform::config::Config;

    fn make_gameboy() -> GameBoy {
        let config = Config::default();
        let app_context = AppContext::new_with_config(config).into_shared();
        GameBoy::new(app_context)
    }

    fn minimal_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x0147] = 0x00; // ROM only
        rom[0x0148] = 0x00; // 32 KB
        rom[0x0149] = 0x00; // no RAM
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    fn minimal_cgb_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x0143] = 0xC0; // CGB-only flag
        rom[0x0147] = 0x00; // ROM only
        rom[0x0148] = 0x00; // 32 KB
        rom[0x0149] = 0x00; // no RAM
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    fn minimal_dual_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x0143] = 0x80; // CGB+DMG compatible flag
        rom[0x0147] = 0x00; // ROM only
        rom[0x0148] = 0x00; // 32 KB
        rom[0x0149] = 0x00; // no RAM
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    fn make_gameboy_with_hardware(hardware: GbHardware) -> GameBoy {
        let mut config = Config::default();
        config.gb.hardware = Some(hardware);
        let app_context = AppContext::new_with_config(config).into_shared();
        GameBoy::new(app_context)
    }

    /// Build a ROM with MBC5+RAM+BATTERY (type 0x1B), 8 KB RAM.
    fn mbc5_battery_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x0147] = 0x1B; // MBC5+RAM+BATTERY
        rom[0x0148] = 0x00; // 32 KB ROM
        rom[0x0149] = 0x02; // 8 KB RAM
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    /// Put an endless `JR -2` at the entry point, so the CPU idles while the
    /// PPU keeps producing frames (a ROM of zeros runs into a STOP).
    fn idling(mut rom: Vec<u8>) -> Vec<u8> {
        rom[0x0100] = 0x18;
        rom[0x0101] = 0xFE;
        rom
    }

    fn make_gameboy_with_color_correction(hardware: Option<GbHardware>) -> GameBoy {
        let mut config = Config::default();
        config.gb.hardware = hardware;
        config.gb.cgb_color_correction = true;
        let app_context = AppContext::new_with_config(config).into_shared();
        GameBoy::new(app_context)
    }

    fn run_frames(gb: &mut GameBoy, frames: u32) {
        for _ in 0..frames {
            while !gb.is_frame_ready() {
                gb.run_tick();
            }
            gb.clear_frame_ready();
        }
    }

    /// The PPU's own, uncorrected frame.
    fn raw_frame(gb: &GameBoy) -> Vec<u8> {
        gb.gb.as_ref().expect("ROM loaded").screen_snapshot()
    }

    fn corrected(raw: &[u8]) -> Vec<u8> {
        let mut rgb = raw.to_vec();
        crate::gb::ppu::rendering::apply_cgb_lcd_correction(&mut rgb);
        rgb
    }

    // ── CGB colour correction on the frame output ───────────────────────────

    #[test]
    fn test_color_correction_applies_to_cgb_game_snapshot() {
        let mut gb = make_gameboy_with_color_correction(None);
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        run_frames(&mut gb, 2);
        let raw = raw_frame(&gb);
        assert_ne!(
            raw,
            corrected(&raw),
            "test frame must change under correction"
        );
        assert_eq!(gb.screen_snapshot(), corrected(&raw));
    }

    #[test]
    fn test_color_correction_off_leaves_cgb_snapshot_raw() {
        let mut gb = make_gameboy();
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        run_frames(&mut gb, 2);
        assert_eq!(gb.screen_snapshot(), raw_frame(&gb));
    }

    #[test]
    fn test_color_correction_applies_to_colourised_dmg_game() {
        let mut gb = make_gameboy_with_color_correction(Some(GbHardware::Cgb));
        gb.load_rom(&idling(minimal_rom()), "test.gb").unwrap();
        run_frames(&mut gb, 2);
        let raw = raw_frame(&gb);
        assert_ne!(
            raw,
            corrected(&raw),
            "test frame must change under correction"
        );
        assert_eq!(gb.screen_snapshot(), corrected(&raw));
    }

    #[test]
    fn test_color_correction_applies_under_gba_hardware() {
        let mut gb = make_gameboy_with_color_correction(Some(GbHardware::Gba));
        gb.load_rom(&idling(minimal_dual_rom()), "test.gbc")
            .unwrap();
        run_frames(&mut gb, 2);
        let raw = raw_frame(&gb);
        assert_ne!(
            raw,
            corrected(&raw),
            "test frame must change under correction"
        );
        assert_eq!(gb.screen_snapshot(), corrected(&raw));
    }

    #[test]
    fn test_color_correction_never_touches_black_and_white_output() {
        let mut gb = make_gameboy_with_color_correction(None);
        gb.load_rom(&idling(minimal_rom()), "test.gb").unwrap();
        run_frames(&mut gb, 2);
        assert_eq!(gb.screen_snapshot(), raw_frame(&gb));
    }

    #[test]
    fn test_color_correction_leaves_screen_crc_raw() {
        let mut gb = make_gameboy_with_color_correction(None);
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        run_frames(&mut gb, 2);
        let raw_crc = gb.gb.as_ref().unwrap().screen_crc32();
        assert_eq!(gb.screen_crc32(), raw_crc);
    }

    #[test]
    fn test_color_correction_follows_runtime_config_change() {
        let mut gb = make_gameboy();
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        run_frames(&mut gb, 2);
        gb.app_context()
            .borrow_mut()
            .config_mut()
            .gb
            .cgb_color_correction = true;
        let raw = raw_frame(&gb);
        assert_ne!(
            raw,
            corrected(&raw),
            "test frame must change under correction"
        );
        assert_eq!(gb.screen_snapshot(), corrected(&raw));
    }

    // ── F8: switching CGB colour correction ─────────────────────────────────

    #[test]
    fn test_toggle_cgb_color_correction_switches_a_cgb_game_both_ways() {
        let mut gb = make_gameboy();
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        run_frames(&mut gb, 2);
        let raw = raw_frame(&gb);

        assert_eq!(gb.toggle_cgb_color_correction(), Some(true));
        assert!(gb.cgb_color_correction());
        assert_eq!(gb.screen_snapshot(), corrected(&raw), "picture at once");

        assert_eq!(gb.toggle_cgb_color_correction(), Some(false));
        assert!(!gb.cgb_color_correction());
        assert_eq!(gb.screen_snapshot(), raw);
    }

    #[test]
    fn test_toggle_cgb_color_correction_starts_from_the_setting() {
        let mut gb = make_gameboy_with_color_correction(None);
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        assert_eq!(gb.toggle_cgb_color_correction(), Some(false));
    }

    #[test]
    fn test_toggle_cgb_color_correction_switches_under_gba_hardware() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Gba);
        gb.load_rom(&idling(minimal_dual_rom()), "test.gbc")
            .unwrap();
        assert_eq!(gb.toggle_cgb_color_correction(), Some(true));
    }

    #[test]
    fn test_toggle_cgb_color_correction_leaves_dmg_game_on_cgb_alone() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Cgb);
        gb.load_rom(&idling(minimal_rom()), "test.gb").unwrap();
        assert_eq!(gb.toggle_cgb_color_correction(), None);
        assert!(!gb.cgb_color_correction());
    }

    #[test]
    fn test_toggle_cgb_color_correction_leaves_dmg_hardware_alone() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Dmg);
        gb.load_rom(&idling(minimal_rom()), "test.gb").unwrap();
        assert_eq!(gb.toggle_cgb_color_correction(), None);
        assert!(!gb.cgb_color_correction());
    }

    #[test]
    fn test_toggle_cgb_color_correction_without_rom_does_nothing() {
        let mut gb = make_gameboy();
        assert_eq!(gb.toggle_cgb_color_correction(), None);
        assert!(!gb.cgb_color_correction());
    }

    #[test]
    fn test_cgb_color_correction_toast_uses_agreed_words() {
        assert_eq!(
            cgb_color_correction_toast_message(true),
            "Colors: GBC screen"
        );
        assert_eq!(cgb_color_correction_toast_message(false), "Colors: Raw");
    }

    // ── safety before ROM load ──────────────────────────────────────────────

    #[test]
    fn test_no_rom_run_tick_returns_zero() {
        let mut gb = make_gameboy();
        assert_eq!(gb.run_tick(), 0);
    }

    #[test]
    fn test_no_rom_is_frame_ready_returns_false() {
        let gb = make_gameboy();
        assert!(!gb.is_frame_ready());
    }

    #[test]
    fn test_no_rom_screen_snapshot_returns_correct_size() {
        let gb = make_gameboy();
        let snap = gb.screen_snapshot();
        assert_eq!(snap.len(), 160 * 144 * 3);
    }

    #[test]
    fn test_no_rom_get_joypad_button_states_returns_zero() {
        let gb = make_gameboy();
        assert_eq!(gb.get_joypad_button_states(), 0);
    }

    #[test]
    fn test_no_rom_set_button_does_not_panic() {
        let mut gb = make_gameboy();
        gb.set_button(0, true); // should not panic
    }

    #[test]
    fn test_no_rom_save_state_returns_err() {
        let gb = make_gameboy();
        assert!(gb.save_state_bytes().is_err());
    }

    #[test]
    fn test_no_rom_load_state_returns_err() {
        let mut gb = make_gameboy();
        assert!(gb.load_state_bytes(&[0u8; 4]).is_err());
    }

    // ── after ROM load ──────────────────────────────────────────────────────

    #[test]
    fn test_load_valid_rom_succeeds() {
        let mut gb = make_gameboy();
        assert!(gb.load_rom(&minimal_rom(), "test.gb").is_ok());
    }

    #[test]
    fn test_load_cgb_rom_succeeds() {
        let mut gb = make_gameboy();
        assert!(gb.load_rom(&minimal_cgb_rom(), "test.gbc").is_ok());
    }

    #[test]
    fn test_cgb_rom_run_tick_returns_nonzero_cycles() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        let cycles = gb.run_tick();
        assert!(cycles > 0, "expected non-zero cycles, got {cycles}");
    }

    #[test]
    fn test_cgb_rom_joypad_roundtrip() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        let mask: u8 = 0b0000_0001; // A pressed
        gb.set_joypad_button_states(mask);
        assert_eq!(gb.get_joypad_button_states(), mask);
    }

    #[test]
    fn test_cgb_rom_audio_sample_rate_does_not_panic() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        gb.set_audio_sample_rate(48_000.0);
    }

    #[test]
    fn test_load_invalid_rom_returns_err() {
        let mut gb = make_gameboy();
        assert!(gb.load_rom(&[0u8; 16], "bad.gb").is_err());
    }

    #[test]
    fn test_run_tick_after_load_returns_nonzero_cycles() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let cycles = gb.run_tick();
        assert!(cycles > 0, "expected non-zero cycles, got {cycles}");
    }

    #[test]
    fn test_set_get_joypad_button_states_roundtrip() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let mask: u8 = 0b0000_1001; // A + Start pressed
        gb.set_joypad_button_states(mask);
        assert_eq!(gb.get_joypad_button_states(), mask);
    }

    #[test]
    fn test_screen_constants() {
        assert_eq!(GameBoy::SCREEN_WIDTH, 160);
        assert_eq!(GameBoy::SCREEN_HEIGHT, 144);
    }

    #[test]
    fn test_reset_soft_after_load_does_not_panic() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        gb.reset(true); // should not panic
    }

    #[test]
    fn test_reset_hard_after_load_does_not_panic() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        gb.reset(false); // should not panic
    }

    #[test]
    fn test_app_context_returns_reference() {
        let gb = make_gameboy();
        let _ = gb.app_context(); // should not panic
    }

    // ── APU sample output ──────────────────────────────────────────────────

    #[test]
    fn test_sample_not_ready_before_rom_load() {
        let gb = make_gameboy();
        assert!(!gb.sample_ready());
    }

    #[test]
    fn test_get_sample_returns_none_before_rom_load() {
        let mut gb = make_gameboy();
        assert!(gb.get_sample().is_none());
    }

    #[test]
    fn test_sample_ready_after_ticks_with_rom() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        // Run 30 ticks; APU should produce at least one sample.
        for _ in 0..30 {
            gb.run_tick();
        }
        assert!(
            gb.sample_ready(),
            "sample must be ready after running 30 ticks"
        );
    }

    #[test]
    fn test_get_sample_consumes_one_queued_sample() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        for _ in 0..30 {
            gb.run_tick();
        }
        assert!(gb.sample_ready());
        assert!(gb.get_sample().is_some());
    }

    #[test]
    fn test_set_audio_sample_rate_does_not_panic() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        gb.set_audio_sample_rate(48_000.0);
    }

    // ── save / load state ──────────────────────────────────────────────────

    #[test]
    fn test_dmg_save_state_returns_ok_after_rom_load() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        for _ in 0..10 {
            gb.run_tick();
        }
        assert!(gb.save_state_bytes().is_ok());
    }

    #[test]
    fn test_cgb_save_state_returns_ok_after_rom_load() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        for _ in 0..10 {
            gb.run_tick();
        }
        assert!(gb.save_state_bytes().is_ok());
    }

    #[test]
    fn test_dmg_save_load_roundtrip() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        for _ in 0..10 {
            gb.run_tick();
        }
        let snap1 = gb.screen_crc32();
        let state = gb.save_state_bytes().unwrap();

        // Run more ticks to change state
        for _ in 0..50 {
            gb.run_tick();
        }

        // Restore and verify
        gb.load_state_bytes(&state).unwrap();
        assert_eq!(gb.screen_crc32(), snap1);
    }

    #[test]
    fn test_cgb_save_load_roundtrip() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        for _ in 0..10 {
            gb.run_tick();
        }
        let snap1 = gb.screen_crc32();
        let state = gb.save_state_bytes().unwrap();

        for _ in 0..50 {
            gb.run_tick();
        }

        gb.load_state_bytes(&state).unwrap();
        assert_eq!(gb.screen_crc32(), snap1);
    }

    #[test]
    fn test_load_state_clears_joypad_button_states() {
        // Regression: pressing a D-pad button, saving state, then loading that
        // state used to leave the button stuck pressed even with no key held.
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        // Press Up (button id 4) and save while it is held.
        gb.set_button(4, true); // Up
        assert_ne!(
            gb.get_joypad_button_states() & (1 << 4),
            0,
            "Up should be pressed before save"
        );
        let state = gb.save_state_bytes().unwrap();

        // Restore state — Up must not remain pressed.
        gb.load_state_bytes(&state).unwrap();

        assert_eq!(
            gb.get_joypad_button_states(),
            0,
            "All joypad buttons must be cleared after loading a save state"
        );
    }

    #[test]
    fn test_load_invalid_state_returns_err() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let result = gb.load_state_bytes(b"invalid json");
        assert!(result.is_err());
    }

    #[test]
    fn test_load_incompatible_version_returns_err() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        for _ in 0..5 {
            gb.run_tick();
        }
        let mut state = gb.save_state_bytes().unwrap();
        // Corrupt the version field in the JSON
        let json_str = String::from_utf8(state).unwrap();
        let corrupted = json_str.replacen(
            &format!("\"version\":{}", GB_SAVESTATE_VERSION),
            "\"version\":9999",
            1,
        );
        state = corrupted.into_bytes();
        let result = gb.load_state_bytes(&state);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("incompatible"));
    }

    #[test]
    fn test_state_path_with_rom_loaded() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "roms/test.gb").unwrap();
        let path = gb.state_path().expect("state_path should be Some");
        assert_eq!(path.to_str().unwrap(), "roms/test.state");
    }

    #[test]
    fn test_state_path_without_rom_loaded() {
        let gb = make_gameboy();
        assert!(gb.state_path().is_none());
    }

    #[test]
    fn test_load_dmg_state_into_cgb_returns_err() {
        let mut dmg_gb = make_gameboy();
        dmg_gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        for _ in 0..10 {
            dmg_gb.run_tick();
        }
        let dmg_state = dmg_gb.save_state_bytes().unwrap();

        let mut cgb_gb = make_gameboy();
        cgb_gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        let result = cgb_gb.load_state_bytes(&dmg_state);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("bus type mismatch"));
    }

    #[test]
    fn test_load_cgb_state_into_dmg_returns_err() {
        let mut cgb_gb = make_gameboy();
        cgb_gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        for _ in 0..10 {
            cgb_gb.run_tick();
        }
        let cgb_state = cgb_gb.save_state_bytes().unwrap();

        let mut dmg_gb = make_gameboy();
        dmg_gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let result = dmg_gb.load_state_bytes(&cgb_state);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("bus type mismatch"));
    }

    // ── The hardware chosen at run time (web: "Game Boy games run on") ────

    fn choose_hardware(gb: &GameBoy, hardware: Option<GbHardware>) {
        gb.app_context().borrow_mut().config_mut().gb.hardware = hardware;
    }

    #[test]
    fn test_reset_after_the_hardware_changes_starts_an_original_game_on_the_new_console() {
        let mut gb = loaded(make_gameboy(), &minimal_rom());
        assert!(!gb.is_cgb_mode());

        choose_hardware(&gb, Some(GbHardware::Cgb));
        assert!(!gb.is_cgb_mode(), "the running game is not interrupted");
        gb.reset(true);
        assert!(gb.is_cgb_mode());

        choose_hardware(&gb, None);
        gb.reset(false);
        assert!(!gb.is_cgb_mode());
    }

    #[test]
    fn test_reset_that_switches_console_keeps_battery_ram() {
        let mut gb = loaded(make_gameboy(), &mbc5_battery_rom());
        let mut ram = gb.cart_ram_snapshot();
        ram[0] = 0x5A;
        ram[0x1FFF] = 0xA5;
        gb.gb.as_mut().unwrap().restore_cart_ram(&ram);

        choose_hardware(&gb, Some(GbHardware::Cgb));
        gb.reset(true);
        assert!(gb.is_cgb_mode());
        assert_eq!(gb.cart_ram_snapshot(), ram);
    }

    #[test]
    fn test_reset_that_switches_console_keeps_the_audio_sample_rate() {
        let mut gb = loaded(make_gameboy(), &minimal_rom());
        gb.set_audio_sample_rate(48_000.0);
        choose_hardware(&gb, Some(GbHardware::Cgb));
        gb.reset(true);
        assert!(gb.is_cgb_mode());
        assert_eq!(gb.gb.as_ref().unwrap().audio_sample_rate(), 48_000.0);
        choose_hardware(&gb, None);
        gb.reset(true);
        assert_eq!(gb.gb.as_ref().unwrap().audio_sample_rate(), 48_000.0);
    }

    #[test]
    fn test_reset_that_switches_console_starts_from_that_consoles_starting_palette() {
        let mut gb = loaded(make_gameboy(), &minimal_rom());
        gb.cycle_palette(); // DMG Green
        choose_hardware(&gb, Some(GbHardware::Cgb));
        gb.reset(true);
        assert_eq!(gb.gbc_palette(), GbcPalette::Auto);
        gb.cycle_gbc_palette(); // Brown
        choose_hardware(&gb, None);
        gb.reset(true);
        assert_eq!(gb.palette(), GbPalette::Grey, "as when the game starts");
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Grey.shades()));
        choose_hardware(&gb, Some(GbHardware::Cgb));
        gb.reset(true);
        assert_eq!(gb.gbc_palette(), GbcPalette::Auto);
    }

    #[test]
    fn test_reset_onto_game_boy_under_the_lcd_filter_starts_in_dmg_green() {
        let mut gb = loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom());
        gb.start_lcd_filter(true);
        assert_eq!(gb.palette(), GbPalette::Grey, "no shade palette on the GBC");
        choose_hardware(&gb, None);
        gb.reset(true);
        assert_eq!(gb.palette(), GbPalette::DmgGreen, "as when the game starts");
        assert_eq!(
            gb.lcd_filter_colors(),
            GbPalette::DmgGreen.lcd_filter_colors()
        );
        choose_hardware(&gb, Some(GbHardware::Cgb));
        gb.reset(true);
        assert_eq!(
            gb.lcd_filter_colors(),
            crate::gb::ppu::dmg_palette::CLASSIC_LCD_FILTER_COLORS,
            "the filter on the GBC as for colour games"
        );
    }

    #[test]
    fn test_reset_on_the_same_console_keeps_the_palette() {
        let mut gb = loaded(make_gameboy(), &minimal_rom());
        gb.cycle_palette(); // DMG Green
        gb.reset(true);
        assert_eq!(gb.palette(), GbPalette::DmgGreen);
    }

    #[test]
    fn test_colour_game_ignores_the_hardware_change_on_reset() {
        for rom in [minimal_cgb_rom(), minimal_dual_rom()] {
            let mut gb = loaded(make_gameboy(), &rom);
            choose_hardware(&gb, Some(GbHardware::Cgb));
            gb.reset(true);
            assert!(gb.is_cgb_mode());
            choose_hardware(&gb, None);
            gb.reset(false);
            assert!(gb.is_cgb_mode());
        }
    }

    #[test]
    fn test_is_original_game() {
        assert!(!make_gameboy().is_original_game());
        assert!(loaded(make_gameboy(), &minimal_rom()).is_original_game());
        assert!(
            loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom()).is_original_game()
        );
        assert!(!loaded(make_gameboy(), &minimal_dual_rom()).is_original_game());
        assert!(!loaded(make_gameboy(), &minimal_cgb_rom()).is_original_game());
    }

    #[test]
    fn test_load_state_as_saved_switches_to_the_saved_console() {
        let mut gb = loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom());
        run_frames(&mut gb, 1);
        let cgb_state = gb.save_state_bytes().unwrap();

        choose_hardware(&gb, None);
        gb.reset(true);
        assert!(!gb.is_cgb_mode());
        run_frames(&mut gb, 1);
        let dmg_state = gb.save_state_bytes().unwrap();

        gb.load_state_bytes_as_saved(&cgb_state).unwrap();
        assert!(gb.is_cgb_mode());
        assert_eq!(saved_cpu_and_wram(&gb), state_cpu_and_wram(&cgb_state));

        gb.load_state_bytes_as_saved(&dmg_state).unwrap();
        assert!(!gb.is_cgb_mode());
        assert_eq!(saved_cpu_and_wram(&gb), state_cpu_and_wram(&dmg_state));
    }

    /// The CPU and work RAM of a state (a DMG state does not round-trip
    /// byte for byte: some PPU fetcher fields are recomputed on load).
    fn state_cpu_and_wram(bytes: &[u8]) -> (String, Vec<u8>) {
        let state = GbSaveState::from_bytes(bytes).unwrap();
        (format!("{:?}", state.cpu), state.bus.wram.to_vec())
    }

    fn saved_cpu_and_wram(gb: &GameBoy) -> (String, Vec<u8>) {
        state_cpu_and_wram(&gb.save_state_bytes().unwrap())
    }

    #[test]
    fn test_load_state_as_saved_across_consoles_keeps_the_palettes_as_a_same_console_load_does() {
        let mut dmg_gb = loaded(make_gameboy(), &minimal_rom());
        let dmg_state = dmg_gb.save_state_bytes().unwrap();
        dmg_gb.run_tick();

        let mut gb = loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom());
        gb.cycle_gbc_palette(); // Brown
        gb.load_state_bytes_as_saved(&dmg_state).unwrap();
        assert!(!gb.is_cgb_mode());
        assert_eq!(gb.gbc_palette(), GbcPalette::Brown);
        assert_eq!(gb.palette(), GbPalette::Grey);
    }

    #[test]
    fn test_load_state_as_saved_refuses_a_dmg_state_for_a_cgb_only_game() {
        let mut dmg_gb = loaded(make_gameboy(), &minimal_rom());
        let dmg_state = dmg_gb.save_state_bytes().unwrap();
        dmg_gb.run_tick();

        let mut gb = loaded(make_gameboy(), &minimal_cgb_rom());
        let result = gb.load_state_bytes_as_saved(&dmg_state);
        assert!(result.unwrap_err().contains("bus type mismatch"));
        assert!(gb.is_cgb_mode());
    }

    #[test]
    fn test_load_state_as_saved_with_garbage_leaves_the_console() {
        let mut gb = loaded(make_gameboy(), &minimal_rom());
        assert!(gb.load_state_bytes_as_saved(b"not a state").is_err());
        assert!(!gb.is_cgb_mode());
        assert!(gb.is_original_game());
    }

    // ── Emulator trait port-1 tests (autorun recording/playback) ──────────
    // These tests verify that the Emulator trait's port-1 interface works for
    // the Game Boy. The autorun system uses port 1 for player 1, so the GB
    // must expose its single joypad on both port 0 (keyboard) and port 1
    // (autorun convention).

    #[test]
    fn test_emulator_trait_port1_reads_buttons_set_via_port0() {
        // Simulates: keyboard sets buttons via port 0; autorun recording reads
        // them via port 1.  Before the fix, port 1 always returned 0.
        use crate::platform::emulator::Emulator;
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let emu: &mut dyn Emulator = &mut gb;

        let state: u8 = 0b0000_1001; // A + Start pressed
        // Keyboard handler sets buttons via port 0
        emu.set_joypad_button_states(0, state);
        // Autorun recording reads via port 1
        assert_eq!(
            emu.get_joypad_button_states(1),
            state,
            "port 1 must reflect buttons set via port 0 (keyboard)"
        );
    }

    #[test]
    fn test_emulator_trait_port1_set_joypad_states_applied_to_gb() {
        // Simulates: autorun playback writes buttons via port 1; verify that
        // the GB joypad state is actually updated.  Before the fix, port 1
        // was silently ignored and the joypad stayed at 0.
        use crate::platform::emulator::Emulator;
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let emu: &mut dyn Emulator = &mut gb;

        let state: u8 = 0b0100_0010; // B + Left pressed
        // Autorun playback writes via port 1
        emu.set_joypad_button_states(1, state);
        // Verify via port 0 (keyboard read) and port 1 (autorun read)
        assert_eq!(
            emu.get_joypad_button_states(0),
            state,
            "port 0 must reflect buttons set via port 1 (autorun playback)"
        );
        assert_eq!(
            emu.get_joypad_button_states(1),
            state,
            "port 1 must reflect buttons set via port 1 (autorun playback)"
        );
    }

    #[test]
    fn test_emulator_trait_port2_returns_zero_for_gb() {
        // GB has no second controller; port 2 must always return 0.
        use crate::platform::emulator::Emulator;
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let emu: &mut dyn Emulator = &mut gb;

        emu.set_joypad_button_states(2, 0xFF);
        assert_eq!(
            emu.get_joypad_button_states(2),
            0,
            "port 2 must return 0 for GB (no second controller)"
        );
    }

    #[test]
    fn test_emulator_trait_port1_set_button_applied_to_gb() {
        // Verify individual button via port 1 is also applied correctly.
        use crate::platform::emulator::Emulator;
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        let emu: &mut dyn Emulator = &mut gb;

        // Press A (button id 0) via port 1
        emu.set_button(1, 0, true);
        assert_ne!(
            emu.get_joypad_button_states(1),
            0,
            "setting a button via port 1 must update the GB joypad"
        );
    }

    #[test]
    fn test_gb_allowed_shaders_includes_expected_presets() {
        use crate::platform::emulator::Emulator;
        let gb = make_gameboy();
        let shaders = gb.allowed_shaders();
        assert_eq!(shaders, crate::filter_names!(crate::platform::shaders::GB));
        assert!(
            shaders.contains(&"none"),
            "GB must allow the 'none' (stock) shader"
        );
        assert!(shaders.contains(&"dmg"), "GB must allow the 'dmg' shader");
        assert!(
            !shaders.contains(&"crt"),
            "GB must NOT allow the 'crt' shader"
        );
        assert!(
            !shaders.contains(&"ntsc"),
            "GB must NOT allow the 'ntsc' shader"
        );
        assert!(
            !shaders.contains(&"pal"),
            "GB must NOT allow the 'pal' shader"
        );
        assert!(
            !shaders.contains(&"smooth"),
            "GB must NOT allow the 'smooth' shader"
        );
    }

    // ── gb-hardware mode selection tests ───────────────────────────────────

    #[test]
    fn test_dmg_rom_with_no_hardware_option_uses_dmg_bus() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Dmg(_))));
    }

    #[test]
    fn test_dual_rom_with_no_hardware_option_uses_cgb_bus() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_dual_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_cgb_only_rom_with_no_hardware_option_uses_cgb_bus() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_dmg_rom_with_dmg_hardware_uses_dmg_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Dmg);
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Dmg(_))));
    }

    #[test]
    fn test_dual_rom_with_dmg_hardware_uses_dmg_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Dmg);
        gb.load_rom(&minimal_dual_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Dmg(_))));
    }

    #[test]
    fn test_cgb_only_rom_with_dmg_hardware_returns_error() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Dmg);
        let result = gb.load_rom(&minimal_cgb_rom(), "test.gbc");
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("CGB-only"));
        assert!(err_msg.contains("--gb-hardware cgb"));
    }

    #[test]
    fn test_dmg_rom_with_cgb_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Cgb);
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_dual_rom_with_cgb_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Cgb);
        gb.load_rom(&minimal_dual_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_cgb_only_rom_with_cgb_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Cgb);
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_dmg_rom_with_gba_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Gba);
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_dual_rom_with_gba_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Gba);
        gb.load_rom(&minimal_dual_rom(), "test.gb").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    #[test]
    fn test_cgb_only_rom_with_gba_hardware_uses_cgb_bus() {
        let mut gb = make_gameboy_with_hardware(GbHardware::Gba);
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        assert!(matches!(gb.gb, Some(GbConsole::Cgb(_))));
    }

    // ── Debugger wrapper tests ──────────────────────────────────────────────

    #[cfg(feature = "native")]
    #[test]
    fn test_create_debugger_snapshot_with_no_rom_returns_default() {
        let gb = make_gameboy();
        let mut view_state = crate::gb::debugging::GbDebuggerViewState::default();

        let snapshot = gb.create_debugger_snapshot(&mut view_state);

        // Should return default snapshot with zeroed CPU regs
        assert_eq!(snapshot.cpu_regs.pc, 0);
        assert_eq!(snapshot.cpu_regs.sp, 0);
        assert_eq!(snapshot.wram_hexdump_base, 0xC000);
        assert_eq!(snapshot.vram_hexdump_base, 0x8000);
        // Hexdump bytes should be allocated but zeroed
        assert_eq!(snapshot.wram_hexdump_bytes.len(), 256);
        assert_eq!(snapshot.vram_hexdump_bytes.len(), 256);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_create_debugger_snapshot_with_rom_captures_state() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        // Run a few cycles to get non-zero state
        for _ in 0..10 {
            gb.run_tick();
        }

        let mut view_state = crate::gb::debugging::GbDebuggerViewState::default();
        let snapshot = gb.create_debugger_snapshot(&mut view_state);

        // Should have captured actual emulator state
        // PC should have advanced from boot (or be at a valid address)
        assert!(snapshot.cpu_regs.pc > 0 || snapshot.cpu_regs.cycles > 0);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_create_ppu_viewer_snapshot_with_no_rom_returns_defaults() {
        let gb = make_gameboy();

        let snapshot = gb.create_ppu_viewer_snapshot();

        // Should return default snapshot with zeroed VRAM
        assert_eq!(snapshot.vram, [0; 0x2000]);
        assert_eq!(snapshot.vram_bank1, [0; 0x2000]);
        assert_eq!(snapshot.oam, [0; 0xA0]);
        assert_eq!(snapshot.lcdc, 0);
        assert!(!snapshot.cgb_mode);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_create_ppu_viewer_snapshot_with_rom_captures_ppu_state() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        // Run to get some PPU state
        for _ in 0..100 {
            gb.run_tick();
        }

        let snapshot = gb.create_ppu_viewer_snapshot();

        // Should have created snapshot successfully
        // Check that we got valid arrays (not just the check would be that they're allocated)
        assert_eq!(snapshot.vram.len(), 0x2000);
        assert_eq!(snapshot.oam.len(), 0xA0);
        // cgb_mode should match the ROM type (DMG in this case)
        assert!(!snapshot.cgb_mode);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_is_cgb_mode_with_no_rom_returns_false() {
        let gb = make_gameboy();
        assert!(!gb.is_cgb_mode());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_is_cgb_mode_with_dmg_rom_returns_false() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();
        assert!(!gb.is_cgb_mode());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_is_cgb_mode_with_cgb_rom_returns_true() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_cgb_rom(), "test.gbc").unwrap();
        assert!(gb.is_cgb_mode());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_toggle_debugger_with_controller_opens_when_closed() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], false);
        assert!(!controller.is_debugger_open());

        gb.toggle_debugger_with_controller(&mut controller);

        assert!(controller.is_debugger_open());
        assert!(controller.is_paused());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_toggle_debugger_with_controller_closes_when_open() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], true);
        assert!(controller.is_debugger_open());

        gb.toggle_debugger_with_controller(&mut controller);

        assert!(!controller.is_debugger_open());
        assert!(!controller.is_paused());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_toggle_debugger_with_no_rom_does_not_panic() {
        let mut gb = make_gameboy();
        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], false);

        // Should not panic even without ROM loaded
        gb.toggle_debugger_with_controller(&mut controller);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_step_into_with_controller_advances_instruction() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], true);

        let mut view_state = crate::gb::debugging::GbDebuggerViewState::default();
        let snapshot_before = gb.create_debugger_snapshot(&mut view_state);
        let pc_before = snapshot_before.cpu_regs.pc;

        gb.step_into_with_controller(&mut controller);

        let snapshot_after = gb.create_debugger_snapshot(&mut view_state);
        let pc_after = snapshot_after.cpu_regs.pc;

        // PC should have advanced by at least 1
        assert!(
            pc_after != pc_before
                || snapshot_after.cpu_regs.cycles > snapshot_before.cpu_regs.cycles
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_step_over_with_controller_executes_instruction() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], true);

        let mut view_state = crate::gb::debugging::GbDebuggerViewState::default();
        let snapshot_before = gb.create_debugger_snapshot(&mut view_state);
        let cycles_before = snapshot_before.cpu_regs.cycles;

        gb.step_over_with_controller(&mut controller);

        let snapshot_after = gb.create_debugger_snapshot(&mut view_state);
        let cycles_after = snapshot_after.cpu_regs.cycles;

        // Cycles should have progressed
        assert!(cycles_after > cycles_before);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_step_into_advances_execution() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], true);

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            step_into: true,
            ..Default::default()
        };

        let mut view_state = crate::gb::debugging::GbDebuggerViewState::default();
        let cycles_before = gb.create_debugger_snapshot(&mut view_state).cpu_regs.cycles;

        gb.apply_ui_action_with_controller(&mut controller, action);

        let cycles_after = gb.create_debugger_snapshot(&mut view_state).cpu_regs.cycles;

        // Should have stepped
        assert!(cycles_after > cycles_before);
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_continue_unpauses_execution() {
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], true);
        assert!(controller.is_paused());

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            continue_run: true,
            ..Default::default()
        };

        gb.apply_ui_action_with_controller(&mut controller, action);

        // Should be unpaused after continue
        assert!(!controller.is_paused());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_wrapper_methods_with_no_rom_do_not_panic() {
        let mut gb = make_gameboy();
        let mut controller = crate::gb::debugging::control::GbDebuggerController::new(&[], false);

        // All methods should handle no-ROM case gracefully
        gb.toggle_debugger_with_controller(&mut controller);
        gb.step_into_with_controller(&mut controller);
        gb.step_over_with_controller(&mut controller);

        let action = crate::gb::debugging::ui::GbDebuggerUiAction::default();
        gb.apply_ui_action_with_controller(&mut controller, action);

        // If we got here without panicking, test passes
    }

    // ── Save RAM persistence ─────────────────────────────────────────────────

    #[test]
    fn test_has_battery_returns_true_for_mbc5_battery_cart() {
        // Given: a GameBoy loaded with an MBC5+RAM+BATTERY ROM
        let mut gb = make_gameboy();
        gb.load_rom(&mbc5_battery_rom(), "test.gb").unwrap();

        // Then: has_battery reports true
        assert!(
            gb.has_battery(),
            "MBC5+RAM+BATTERY cart should report has_battery=true"
        );
    }

    #[test]
    fn test_has_battery_returns_false_for_rom_only_cart() {
        // Given: a GameBoy loaded with a ROM-only cartridge (no battery)
        let mut gb = make_gameboy();
        gb.load_rom(&minimal_rom(), "test.gb").unwrap();

        // Then: has_battery reports false
        assert!(
            !gb.has_battery(),
            "ROM-only cart should report has_battery=false"
        );
    }

    #[test]
    fn test_save_ram_writes_sav_file_for_battery_cart() {
        // Given: a GameBoy with MBC5+RAM+BATTERY ROM loaded from a temp dir
        let dir = tempfile::tempdir().unwrap();
        let rom_path = dir.path().join("test_battery.gb");
        let sav_path = dir.path().join("test_battery.sav");
        std::fs::write(&rom_path, mbc5_battery_rom()).unwrap();

        let mut gb = make_gameboy();
        gb.load_rom(
            &std::fs::read(&rom_path).unwrap(),
            rom_path.to_str().unwrap(),
        )
        .unwrap();

        // When: save_ram is called
        let result = gb.save_ram();

        // Then: succeeds and .sav file exists
        assert!(result.is_ok(), "save_ram should succeed");
        assert!(sav_path.exists(), ".sav file should be created");
    }

    #[test]
    fn test_load_rom_restores_sav_file_for_battery_cart() {
        // Given: a .sav file with known data exists alongside the ROM
        let dir = tempfile::tempdir().unwrap();
        let rom_path = dir.path().join("test_battery.gb");
        let sav_path = dir.path().join("test_battery.sav");

        // Write a ROM and a .sav file with recognizable pattern
        std::fs::write(&rom_path, mbc5_battery_rom()).unwrap();
        let mut save_data = vec![0u8; 8 * 1024]; // 8 KB matching the cart RAM size
        save_data[0] = 0xAA;
        save_data[1] = 0xBB;
        save_data[42] = 0xCC;
        std::fs::write(&sav_path, &save_data).unwrap();

        // When: load_rom is called with the ROM path
        let mut gb = make_gameboy();
        gb.load_rom(
            &std::fs::read(&rom_path).unwrap(),
            rom_path.to_str().unwrap(),
        )
        .unwrap();

        // Then: cart RAM should contain the saved data
        let ram_snapshot = gb.cart_ram_snapshot();
        assert_eq!(ram_snapshot[0], 0xAA, "save data byte 0 should be restored");
        assert_eq!(ram_snapshot[1], 0xBB, "save data byte 1 should be restored");
        assert_eq!(
            ram_snapshot[42], 0xCC,
            "save data byte 42 should be restored"
        );
    }

    // ── shade palette (gb-palette / F8) ─────────────────────────────────────

    use crate::gb::ppu::GbPalette;

    fn make_gameboy_with_palette(palette: Option<GbPalette>) -> GameBoy {
        let mut config = Config::default();
        config.gb.palette = palette;
        let app_context = AppContext::new_with_config(config).into_shared();
        GameBoy::new(app_context)
    }

    fn loaded(mut gb: GameBoy, rom: &[u8]) -> GameBoy {
        gb.load_rom(rom, "test.gb").unwrap();
        gb
    }

    #[test]
    fn test_dmg_game_starts_grey_when_no_palette_is_configured() {
        let gb = loaded(make_gameboy_with_palette(None), &minimal_rom());
        assert_eq!(gb.palette(), GbPalette::Grey);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Grey.shades()));
    }

    #[test]
    fn test_dmg_game_starts_in_the_configured_palette() {
        let gb = loaded(
            make_gameboy_with_palette(Some(GbPalette::Pocket)),
            &minimal_rom(),
        );
        assert!(gb.is_dmg());
        assert_eq!(gb.palette(), GbPalette::Pocket);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Pocket.shades()));
    }

    #[test]
    fn test_palette_survives_hard_reset_and_state_load() {
        let mut gb = loaded(
            make_gameboy_with_palette(Some(GbPalette::Light)),
            &minimal_rom(),
        );
        let state = gb.save_state_bytes().unwrap();
        gb.reset(false);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Light.shades()));
        gb.load_state_bytes(&state).unwrap();
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Light.shades()));
    }

    #[test]
    fn test_cycle_palette_advances_wraps_and_redraws() {
        let mut gb = loaded(make_gameboy_with_palette(None), &minimal_rom());
        assert_eq!(gb.cycle_palette(), Some(GbPalette::DmgGreen));
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::DmgGreen.shades()));
        assert_eq!(gb.cycle_palette(), Some(GbPalette::Pocket));
        assert_eq!(gb.cycle_palette(), Some(GbPalette::Light));
        assert_eq!(gb.cycle_palette(), Some(GbPalette::Grey));
    }

    #[test]
    fn test_cycle_palette_does_nothing_in_a_cgb_game() {
        let mut gb = loaded(make_gameboy_with_palette(None), &minimal_cgb_rom());
        assert!(!gb.is_dmg());
        assert_eq!(gb.cycle_palette(), None);
        assert_eq!(gb.palette(), GbPalette::Grey);
    }

    #[test]
    fn test_cycle_palette_does_nothing_for_a_dmg_game_on_cgb_hardware() {
        let mut gb = loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom());
        assert_eq!(gb.cycle_palette(), None);
    }

    #[test]
    fn test_cycle_palette_without_a_rom_does_nothing() {
        let mut gb = make_gameboy();
        assert_eq!(gb.cycle_palette(), None);
    }

    // ── F8: one action per game, returning the corner message ───────────────

    #[test]
    fn test_f8_action_in_a_dmg_game_cycles_the_shades() {
        let mut gb = loaded(make_gameboy_with_palette(None), &minimal_rom());
        assert_eq!(gb.f8_action().as_deref(), Some("Palette: DMG Green"));
        assert_eq!(gb.palette(), GbPalette::DmgGreen);
    }

    #[test]
    fn test_f8_action_in_a_dmg_game_on_cgb_hardware_cycles_the_colourisation() {
        let mut gb = loaded(make_gameboy_with_hardware(GbHardware::Cgb), &minimal_rom());
        assert_eq!(gb.f8_action().as_deref(), Some("Palette: Brown"));
        assert!(!gb.cgb_color_correction(), "correction is left alone");
    }

    #[test]
    fn test_f8_action_in_a_colour_game_switches_the_correction() {
        let mut gb = make_gameboy();
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        assert_eq!(gb.f8_action().as_deref(), Some("Colors: GBC screen"));
        assert!(gb.cgb_color_correction());
        assert_eq!(gb.f8_action().as_deref(), Some("Colors: Raw"));
        assert!(!gb.cgb_color_correction());
    }

    #[test]
    fn test_f8_action_without_a_rom_does_nothing() {
        let mut gb = make_gameboy();
        assert_eq!(gb.f8_action(), None);
    }

    #[test]
    fn test_color_correction_label_names_the_state_in_the_toast_words() {
        let mut gb = make_gameboy();
        gb.load_rom(&idling(minimal_cgb_rom()), "test.gbc").unwrap();
        assert_eq!(gb.color_correction_label(), "Colors: Raw");
        gb.toggle_cgb_color_correction();
        assert_eq!(gb.color_correction_label(), "Colors: GBC screen");
    }

    #[test]
    fn test_lcd_filter_gets_grey_input_and_keeps_the_chosen_palette() {
        let mut gb = loaded(
            make_gameboy_with_palette(Some(GbPalette::Pocket)),
            &minimal_rom(),
        );
        gb.set_lcd_filter_active(true);
        assert_eq!(gb.palette(), GbPalette::Pocket);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Grey.shades()));
        gb.reset(false);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Grey.shades()));
        gb.set_lcd_filter_active(false);
        assert_eq!(gb.drawn_dmg_shades(), Some(GbPalette::Pocket.shades()));
    }

    #[test]
    fn test_lcd_filter_start_picks_dmg_green_only_when_nothing_is_configured() {
        let mut unconfigured = loaded(make_gameboy_with_palette(None), &minimal_rom());
        unconfigured.start_lcd_filter(true);
        assert_eq!(unconfigured.palette(), GbPalette::DmgGreen);

        let mut configured = loaded(
            make_gameboy_with_palette(Some(GbPalette::Grey)),
            &minimal_rom(),
        );
        configured.start_lcd_filter(true);
        assert_eq!(configured.palette(), GbPalette::Grey);

        let mut no_filter = loaded(make_gameboy_with_palette(None), &minimal_rom());
        no_filter.start_lcd_filter(false);
        assert_eq!(no_filter.palette(), GbPalette::Grey);
        assert_eq!(no_filter.drawn_dmg_shades(), Some(GbPalette::Grey.shades()));
    }

    #[test]
    fn test_lcd_filter_colours_follow_the_palette_in_a_dmg_game() {
        let mut gb = loaded(
            make_gameboy_with_palette(Some(GbPalette::Pocket)),
            &minimal_rom(),
        );
        gb.start_lcd_filter(true);
        assert_eq!(
            gb.lcd_filter_colors(),
            GbPalette::Pocket.lcd_filter_colors()
        );
    }

    #[test]
    fn test_lcd_filter_keeps_its_classic_colours_in_a_cgb_game() {
        let mut gb = loaded(
            make_gameboy_with_palette(Some(GbPalette::Light)),
            &minimal_cgb_rom(),
        );
        gb.start_lcd_filter(true);
        assert_eq!(
            gb.lcd_filter_colors(),
            crate::gb::ppu::dmg_palette::CLASSIC_LCD_FILTER_COLORS
        );
        let mut unconfigured = loaded(make_gameboy_with_palette(None), &minimal_cgb_rom());
        unconfigured.start_lcd_filter(true);
        assert_eq!(unconfigured.palette(), GbPalette::Grey);
        assert_eq!(
            unconfigured.lcd_filter_colors(),
            crate::gb::ppu::dmg_palette::CLASSIC_LCD_FILTER_COLORS
        );
    }

    // ── gbc-palette (DMG game on Game Boy Color hardware / F8) ─────────────

    use crate::gb::compat_palettes::{self, GbcPalette};

    fn make_cgb_gameboy_with_gbc_palette(palette: GbcPalette) -> GameBoy {
        let mut config = Config::default();
        config.gb.hardware = Some(GbHardware::Cgb);
        config.gb.gbc_palette = palette;
        let app_context = AppContext::new_with_config(config).into_shared();
        GameBoy::new(app_context)
    }

    fn bg0_of(palette: GbcPalette) -> [u16; 4] {
        compat_palettes::get_palette_colors_by_id(palette.combination_id().unwrap()).bg0
    }

    #[test]
    fn test_gbc_palette_from_config_colours_the_dmg_game_from_the_start() {
        let gb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Red),
            &minimal_rom(),
        );
        assert_eq!(gb.gbc_palette(), GbcPalette::Red);
        assert_eq!(gb.drawn_compat_bg0(), Some(bg0_of(GbcPalette::Red)));
    }

    #[test]
    fn test_gbc_palette_survives_hard_reset_and_state_load() {
        let mut gb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Auto),
            &minimal_rom(),
        );
        let state = gb.save_state_bytes().unwrap();
        gb.cycle_gbc_palette(); // Brown
        gb.reset(false);
        assert_eq!(gb.drawn_compat_bg0(), Some(bg0_of(GbcPalette::Brown)));
        gb.load_state_bytes(&state).unwrap();
        assert_eq!(gb.drawn_compat_bg0(), Some(bg0_of(GbcPalette::Brown)));
    }

    #[test]
    fn test_state_saved_under_a_chosen_palette_loads_in_auto_when_auto_is_chosen() {
        let mut gb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Auto),
            &minimal_rom(),
        );
        let auto = gb.drawn_compat_bg0();
        for _ in 0..2 {
            gb.cycle_gbc_palette(); // Brown, Red
        }
        let red_state = gb.save_state_bytes().unwrap();
        for _ in 0..11 {
            gb.cycle_gbc_palette(); // … Reverse, Auto
        }
        assert_eq!(gb.gbc_palette(), GbcPalette::Auto);
        gb.load_state_bytes(&red_state).unwrap();
        assert_eq!(gb.drawn_compat_bg0(), auto);
    }

    #[test]
    fn test_cycle_gbc_palette_toasts_wraps_to_auto_and_redraws() {
        let mut gb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Auto),
            &minimal_rom(),
        );
        let auto = gb.drawn_compat_bg0();
        assert_eq!(gb.cycle_gbc_palette().as_deref(), Some("Palette: Brown"));
        assert_eq!(gb.drawn_compat_bg0(), Some(bg0_of(GbcPalette::Brown)));
        for _ in 0..11 {
            gb.cycle_gbc_palette();
        }
        assert_eq!(gb.gbc_palette(), GbcPalette::Reverse);
        // The all-zero title is unknown, so Auto picks Dark Green.
        assert_eq!(
            gb.cycle_gbc_palette().as_deref(),
            Some("Palette: Auto (Dark Green)")
        );
        assert_eq!(gb.drawn_compat_bg0(), auto);
    }

    #[test]
    fn test_cycle_gbc_palette_does_nothing_outside_a_colourised_dmg_game() {
        // A DMG game on DMG hardware: nr-630's shade palette owns F8.
        let mut dmg = loaded(make_gameboy_with_palette(None), &minimal_rom());
        assert_eq!(dmg.cycle_gbc_palette(), None);
        // A Game Boy Color game.
        let mut cgb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Red),
            &minimal_dual_rom(),
        );
        assert_eq!(cgb.cycle_gbc_palette(), None);
        assert_eq!(cgb.gbc_palette(), GbcPalette::Red);
    }

    // ── palette_label (the web's Palette button) ────────────────────────────

    #[test]
    fn test_palette_label_names_the_shade_palette_as_the_toast_does() {
        let mut gb = loaded(make_gameboy_with_palette(None), &minimal_rom());
        assert_eq!(gb.palette_label().as_deref(), Some("Palette: Grey"));
        gb.cycle_palette();
        assert_eq!(gb.palette_label().as_deref(), Some("Palette: DMG Green"));
    }

    #[test]
    fn test_palette_label_follows_the_lcd_filter_start() {
        let mut gb = loaded(make_gameboy_with_palette(None), &minimal_rom());
        gb.start_lcd_filter(true);
        assert_eq!(gb.palette_label().as_deref(), Some("Palette: DMG Green"));
    }

    #[test]
    fn test_palette_label_names_the_colourisation_of_a_dmg_game_on_cgb_hardware() {
        let mut gb = loaded(
            make_cgb_gameboy_with_gbc_palette(GbcPalette::Auto),
            &minimal_rom(),
        );
        assert_eq!(
            gb.palette_label().as_deref(),
            Some("Palette: Auto (Dark Green)")
        );
        let toast = gb.cycle_gbc_palette();
        assert_eq!(gb.palette_label(), toast);
    }

    #[test]
    fn test_palette_label_is_none_where_f8_does_nothing() {
        assert_eq!(make_gameboy().palette_label(), None);
        let cgb = loaded(make_gameboy_with_palette(None), &minimal_cgb_rom());
        assert_eq!(cgb.palette_label(), None);
    }
}
