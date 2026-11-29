//! SNES input (controller) handling.
//!
//! This module implements the SNES controller ports and the standard 12-button
//! joypad, wired through both access methods documented by fullsnes
//! ("SNES Controllers I/O Ports"):
//!
//! - **Manual serial read** via `$4016`/`$4017` (JOYSER0/1) with the `$4016`
//!   bit-0 strobe ([`InputPorts::write_joywr`]).
//! - **Automatic reading** into `$4218`-`$421F` (JOY1-JOY4), enabled by
//!   `$4200` bit 0 and reported busy via `$4212` bit 0.
//!
//! The bus owns a single [`InputPorts`] and routes the relevant registers to
//! it; the two access methods share each controller's internal shift register
//! so the documented "manual read during auto-joypad corrupts state" behaviour
//! falls out naturally.

mod mouse_controller;
mod mouse_games;
pub mod mouse_motion;
mod multitap;
mod standard_controller;
mod super_scope;
mod super_scope_games;

use serde::{Deserialize, Serialize};

pub use mouse_controller::MouseController;
pub use mouse_games::is_snes_mouse_game;
pub use multitap::{Multitap, MultitapState};
pub use standard_controller::StandardController;
pub use super_scope::SuperScopeController;
pub use super_scope_games::is_super_scope_game;

/// The peripheral a recognised game is played with, plugged in for it when it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePeripheral {
    /// Nothing special: the configured devices.
    None,
    /// A Super Scope game: the scope goes into port 2.
    SuperScope,
    /// A game that needs the SNES Mouse: the mouse goes into port 1.
    Mouse,
}

impl GamePeripheral {
    /// The peripheral the game with this raw header title is played with.
    pub fn of_title(title_bytes: &[u8]) -> Self {
        if is_super_scope_game(title_bytes) {
            Self::SuperScope
        } else if is_snes_mouse_game(title_bytes) {
            Self::Mouse
        } else {
            Self::None
        }
    }
}

/// The 12 logical buttons of a standard SNES controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnesButton {
    B,
    Y,
    Select,
    Start,
    Up,
    Down,
    Left,
    Right,
    A,
    X,
    L,
    R,
}

/// Convert a platform button id to a [`SnesButton`].
///
/// Ids extend the platform-wide NES convention with `X` and `Y`:
/// `0=A, 1=B, 2=Select, 3=Start, 4=Up, 5=Down, 6=Left, 7=Right, 8=L, 9=R,
/// 10=X, 11=Y`.
pub fn button_from_id(id: u8) -> Option<SnesButton> {
    Some(match id {
        0 => SnesButton::A,
        1 => SnesButton::B,
        2 => SnesButton::Select,
        3 => SnesButton::Start,
        4 => SnesButton::Up,
        5 => SnesButton::Down,
        6 => SnesButton::Left,
        7 => SnesButton::Right,
        8 => SnesButton::L,
        9 => SnesButton::R,
        10 => SnesButton::X,
        11 => SnesButton::Y,
        _ => return None,
    })
}

/// Convert a [`SnesButton`] to its platform button id: the inverse of
/// [`button_from_id`].
pub fn button_to_id(button: SnesButton) -> u8 {
    match button {
        SnesButton::A => 0,
        SnesButton::B => 1,
        SnesButton::Select => 2,
        SnesButton::Start => 3,
        SnesButton::Up => 4,
        SnesButton::Down => 5,
        SnesButton::Left => 6,
        SnesButton::Right => 7,
        SnesButton::L => 8,
        SnesButton::R => 9,
        SnesButton::X => 10,
        SnesButton::Y => 11,
    }
}

/// Persisted state for a single controller's shift register.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct SnesControllerState {
    #[serde(default)]
    pub pressed: u16,
    #[serde(default)]
    pub shift: u8,
    #[serde(default)]
    pub strobe: bool,
    #[serde(default)]
    pub mouse_speed: u8,
    #[serde(default)]
    pub mouse_left_button: bool,
    #[serde(default)]
    pub mouse_right_button: bool,
    #[serde(default)]
    pub mouse_accum_dx: i16,
    #[serde(default)]
    pub mouse_accum_dy: i16,
    #[serde(default)]
    pub mouse_report_dx: i16,
    #[serde(default)]
    pub mouse_report_dy: i16,
    #[serde(default)]
    pub superscope_x: i16,
    #[serde(default)]
    pub superscope_y: i16,
    #[serde(default)]
    pub superscope_trigger: bool,
    #[serde(default)]
    pub superscope_cursor: bool,
    #[serde(default)]
    pub superscope_turbo: bool,
    #[serde(default)]
    pub superscope_pause: bool,
    #[serde(default)]
    pub superscope_offscreen: bool,
    #[serde(default)]
    pub superscope_turbo_enabled: bool,
    #[serde(default)]
    pub superscope_turbo_lock: bool,
    #[serde(default)]
    pub superscope_trigger_output: bool,
    #[serde(default)]
    pub superscope_pause_output: bool,
    #[serde(default)]
    pub superscope_trigger_lock: bool,
    #[serde(default)]
    pub superscope_pause_lock: bool,
    #[serde(default)]
    pub superscope_latched: bool,
}

/// The kind of device plugged into a controller port.
///
/// Selectable per port via `--snes-controller-port1` / `--snes-controller-port2`.
/// [`Standard`](Self::Standard), [`Multitap`](Self::Multitap), and
/// [`Mouse`](Self::Mouse) are implemented; remaining variants currently fall
/// back to a standard controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SnesControllerType {
    #[default]
    Standard,
    Multitap,
    Mouse,
    SuperScope,
}

