//! What every web console binding does the same way, written once.
//!
//! `wasm_bindgen` cannot export a generic type, so each console keeps its own exported struct
//! (`WasmNes`, `WasmGb`, `WasmGba`, `WasmSnes`). Each holds a [`WebConsole`] in a field named
//! `web`, and `web_console_bindings!` generates the exported methods that only forward to it.
//! A new web-facing concept every console shares is written here once and added to that macro:
//! recording and replaying runs (autorun: record, replay, checkpoints, status) is one of them.
//!
//! This module does not depend on `wasm_bindgen`, so its tests run in the host build.

use crate::platform::autorun::{checkpoint_state_for, unpack_state};
use crate::platform::emulator::Emulator;
use crate::platform::frontend_toasts::cartridge_load_toast_message;
use crate::wasm_autorun::WasmAutorunState;
use std::collections::BTreeMap;

/// The sample rate a console plays at from the moment a game loads, until the page sets its own.
pub const WEB_AUDIO_SAMPLE_RATE: f32 = 44_100.0;

/// One console as the web page drives it: the core, whether a game is loaded, whether sound is
/// muted, and the toasts waiting for the page.
pub struct WebConsole<E: Emulator> {
    core: E,
    audio_muted: bool,
    rom_loaded: bool,
    pending_toasts: Vec<String>,
    /// The run being recorded or replayed, if any. Only the page arms or clears it; loading a
    /// game keeps it, since a recording is armed before its game loads so that it starts at
    /// power-on.
    autorun: Option<WasmAutorunState>,
    /// What the player holds, as a run's frame holds it ([`Self::joypads`]), while a replay
    /// holds the pads instead, or while a press waits for the next frame
    /// ([`Self::hold_player_button`]); `None` when the pads are the player's. Given back the
    /// moment the run's input stops (nr-edea).
    player_pads: Option<[u8; 2]>,
    /// The player's changes held back while the debugger holds the game, by button
    /// ([`Self::defer_button`]).
    deferred_buttons: BTreeMap<u8, bool>,
}

impl<E: Emulator> WebConsole<E> {
    pub fn new(core: E) -> Self {
        Self {
            core,
            audio_muted: false,
            rom_loaded: false,
            pending_toasts: Vec::new(),
            autorun: None,
            player_pads: None,
            deferred_buttons: BTreeMap::new(),
        }
    }

    pub fn core(&self) -> &E {
        &self.core
    }

    pub fn core_mut(&mut self) -> &mut E {
        &mut self.core
    }

    /// Whether a game loaded; false from the start of every load until it succeeds.
    pub fn rom_loaded(&self) -> bool {
        self.rom_loaded
    }

    /// Loads `rom` into the core and reports it (see [`Self::record_load`] and
    /// [`Self::record_refusal`]); a loaded game plays at [`WEB_AUDIO_SAMPLE_RATE`].
    pub fn load_rom(&mut self, rom: &[u8], name: &str) -> Result<(), String> {
        self.rom_loaded = false;
        let result = self.core.load_rom(rom, name);
        if result.is_ok() {
            self.core.set_audio_sample_rate(WEB_AUDIO_SAMPLE_RATE);
            self.record_load(name);
        } else {
            self.record_refusal();
        }
        result
    }

    /// Reports a game the core has loaded: what the core said while loading comes first, in
    /// the order it was raised, then that the cartridge loaded.
    pub fn record_load(&mut self, name: &str) {
        self.finish_load(true);
        self.push_toast(cartridge_load_toast_message(name, true));
    }

    /// Reports a refused file: what the core said, but no load message, since the page tells
    /// the player why in its own words (nr-mztz, nr-55w3).
    pub fn record_refusal(&mut self) {
        self.finish_load(false);
    }

    fn finish_load(&mut self, loaded: bool) {
        self.take_core_toasts();
        self.rom_loaded = loaded;
        // Held back for the game before: the new one never gets them.
        self.deferred_buttons.clear();
    }

    /// Holds back a press or release of the player's button `button` while the debugger holds
    /// the game, for a core that raises an interrupt on a press: one let go again before the
    /// game runs must leave nothing behind. The latest change of each button wins.
    pub fn defer_button(&mut self, button: u8, pressed: bool) {
        self.deferred_buttons.insert(button, pressed);
    }

    /// The changes held back, for the game about to run: releases first, so no two buttons are
    /// down together that the player never held together.
    pub fn take_deferred_buttons(&mut self) -> Vec<(u8, bool)> {
        let mut changes: Vec<_> = std::mem::take(&mut self.deferred_buttons)
            .into_iter()
            .collect();
        changes.sort_by_key(|&(_, pressed)| pressed);
        changes
    }

    pub fn push_toast(&mut self, text: String) {
        self.pending_toasts.push(text);
    }

    /// Every toast waiting for the page, the core's included, oldest first; none are kept.
    pub fn drain_toasts(&mut self) -> Vec<String> {
        // The page shows only what this returns, so the core's toasts are forwarded here too.
        self.take_core_toasts();
        std::mem::take(&mut self.pending_toasts)
    }

    fn take_core_toasts(&mut self) {
        let core_toasts = self.core.app_context().borrow_mut().take_toasts();
        self.pending_toasts.extend(core_toasts);
    }

    /// F8 in the running game (see [`Emulator::f8_action`]): the corner message to show, or `""`
    /// when nothing changed.
    pub fn f8_action(&mut self) -> String {
        self.core.f8_action().unwrap_or_default()
    }

    /// Every mono sample the core has made since the last call; none while muted.
    pub fn audio_samples(&mut self) -> Vec<f32> {
        if self.audio_muted {
            self.discard_audio();
            return Vec::new();
        }
        std::iter::from_fn(|| self.core.get_sample()).collect()
    }

    /// Every stereo sample the core has made since the last call, interleaved left/right; none
    /// while muted.
    pub fn audio_samples_stereo(&mut self) -> Vec<f32> {
        if self.audio_muted {
            self.discard_audio();
            return Vec::new();
        }
        std::iter::from_fn(|| self.core.get_stereo_sample())
            .flat_map(|(left, right)| [left, right])
            .collect()
    }

    pub fn set_audio_sample_rate(&mut self, sample_rate: f32) {
        self.core.set_audio_sample_rate(sample_rate);
    }

    /// Muting also throws away the sound already made, so unmuting never plays stale audio.
    pub fn set_audio_muted(&mut self, muted: bool) {
        self.audio_muted = muted;
        if muted {
            self.discard_audio();
        }
    }

    pub fn is_audio_muted(&self) -> bool {
        self.audio_muted
    }

    fn discard_audio(&mut self) {
        while self.core.get_sample().is_some() {}
    }

    pub fn reset(&mut self, soft_reset: bool) {
        self.core.reset(soft_reset);
    }

    /// Runs the core until it has a frame to show, in one call of its own loop, and takes it.
    pub fn run_until_frame_ready(&mut self) {
        self.run_frame_with(|core| {
            core.run_until_frame();
            if core.is_ready_to_render() {
                core.clear_ready_to_render();
            }
        });
    }

    /// Runs one frame with `run`, inside the run's frame hooks: a replayed frame's input is set
    /// before it, and after it the frame is recorded or its checkpoint verified. Every frame a
    /// console shows goes through here, so a console records runs by being a `WebConsole`.
    pub fn run_frame_with(&mut self, run: impl FnOnce(&mut E)) {
        let input = self.begin_autorun_frame();
        run(&mut self.core);
        self.end_autorun_frame(input);
    }

    /// The input the coming frame runs with, as both players' joypad bitmasks: the run's own
    /// when it is replaying, which is set on the core here, otherwise the player's. A frame
    /// that takes no input from the run first puts the player's pads back, if a replay held them.
    fn begin_autorun_frame(&mut self) -> (u8, u8) {
        let replayed = self.autorun.as_mut().and_then(|state| {
            state.begin_frame();
            if state.is_replaying() {
                state.next_playback_frame()
            } else {
                None
            }
        });
        if let Some(frame) = replayed {
            if self.player_pads.is_none() {
                self.player_pads = Some(self.joypads());
            }
            self.set_joypads([frame.player1, frame.player2]);
            return (frame.player1, frame.player2);
        }
        // The run's input has stopped: the player's goes on, and it is what gets recorded.
        self.give_back_player_pads();
        if self.autorun.is_none() {
            return (0, 0);
        }
        self.core.autorun_input()
    }

    fn end_autorun_frame(&mut self, (player1, player2): (u8, u8)) {
        let Some(state) = self.autorun.as_mut() else {
            return;
        };
        if state.should_record_frame() {
            if state.record_frame(player1, player2) {
                let crc = self.core.screen_crc32();
                let state_bytes = self.checkpoint_state();
                if let Some(state) = self.autorun.as_mut() {
                    state.record_checkpoint(crc, state_bytes);
                }
            }
        } else if state.playback_checkpoint_due() {
            // The CRC is taken only on a checkpoint's frame, one in an interval.
            state.check_playback_checkpoint(self.core.screen_crc32());
        }
    }