impl SnesControllerType {
    /// Parse a controller-type config/CLI value (case-insensitive).
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "standard" => Some(Self::Standard),
            "multitap" => Some(Self::Multitap),
            "mouse" => Some(Self::Mouse),
            "superscope" => Some(Self::SuperScope),
            _ => None,
        }
    }

    /// Build the controller device for this type.
    fn build(self) -> Box<dyn SnesController> {
        match self {
            Self::Standard => Box::new(StandardController::new()),
            Self::Multitap => Box::new(Multitap::new()),
            Self::Mouse => Box::new(MouseController::new()),
            Self::SuperScope => Box::new(SuperScopeController::new()),
        }
    }
}

/// Behaviour shared by all devices that plug into a SNES controller port.
pub trait SnesController {
    /// Drive the `OUT0` strobe/latch line shared by both gameports (`$4016`
    /// bit 0). While high the shift register is held reloaded.
    fn write_strobe(&mut self, high: bool);

    /// Update the controller-port PIO select line (`$4201` bit 7).
    fn write_select(&mut self, _high: bool) {}

    /// Return the current serial bit pair `(data1, data2)` exposed on the
    /// port's pin 4 / pin 5 data lines and advance the shift register by one
    /// clock (unless the strobe line is held high).
    fn read(&mut self) -> (bool, bool);

    /// Set a logical button's pressed state. Returns `true` if the device
    /// supports the button.
    fn set_button(&mut self, button: SnesButton, pressed: bool) -> bool;

    /// Set a button on a logical player slot. The default implementation maps
    /// slot 0 to [`Self::set_button`] and ignores the rest.
    fn set_player_button(&mut self, player: u8, button: SnesButton, pressed: bool) -> bool {
        if player == 0 {
            self.set_button(button, pressed)
        } else {
            false
        }
    }

    /// Add relative mouse motion in host-space units.
    fn add_mouse_delta(&mut self, _dx: i16, _dy: i16) -> bool {
        false
    }

    /// Set the left mouse button state.
    fn set_mouse_left_button(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Set the right mouse button state.
    fn set_mouse_right_button(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Set the Super Scope aiming coordinates.
    fn set_superscope_position(&mut self, _x: i16, _y: i16) -> bool {
        false
    }

    /// Set the Super Scope trigger button state.
    fn set_superscope_trigger(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Set the Super Scope cursor button state.
    fn set_superscope_cursor(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Set the Super Scope turbo switch state.
    fn set_superscope_turbo(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Set the Super Scope pause button state.
    fn set_superscope_pause(&mut self, _pressed: bool) -> bool {
        false
    }

    /// Super Scope only: flip the Turbo switch and return its new position
    /// (`true` = on). Other devices return `None`.
    fn toggle_superscope_turbo(&mut self) -> Option<bool> {
        None
    }

    /// Whether this device is a Super Scope.
    fn is_superscope(&self) -> bool {
        false
    }

    /// Super Scope only: the `(OPHCT, OPVCT)` aim-latch request to forward to
    /// the PPU when the fire or cursor button is held and the aim is on-screen,
    /// or `None` otherwise. The coordinates carry the Mesen2 centering offset.
    fn superscope_latch_request(&self) -> Option<(u16, u16)> {
        None
    }

    /// Whether this device is an SNES mouse.
    fn is_mouse(&self) -> bool {
        false
    }

    /// Return the raw pressed-state mask in serial-bit order (bit 0 = B,
    /// bit 1 = Y, ..., bit 11 = R). Devices without buttons return `0`.
    fn button_states(&self) -> u16 {
        0
    }

    /// Return the 8-bit NES-convention joypad state for a logical player slot.
    fn player_joypad_button_states(&self, player: u8) -> u8 {
        if player == 0 {
            pressed_mask_to_joypad_state(self.button_states())
        } else {
            0
        }
    }

    /// Capture the device's shift-register state for a save-state.
    fn capture_state(&self) -> SnesControllerState;

    /// Restore the device's shift-register state from a save-state.
    fn restore_state(&mut self, state: &SnesControllerState);

    /// Capture extended state for multi-controller devices such as multitaps.
    fn capture_multitap_state(&self) -> Option<MultitapState> {
        let _ = self;
        None
    }

    /// Restore extended state for multi-controller devices such as multitaps.
    fn restore_multitap_state(&mut self, _state: &MultitapState) {}
}

/// Master clocks per step of the auto-joypad sequencer.
///
/// Mesen2 (`InternalRegisters::ProcessAutoJoypad`, after undisbeliever's hardware tests and the
/// S-CPU schematics) runs the read as 128-clock steps counted from the latch strobe: step 1
/// raises the busy flag and clears JOY1-JOY4, step 2 releases the latch, and each 256-clock pair
/// of steps from 3/4 to 33/34 clocks one bit into the registers. The busy flag falls at step 34,
/// so it is up for 33 steps, the 4224 master cycles fullsnes gives.
pub(crate) const AUTO_JOYPAD_STEP_CLOCKS: u32 = 128;

/// The sequencer's last step, at which the 16th bit is shifted in and the busy flag falls.
const AUTO_JOYPAD_LAST_STEP: u32 = 34;

/// Master-clock duration of the auto-joypad busy window (fullsnes: the read
/// "ends 4224 master cycles later", with `$4212` bit 0 set during it).
#[cfg(test)]
const AUTO_JOYPAD_BUSY_CYCLES: u32 = (AUTO_JOYPAD_LAST_STEP - 1) * AUTO_JOYPAD_STEP_CLOCKS;

/// Master clocks from the latch strobe to the end of the read.
#[cfg(test)]
const AUTO_JOYPAD_SEQUENCE_CLOCKS: u32 = AUTO_JOYPAD_LAST_STEP * AUTO_JOYPAD_STEP_CLOCKS;

/// Persisted state for the whole input subsystem.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct InputPortsState {
    #[serde(default)]
    pub port1_type: SnesControllerType,
    #[serde(default)]
    pub port2_type: SnesControllerType,
    #[serde(default)]
    pub port1: SnesControllerState,
    #[serde(default)]
    pub port2: SnesControllerState,
    #[serde(default)]
    pub port1_multitap: Option<MultitapState>,
    #[serde(default)]
    pub port2_multitap: Option<MultitapState>,
    #[serde(default)]
    pub auto_enable: bool,
    /// Master clocks since the running auto-joypad read's latch strobe; `None` when idle.
    #[serde(default)]
    pub auto_clock: Option<u32>,
    /// Port data sampled on the sequencer's last odd step, waiting for the even step's shift.
    #[serde(default)]
    pub auto_sample: [bool; 4],
    #[serde(default)]
    pub joy: [u16; 4],
    #[serde(default = "default_wrio")]
    pub wrio: u8,
    #[serde(default)]
    pub strobe: bool,
}

/// The pair of SNES controller ports and the auto-joypad sequencer.
pub struct InputPorts {
    port1_type: SnesControllerType,
    port2_type: SnesControllerType,
    port1: Box<dyn SnesController>,
    port2: Box<dyn SnesController>,
    /// Auto-joypad enable (`$4200` bit 0).
    auto_enable: bool,
    /// Master clocks since the running auto-joypad read's latch strobe (step 0 of the
    /// sequencer, see [`AUTO_JOYPAD_STEP_CLOCKS`]); `None` when no read is running.
    auto_clock: Option<u32>,
    /// Port data sampled on the last odd step (JOY1-JOY4 order), shifted in on the even step.
    auto_sample: [bool; 4],
    /// Auto-read result registers JOY1-JOY4 (`$4218`-`$421F`). These are shifted
    /// in progressively over the busy window, so a read mid-window sees an
    /// incomplete (and possibly manual-read-corrupted) value.
    joy: [u16; 4],
    /// Last WRIO ($4201) value written by the CPU.
    wrio: u8,
    /// Last value written to `$4016` bit 0 by the CPU. The latch line the ports see (OUT0) is
    /// this OR the auto-read sequencer's strobe (see [`Self::drive_latch`]).
    strobe: bool,
}

impl Default for InputPorts {
    fn default() -> Self {
        Self::new()
    }
}

impl InputPorts {
    /// Create a pair of ports, each holding a standard controller.
    pub fn new() -> Self {
        Self {
            port1_type: SnesControllerType::Standard,
            port2_type: SnesControllerType::Standard,
            port1: Box::new(StandardController::new()),
            port2: Box::new(StandardController::new()),
            auto_enable: false,
            auto_clock: None,
            auto_sample: [false; 4],
            joy: [0; 4],
            wrio: default_wrio(),
            strobe: false,
        }
    }

    /// Replace the port devices according to the configured controller types.
    pub fn configure(&mut self, port1: SnesControllerType, port2: SnesControllerType) {
        let resolved_port1 = if port1 == SnesControllerType::Multitap {
            crate::platform::debugging::log_info(
                "SNES multitap on port 1 is not supported; using a standard controller".to_string(),
            );
            SnesControllerType::Standard
        } else {
            port1
        };
        self.port1_type = resolved_port1;
        self.port2_type = port2;
        self.port1 = resolved_port1.build();
        self.port2 = port2.build();
        self.write_wrio(self.wrio);
    }

    /// `$4016` write (JOYWR): drive the `OUT0` strobe line of both gameports.
    pub fn write_joywr(&mut self, value: u8) {
        self.strobe = value & 0x01 != 0;
        self.drive_latch();
    }

    /// Drive the latch line of both gameports: the CPU's `$4016` bit 0 OR the auto-read
    /// sequencer's strobe, which is held from step 0 to step 2 (Mesen2 `SetAutoReadStrobe`;
    /// fullsnes: with OUT0 set during an auto-read "all 16bit will be equal to the B-button
    /// state").
    fn drive_latch(&mut self) {
        let auto_strobe = self
            .auto_clock
            .is_some_and(|clock| clock < 2 * AUTO_JOYPAD_STEP_CLOCKS);
        let high = self.strobe || auto_strobe;
        self.port1.write_strobe(high);
        self.port2.write_strobe(high);
    }

    /// Write WRIO ($4201) and fan out the per-port select bits:
    /// bit 6 -> port 1 pin 6, bit 7 -> port 2 pin 6.
    pub fn write_wrio(&mut self, value: u8) {
        self.wrio = value;
        self.port1.write_select(value & 0x40 != 0);
        self.port2.write_select(value & 0x80 != 0);
    }

    /// `$4016` read (JOYA): bit 0 = gameport 1 pin 4 (JOY1), bit 1 = gameport 1
    /// pin 5 (JOY3); bits 7-2 are open bus. Reading clocks gameport 1.
    pub fn read_joya(&mut self, open_bus: u8) -> u8 {
        let (d1, d2) = self.port1.read();
        (open_bus & 0xFC) | (d1 as u8) | ((d2 as u8) << 1)
    }

    /// `$4017` read (JOYB): bit 0 = gameport 2 pin 4 (JOY2), bit 1 = gameport 2
    /// pin 5 (JOY4); bits 4-2 are grounded and always read `1`; bits 7-5 are
    /// open bus. Reading clocks gameport 2.
    pub fn read_joyb(&mut self, open_bus: u8) -> u8 {
        let (d1, d2) = self.port2.read();
        (open_bus & 0xE0) | 0x1C | (d1 as u8) | ((d2 as u8) << 1)
    }

    /// Set the auto-joypad enable bit (`$4200` bit 0).
    pub fn set_auto_enable(&mut self, enable: bool) {
        self.auto_enable = enable;
    }

    /// Whether auto-joypad reading is currently enabled.
    pub fn auto_enabled(&self) -> bool {
        self.auto_enable
    }

    /// Whether the auto-joypad busy window is active (`$4212` bit 0).
    pub fn auto_busy(&self) -> bool {
        self.auto_clock
            .is_some_and(|clock| clock >= AUTO_JOYPAD_STEP_CLOCKS)
    }

    /// Read a JOY1-JOY4 auto-read register byte (`$4218`-`$421F`).
    pub fn read_joy_register(&self, offset: u16) -> Option<u8> {
        let index = ((offset - 0x4218) / 2) as usize;
        if index >= self.joy.len() {
            return None;
        }
        let word = self.joy[index];
        Some(if offset & 1 == 0 {
            (word & 0x00FF) as u8
        } else {
            (word >> 8) as u8
        })
    }

    /// Advance the auto-joypad sequencer by one master clock (see [`AUTO_JOYPAD_STEP_CLOCKS`]).
    pub fn tick(&mut self) {
        let Some(clock) = self.auto_clock else {
            return;
        };
        let clock = clock + 1;
        self.auto_clock = Some(clock);
        if clock % AUTO_JOYPAD_STEP_CLOCKS != 0 {
            return;
        }
        match clock / AUTO_JOYPAD_STEP_CLOCKS {
            1 => self.joy = [0; 4],
            2 => self.drive_latch(),
            step if step >= 3 && step % 2 == 1 => self.sample_auto_bit(),
            step if step >= 4 => {
                self.shift_auto_bit();
                if step == AUTO_JOYPAD_LAST_STEP {
                    self.auto_clock = None;
                }
            }
            _ => {}
        }
    }

    /// Begin an auto-joypad read at its latch strobe on the first VBlank scanline (step 0 of
    /// the sequencer): latch both ports, holding the strobe until step 2. The 16 data bits are
    /// then clocked into JOY1-JOY4 progressively (see [`Self::tick`]) using the same shift
    /// registers as manual `$4016`/`$4017` reads, so a manual read mid-window corrupts the
    /// result exactly as on hardware.
    pub fn trigger_auto_read(&mut self) {
        if !self.auto_enable {
            return;
        }
        self.auto_clock = Some(0);
        self.drive_latch();
    }

    /// Clock one bit out of both ports (an odd sequencer step). JOY1/JOY2 take pin-4 data;
    /// JOY3/JOY4 take pin-5 data.
    fn sample_auto_bit(&mut self) {
        let (p1d1, p1d2) = self.port1.read();
        let (p2d1, p2d2) = self.port2.read();
        self.auto_sample = [p1d1, p2d1, p1d2, p2d2];
    }

    /// Shift the bits sampled on the previous odd step into the JOY registers, MSB first (an
    /// even sequencer step).
    fn shift_auto_bit(&mut self) {
        for (joy, bit) in self.joy.iter_mut().zip(self.auto_sample) {
            *joy = (*joy << 1) | u16::from(bit);
        }
    }

    /// Set a single button on the given port's device.
    pub fn set_button(&mut self, port: u8, button: SnesButton, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_player_button(0, button, pressed);
            }
            1..=4 => {
                let _ = self.port2.set_player_button(port - 1, button, pressed);
            }
            _ => {}
        }
    }

    /// Bulk-set the 8 NES-convention buttons (A, B, Select, Start, Up, Down,
    /// Left, Right) on the given port, preserving X/Y/L/R.
    pub fn set_joypad_button_states(&mut self, port: u8, state: u8) {
        const BUTTONS: [SnesButton; 8] = [
            SnesButton::A,
            SnesButton::B,
            SnesButton::Select,
            SnesButton::Start,
            SnesButton::Up,
            SnesButton::Down,
            SnesButton::Left,
            SnesButton::Right,
        ];
        let apply = |device: &mut dyn SnesController, player: u8| {
            for (bit, button) in BUTTONS.into_iter().enumerate() {
                let _ = device.set_player_button(player, button, state & (1 << bit) != 0);
            }
        };
        match port {
            0 => apply(self.port1.as_mut(), 0),
            1..=4 => apply(self.port2.as_mut(), port - 1),
            _ => {}
        }
    }

    /// The two bytes an autorun frame records: controller port 1's player in
    /// the NES convention, then that player's L, R, X and Y in bits 0..=3. The
    /// second controller is not recorded: two pads need more than two bytes.
    pub fn autorun_input(&self) -> (u8, u8) {
        let pressed = self.port1.button_states();
        let bit = |i: u8| ((pressed >> i) & 1) as u8;
        let extra = bit(10) // L -> bit 0
            | (bit(11) << 1) // R -> bit 1
            | (bit(9) << 2) // X -> bit 2
            | (bit(1) << 3); // Y -> bit 3
        (self.joypad_button_states(0), extra)
    }

    /// Put an autorun frame's two bytes back on controller port 1's player:
    /// the inverse of [`autorun_input`](Self::autorun_input). Bits 4..=7 of
    /// `player2` are ignored. Every button on controller port 2 (each multitap
    /// player included) is released: the recording holds nothing for it, so a
    /// second pad's live input must not reach a replay.
    pub fn apply_autorun_input(&mut self, player1: u8, player2: u8) {
        const ALL: [SnesButton; 12] = [
            SnesButton::B,
            SnesButton::Y,
            SnesButton::Select,
            SnesButton::Start,
            SnesButton::Up,
            SnesButton::Down,
            SnesButton::Left,
            SnesButton::Right,
            SnesButton::A,
            SnesButton::X,
            SnesButton::L,
            SnesButton::R,
        ];
        for player in 0..4 {
            for button in ALL {
                let _ = self.port2.set_player_button(player, button, false);
            }
        }
        self.set_joypad_button_states(0, player1);
        const EXTRA: [SnesButton; 4] = [SnesButton::L, SnesButton::R, SnesButton::X, SnesButton::Y];
        for (bit, button) in EXTRA.into_iter().enumerate() {
            let _ = self
                .port1
                .set_player_button(0, button, player2 & (1 << bit) != 0);
        }
    }

    /// Add relative mouse motion to the configured device on the given port.
    pub fn add_mouse_delta(&mut self, port: u8, dx: i16, dy: i16) {
        match port {
            0 => {
                let _ = self.port1.add_mouse_delta(dx, dy);
            }
            1..=4 => {
                let _ = self.port2.add_mouse_delta(dx, dy);
            }
            _ => {}
        }
    }

    /// Set left mouse button state on the configured device on the given port.
    pub fn set_mouse_left_button(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_mouse_left_button(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_mouse_left_button(pressed);
            }
            _ => {}
        }
    }

    /// Set right mouse button state on the configured device on the given port.
    pub fn set_mouse_right_button(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_mouse_right_button(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_mouse_right_button(pressed);
            }
            _ => {}
        }
    }