    /// A run's checkpoint state as it is stored: the core's save state, deflated when the
    /// console is one that [`crate::platform::autorun::packs_checkpoint_states`] names, the rule
    /// the desktop reads too. An empty state (no game) stays empty, so it names no console.
    fn checkpoint_state(&self) -> Vec<u8> {
        checkpoint_state_for(
            self.core.system_type(),
            self.core.save_state_bytes().unwrap_or_default(),
        )
    }

    /// Applies the player's input (a key pressed or let go) to the core. While a replay holds
    /// pads 1 and 2 it lands on what the player holds instead, which goes back on the pads when
    /// the replay ends. Every binding's button setter goes through here.
    pub fn with_player_pads(&mut self, apply: impl FnOnce(&mut E)) {
        let Some(player) = self.player_pads else {
            apply(&mut self.core);
            return;
        };
        let run = self.joypads();
        self.set_joypads(player);
        apply(&mut self.core);
        self.player_pads = Some(self.joypads());
        self.set_joypads(run);
    }

    /// While a run is armed, a press or release of button `bit` on pad `port` (1 or 2) lands on
    /// what the player holds, which reaches the core only at the start of a frame that takes
    /// no input from the run: so it is recorded exactly as the game saw it, and never reaches
    /// a replay. A core that raises an interrupt on a press (the Game Boy) would otherwise take
    /// one between two frames that the run can neither record nor replay. Returns `false`,
    /// changing nothing, with no run armed: the caller applies the press itself.
    pub fn hold_player_button(&mut self, port: u8, bit: u8, pressed: bool) -> bool {
        if self.autorun.is_none() {
            return false;
        }
        let mut pads = self.player_pads.unwrap_or_else(|| self.joypads());
        let pad = &mut pads[usize::from(port.clamp(1, 2) - 1)];
        if pressed {
            *pad |= 1 << bit;
        } else {
            *pad &= !(1 << bit);
        }
        self.player_pads = Some(pads);
        true
    }

    fn give_back_player_pads(&mut self) {
        if let Some(player) = self.player_pads.take() {
            self.set_joypads(player);
        }
    }

    /// The pads as a run's frame holds them: the core's two autorun bytes, which on the SNES
    /// are player 1's twelve buttons and elsewhere joypads 1 and 2 (nr-u0d4).
    fn joypads(&self) -> [u8; 2] {
        let (player1, player2) = self.core.autorun_input();
        [player1, player2]
    }

    /// Puts a run's frame on the pads: the inverse of [`Self::joypads`]. On the SNES it also
    /// releases the second controller, which a run does not record.
    fn set_joypads(&mut self, [player1, player2]: [u8; 2]) {
        self.core.apply_autorun_input(player1, player2);
    }

    /// Arms a recording: every frame from now on is recorded, until [`Self::stop_autorun`].
    pub fn start_autorun_recording(&mut self) {
        self.autorun = Some(WasmAutorunState::new_recording());
    }

    /// Whether `bytes` is a run this console can replay from `checkpoint` (power-on when
    /// `None`), keeping on recording after it when `extend`. Nothing is armed.
    pub fn check_autorun_playback(
        &self,
        bytes: &[u8],
        checkpoint: Option<u32>,
        extend: bool,
    ) -> Result<(), String> {
        WasmAutorunState::new_playback(bytes, checkpoint, extend).map(|_| ())
    }

    /// Arms a replay of `bytes` from `checkpoint` (power-on when `None`), keeping on recording
    /// after it when `extend`. Starting at a checkpoint restores its state into the core first;
    /// a state the core cannot restore leaves no run armed.
    pub fn load_autorun_playback(
        &mut self,
        bytes: &[u8],
        checkpoint: Option<u32>,
        extend: bool,
    ) -> Result<(), String> {
        let (state, restore) = WasmAutorunState::new_playback(bytes, checkpoint, extend)?;
        // The run plays on the console it was recorded on, whatever the game runs on now: the
        // checkpoint's, or for a replay from power-on the run's last one (nr-516e.2).
        // An empty state (a recording stopped with no game) names no console.
        // Any console replays a packed state: a plain one passes through unchanged.
        let restore = restore.map(|saved| unpack_state(&saved)).transpose()?;
        // The run's last state is read only when no checkpoint is restored.
        let last = match restore {
            Some(_) => None,
            None => state
                .last_checkpoint_state()
                .map(unpack_state)
                .transpose()?,
        };
        if let Some(saved) = restore
            .as_deref()
            .or(last.as_deref())
            .filter(|saved| !saved.is_empty())
        {
            self.core.power_on_as_saved_in(saved)?;
        }
        if let Some(state_bytes) = restore {
            // A restored state holds the run's pads, not the player's: keep the player's.
            let player = self.player_pads.unwrap_or_else(|| self.joypads());
            self.core.load_state_bytes(&state_bytes)?;
            self.player_pads = Some(player);
        }
        self.autorun = Some(state);
        Ok(())
    }

    /// Ends the run and returns a recording as the bytes of its file, with a final checkpoint
    /// at the frame shown now; empty for a replay or no run at all.
    pub fn stop_autorun(&mut self) -> Vec<u8> {
        self.give_back_player_pads();
        let Some(mut state) = self.autorun.take() else {
            return Vec::new();
        };
        if !state.is_recording() {
            return Vec::new();
        }
        let state_bytes = self.checkpoint_state();
        state.finalize_recording(self.core.screen_crc32(), state_bytes)
    }

    /// Ends the run without saving anything.
    pub fn clear_autorun(&mut self) {
        self.give_back_player_pads();
        self.autorun = None;
    }

    /// Checkpoints of the armed run whose screen did not match the recording (0 with no run).
    pub fn autorun_crc_mismatches(&self) -> usize {
        self.autorun.as_ref().map_or(0, |s| s.crc_mismatches())
    }

    /// Checkpoints of the armed run compared with the recording so far (0 with no run).
    pub fn autorun_checkpoints_verified(&self) -> usize {
        self.autorun
            .as_ref()
            .map_or(0, |s| s.total_checkpoints_verified())
    }

    /// Whether a run is armed: recording or replaying.
    pub fn is_autorun_active(&self) -> bool {
        self.autorun.is_some()
    }

    /// Whether the run records: a recording, or a Keep-recording replay.
    pub fn autorun_is_recording(&self) -> bool {
        self.autorun.as_ref().is_some_and(|s| s.is_recording())
    }

    /// Whether the run is a pure replay.
    pub fn autorun_is_playback(&self) -> bool {
        self.autorun.as_ref().is_some_and(|s| s.is_playback())
    }

    /// Whether a pure replay has played every recorded frame.
    pub fn autorun_playback_finished(&self) -> bool {
        self.autorun
            .as_ref()
            .is_some_and(|s| s.is_playback_finished())
    }

    /// Whether the run's own input is playing: a pure replay, or a Keep-recording one still
    /// inside the recorded part.
    pub fn autorun_is_replaying(&self) -> bool {
        self.autorun.as_ref().is_some_and(|s| s.is_replaying())
    }

    /// Frames of the run played or recorded so far (0 with no run).
    pub fn autorun_frame_index(&self) -> u32 {
        self.autorun
            .as_ref()
            .map_or(0, |s| s.current_frame_index() as u32)
    }

    /// The run's length in frames: what was recorded so far, or the loaded run's length.
    pub fn autorun_total_frames(&self) -> u32 {
        self.autorun.as_ref().map_or(0, |s| s.total_frames() as u32)
    }
}

/// A `width` × `height` RGBA8888 frame, black and fully opaque: what a console shows with no game.
pub fn opaque_black_rgba(width: u32, height: u32) -> Vec<u8> {
    [0, 0, 0, 0xFF].repeat((width * height) as usize)
}

/// The page's checkpoint number: 0-based, or negative for power-on.
pub fn checkpoint_from_js(checkpoint_idx: i32) -> Option<u32> {
    u32::try_from(checkpoint_idx).ok()
}