    /// Set Super Scope aiming coordinates on the configured device.
    pub fn set_superscope_position(&mut self, port: u8, x: i16, y: i16) {
        match port {
            0 => {
                let _ = self.port1.set_superscope_position(x, y);
            }
            1..=4 => {
                let _ = self.port2.set_superscope_position(x, y);
            }
            _ => {}
        }
    }

    /// Set Super Scope trigger button state on the configured device.
    pub fn set_superscope_trigger(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_superscope_trigger(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_superscope_trigger(pressed);
            }
            _ => {}
        }
    }

    /// Set Super Scope cursor button state on the configured device.
    pub fn set_superscope_cursor(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_superscope_cursor(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_superscope_cursor(pressed);
            }
            _ => {}
        }
    }

    /// Set Super Scope turbo switch state on the configured device.
    pub fn set_superscope_turbo(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_superscope_turbo(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_superscope_turbo(pressed);
            }
            _ => {}
        }
    }

    /// Flip the Turbo switch of the Super Scope on the given port and return its new
    /// position, or `None` when that port has no Super Scope.
    pub fn toggle_superscope_turbo(&mut self, port: u8) -> Option<bool> {
        match port {
            0 => self.port1.toggle_superscope_turbo(),
            1 => self.port2.toggle_superscope_turbo(),
            _ => None,
        }
    }

    /// Set Super Scope pause button state on the configured device.
    pub fn set_superscope_pause(&mut self, port: u8, pressed: bool) {
        match port {
            0 => {
                let _ = self.port1.set_superscope_pause(pressed);
            }
            1..=4 => {
                let _ = self.port2.set_superscope_pause(pressed);
            }
            _ => {}
        }
    }

    /// Returns true if any controller port currently hosts an SNES mouse.
    pub fn has_mouse(&self) -> bool {
        self.port1.is_mouse() || self.port2.is_mouse()
    }

    /// Returns true if any controller port currently hosts a Super Scope.
    pub fn has_superscope(&self) -> bool {
        self.port1.is_superscope() || self.port2.is_superscope()
    }

    /// The `(OPHCT, OPVCT)` aim-latch request from a Super Scope on either port,
    /// or `None` when no scope is aimed on-screen with the fire/cursor held. The
    /// bus polls this once per frame to re-arm the PPU location latch.
    pub fn superscope_latch_request(&self) -> Option<(u16, u16)> {
        self.port1
            .superscope_latch_request()
            .or_else(|| self.port2.superscope_latch_request())
    }

    /// Returns true if the given physical SNES port hosts a mouse.
    pub fn has_mouse_on_port(&self, port: u8) -> bool {
        match port {
            0 => self.port1.is_mouse(),
            1 => self.port2.is_mouse(),
            _ => false,
        }
    }

    /// Returns true if the given physical SNES port currently hosts a Super Scope.
    pub fn has_superscope_on_port(&self, port: u8) -> bool {
        match port {
            0 => self.port1.is_superscope(),
            1 => self.port2.is_superscope(),
            _ => false,
        }
    }

    /// The state of the SNES Mouse on the given physical port, or `None` when that port has
    /// no mouse.
    pub fn mouse_state(&self, port: u8) -> Option<SnesControllerState> {
        let device = match port {
            0 => &self.port1,
            1 => &self.port2,
            _ => return None,
        };
        device.is_mouse().then(|| device.capture_state())
    }

    /// The state of whatever device is in port 1.
    // Only the native keyboard tests read it.
    #[cfg(all(test, feature = "native"))]
    pub(crate) fn port1_state(&self) -> SnesControllerState {
        self.port1.capture_state()
    }

    /// The state of the Super Scope on the given physical port (aim, buttons, Turbo), or
    /// `None` when that port has no Super Scope.
    pub fn superscope_state(&self, port: u8) -> Option<SnesControllerState> {
        let device = match port {
            0 => &self.port1,
            1 => &self.port2,
            _ => return None,
        };
        device.is_superscope().then(|| device.capture_state())
    }

    /// Returns true if the given physical SNES port currently hosts a multitap.
    pub fn is_multitap_on_port(&self, port: u8) -> bool {
        match port {
            0 => self.port1_type == SnesControllerType::Multitap,
            1 => self.port2_type == SnesControllerType::Multitap,
            _ => false,
        }
    }

    /// Return the 8 NES-convention button states for the given port.
    pub fn joypad_button_states(&self, port: u8) -> u8 {
        match port {
            0 => self.port1.player_joypad_button_states(0),
            1..=4 => self.port2.player_joypad_button_states(port - 1),
            _ => 0,
        }
    }

    /// Capture the input subsystem state for a save-state.
    pub fn capture_state(&self) -> InputPortsState {
        // Every field is named, so a new one fails to build until it is saved or marked transient.
        let &Self {
            port1_type,
            port2_type,
            ref port1,
            ref port2,
            auto_enable,
            auto_clock,
            auto_sample,
            joy,
            wrio,
            strobe,
        } = self;
        InputPortsState {
            port1_type,
            port2_type,
            port1: port1.capture_state(),
            port2: port2.capture_state(),
            port1_multitap: port1.capture_multitap_state(),
            port2_multitap: port2.capture_multitap_state(),
            auto_enable,
            auto_clock,
            auto_sample,
            joy,
            wrio,
            strobe,
        }
    }

    /// Restore the input subsystem state from a save-state.
    pub fn restore_state(&mut self, state: &InputPortsState) {
        // Every saved field is named; one never restored is an unused binding the gate rejects.
        let &InputPortsState {
            port1_type,
            port2_type,
            ref port1,
            ref port2,
            ref port1_multitap,
            ref port2_multitap,
            auto_enable,
            auto_clock,
            auto_sample,
            joy,
            wrio,
            strobe,
        } = state;
        self.configure(port1_type, port2_type);
        self.port1.restore_state(port1);
        self.port2.restore_state(port2);
        if let Some(multitap_state) = port1_multitap {
            self.port1.restore_multitap_state(multitap_state);
        }
        if let Some(multitap_state) = port2_multitap {
            self.port2.restore_multitap_state(multitap_state);
        }
        self.auto_enable = auto_enable;
        self.auto_clock = auto_clock;
        self.auto_sample = auto_sample;
        self.joy = joy;
        self.write_wrio(wrio);
        self.strobe = strobe;
    }
}