/// Generates the exported methods that every console binding forwards unchanged to the
/// [`WebConsole`] in its `web` field. The JavaScript names are the page's, so they stay as they are.
#[cfg(feature = "wasm")]
macro_rules! web_console_bindings {
    ($shell:ident) => {
        #[::wasm_bindgen::prelude::wasm_bindgen]
        impl $shell {
            /// Drain the toast messages waiting for the page, the core's included.
            pub fn drain_toasts(&mut self) -> Vec<::wasm_bindgen::JsValue> {
                self.web
                    .drain_toasts()
                    .into_iter()
                    .map(::wasm_bindgen::JsValue::from)
                    .collect()
            }

            /// F8 and the Palette/Colors buttons: whatever F8 does in the running game. Returns
            /// the corner message for the page to show, or `""` when nothing changed.
            pub fn cycle_palette(&mut self) -> String {
                self.web.f8_action()
            }

            /// The hash network play compares (nr-ayk5.6): the same on two games that are the
            /// same, whatever audio the page has taken out yet; 0 when there is no game.
            pub fn state_hash(&self) -> u32 {
                crate::platform::emulator::Emulator::netplay_state_hash(self.web.core())
                    .unwrap_or(0)
            }

            /// Collect all pending mono audio samples; empty while muted. Call after each frame.
            pub fn get_audio_samples(&mut self) -> Vec<f32> {
                self.web.audio_samples()
            }

            /// Set the emulator audio output sample rate in Hz.
            pub fn set_audio_sample_rate(&mut self, sample_rate: f32) {
                self.web.set_audio_sample_rate(sample_rate);
            }

            /// Set audio mute state.
            pub fn set_audio_muted(&mut self, muted: bool) {
                self.web.set_audio_muted(muted);
            }

            /// Returns `true` if audio is currently muted.
            pub fn is_audio_muted(&self) -> bool {
                self.web.is_audio_muted()
            }

            /// Arm a recording of a run: every frame from now on is recorded. Call before
            /// `load_rom`, so the run starts at power-on; `stop_autorun` saves it.
            pub fn start_autorun_recording(&mut self) {
                self.web.start_autorun_recording();
            }

            /// Whether `bytes` is a run this core can replay from `checkpoint_idx` (0-based, or
            /// -1 for power-on), keeping on recording after it when `extend`. Arms nothing.
            pub fn check_autorun_playback(
                &self,
                bytes: &[u8],
                checkpoint_idx: i32,
                extend: bool,
            ) -> Result<(), ::wasm_bindgen::JsValue> {
                self.web
                    .check_autorun_playback(
                        bytes,
                        $crate::web_console::checkpoint_from_js(checkpoint_idx),
                        extend,
                    )
                    .map_err(|e| ::wasm_bindgen::JsValue::from_str(&e))
            }

            /// Arm a replay of `bytes` from `checkpoint_idx` (0-based, or -1 for power-on),
            /// keeping on recording after it when `extend`. Call after `load_rom`: starting at a
            /// checkpoint restores its state into the core.
            pub fn load_autorun_playback(
                &mut self,
                bytes: &[u8],
                checkpoint_idx: i32,
                extend: bool,
            ) -> Result<(), ::wasm_bindgen::JsValue> {
                self.web
                    .load_autorun_playback(
                        bytes,
                        $crate::web_console::checkpoint_from_js(checkpoint_idx),
                        extend,
                    )
                    .map_err(|e| ::wasm_bindgen::JsValue::from_str(&e))
            }

            /// End the run and return a recording's file bytes, for the page to download;
            /// empty for a replay or no run.
            pub fn stop_autorun(&mut self) -> Vec<u8> {
                self.web.stop_autorun()
            }

            /// End the run without saving anything.
            pub fn clear_autorun(&mut self) {
                self.web.clear_autorun();
            }

            /// Returns `true` while a run is armed, recording or replaying.
            pub fn is_autorun_active(&self) -> bool {
                self.web.is_autorun_active()
            }

            /// Returns `true` while the run records: a recording, or a Keep-recording replay.
            pub fn autorun_is_recording(&self) -> bool {
                self.web.autorun_is_recording()
            }

            /// Returns `true` while the run is a pure replay.
            pub fn autorun_is_playback(&self) -> bool {
                self.web.autorun_is_playback()
            }

            /// Checkpoints whose screen did not match the recording (0 with no run).
            pub fn autorun_crc_mismatches(&self) -> usize {
                self.web.autorun_crc_mismatches()
            }

            /// Checkpoints compared with the recording so far (0 with no run).
            pub fn autorun_checkpoints_verified(&self) -> usize {
                self.web.autorun_checkpoints_verified()
            }

            /// Returns `true` once a pure replay has played every recorded frame: the page
            /// stops the game then.
            pub fn autorun_playback_finished(&self) -> bool {
                self.web.autorun_playback_finished()
            }

            /// Returns `true` while the run's own input plays: a pure replay, or a
            /// Keep-recording one still inside its recorded part. The Record chip says
            /// Replaying exactly then.
            pub fn autorun_is_replaying(&self) -> bool {
                self.web.autorun_is_replaying()
            }

            /// Frames of the run played or recorded so far (0 with no run).
            pub fn autorun_frame_index(&self) -> u32 {
                self.web.autorun_frame_index()
            }

            /// The run's length in frames: what was recorded so far, or the loaded run's.
            pub fn autorun_total_frames(&self) -> u32 {
                self.web.autorun_total_frames()
            }
        }
    };
}
#[cfg(feature = "wasm")]
pub(crate) use web_console_bindings;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gb::GameBoy;
    use crate::platform::app_context::AppContext;
    use crate::platform::autorun::{AutorunFile, AutorunFormat, CHECKPOINT_INTERVAL_FRAMES};
    use crate::platform::frontend_toasts::cartridge_load_toast_message;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn web_gb() -> WebConsole<GameBoy> {
        let app_context = Rc::new(RefCell::new(
            AppContext::new_with_config(Default::default()),
        ));
        WebConsole::new(GameBoy::new(app_context))
    }

    /// A 32 KB ROM-only cartridge with a valid header checksum; its code is all NOPs.
    fn minimal_gb_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    fn raise_core_toast(web: &WebConsole<GameBoy>, text: &str) {
        web.core().app_context().borrow_mut().add_toast(text);
    }

    #[test]
    fn deferred_buttons_come_back_releases_first_and_once() {
        let mut web = web_gb();
        web.defer_button(0, true);
        web.defer_button(4, true);
        web.defer_button(6, true);
        web.defer_button(6, false);
        assert_eq!(
            web.take_deferred_buttons(),
            [(6, false), (0, true), (4, true)]
        );
        assert!(web.take_deferred_buttons().is_empty());
    }

    #[test]
    fn a_new_game_drops_the_deferred_buttons() {
        let mut web = web_gb();
        web.defer_button(0, true);
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        assert!(web.take_deferred_buttons().is_empty());
    }

    #[test]
    fn drain_toasts_forwards_the_core_toasts_once() {
        let mut web = web_gb();
        raise_core_toast(&web, "from the core");
        assert_eq!(web.drain_toasts(), ["from the core"]);
        assert!(web.drain_toasts().is_empty());
    }

    #[test]
    fn a_successful_load_says_so_after_what_the_core_said() {
        let mut web = web_gb();
        raise_core_toast(&web, "from the core");
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        assert!(web.rom_loaded());
        assert_eq!(
            web.drain_toasts(),
            [
                "from the core".to_string(),
                cartridge_load_toast_message("game.gb", true)
            ]
        );
    }

    #[test]
    fn a_failed_load_leaves_no_game_and_raises_no_message() {
        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        let _ = web.drain_toasts();
        assert!(web.load_rom(&[0u8; 16], "broken.gb").is_err());
        assert!(!web.rom_loaded());
        assert!(web.drain_toasts().is_empty());
    }

    #[test]
    fn a_refusal_leaves_no_game_and_says_only_what_the_core_said() {
        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        let _ = web.drain_toasts();
        web.defer_button(0, true);
        raise_core_toast(&web, "from the core");
        web.record_refusal();
        assert!(!web.rom_loaded());
        assert!(web.take_deferred_buttons().is_empty());
        assert_eq!(web.drain_toasts(), ["from the core"]);
    }

    #[test]
    fn muted_audio_returns_nothing_and_discards_what_was_queued() {
        let mut unmuted = web_gb();
        unmuted
            .load_rom(&minimal_gb_rom(), "game.gb")
            .expect("loads");
        unmuted.run_until_frame_ready();
        assert!(!unmuted.audio_samples().is_empty(), "a frame makes sound");

        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        web.run_until_frame_ready();
        web.set_audio_muted(true);
        assert!(web.is_audio_muted());
        // No read while muted: muting itself must throw the queued sound away.
        web.set_audio_muted(false);
        assert!(!web.is_audio_muted());
        assert!(
            web.audio_samples().is_empty(),
            "what was queued before muting is gone"
        );
    }

    #[test]
    fn audio_samples_while_muted_are_empty() {
        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        web.set_audio_muted(true);
        web.run_until_frame_ready();
        assert!(web.audio_samples().is_empty());
    }

    #[test]
    fn muted_stereo_audio_returns_nothing() {
        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        web.run_until_frame_ready();
        let stereo = web.audio_samples_stereo();
        assert!(
            !stereo.is_empty() && stereo.len().is_multiple_of(2),
            "interleaved"
        );
        web.run_until_frame_ready();
        web.set_audio_muted(true);
        assert!(web.audio_samples_stereo().is_empty());
    }

    #[test]
    fn f8_without_a_game_returns_an_empty_message() {
        assert_eq!(web_gb().f8_action(), "");
    }

    #[test]
    fn run_until_frame_ready_finishes_one_frame() {
        let mut web = web_gb();
        web.load_rom(&minimal_gb_rom(), "game.gb").expect("loads");
        assert!(!web.core().sample_ready(), "nothing has run yet");
        web.run_until_frame_ready();
        assert!(web.core().sample_ready(), "a frame's worth of the core ran");
        assert!(!web.core().is_ready_to_render(), "the frame was taken");
    }

    /// A console whose every tick is a whole frame, and whose picture and state are the
    /// input history: a replay that plays anything but the recorded input, or restores the
    /// wrong state, shows a different picture at the next checkpoint.
    struct FakeCore {
        app_context: crate::platform::app_context::SharedAppContext,
        ready: bool,
        pads: [u8; 2],
        frames: u32,
        history: u32,
        /// The saved states it was asked to power on as, in order.
        powered_on_as: Vec<Vec<u8>>,
        /// Calls of its own run loop, [`Emulator::run_cycles`].
        runs: u32,
    }

    impl FakeCore {
        fn new() -> Self {
            Self {
                app_context: Rc::new(RefCell::new(
                    AppContext::new_with_config(Default::default()),
                )),
                ready: false,
                pads: [0; 2],
                frames: 0,
                history: 0,
                powered_on_as: Vec::new(),
                runs: 0,
            }
        }

        /// What a save state holds: the pads too, as a console's does.
        fn state(&self) -> [u32; 3] {
            let pads = u32::from(self.pads[0]) | (u32::from(self.pads[1]) << 8);
            [self.frames, self.history, pads]
        }
    }

    impl Emulator for FakeCore {
        fn system_type(&self) -> crate::platform::emulator::SystemType {
            crate::platform::emulator::SystemType::GameBoy
        }
        fn allowed_shaders(&self) -> &'static [&'static str] {
            &[]
        }
        fn load_rom(&mut self, _bytes: &[u8], _name: &str) -> Result<(), String> {
            *self = Self::new();
            Ok(())
        }
        fn run_cycles(&mut self, cycles: u64) -> u64 {
            self.runs += 1;
            crate::platform::emulator::run_steps_until(
                self,
                cycles,
                Self::run_tick,
                Self::is_ready_to_render,
            )
        }
        fn run_tick(&mut self) -> u8 {
            self.frames += 1;
            let pads = u32::from(self.pads[0]) | (u32::from(self.pads[1]) << 8);
            self.history = self.history.wrapping_mul(31).wrapping_add(pads + 1);
            self.ready = true;
            1
        }
        fn is_ready_to_render(&self) -> bool {
            self.ready
        }
        fn clear_ready_to_render(&mut self) {
            self.ready = false;
        }
        fn screen_width(&self) -> u32 {
            1
        }
        fn screen_height(&self) -> u32 {
            1
        }
        fn screen_snapshot(&self) -> Vec<u8> {
            self.history.to_le_bytes().to_vec()
        }
        fn screen_crc32(&self) -> u32 {
            crate::platform::autorun::crc32(&self.screen_snapshot())
        }
        fn sample_ready(&self) -> bool {
            false
        }
        fn get_sample(&mut self) -> Option<f32> {
            None
        }
        fn set_audio_sample_rate(&mut self, _rate: f32) {}
        fn set_button(&mut self, port: u8, button_id: u8, pressed: bool) {
            let pad = &mut self.pads[usize::from(port - 1)];
            if pressed {
                *pad |= 1 << button_id;
            } else {
                *pad &= !(1 << button_id);
            }
        }
        fn set_joypad_button_states(&mut self, port: u8, state: u8) {
            self.pads[usize::from(port - 1)] = state;
        }
        fn get_joypad_button_states(&self, port: u8) -> u8 {
            self.pads[usize::from(port - 1)]
        }
        fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
            serde_json::to_vec(&self.state()).map_err(|e| e.to_string())
        }
        fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
            let [frames, history, pads]: [u32; 3] =
                serde_json::from_slice(data).map_err(|e| e.to_string())?;
            [self.frames, self.history] = [frames, history];
            self.pads = [pads as u8, (pads >> 8) as u8];
            Ok(())
        }
        fn power_on_as_saved_in(&mut self, state: &[u8]) -> Result<(), String> {
            self.powered_on_as.push(state.to_vec());
            Ok(())
        }
        fn reset(&mut self, _soft_reset: bool) {}
        fn save_ram(&self) -> Result<(), String> {
            Ok(())
        }
        fn app_context(&self) -> &crate::platform::app_context::SharedAppContext {
            &self.app_context
        }
        fn target_frame_duration(&self) -> std::time::Duration {
            std::time::Duration::ZERO
        }
        fn f8_action(&mut self) -> Option<String> {
            None
        }
    }

    fn loaded_fake() -> WebConsole<FakeCore> {
        let mut web = WebConsole::new(FakeCore::new());
        web.load_rom(&[], "game.gb").expect("loads");
        web
    }

    /// Both players' input for frame `i` of a recording: different every frame.
    fn input(i: usize) -> (u8, u8) {
        ((i * 7 % 256) as u8, (i * 13 % 256) as u8)
    }

    /// Records `frames` frames from power-on, with [`input`]'s input, and returns the saved run.
    fn record(frames: usize) -> Vec<u8> {
        let mut web = WebConsole::new(FakeCore::new());
        web.start_autorun_recording();
        web.load_rom(&[], "game.gb").expect("loads");
        for i in 0..frames {
            let (p1, p2) = input(i);
            web.core_mut().set_joypad_button_states(1, p1);
            web.core_mut().set_joypad_button_states(2, p2);
            web.run_until_frame_ready();
        }
        web.stop_autorun()
    }

    /// Replays `web`'s armed run to its end; returns (CRC mismatches, checkpoints verified).
    fn replay_to_the_end(web: &mut WebConsole<FakeCore>) -> (usize, usize) {
        while !web.autorun_playback_finished() {
            // The player's keys lose to the run's.
            web.core_mut().set_joypad_button_states(1, 0xFF);
            web.run_until_frame_ready();
        }
        let state = web.autorun.as_ref().expect("still armed");
        (state.crc_mismatches(), state.total_checkpoints_verified())
    }

    /// A run's file read back, in either form.
    fn run_file(run: &[u8]) -> AutorunFile {
        crate::platform::autorun::autorun_from_bytes(run, None).expect("a run")
    }

    /// `run` changed by `edit`, saved again in the binary form the web writes.
    fn edited_run(run: &[u8], edit: impl FnOnce(&mut AutorunFile)) -> Vec<u8> {
        let mut file = run_file(run);
        edit(&mut file);
        crate::platform::autorun::autorun_to_bytes(&file, AutorunFormat::Binary, None)
            .expect("encodes")
    }

    fn checkpoint_state(run: &[u8], checkpoint: usize) -> Vec<u8> {
        run_file(run).checkpoints[checkpoint].state_bytes.clone()
    }

    fn last_checkpoint_state(run: &[u8]) -> Vec<u8> {
        run_file(run)
            .checkpoints
            .last()
            .expect("checkpoints")
            .state_bytes
            .clone()
    }

    #[test]
    fn a_replay_from_power_on_powers_on_the_console_its_run_was_recorded_on() {
        let run = record(3);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert_eq!(web.core().powered_on_as, vec![last_checkpoint_state(&run)]);
    }

    #[test]
    fn a_replay_from_a_checkpoint_powers_on_the_console_that_checkpoint_was_saved_on() {
        let run = record(CHECKPOINT_INTERVAL_FRAMES as usize + 2);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, Some(0), false)
            .expect("plays");
        assert_eq!(web.core().powered_on_as, vec![checkpoint_state(&run, 0)]);
    }

    #[test]
    fn a_replay_from_power_on_of_a_run_whose_last_state_is_empty_powers_on_nothing() {
        let run = edited_run(&record(3), |file| {
            for checkpoint in &mut file.checkpoints {
                checkpoint.state_bytes.clear();
            }
        });
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert!(web.core().powered_on_as.is_empty());
    }

    #[test]
    fn a_press_with_no_run_armed_is_not_held() {
        let mut web = loaded_fake();
        assert!(!web.hold_player_button(1, 3, true), "the caller applies it");
        assert_eq!(web.core().pads, [0, 0]);
    }

    #[test]
    fn a_press_while_recording_reaches_the_core_at_the_next_frame_and_is_recorded() {
        let mut web = WebConsole::new(FakeCore::new());
        web.start_autorun_recording();
        web.load_rom(&[], "game.gb").expect("loads");
        assert!(web.hold_player_button(1, 3, true));
        assert_eq!(web.core().pads, [0, 0], "not between frames");
        web.run_until_frame_ready();
        assert_eq!(web.core().pads, [0x08, 0], "at the frame");
        let run = web.stop_autorun();
        let mut replay = loaded_fake();
        replay
            .load_autorun_playback(&run, None, false)
            .expect("plays");
        replay.run_until_frame_ready();
        assert_eq!(replay.core().pads[0], 0x08, "the press was recorded");
    }

    #[test]
    fn a_press_into_a_replay_never_reaches_the_core_and_is_handed_back_after() {
        let run = record(3);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        web.run_until_frame_ready();
        let replayed = web.core().pads;
        assert!(web.hold_player_button(1, 0, true));
        assert_eq!(web.core().pads, replayed, "the run's input stays");
        web.run_until_frame_ready();
        assert_eq!(web.core().pads, [input(1).0, input(1).1]);
        web.clear_autorun();
        assert_eq!(web.core().pads, [0x01, 0], "the player's, press included");
    }

    #[test]
    fn a_recording_replays_the_input_it_recorded() {
        let run = record(5);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert!(web.autorun_is_replaying() && web.autorun_is_playback());
        for i in 0..5 {
            web.core_mut().set_joypad_button_states(1, 0xFF);
            web.run_until_frame_ready();
            assert_eq!(
                (
                    web.core().get_joypad_button_states(1),
                    web.core().get_joypad_button_states(2)
                ),
                input(i),
                "frame {i}"
            );
        }
        assert!(web.autorun_playback_finished());
    }

    #[test]
    fn a_replay_of_a_recording_verifies_every_checkpoint() {
        let frames = 2 * CHECKPOINT_INTERVAL_FRAMES as usize + 5;
        let run = record(frames);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert_eq!(web.autorun_total_frames(), frames as u32);
        assert_eq!(
            replay_to_the_end(&mut web),
            (0, 3),
            "two periodic, one final"
        );
    }

    #[test]
    fn a_replay_that_plays_differently_is_caught_at_its_checkpoint() {
        let run = edited_run(&record(4), |file| file.checkpoints[0].screen_crc = 0);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert_eq!(replay_to_the_end(&mut web), (1, 1));
    }

    #[test]
    fn a_run_of_no_frames_replays_without_failing() {
        let run = record(0);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert!(web.autorun_playback_finished());
        web.run_until_frame_ready(); // the page draws one more frame before it stops
        assert_eq!(web.autorun_frame_index(), 0);
    }

    #[test]
    fn a_checkpoint_holds_the_cores_own_save_state() {
        let interval = CHECKPOINT_INTERVAL_FRAMES as usize;
        let run = record(interval + 2);
        let mut web = WebConsole::new(FakeCore::new());
        web.load_rom(&[], "game.gb").expect("loads");
        for i in 0..interval {
            let (p1, p2) = input(i);
            web.core_mut().set_joypad_button_states(1, p1);
            web.core_mut().set_joypad_button_states(2, p2);
            web.run_until_frame_ready();
        }
        assert_eq!(
            checkpoint_state(&run, 0),
            web.core().save_state_bytes().expect("saves")
        );
    }

    #[test]
    fn a_replay_from_a_checkpoint_restores_its_state_and_plays_on() {
        let frames = CHECKPOINT_INTERVAL_FRAMES as usize + 7;
        let run = record(frames);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, Some(0), false)
            .expect("plays");
        assert_eq!(
            web.core().save_state_bytes().expect("saves"),
            checkpoint_state(&run, 0)
        );
        assert_eq!(web.autorun_frame_index(), CHECKPOINT_INTERVAL_FRAMES);
        assert_eq!(replay_to_the_end(&mut web), (0, 1), "the final checkpoint");
    }

    #[test]
    fn keep_recording_replays_then_records_the_players_input() {
        let run = record(3);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, true).expect("plays");
        assert!(web.autorun_is_recording() && web.autorun_is_replaying());
        for _ in 0..3 {
            web.run_until_frame_ready();
        }
        assert!(!web.autorun_is_replaying(), "the recorded part has ended");
        web.with_player_pads(|core| {
            core.set_joypad_button_states(1, 0x5A);
            core.set_joypad_button_states(2, 0xA5);
        });
        web.run_until_frame_ready();
        let extended = web.stop_autorun();

        let mut replay = loaded_fake();
        replay
            .load_autorun_playback(&extended, None, false)
            .expect("plays");
        assert_eq!(replay.autorun_total_frames(), 4);
        for _ in 0..4 {
            replay.run_until_frame_ready();
        }
        assert_eq!(
            (
                replay.core().get_joypad_button_states(1),
                replay.core().get_joypad_button_states(2)
            ),
            (0x5A, 0xA5)
        );
    }

    fn pads(web: &WebConsole<FakeCore>) -> (u8, u8) {
        (
            web.core().get_joypad_button_states(1),
            web.core().get_joypad_button_states(2),
        )
    }

    /// The input each frame of `run` replays.
    fn replayed_input(run: &[u8]) -> Vec<(u8, u8)> {
        let mut web = loaded_fake();
        web.load_autorun_playback(run, None, false).expect("plays");
        let mut frames = Vec::new();
        while !web.autorun_playback_finished() {
            web.run_until_frame_ready();
            frames.push(pads(&web));
        }
        frames
    }

    /// nr-edea: a Keep-recording run whose last frame holds buttons, extended while the player
    /// holds none, records none after the replay and runs none either: the replay put the
    /// run's buttons on the pads, and they must not stay there once it ends.
    #[test]
    fn keep_recording_lets_go_of_the_runs_buttons_when_the_player_holds_none() {
        let run = record(3);
        assert_ne!(input(2), (0, 0), "the run ends holding buttons");
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, true).expect("plays");
        for _ in 0..3 {
            web.run_until_frame_ready();
        }
        assert_eq!(pads(&web), input(2), "the replay holds the run's buttons");
        for _ in 0..2 {
            web.run_until_frame_ready();
        }
        assert_eq!(pads(&web), (0, 0), "the player holds nothing");
        let extended = web.stop_autorun();
        assert_eq!(
            replayed_input(&extended),
            [input(0), input(1), input(2), (0, 0), (0, 0)]
        );
    }

    /// nr-edea: what the player presses and lets go of during the replay is what runs after it.
    #[test]
    fn after_a_replay_the_pads_hold_what_the_player_holds() {
        let run = record(3);
        let mut web = loaded_fake();
        web.with_player_pads(|core| core.set_button(1, 0, true)); // held from before the replay
        web.load_autorun_playback(&run, None, true).expect("plays");
        web.run_until_frame_ready();
        web.with_player_pads(|core| core.set_button(1, 0, false));
        web.with_player_pads(|core| core.set_button(2, 3, true));
        assert_eq!(pads(&web), input(0), "the run's buttons stay on the pads");
        for _ in 0..3 {
            web.run_until_frame_ready();
        }
        assert_eq!(pads(&web), (0, 1 << 3));
        let extended = web.stop_autorun();
        assert_eq!(replayed_input(&extended)[3], (0, 1 << 3));
    }

    /// nr-edea: a replay from a checkpoint restores the run's pads with its state, and still
    /// gives the player's back when it ends.
    #[test]
    fn a_replay_from_a_checkpoint_gives_back_the_pads_the_player_held_before_it() {
        let frames = CHECKPOINT_INTERVAL_FRAMES as usize + 2;
        let run = record(frames);
        let mut web = loaded_fake();
        web.with_player_pads(|core| core.set_button(2, 6, true));
        web.load_autorun_playback(&run, Some(0), false)
            .expect("plays");
        while !web.autorun_playback_finished() {
            web.run_until_frame_ready();
        }
        web.run_until_frame_ready();
        assert_eq!(pads(&web), (0, 1 << 6));
    }

    /// nr-edea: a plain replay that has played every frame gives the pads back to the player.
    #[test]
    fn a_finished_replay_gives_the_pads_back_to_the_player() {
        let run = record(3);
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, None, false).expect("plays");
        while !web.autorun_playback_finished() {
            web.run_until_frame_ready();
        }
        assert_eq!(pads(&web), input(2));
        web.run_until_frame_ready(); // the page draws one more frame before it stops
        assert_eq!(pads(&web), (0, 0));
    }

    /// nr-edea: ending a run mid-replay gives the pads back to the player at once.
    #[test]
    fn ending_a_run_mid_replay_gives_the_pads_back_to_the_player() {
        let run = record(3);
        for end in [
            (|web: &mut WebConsole<FakeCore>| web.clear_autorun()) as fn(&mut _),
            |web| {
                web.stop_autorun();
            },
        ] {
            let mut web = loaded_fake();
            web.with_player_pads(|core| core.set_button(1, 7, true));
            web.load_autorun_playback(&run, None, true).expect("plays");
            web.run_until_frame_ready();
            web.run_until_frame_ready();
            end(&mut web);
            assert_eq!(pads(&web), (1 << 7, 0));
        }
    }

    #[test]
    fn a_state_the_core_cannot_restore_arms_nothing() {
        let run = edited_run(&record(2), |file| {
            file.checkpoints[0].state_bytes = vec![1, 2, 3];
        });
        let mut web = loaded_fake();
        assert!(web.load_autorun_playback(&run, Some(0), false).is_err());
        assert!(!web.is_autorun_active());
    }

    #[test]
    fn checking_a_run_arms_nothing_and_changes_nothing() {
        let run = record(2);
        let mut web = loaded_fake();
        web.run_until_frame_ready();
        let before = web.core().state();
        web.check_autorun_playback(&run, Some(0), true)
            .expect("readable");
        assert!(!web.is_autorun_active());
        assert_eq!(web.core().state(), before);
    }

    #[test]
    fn an_unreadable_run_is_refused_and_arms_nothing() {
        let mut web = loaded_fake();
        assert!(
            web.check_autorun_playback(b"not a run", None, false)
                .is_err()
        );
        assert!(
            web.load_autorun_playback(b"not a run", None, false)
                .is_err()
        );
        assert!(
            web.check_autorun_playback(&record(1), Some(5), false)
                .is_err()
        );
        assert!(!web.is_autorun_active());
    }

    #[test]
    fn stopping_without_a_recording_returns_nothing_and_clears_the_run() {
        let run = record(1);
        let mut web = loaded_fake();
        assert!(web.stop_autorun().is_empty(), "no run at all");
        web.load_autorun_playback(&run, None, false).expect("plays");
        assert!(web.stop_autorun().is_empty(), "a replay saves nothing");
        assert!(!web.is_autorun_active());
    }

    #[test]
    fn clearing_a_recording_saves_nothing() {
        let mut web = loaded_fake();
        web.start_autorun_recording();
        web.run_until_frame_ready();
        web.clear_autorun();
        assert!(!web.is_autorun_active());
        assert!(web.stop_autorun().is_empty());
    }

    #[test]
    fn status_reads_idle_with_no_run() {
        let web = loaded_fake();
        assert!(!web.is_autorun_active());
        assert!(!web.autorun_is_recording());
        assert!(!web.autorun_is_playback());
        assert!(!web.autorun_is_replaying());
        assert!(!web.autorun_playback_finished());
        assert_eq!(web.autorun_frame_index(), 0);
        assert_eq!(web.autorun_total_frames(), 0);
    }

    #[test]
    fn a_frame_is_run_in_one_call_of_the_core_s_own_loop() {
        let mut web = loaded_fake();
        web.run_until_frame_ready();
        web.run_until_frame_ready();
        assert_eq!(web.core().runs, 2);
        assert!(!web.core().is_ready_to_render(), "the frame was taken");
    }

    #[test]
    fn a_recording_armed_before_loading_counts_its_frames() {
        let mut web = WebConsole::new(FakeCore::new());
        web.start_autorun_recording();
        web.load_rom(&[], "game.gb").expect("loads");
        assert!(web.autorun_is_recording() && !web.autorun_is_replaying());
        web.run_until_frame_ready();
        web.run_until_frame_ready();
        assert_eq!(web.autorun_frame_index(), 2);
        assert_eq!(web.autorun_total_frames(), 2);
    }

    #[test]
    fn a_frame_run_another_way_is_recorded_too() {
        let mut web = loaded_fake();
        web.start_autorun_recording();
        web.run_frame_with(|core| {
            core.run_tick();
        });
        assert_eq!(web.autorun_frame_index(), 1);
    }

    /// A checkpoint's CRC is the core's own `screen_crc32`, the one the desktop verifies a run
    /// with: an NES run recorded on the web checks out on the desktop. It used to be the CRC of
    /// the picture cropped by the default 8-line vertical overscan, which never matched there.
    #[test]
    fn an_nes_checkpoint_has_the_crc_the_desktop_verifies() {
        let app_context = Rc::new(RefCell::new(AppContext::new_with_config(
            crate::nes::console::Config::default(),
        )));
        let mut web = WebConsole::new(crate::nes::console::Nes::new(app_context));
        web.core()
            .get_screen_buffer()
            .set_pixel(17, 2, 0x21, 0x42, 0x63);
        web.start_autorun_recording();
        let run = web.stop_autorun();
        let crc = run_file(&run).checkpoints[0].screen_crc;
        assert_eq!(crc, Emulator::screen_crc32(web.core()));
        let cropped = web.core().get_screen_buffer().cropped_snapshot(0, 8);
        assert_ne!(
            crc,
            crate::platform::autorun::crc32(&cropped),
            "the row is outside the crop"
        );
    }

    /// An NES run recorded on the web of `frames` frames, with the real core's save states.
    fn nes_web_recording(frames: usize) -> Vec<u8> {
        let app_context = Rc::new(RefCell::new(AppContext::new_with_config(
            crate::nes::console::Config::default(),
        )));
        let mut web = WebConsole::new(crate::nes::console::Nes::new(app_context));
        web.start_autorun_recording();
        for _ in 0..frames {
            web.autorun.as_mut().expect("recording").record_frame(0, 0);
        }
        let state = web.checkpoint_state();
        web.autorun
            .as_mut()
            .expect("recording")
            .record_checkpoint(0x5A5A, state);
        web.stop_autorun()
    }

    #[test]
    fn an_nes_web_run_is_much_smaller_than_the_old_pretty_json() {
        let run = nes_web_recording(CHECKPOINT_INTERVAL_FRAMES as usize);
        let file = run_file(&run);
        let old = crate::platform::autorun::autorun_to_bytes(&file, AutorunFormat::Json, None)
            .expect("encodes");
        assert!(
            run.len() * 5 < old.len(),
            "binary {} bytes against {} as JSON",
            run.len(),
            old.len()
        );
    }

    #[test]
    fn a_web_run_saved_next_to_the_game_loads_in_the_desktop_loader() {
        let run = nes_web_recording(CHECKPOINT_INTERVAL_FRAMES as usize + 5);
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("Zelda.autorun");
        std::fs::write(&path, &run).expect("download");
        let desktop = crate::platform::autorun::load_autorun_file(&path, None).expect("loads");
        assert_eq!(desktop, run_file(&run));
        assert_eq!(desktop.checkpoints.len(), 2);
    }

    /// The NES config both sides of a web-to-desktop replay use: RAM powers on zeroed, as the
    /// headless autorun checks run it, so the two consoles start from the same machine.
    fn deterministic_nes_config() -> crate::nes::console::Config {
        let mut config = crate::nes::console::Config::default();
        config.frontend.ram_init_mode = crate::nes::console::RamInitMode::Zero;
        config
    }

    #[test]
    fn a_web_run_of_a_real_game_replays_on_the_desktop_with_every_checkpoint_matching() {
        // Review of PR #3464: proves the replay, not just the load. allpads draws what it reads
        // from the pads, so the held buttons change the screen the CRCs compare.
        let rom = std::fs::read("roms/nes/automated_tests/allpads-r9/allpads.nes").expect("rom");
        let app_context = Rc::new(RefCell::new(AppContext::new_with_config(
            deterministic_nes_config(),
        )));
        let mut web = WebConsole::new(crate::nes::console::Nes::new(app_context));
        web.start_autorun_recording();
        web.load_rom(&rom, "allpads.nes").expect("loads");
        for frame in 0..(2 * CHECKPOINT_INTERVAL_FRAMES as usize + 10) {
            web.core_mut()
                .set_joypad_button_states(1, if (100..400).contains(&frame) { 0x81 } else { 0 });
            web.run_until_frame_ready();
        }
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("allpads.autorun");
        std::fs::write(&path, web.stop_autorun()).expect("download");

        let run = crate::platform::autorun::load_autorun_file(&path, None).expect("loads");
        assert_eq!(
            run.checkpoints.len(),
            3,
            "two interval checkpoints and a last one"
        );
        let mut desktop = crate::platform::emulator::Console::new_nes(AppContext::new_with_config(
            deterministic_nes_config(),
        ));
        desktop.load_rom(&rom, "allpads.nes").expect("loads");
        let mut crcs = Vec::new();
        let verified =
            crate::platform::autorun::replay_checkpoint_crcs(&mut desktop, &run, |_, crc| {
                crcs.push(crc)
            });
        assert_eq!(verified, 3);
        let recorded: Vec<u32> = run.checkpoints.iter().map(|cp| cp.screen_crc).collect();
        assert_eq!(crcs, recorded);
        assert_ne!(
            recorded[0], recorded[2],
            "the held buttons changed the screen"
        );
    }

    #[test]
    fn a_run_the_desktop_saved_replays_on_the_web() {
        let file = run_file(&record(CHECKPOINT_INTERVAL_FRAMES as usize + 3));
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("Zelda.autorun");
        crate::platform::autorun::save_autorun_file(&path, &file, AutorunFormat::Binary, None)
            .expect("the desktop saves");
        let desktop_run = std::fs::read(&path).expect("read");
        let mut web = loaded_fake();
        web.load_autorun_playback(&desktop_run, Some(0), false)
            .expect("plays from its checkpoint");
        assert_eq!(web.autorun_frame_index(), CHECKPOINT_INTERVAL_FRAMES);
        assert_eq!(replay_to_the_end(&mut web).0, 0, "no checkpoint differs");
    }

    #[test]
    fn a_negative_checkpoint_from_the_page_is_power_on() {
        assert_eq!(checkpoint_from_js(-1), None);
        assert_eq!(checkpoint_from_js(0), Some(0));
        assert_eq!(checkpoint_from_js(7), Some(7));
    }

    #[test]
    fn opaque_black_rgba_is_black_and_opaque() {
        let rgba = opaque_black_rgba(3, 2);
        assert_eq!(rgba.len(), 3 * 2 * 4);
        for pixel in rgba.as_chunks::<4>().0 {
            assert_eq!(pixel, &[0, 0, 0, 0xFF]);
        }
    }

    // ── nr-u0d4: a SNES run is player 1's twelve buttons, as the desktop records it ──

    /// SNES platform button ids (`crate::snes::input::button_from_id`) and core ports.
    const SNES_A: u8 = 0;
    const SNES_START: u8 = 3;
    const SNES_LEFT: u8 = 6;
    const SNES_L: u8 = 8;
    const SNES_Y: u8 = 11;
    const SNES_PLAYER1: u8 = 0;
    const SNES_PLAYER2: u8 = 1;

    fn snes_rom() -> Vec<u8> {
        crate::snes::test_support::minimal_lorom(b"AUTORUN")
    }

    fn web_snes() -> WebConsole<crate::snes::console::Snes> {
        WebConsole::new(crate::snes::console::Snes::new(
            crate::snes::test_support::snes_test_app_context(),
        ))
    }

    /// Records two frames: player 1 holds A and L, then Left and Y, while player 2 holds
    /// Start, which a SNES run does not record; returns the saved run.
    fn record_snes() -> Vec<u8> {
        let mut web = web_snes();
        web.start_autorun_recording();
        web.load_rom(&snes_rom(), "game.sfc").expect("loads");
        let press = |web: &mut WebConsole<_>, port, id, pressed| {
            web.with_player_pads(|snes: &mut crate::snes::console::Snes| {
                snes.set_button(port, id, pressed)
            })
        };
        press(&mut web, SNES_PLAYER2, SNES_START, true);
        press(&mut web, SNES_PLAYER1, SNES_A, true);
        press(&mut web, SNES_PLAYER1, SNES_L, true);
        web.run_until_frame_ready();
        press(&mut web, SNES_PLAYER1, SNES_A, false);
        press(&mut web, SNES_PLAYER1, SNES_L, false);
        press(&mut web, SNES_PLAYER1, SNES_LEFT, true);
        press(&mut web, SNES_PLAYER1, SNES_Y, true);
        web.run_until_frame_ready();
        web.stop_autorun()
    }

    /// Player 1's twelve buttons as the core's autorun input packs them: the eight
    /// NES-convention buttons, then L, R, X and Y in bits 0..=3.
    const SNES_FRAME0: (u8, u8) = (1 << SNES_A, 0b0001);
    const SNES_FRAME1: (u8, u8) = (1 << SNES_LEFT, 0b1000);

    #[test]
    fn a_snes_replay_plays_player_1s_twelve_buttons_as_recorded() {
        let run = record_snes();
        let mut web = web_snes();
        web.load_rom(&snes_rom(), "game.sfc").expect("loads");
        web.load_autorun_playback(&run, None, false).expect("plays");
        web.run_until_frame_ready();
        assert_eq!(web.core().autorun_input(), SNES_FRAME0, "frame 0");
        web.run_until_frame_ready();
        assert_eq!(web.core().autorun_input(), SNES_FRAME1, "frame 1");
    }

    #[test]
    fn during_a_snes_replay_player_1s_presses_do_not_reach_the_core() {
        let run = record_snes();
        let mut web = web_snes();
        web.load_rom(&snes_rom(), "game.sfc").expect("loads");
        web.load_autorun_playback(&run, None, true).expect("plays");
        web.run_until_frame_ready();
        for (port, id) in [(SNES_PLAYER1, SNES_START), (SNES_PLAYER1, SNES_Y)] {
            web.with_player_pads(|snes| snes.set_button(port, id, true));
        }
        web.with_player_pads(|snes| snes.set_button(SNES_PLAYER2, SNES_A, true));
        assert_eq!(web.core().autorun_input(), SNES_FRAME0, "the run's input");
        assert_eq!(web.core().get_joypad_button_states(SNES_PLAYER2), 0);
        web.run_until_frame_ready();
        assert_eq!(web.core().autorun_input(), SNES_FRAME1, "the run's input");
        web.run_until_frame_ready();
        assert_eq!(
            web.core().autorun_input(),
            (1 << SNES_START, 0b1000),
            "once the run's input stops, player 1 holds what they pressed during it"
        );
    }

    // ── nr-gghl.2: a Game Boy Advance run, its shoulder buttons and its packed checkpoints ──

    /// GBA platform button ids (the eight NES-convention buttons, then L and R).
    const GBA_A: u8 = 0;
    const GBA_L: u8 = 8;
    const GBA_R: u8 = 9;
    /// Just over two checkpoint intervals: two interval checkpoints and a final one.
    const GBA_FRAMES: usize = 610;

    fn web_gba() -> WebConsole<crate::gba::Gba> {
        let app_context = Rc::new(RefCell::new(
            AppContext::new_with_config(Default::default()),
        ));
        let mut web = WebConsole::new(crate::gba::Gba::new(app_context));
        web.load_rom(&gba_rom(), "armwrestler.gba")
            .expect("ROM loads");
        web
    }

    fn gba_rom() -> Vec<u8> {
        std::fs::read("roms/gba/automated_tests/armwrestler/armwrestler.gba").expect("test ROM")
    }

    /// The buttons the player holds on frame `f` of the recording, by platform id.
    fn gba_held(f: usize) -> &'static [u8] {
        match f {
            100..140 => &[GBA_L],
            200..240 => &[GBA_R],
            300..320 => &[GBA_A],
            _ => &[],
        }
    }

    /// One recording, made once and shared: from power-on, holding L, then R, then A.
    fn gba_recording() -> &'static [u8] {
        static RUN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        RUN.get_or_init(|| {
            let app_context = Rc::new(RefCell::new(
                AppContext::new_with_config(Default::default()),
            ));
            let mut web = WebConsole::new(crate::gba::Gba::new(app_context));
            web.start_autorun_recording();
            web.load_rom(&gba_rom(), "armwrestler.gba")
                .expect("ROM loads");
            for f in 0..GBA_FRAMES {
                for id in 0..10u8 {
                    let pressed = gba_held(f).contains(&id);
                    web.with_player_pads(|gba| gba.set_button(1, id, pressed));
                }
                web.run_until_frame_ready();
            }
            web.stop_autorun()
        })
    }

    /// Plays the armed run to its end, checking on every frame that the game's KEYINPUT
    /// register (active low: A bit 0, R bit 8, L bit 9) shows what was held.
    fn replay_gba_to_the_end(web: &mut WebConsole<crate::gba::Gba>) -> (usize, usize) {
        while !web.autorun_playback_finished() {
            let f = web.autorun_frame_index() as usize;
            web.run_until_frame_ready();
            let pressed = !web.core().bus().keypad.read_keyinput() & 0x0301;
            let held = gba_held(f);
            let expected = u16::from(held.contains(&GBA_A))
                | (u16::from(held.contains(&GBA_R)) << 8)
                | (u16::from(held.contains(&GBA_L)) << 9);
            assert_eq!(pressed, expected, "frame {f}");
        }
        let state = web.autorun.as_ref().expect("still armed");
        (state.crc_mismatches(), state.total_checkpoints_verified())
    }

    #[test]
    fn a_gba_run_records_the_shoulder_buttons_in_the_second_byte_as_the_desktop_does() {
        let file = run_file(gba_recording());
        assert_eq!(file.frames.len(), GBA_FRAMES);
        // One run-length entry per press: L held, then R held.
        let shoulders: Vec<u8> = crate::platform::autorun::encode_rle_frames(&file.frames)
            .iter()
            .map(|f| f.player2)
            .filter(|&p2| p2 != 0)
            .collect();
        assert_eq!(shoulders, [0b01, 0b10], "L, then R");
        assert!(
            file.checkpoints.len() >= 3,
            "two interval checkpoints and a last one"
        );
    }

    #[test]
    fn a_gba_run_keeps_its_checkpoint_states_small() {
        // Plain, each GBA checkpoint was about 17.7 MB of the run file (review of PR #3418).
        let run = gba_recording();
        assert!(run.len() < 3_000_000, "{} bytes", run.len());
        for checkpoint in 0..3 {
            assert!(
                checkpoint_state(run, checkpoint)
                    .starts_with(crate::platform::autorun::PACKED_STATE_MAGIC),
                "checkpoint {checkpoint} is packed"
            );
        }
    }

    #[test]
    fn a_gba_run_replays_from_power_on_with_every_checkpoint_matching() {
        let mut web = web_gba();
        web.load_autorun_playback(gba_recording(), None, false)
            .expect("plays");
        let (mismatches, verified) = replay_gba_to_the_end(&mut web);
        assert_eq!(mismatches, 0);
        assert!(verified >= 3, "{verified} checkpoints compared");
    }

    #[test]
    fn a_gba_run_replays_from_a_checkpoint_with_every_later_checkpoint_matching() {
        let mut web = web_gba();
        web.load_autorun_playback(gba_recording(), Some(0), false)
            .expect("restores the packed state and plays");
        assert_eq!(web.autorun_frame_index(), CHECKPOINT_INTERVAL_FRAMES);
        let (mismatches, verified) = replay_gba_to_the_end(&mut web);
        assert_eq!(mismatches, 0);
        assert!(verified >= 2, "{verified} checkpoints compared");
    }

    /// A run of one interval checkpoint and a final one, with checkpoint 0's state packed and
    /// the final one's `last` (a damaged packed state, say).
    fn run_with_packed_first_checkpoint(last: &[u8]) -> Vec<u8> {
        edited_run(&record(CHECKPOINT_INTERVAL_FRAMES as usize + 7), |file| {
            file.checkpoints[0].state_bytes =
                crate::platform::autorun::pack_state(&file.checkpoints[0].state_bytes);
            file.checkpoints[1].state_bytes = last.to_vec();
        })
    }

    #[test]
    fn a_replay_from_a_packed_checkpoint_does_not_read_a_damaged_last_one() {
        let run = run_with_packed_first_checkpoint(b"NSZ1\x00");
        let mut web = loaded_fake();
        web.load_autorun_playback(&run, Some(0), false)
            .expect("checkpoint 0 is intact");
        let first = unpack_state(&checkpoint_state(&run, 0)).expect("unpacks");
        assert_eq!(web.core().save_state_bytes().expect("saves"), first);
    }

    #[test]
    fn a_replay_from_a_damaged_packed_checkpoint_is_refused_and_arms_nothing() {
        let run = run_with_packed_first_checkpoint(b"NSZ1\x00");
        let mut web = loaded_fake();
        assert!(web.load_autorun_playback(&run, Some(1), false).is_err());
        assert!(!web.is_autorun_active());
    }

    // ── nr-ughd.2: an SNES run's checkpoints on the web, as the Record window replays them ──

    /// Just over two checkpoint intervals: two interval checkpoints and a final one.
    const SNES_FRAMES: usize = 610;

    fn snes_test_rom() -> Vec<u8> {
        std::fs::read("roms/snes/automated_tests/blargg_apu/spc_smp.sfc").expect("test ROM")
    }

    /// An SNES web console; it packs its checkpoint states by `packs_checkpoint_states`.
    fn packing_web_snes() -> WebConsole<crate::snes::console::Snes> {
        web_snes()
    }

    fn web_snes_with_test_rom() -> WebConsole<crate::snes::console::Snes> {
        let mut web = packing_web_snes();
        web.load_rom(&snes_test_rom(), "spc_smp.sfc")
            .expect("ROM loads");
        web
    }

    /// One recording, made once and shared: from power-on, player 1 holding A, then L, then Y.
    fn snes_recording() -> &'static [u8] {
        static RUN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        RUN.get_or_init(|| {
            let mut web = packing_web_snes();
            web.start_autorun_recording();
            web.load_rom(&snes_test_rom(), "spc_smp.sfc")
                .expect("ROM loads");
            for f in 0..SNES_FRAMES {
                let held: &[u8] = match f {
                    100..140 => &[SNES_A],
                    200..240 => &[SNES_L],
                    300..320 => &[SNES_Y],
                    _ => &[],
                };
                for id in 0..12u8 {
                    let pressed = held.contains(&id);
                    web.with_player_pads(|snes: &mut crate::snes::console::Snes| {
                        snes.set_button(SNES_PLAYER1, id, pressed)
                    });
                }
                web.run_until_frame_ready();
            }
            web.stop_autorun()
        })
    }

    fn replay_snes_to_the_end(web: &mut WebConsole<crate::snes::console::Snes>) -> (usize, usize) {
        while !web.autorun_playback_finished() {
            web.run_until_frame_ready();
        }
        let state = web.autorun.as_ref().expect("still armed");
        (state.crc_mismatches(), state.total_checkpoints_verified())
    }

    #[test]
    fn a_snes_run_replays_from_power_on_with_every_checkpoint_matching() {
        let mut web = web_snes_with_test_rom();
        web.load_autorun_playback(snes_recording(), None, false)
            .expect("plays");
        let (mismatches, verified) = replay_snes_to_the_end(&mut web);
        assert_eq!(mismatches, 0);
        assert!(verified >= 3, "{verified} checkpoints compared");
    }

    #[test]
    fn a_snes_run_replays_from_a_checkpoint_with_every_later_checkpoint_matching() {
        let mut web = web_snes_with_test_rom();
        web.load_autorun_playback(snes_recording(), Some(0), false)
            .expect("restores the checkpoint's state and plays");
        assert_eq!(web.autorun_frame_index(), CHECKPOINT_INTERVAL_FRAMES);
        let (mismatches, verified) = replay_snes_to_the_end(&mut web);
        assert_eq!(mismatches, 0);
        assert!(verified >= 2, "{verified} checkpoints compared");
    }

    #[test]
    fn a_snes_run_keeps_its_checkpoint_states_small() {
        // Plain, each SNES checkpoint was about 8.5 MB of the run file (nr-ughd.2).
        let run = snes_recording();
        assert!(run.len() < 3_000_000, "{} bytes", run.len());
        for checkpoint in 0..3 {
            assert!(
                checkpoint_state(run, checkpoint)
                    .starts_with(crate::platform::autorun::PACKED_STATE_MAGIC),
                "checkpoint {checkpoint} is packed"
            );
        }
        // The Record window tells an SNES run by its last state's `rom_identity` (autorun_file.ts).
        let state: serde_json::Value = serde_json::from_slice(
            &crate::platform::autorun::unpack_state(&last_checkpoint_state(run)).expect("inflates"),
        )
        .expect("a JSON state");
        assert!(
            state.get("rom_identity").is_some(),
            "names the ROM identity"
        );
        assert!(state["bus"].get("bus_type").is_none() && state["bus"].get("ewram").is_none());
    }

    // ── nr-y42r: a run recorded on either side restores on the other, for every console ──

    #[cfg(feature = "native")]
    /// What a console's save state stands in for: JSON, as every core's is.
    fn stand_in_state(system: crate::platform::emulator::SystemType) -> Vec<u8> {
        format!("{{\"system\":\"{system:?}\",\"ram\":[0,0,0,0,0,0,0,0]}}").into_bytes()
    }

    #[cfg(feature = "native")]
    const EVERY_SYSTEM: [crate::platform::emulator::SystemType; 4] = {
        use crate::platform::emulator::SystemType::*;
        [Nes, GameBoy, Gba, Snes]
    };

    #[cfg(feature = "native")]
    #[test]
    fn a_run_the_web_recorded_restores_on_the_desktop_for_every_console() {
        use crate::platform::autorun::state::AutorunState;
        use crate::platform::autorun::{AutorunMode, autorun_path_for_rom};
        for system in EVERY_SYSTEM {
            let state = stand_in_state(system);
            let mut web = WasmAutorunState::new_recording();
            for _ in 0..CHECKPOINT_INTERVAL_FRAMES {
                web.record_frame(0, 0);
            }
            web.record_checkpoint(0xAB, checkpoint_state_for(system, state.clone()));
            let bytes = web.finalize_recording(0xCD, checkpoint_state_for(system, state.clone()));

            let dir = tempfile::tempdir().expect("tempdir");
            let rom = dir.path().join("game.rom");
            std::fs::write(autorun_path_for_rom(&rom), &bytes).expect("write run");
            let (desktop, pending) = AutorunState::new(
                AutorunMode::Playback,
                rom.to_str().unwrap(),
                false,
                false,
                Some(0),
                AutorunFormat::Binary,
            )
            .unwrap_or_else(|e| panic!("{system:?}: the desktop reads the web's run: {e}"));
            assert_eq!(desktop.total_checkpoints(), 2, "{system:?}");
            assert_eq!(pending.expect("restores").state_bytes, state, "{system:?}");
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_run_the_desktop_recorded_restores_on_the_web_for_every_console() {
        use crate::platform::autorun::state::AutorunState;
        use crate::platform::autorun::{AutorunMode, autorun_path_for_rom};
        for system in EVERY_SYSTEM {
            let state = stand_in_state(system);
            let dir = tempfile::tempdir().expect("tempdir");
            let rom = dir.path().join("game.rom");
            let (mut desktop, _) = AutorunState::new(
                AutorunMode::Record,
                rom.to_str().unwrap(),
                false,
                false,
                None,
                AutorunFormat::Binary,
            )
            .expect("records");
            for _ in 0..CHECKPOINT_INTERVAL_FRAMES {
                desktop.record_frame(0, 0);
            }
            desktop.record_checkpoint(0xAB, checkpoint_state_for(system, state.clone()));
            desktop
                .save_with_final_checkpoint(0xCD, checkpoint_state_for(system, state.clone()))
                .expect("saves");

            let bytes = std::fs::read(autorun_path_for_rom(&rom)).expect("read run");
            let (web, pending) = WasmAutorunState::new_playback(&bytes, Some(0), false)
                .unwrap_or_else(|e| panic!("{system:?}: the web reads the desktop's run: {e}"));
            assert_eq!(web.total_frames(), CHECKPOINT_INTERVAL_FRAMES as usize);
            assert_eq!(
                unpack_state(&pending.expect("restores")).expect("unpacks"),
                state,
                "{system:?}"
            );
        }
    }
}