fn default_wrio() -> u8 {
    0xFF
}

fn pressed_mask_to_joypad_state(pressed: u16) -> u8 {
    let bit = |i: u8| ((pressed >> i) & 1) as u8;
    bit(8)            // A   -> bit 0
        | (bit(0) << 1) // B   -> bit 1
        | (bit(2) << 2) // Sel -> bit 2
        | (bit(3) << 3) // Sta -> bit 3
        | (bit(4) << 4) // Up  -> bit 4
        | (bit(5) << 5) // Dn  -> bit 5
        | (bit(6) << 6) // Lf  -> bit 6
        | (bit(7) << 7) // Rt  -> bit 7
}

#[cfg(test)]
mod tests {
    use super::mouse_controller::MouseController;
    use super::*;

    #[test]
    fn button_id_mapping_covers_all_twelve_buttons() {
        let ids = [
            (0, SnesButton::A),
            (1, SnesButton::B),
            (2, SnesButton::Select),
            (3, SnesButton::Start),
            (4, SnesButton::Up),
            (5, SnesButton::Down),
            (6, SnesButton::Left),
            (7, SnesButton::Right),
            (8, SnesButton::L),
            (9, SnesButton::R),
            (10, SnesButton::X),
            (11, SnesButton::Y),
        ];
        for (id, button) in ids {
            assert_eq!(button_from_id(id), Some(button));
            assert_eq!(button_to_id(button), id, "inverse mapping for {button:?}");
        }
        assert_eq!(button_from_id(12), None);
    }

    #[test]
    fn auto_read_disabled_does_not_start_busy_window() {
        let mut ports = InputPorts::new();
        ports.trigger_auto_read();
        assert!(!ports.auto_busy());
    }

    #[test]
    fn auto_read_populates_joy1_after_busy_window() {
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::B, true);
        ports.set_button(0, SnesButton::Start, true);
        ports.trigger_auto_read();

        for _ in 0..AUTO_JOYPAD_STEP_CLOCKS - 1 {
            ports.tick();
        }
        assert!(
            !ports.auto_busy(),
            "busy rises one sequencer step after the strobe"
        );
        ports.tick();
        assert!(ports.auto_busy(), "busy flag set one step after the strobe");
        // Before any bits are clocked, JOY1 reads as the freshly-reset value.
        assert_eq!(ports.read_joy_register(0x4218), Some(0x00));

        for _ in 0..AUTO_JOYPAD_BUSY_CYCLES - 1 {
            ports.tick();
        }
        assert!(ports.auto_busy(), "busy holds for 4224 clocks");
        ports.tick();
        assert!(!ports.auto_busy(), "busy flag cleared after the window");

        // JOY1: B = bit 15, Start = bit 12 -> 0x9000.
        assert_eq!(ports.read_joy_register(0x4218), Some(0x00)); // low byte
        assert_eq!(ports.read_joy_register(0x4219), Some(0x90)); // high byte
    }

    fn joy1(ports: &InputPorts) -> u16 {
        (ports.read_joy_register(0x4219).unwrap() as u16) << 8
            | ports.read_joy_register(0x4218).unwrap() as u16
    }

    fn tick_n(ports: &mut InputPorts, clocks: u32) {
        for _ in 0..clocks {
            ports.tick();
        }
    }

    /// Mesen2 `ProcessAutoJoypad`, one 128-clock step at a time from the latch strobe (step 0).
    #[test]
    fn auto_read_sequencer_steps() {
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::Start, true);
        ports.trigger_auto_read();
        tick_n(&mut ports, AUTO_JOYPAD_SEQUENCE_CLOCKS);
        assert_eq!(joy1(&ports), 0x1000, "previous frame's read");

        ports.set_button(0, SnesButton::Start, false);
        ports.set_button(0, SnesButton::B, true);
        ports.trigger_auto_read();
        tick_n(&mut ports, AUTO_JOYPAD_STEP_CLOCKS - 1);
        assert_eq!(
            joy1(&ports),
            0x1000,
            "JOY1 keeps last frame's value until step 1"
        );
        ports.tick();
        assert_eq!(joy1(&ports), 0, "step 1 clears JOY1");

        // Steps 1-2: the latch is still held, so manual reads do not advance the shift register.
        ports.read_joya(0x00);
        ports.read_joya(0x00);

        tick_n(&mut ports, 3 * AUTO_JOYPAD_STEP_CLOCKS - 1);
        assert_eq!(joy1(&ports), 0, "no bit before step 4");
        ports.tick();
        assert_eq!(joy1(&ports), 0x0001, "step 4 shifts in the first bit (B)");
        tick_n(&mut ports, 2 * AUTO_JOYPAD_STEP_CLOCKS - 1);
        assert_eq!(joy1(&ports), 0x0001, "one bit per 256 clocks");
        ports.tick();
        assert_eq!(joy1(&ports), 0x0002, "step 6 shifts in the second bit (Y)");

        tick_n(
            &mut ports,
            AUTO_JOYPAD_SEQUENCE_CLOCKS - 6 * AUTO_JOYPAD_STEP_CLOCKS,
        );
        assert_eq!(joy1(&ports), 0x8000, "the held latch kept B as bit 15");
        assert!(!ports.auto_busy());
    }

    /// Mesen2 reads the ports on the odd step and shifts that sample in on the even step, so a
    /// manual `$4016` read between them clocks the port past a bit the sequencer already has.
    #[test]
    fn auto_read_samples_the_port_on_the_odd_step() {
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::B, true);
        ports.trigger_auto_read();
        tick_n(&mut ports, 3 * AUTO_JOYPAD_STEP_CLOCKS);
        ports.read_joya(0x00); // between step 3 (B sampled) and step 4 (B shifted in)
        tick_n(&mut ports, AUTO_JOYPAD_STEP_CLOCKS);
        assert_eq!(
            joy1(&ports),
            0x0001,
            "B, sampled at step 3, reaches JOY1 at step 4"
        );
    }

    /// The latch line (OUT0) is the CPU's `$4016` bit 0 OR the auto-read strobe (Mesen2
    /// `SetAutoReadStrobe`; fullsnes: with OUT0 set "all 16bit will be equal to the B-button
    /// state").
    #[test]
    fn auto_read_latch_is_the_cpu_strobe_or_the_sequencer_strobe() {
        // CPU leaves OUT0 high: the ports stay latched through the whole read.
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::B, true);
        ports.write_joywr(1);
        ports.trigger_auto_read();
        tick_n(&mut ports, AUTO_JOYPAD_SEQUENCE_CLOCKS);
        assert_eq!(
            joy1(&ports),
            0xFFFF,
            "every bit is B while OUT0 is held high"
        );

        // CPU clears OUT0 during steps 0-1: the sequencer still holds the latch until step 2.
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::A, true);
        ports.trigger_auto_read();
        tick_n(&mut ports, AUTO_JOYPAD_STEP_CLOCKS);
        ports.write_joywr(0);
        ports.read_joya(0x00);
        ports.read_joya(0x00);
        tick_n(
            &mut ports,
            AUTO_JOYPAD_SEQUENCE_CLOCKS - AUTO_JOYPAD_STEP_CLOCKS,
        );
        assert_eq!(
            joy1(&ports),
            0x0080,
            "A = serial bit 7, the reads were ignored"
        );
    }

    #[test]
    fn manual_read_during_auto_window_corrupts_the_result() {
        // Clean reference read (no interference).
        let mut clean = InputPorts::new();
        clean.set_auto_enable(true);
        clean.set_button(0, SnesButton::A, true);
        clean.trigger_auto_read();
        for _ in 0..AUTO_JOYPAD_SEQUENCE_CLOCKS {
            clean.tick();
        }
        let clean_joy1 = (clean.read_joy_register(0x4219).unwrap() as u16) << 8
            | clean.read_joy_register(0x4218).unwrap() as u16;
        assert_eq!(clean_joy1, 0x0080, "A = serial bit 7");

        // Same input, but a manual $4016 read steals a clock from port 1 partway
        // through the busy window, desyncing the shared shift register.
        let mut corrupted = InputPorts::new();
        corrupted.set_auto_enable(true);
        corrupted.set_button(0, SnesButton::A, true);
        corrupted.trigger_auto_read();
        for _ in 0..(AUTO_JOYPAD_SEQUENCE_CLOCKS / 4) {
            corrupted.tick();
        }
        corrupted.read_joya(0x00); // stolen clock
        for _ in 0..(AUTO_JOYPAD_SEQUENCE_CLOCKS - AUTO_JOYPAD_SEQUENCE_CLOCKS / 4) {
            corrupted.tick();
        }
        let corrupted_joy1 = (corrupted.read_joy_register(0x4219).unwrap() as u16) << 8
            | corrupted.read_joy_register(0x4218).unwrap() as u16;
        assert_ne!(
            corrupted_joy1, clean_joy1,
            "a manual read during the busy window corrupts the auto-read result"
        );
    }

    #[test]
    fn auto_read_uses_correct_port_to_joy_mapping() {
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(1, SnesButton::A, true); // port 2 -> JOY2
        ports.trigger_auto_read();
        for _ in 0..AUTO_JOYPAD_SEQUENCE_CLOCKS {
            ports.tick();
        }
        // A = serial bit 7 (9th out) -> JOY word bit 7 = 0x0080.
        assert_eq!(ports.read_joy_register(0x421A), Some(0x80)); // JOY2 low
        assert_eq!(ports.read_joy_register(0x421B), Some(0x00)); // JOY2 high
        assert_eq!(ports.read_joy_register(0x4218), Some(0x00)); // JOY1 untouched
    }

    #[test]
    fn manual_serial_read_agrees_with_auto_read() {
        let mut ports = InputPorts::new();
        ports.set_button(0, SnesButton::B, true);
        ports.set_button(0, SnesButton::Down, true);
        ports.set_button(0, SnesButton::R, true);

        // Auto path.
        ports.set_auto_enable(true);
        ports.trigger_auto_read();
        for _ in 0..AUTO_JOYPAD_SEQUENCE_CLOCKS {
            ports.tick();
        }
        let auto = (ports.read_joy_register(0x4219).unwrap() as u16) << 8
            | ports.read_joy_register(0x4218).unwrap() as u16;

        // Manual path: strobe then read 16 bits from $4016 bit 0.
        ports.write_joywr(1);
        ports.write_joywr(0);
        let mut manual = 0u16;
        for _ in 0..16 {
            let bit = ports.read_joya(0x00) & 1;
            manual = (manual << 1) | bit as u16;
        }
        assert_eq!(manual, auto);
    }

    #[test]
    fn joyb_grounded_bits_2_to_4_read_one() {
        let mut ports = InputPorts::new();
        let value = ports.read_joyb(0x00);
        assert_eq!(value & 0x1C, 0x1C, "bits 2-4 are grounded and read 1");
    }

    #[test]
    fn joya_preserves_open_bus_upper_bits() {
        let mut ports = InputPorts::new();
        let value = ports.read_joya(0xFC);
        assert_eq!(value & 0xFC, 0xFC, "bits 7-2 reflect open bus");
    }

    #[test]
    fn joyb_preserves_open_bus_bits_7_to_5() {
        let mut ports = InputPorts::new();
        let value = ports.read_joyb(0xE0);
        assert_eq!(value & 0xE0, 0xE0, "bits 7-5 reflect open bus");
    }

    #[test]
    fn apply_autorun_input_releases_every_button_on_controller_port_2() {
        // A recording holds only player 1, so a replay releases the second
        // controller: its live input must not reach the game (nr-ughd.1).
        let mut ports = InputPorts::new();
        for button in [SnesButton::A, SnesButton::L, SnesButton::X, SnesButton::Y] {
            ports.set_button(1, button, true);
        }
        ports.apply_autorun_input(0x01, 0x01);
        assert_eq!(ports.port2.button_states(), 0, "all twelve released");
        assert_eq!(
            ports.port1.button_states(),
            1 << 8 | 1 << 10,
            "player 1 holds A and L"
        );
    }

    #[test]
    fn bulk_state_round_trips_eight_buttons_and_preserves_others() {
        let mut ports = InputPorts::new();
        ports.set_button(0, SnesButton::X, true);
        ports.set_button(0, SnesButton::L, true);
        ports.set_joypad_button_states(0, 0b1010_0101);
        assert_eq!(ports.joypad_button_states(0), 0b1010_0101);
        // X and L preserved (visible via auto-read bits 6 and 5).
        ports.set_auto_enable(true);
        ports.trigger_auto_read();
        for _ in 0..AUTO_JOYPAD_SEQUENCE_CLOCKS {
            ports.tick();
        }
        let joy1 = (ports.read_joy_register(0x4219).unwrap() as u16) << 8
            | ports.read_joy_register(0x4218).unwrap() as u16;
        assert_ne!(joy1 & (1 << 6), 0, "X preserved");
        assert_ne!(joy1 & (1 << 5), 0, "L preserved");
    }

    #[test]
    fn input_state_round_trips() {
        let mut ports = InputPorts::new();
        ports.set_auto_enable(true);
        ports.set_button(0, SnesButton::Y, true);
        ports.write_wrio(0x40);
        ports.trigger_auto_read();
        ports.tick();
        let state = ports.capture_state();

        let mut restored = InputPorts::new();
        restored.restore_state(&state);
        assert_eq!(restored.capture_state(), state);
    }

    #[test]
    fn superscope_controller_type_builds_superscope_device() {
        let mut ports = InputPorts::new();
        ports.configure(SnesControllerType::SuperScope, SnesControllerType::Standard);
        assert!(ports.has_superscope_on_port(0));
    }

    #[test]
    fn toggle_superscope_turbo_reaches_the_scope_port_only() {
        let mut ports = InputPorts::new();
        ports.configure(SnesControllerType::Standard, SnesControllerType::SuperScope);
        assert_eq!(ports.toggle_superscope_turbo(0), None);
        assert_eq!(ports.toggle_superscope_turbo(1), Some(true));
        assert_eq!(ports.toggle_superscope_turbo(1), Some(false));
    }

    #[test]
    fn superscope_state_round_trips() {
        let mut ports = InputPorts::new();
        ports.configure(SnesControllerType::SuperScope, SnesControllerType::Standard);
        ports.set_superscope_position(0, 42, 84);
        ports.set_superscope_trigger(0, true);
        ports.set_superscope_cursor(0, true);
        ports.set_superscope_turbo(0, true);
        ports.set_superscope_pause(0, true);

        let state = ports.capture_state();

        let mut restored = InputPorts::new();
        restored.restore_state(&state);
        assert_eq!(restored.capture_state(), state);
    }

    #[test]
    fn configuring_multitap_on_port1_falls_back_to_standard() {
        let mut ports = InputPorts::new();
        ports.configure(SnesControllerType::Multitap, SnesControllerType::Standard);
        let state = ports.capture_state();
        assert_eq!(state.port1_type, SnesControllerType::Standard);
        assert_eq!(state.port2_type, SnesControllerType::Standard);
    }

    #[test]
    fn mouse_controller_type_builds_mouse_device() {
        let mut ports = InputPorts::new();
        ports.configure(SnesControllerType::Mouse, SnesControllerType::Standard);
        assert!(ports.has_mouse());
    }

    #[test]
    fn mouse_relative_delta_and_buttons_affect_serial_report() {
        let mut mouse = MouseController::new();
        mouse.set_mouse_left_button(true);
        mouse.set_mouse_right_button(true);
        mouse.add_mouse_delta(-3, 4);
        mouse.write_strobe(true);
        mouse.write_strobe(false);

        let mut packet = [0u8; 4];
        for byte in &mut packet {
            for _ in 0..8 {
                let (bit, _) = mouse.read();
                *byte = (*byte << 1) | u8::from(bit);
            }
        }

        assert_eq!(packet[1], 0xC1, "header/button byte");
        assert_eq!(packet[2], 0x04, "vertical byte");
        assert_eq!(packet[3], 0x83, "horizontal byte");
    }

    #[test]
    fn mouse_speed_cycles_on_reads_while_strobe_high() {
        let mut mouse = MouseController::new();

        mouse.write_strobe(true);
        let _ = mouse.read();
        mouse.write_strobe(false);
        let slow = mouse.capture_state();
        assert_eq!(slow.mouse_speed, 1);

        mouse.write_strobe(true);
        let _ = mouse.read();
        mouse.write_strobe(false);
        let fast = mouse.capture_state();
        assert_eq!(fast.mouse_speed, 2);

        mouse.write_strobe(true);
        let _ = mouse.read();
        mouse.write_strobe(false);
        let normal = mouse.capture_state();
        assert_eq!(normal.mouse_speed, 0);
    }
}
