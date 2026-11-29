use crate::platform::autorun::AutorunMode;
use crate::platform::autorun::unpack_state;
use crate::platform::autorun::{
    AUTORUN_VERSION, AutorunCheckpoint, AutorunFile, AutorunFileV2, AutorunFileV3OnDisk,
    AutorunFileV3Ser, AutorunFrame, CHECKPOINT_INTERVAL_FRAMES, decode_rle_frames,
    encode_rle_frames,
};
use crate::platform::emulator::SystemType;

/// In-memory autorun state for the WASM frontend.
///
/// Unlike the native frontend's `AutorunState` this variant never
/// touches the file system – recordings are created in memory and returned as raw
/// bytes that the JavaScript layer can trigger the browser to download.
pub struct WasmAutorunState {
    autorun: AutorunFile,
    frame_index: usize,
    extending_playback: bool,
    mode: AutorunMode,
    playback_checkpoint_idx: usize,
    crc_mismatches: usize,
    total_checkpoints_verified: usize,
    current_frame_prerecorded: bool,
}

impl WasmAutorunState {
    /// Create a fresh recording state with no frames.
    pub fn new_recording() -> Self {
        WasmAutorunState {
            autorun: AutorunFile {
                version: AUTORUN_VERSION,
                frames: Vec::new(),
                checkpoints: Vec::new(),
            },
            frame_index: 0,
            extending_playback: false,
            mode: AutorunMode::Record,
            playback_checkpoint_idx: 0,
            crc_mismatches: 0,
            total_checkpoints_verified: 0,
            current_frame_prerecorded: false,
        }
    }

    /// Create a playback state from serialized [`AutorunFile`] bytes.
    ///
    /// Returns `(state, pending_restore)` where `pending_restore` is `Some(state_bytes)` when
    /// the caller must restore the NES state before starting emulation (checkpoint seek or
    /// extend mode).
    ///
    /// # Parameters
    /// * `bytes` – JSON-serialized [`AutorunFile`].
    /// * `checkpoint_idx` – If `Some(idx)`, start playback from that checkpoint (0-based).
    /// * `extend` – If `true`, play back and then continue recording (extend mode).
    pub fn new_playback(
        bytes: &[u8],
        checkpoint_idx: Option<u32>,
        extend: bool,
    ) -> Result<(Self, Option<Vec<u8>>), String> {
        let autorun = parse_autorun_bytes(bytes)?;

        if extend {
            return Self::new_extend(autorun, checkpoint_idx);
        }

        let (frame_index, playback_checkpoint_idx, pending) =
            Self::start_point(&autorun, checkpoint_idx)?;

        Ok((
            WasmAutorunState {
                autorun,
                frame_index,
                extending_playback: false,
                mode: AutorunMode::Playback,
                playback_checkpoint_idx,
                crc_mismatches: 0,
                total_checkpoints_verified: 0,
                current_frame_prerecorded: false,
            },
            pending,
        ))
    }

    /// Build extend state: replay the run from the chosen point, then record on after its end.
    ///
    /// `checkpoint_idx` is where the replay starts, as for pure playback: `None` is power-on,
    /// `Some(k)` restores checkpoint `k` and replays the frames after it (nr-5qo5; before, extend
    /// ignored the choice and always restored the second-to-last checkpoint).
    fn new_extend(
        autorun: AutorunFile,
        checkpoint_idx: Option<u32>,
    ) -> Result<(Self, Option<Vec<u8>>), String> {
        let (frame_index, playback_checkpoint_idx, pending) =
            Self::start_point(&autorun, checkpoint_idx)?;
        let extending_playback = frame_index < autorun.frames.len();
        Ok((
            WasmAutorunState {
                autorun,
                frame_index,
                extending_playback,
                mode: AutorunMode::Record,
                playback_checkpoint_idx,
                crc_mismatches: 0,
                total_checkpoints_verified: 0,
                current_frame_prerecorded: false,
            },
            pending,
        ))
    }

    /// Where a replay starts: the next frame, the next checkpoint to verify, and the state to
    /// restore first (none from power-on).
    fn start_point(
        autorun: &AutorunFile,
        checkpoint_idx: Option<u32>,
    ) -> Result<(usize, usize, Option<Vec<u8>>), String> {
        let Some(cp_idx) = checkpoint_idx else {
            return Ok((0, 0, None));
        };
        let cp_idx = cp_idx as usize;
        let cp = autorun.checkpoints.get(cp_idx).ok_or_else(|| {
            format!(
                "Checkpoint index {cp_idx} out of range (recording has {} checkpoints)",
                autorun.checkpoints.len()
            )
        })?;
        Ok((
            cp.frame_index as usize + 1,
            cp_idx + 1,
            Some(unpack_state(&cp.state_bytes)?),
        ))
    }

    /// Signal the start of a new frame cycle.  Must be called before [`next_playback_frame`].
    pub fn begin_frame(&mut self) {
        self.current_frame_prerecorded = false;
    }

    /// Returns true if the current frame's inputs came from a pre-recorded source.
    pub fn current_frame_was_prerecorded(&self) -> bool {
        self.current_frame_prerecorded
    }

    /// Get the next pre-recorded frame.  Returns `None` when playback is exhausted.
    pub fn next_playback_frame(&mut self) -> Option<AutorunFrame> {
        if self.frame_index < self.autorun.frames.len() {
            let frame = self.autorun.frames[self.frame_index].clone();
            self.frame_index += 1;
            self.current_frame_prerecorded = true;
            Some(frame)
        } else {
            None
        }
    }

    /// Record one frame.  Returns `true` when a checkpoint should be captured.
    pub fn record_frame(&mut self, player1: u8, player2: u8) -> bool {
        self.autorun.frames.push(AutorunFrame { player1, player2 });
        self.frame_index += 1;
        (self.frame_index as u32).is_multiple_of(CHECKPOINT_INTERVAL_FRAMES)
    }

    /// Persist a checkpoint.  Call immediately after `record_frame` returns `true`.
    pub fn record_checkpoint(&mut self, screen_crc: u32, state_bytes: Vec<u8>) {
        self.autorun.checkpoints.push(AutorunCheckpoint {
            frame_index: (self.frame_index - 1) as u32,
            screen_crc,
            state_bytes,
        });
    }

    /// Append a final checkpoint and return the recording as serialized JSON bytes.
    ///
    /// The output uses v3 RLE-encoded frames, matching the native save format.
    pub fn finalize_recording(&mut self, screen_crc: u32, state_bytes: Vec<u8>) -> Vec<u8> {
        self.autorun.checkpoints.push(AutorunCheckpoint {
            frame_index: self.frame_index.saturating_sub(1) as u32,
            screen_crc,
            state_bytes,
        });
        let v3 = AutorunFileV3Ser {
            version: AUTORUN_VERSION,
            frames: encode_rle_frames(&self.autorun.frames),
            checkpoints: &self.autorun.checkpoints,
        };
        serde_json::to_vec_pretty(&v3).unwrap_or_default()
    }

    /// Check whether the just-completed frame has a playback checkpoint, verify CRC.
    ///
    /// Returns `Some(true)` on CRC match, `Some(false)` on mismatch, `None` if no checkpoint.
    pub fn check_playback_checkpoint(&mut self, screen_crc: u32) -> Option<bool> {
        let current = (self.frame_index - 1) as u32;
        let mut matched = None;
        while self.playback_checkpoint_idx < self.autorun.checkpoints.len()
            && self.autorun.checkpoints[self.playback_checkpoint_idx].frame_index == current
        {
            let expected = self.autorun.checkpoints[self.playback_checkpoint_idx].screen_crc;
            let ok = screen_crc == expected;
            if !ok {
                self.crc_mismatches += 1;
            }
            self.total_checkpoints_verified += 1;
            self.playback_checkpoint_idx += 1;
            matched = Some(ok);
        }
        matched
    }

    /// True while in extend mode and still replaying the existing recording.
    pub fn is_extending_playback(&self) -> bool {
        self.extending_playback && self.frame_index < self.autorun.frames.len()
    }

    /// True while input comes from the run: pure playback, or extend still inside the
    /// recorded part. The web chip says Replaying exactly then.
    pub fn is_replaying(&self) -> bool {
        self.is_playback() || self.is_extending_playback()
    }

    /// True when the frame just run is a new one to record: recording, and its input did not
    /// come from the run (the last replayed frame of an extend was recorded a second time
    /// before, shifting every input after it by a frame).
    pub fn should_record_frame(&self) -> bool {
        self.is_recording() && !self.current_frame_prerecorded
    }

    /// True when the state is in recording mode (original or extend).
    pub fn is_recording(&self) -> bool {
        self.mode == AutorunMode::Record
    }

    /// True when the state is in playback mode (not recording).
    pub fn is_playback(&self) -> bool {
        self.mode == AutorunMode::Playback
    }

    /// Returns `true` when pure playback (non-extend mode) has consumed all recorded frames.
    ///
    /// This is the signal for the frontend to stop emulation at the end of a run.
    /// Returns `false` for recording mode and extend mode.
    pub fn is_playback_finished(&self) -> bool {
        self.mode == AutorunMode::Playback && self.frame_index >= self.autorun.frames.len()
    }

    /// Number of CRC mismatches detected during playback.
    pub fn crc_mismatches(&self) -> usize {
        self.crc_mismatches
    }

    /// Total number of checkpoints verified during playback.
    pub fn total_checkpoints_verified(&self) -> usize {
        self.total_checkpoints_verified
    }

    /// Current frame index.
    pub fn current_frame_index(&self) -> usize {
        self.frame_index
    }

    /// Total number of frames in the recording.
    pub fn total_frames(&self) -> usize {
        self.autorun.frames.len()
    }
}

/// The console a run was recorded on, told by which core's save state its first checkpoint
/// with a state is: `None` when it has none, or one neither the NES nor the GBA core reads (a
/// Game Boy or SNES run from the desktop, say). The run file names no system, so this is how the
/// Record window refuses a run from the other console without a format change (nr-gghl.2).
pub fn recorded_system(bytes: &[u8]) -> Option<SystemType> {
    let autorun = parse_autorun_bytes(bytes).ok()?;
    let state = autorun
        .checkpoints
        .iter()
        .map(|cp| cp.state_bytes.as_slice())
        .find(|state| !state.is_empty())?;
    let state = unpack_state(state).ok()?;
    if crate::nes::console::SaveState::from_bytes(&state).is_ok() {
        Some(SystemType::Nes)
    } else if crate::gba::console::save_state::GbaSaveState::from_bytes(&state).is_ok() {
        Some(SystemType::Gba)
    } else {
        None
    }
}

/// A GBA pad's held buttons, by platform button id (0 A … 7 Right, 8 L, 9 R), as one run frame:
/// the eight NES-convention buttons in the first player's byte, L in bit 0 and R in bit 1 of the
/// second's. The GBA has one pad, so the second byte is otherwise unused; the desktop's
/// recordings encode the pad the same way (nr-gghl.1).
pub fn gba_frame_from_buttons(buttons: u16) -> (u8, u8) {
    ((buttons & 0xFF) as u8, ((buttons >> 8) & 0b11) as u8)
}

/// The inverse of [`gba_frame_from_buttons`]; bits of the second byte above R are dropped.
pub fn gba_buttons_from_frame(player1: u8, player2: u8) -> u16 {
    u16::from(player1) | (u16::from(player2 & 0b11) << 8)
}

fn parse_autorun_bytes(bytes: &[u8]) -> Result<AutorunFile, String> {
    let json_value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Failed to parse autorun file: {e}"))?;

    let version = json_value["version"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| "Missing or invalid version field in autorun file".to_string())?;

    match version {
        2 => {
            let v2: AutorunFileV2 = serde_json::from_value(json_value)
                .map_err(|e| format!("Failed to deserialize autorun v2 file: {e}"))?;
            Ok(AutorunFile {
                version: AUTORUN_VERSION,
                frames: v2.frames,
                checkpoints: v2.checkpoints,
            })
        }
        3 => {
            let v3: AutorunFileV3OnDisk = serde_json::from_value(json_value)
                .map_err(|e| format!("Failed to deserialize autorun v3 file: {e}"))?;
            Ok(AutorunFile {
                version: AUTORUN_VERSION,
                frames: decode_rle_frames(&v3.frames)?,
                checkpoints: v3.checkpoints,
            })
        }
        _ => Err(format!("Unsupported autorun version: {version}")),
    }
}

/// The run bindings every recording console shares, read from its `autorun_state` field: the
/// page asks each the same questions of its run (nr-5qo5; the GBA joined in nr-gghl.2). The
/// frame hook, the start and the stop stay on each console, since each takes its own CRC and state.
#[cfg(feature = "wasm")]
macro_rules! wasm_autorun_status_bindings {
    ($shell:ident) => {
        #[::wasm_bindgen::prelude::wasm_bindgen]
        impl $shell {
            /// Clear any active autorun state without finalizing a recording.
            pub fn clear_autorun(&mut self) {
                self.autorun_state = None;
            }

            /// Returns `true` if an autorun (recording or playback) is currently active.
            pub fn is_autorun_active(&self) -> bool {
                self.autorun_state.is_some()
            }

            /// Returns `true` if the emulator is currently recording an autorun.
            pub fn autorun_is_recording(&self) -> bool {
                self.autorun_state
                    .as_ref()
                    .is_some_and(|s| s.is_recording())
            }

            /// Returns `true` if the emulator is currently playing back an autorun.
            pub fn autorun_is_playback(&self) -> bool {
                self.autorun_state.as_ref().is_some_and(|s| s.is_playback())
            }

            /// Returns `true` when pure playback has exhausted all recorded frames.
            ///
            /// The JavaScript layer should call this after each rendered frame and stop
            /// emulation when it returns `true`.
            pub fn autorun_playback_finished(&self) -> bool {
                self.autorun_state
                    .as_ref()
                    .is_some_and(|s| s.is_playback_finished())
            }

            /// Returns `true` while the run's own input is being played: pure playback, or an
            /// extend still inside the recorded part. The web Record chip says Replaying exactly then.
            pub fn autorun_is_replaying(&self) -> bool {
                self.autorun_state
                    .as_ref()
                    .is_some_and(|s| s.is_replaying())
            }

            /// Frames of the run played or recorded so far, in any mode (0 with no run).
            pub fn autorun_frame_index(&self) -> u32 {
                self.autorun_state
                    .as_ref()
                    .map_or(0, |s| s.current_frame_index() as u32)
            }

            /// The run's length in frames: what was recorded so far, or the loaded run's length.
            pub fn autorun_total_frames(&self) -> u32 {
                self.autorun_state
                    .as_ref()
                    .map_or(0, |s| s.total_frames() as u32)
            }
        }
    };
}
#[cfg(feature = "wasm")]
pub(crate) use wasm_autorun_status_bindings;

#[cfg(test)]
mod tests {
    use super::*;

    fn make_autorun_bytes(num_frames: usize, num_checkpoints: usize) -> Vec<u8> {
        let checkpoints: Vec<AutorunCheckpoint> = (0..num_checkpoints)
            .map(|i| {
                let frame = ((i + 1) * num_frames)
                    .checked_div(num_checkpoints)
                    .unwrap_or(0)
                    .saturating_sub(1) as u32;
                AutorunCheckpoint {
                    frame_index: frame,
                    screen_crc: (i as u32 + 1) * 0x1111,
                    state_bytes: format!("state{i}").into_bytes(),
                }
            })
            .collect();
        let frames: Vec<AutorunFrame> = (0..num_frames)
            .map(|i| AutorunFrame {
                player1: (i % 256) as u8,
                player2: 0,
            })
            .collect();
        let v3 = AutorunFileV3Ser {
            version: AUTORUN_VERSION,
            frames: encode_rle_frames(&frames),
            checkpoints: &checkpoints,
        };
        serde_json::to_vec(&v3).expect("serialize")
    }

    /// Serialize an in-memory AutorunFile to v3 RLE JSON bytes (for tests that
    /// construct an AutorunFile manually).
    fn autorun_to_v3_bytes(file: &AutorunFile) -> Vec<u8> {
        let v3 = AutorunFileV3Ser {
            version: AUTORUN_VERSION,
            frames: encode_rle_frames(&file.frames),
            checkpoints: &file.checkpoints,
        };
        serde_json::to_vec(&v3).expect("serialize")
    }

    // ── new_recording ────────────────────────────────────────────────────────

    #[test]
    fn new_recording_starts_with_no_frames() {
        let state = WasmAutorunState::new_recording();
        assert_eq!(state.total_frames(), 0);
    }

    #[test]
    fn new_recording_is_in_record_mode() {
        let state = WasmAutorunState::new_recording();
        assert!(state.is_recording());
        assert!(!state.is_playback());
    }

    #[test]
    fn new_recording_frame_index_is_zero() {
        let state = WasmAutorunState::new_recording();
        assert_eq!(state.current_frame_index(), 0);
    }

    // ── record_frame ────────────────────────────────────────────────────────

    #[test]
    fn record_frame_returns_true_at_checkpoint_interval() {
        let mut state = WasmAutorunState::new_recording();
        for _ in 0..299 {
            assert!(!state.record_frame(0, 0));
        }
        assert!(
            state.record_frame(0, 0),
            "frame 300 should trigger checkpoint"
        );
    }

    #[test]
    fn record_frame_increments_frame_index() {
        let mut state = WasmAutorunState::new_recording();
        state.record_frame(1, 2);
        assert_eq!(state.current_frame_index(), 1);
    }

    // ── record_checkpoint + finalize_recording ───────────────────────────────

    #[test]
    fn finalize_recording_returns_valid_bytes() {
        let mut state = WasmAutorunState::new_recording();
        state.record_frame(1, 0);
        let bytes = state.finalize_recording(0xDEAD, b"end".to_vec());
        let file: AutorunFile = serde_json::from_slice(&bytes).expect("bytes must be valid JSON");
        assert_eq!(file.version, AUTORUN_VERSION);
        assert_eq!(file.frames.len(), 1);
        assert_eq!(file.checkpoints.last().unwrap().screen_crc, 0xDEAD);
    }

    #[test]
    fn record_checkpoint_stores_crc_and_state() {
        let mut state = WasmAutorunState::new_recording();
        for _ in 0..300 {
            state.record_frame(0, 0);
        }
        state.record_checkpoint(0xCAFE, b"s".to_vec());
        assert_eq!(state.autorun.checkpoints.len(), 1);
        assert_eq!(state.autorun.checkpoints[0].screen_crc, 0xCAFE);
    }

    // ── new_playback – basic ────────────────────────────────────────────────

    #[test]
    fn new_playback_from_start_has_no_pending_restore() {
        let bytes = make_autorun_bytes(300, 1);
        let (state, pending) =
            WasmAutorunState::new_playback(&bytes, None, false).expect("create playback");
        assert!(pending.is_none());
        assert_eq!(state.current_frame_index(), 0);
    }

    #[test]
    fn new_playback_is_in_playback_mode() {
        let bytes = make_autorun_bytes(300, 1);
        let (state, _) =
            WasmAutorunState::new_playback(&bytes, None, false).expect("create playback");
        assert!(state.is_playback());
        assert!(!state.is_recording());
    }

    #[test]
    fn new_playback_from_checkpoint_returns_pending_restore() {
        let bytes = make_autorun_bytes(600, 2);
        let (state, pending) = WasmAutorunState::new_playback(&bytes, Some(0), false).expect("ok");
        assert!(pending.is_some());
        // Frame index should be checkpoint[0].frame_index + 1
        let file: AutorunFile = serde_json::from_slice(&bytes).unwrap();
        let expected_idx = file.checkpoints[0].frame_index as usize + 1;
        assert_eq!(state.current_frame_index(), expected_idx);
    }

    #[test]
    fn new_playback_invalid_bytes_returns_error() {
        let result = WasmAutorunState::new_playback(b"not json", None, false);
        assert!(result.is_err());
    }

    #[test]
    fn new_playback_checkpoint_out_of_range_returns_error() {
        let bytes = make_autorun_bytes(300, 1);
        let result = WasmAutorunState::new_playback(&bytes, Some(99), false);
        assert!(result.is_err());
    }

    // ── next_playback_frame ─────────────────────────────────────────────────

    #[test]
    fn next_playback_frame_returns_recorded_input() {
        let file = AutorunFile {
            version: AUTORUN_VERSION,
            frames: vec![AutorunFrame {
                player1: 42,
                player2: 7,
            }],
            checkpoints: vec![AutorunCheckpoint {
                frame_index: 0,
                screen_crc: 0,
                state_bytes: vec![],
            }],
        };
        let bytes = autorun_to_v3_bytes(&file);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        state.begin_frame();
        let frame = state.next_playback_frame();
        assert!(frame.is_some());
        let f = frame.unwrap();
        assert_eq!(f.player1, 42);
        assert_eq!(f.player2, 7);
    }

    #[test]
    fn next_playback_frame_returns_none_when_exhausted() {
        let bytes = make_autorun_bytes(1, 1);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        state.begin_frame();
        state.next_playback_frame(); // consume
        state.begin_frame();
        assert!(state.next_playback_frame().is_none());
    }

    // ── extend mode ─────────────────────────────────────────────────────────

    #[test]
    fn extend_mode_is_extending_playback_initially() {
        let bytes = make_autorun_bytes(600, 2);
        let (state, _) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        assert!(state.is_extending_playback());
        assert!(state.is_recording()); // extend = record mode
    }

    #[test]
    fn extend_mode_with_no_checkpoints_starts_fresh() {
        let bytes = make_autorun_bytes(0, 0);
        let (state, pending) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        assert!(pending.is_none());
        assert!(!state.is_extending_playback());
        assert_eq!(state.current_frame_index(), 0);
    }

    /// Drains one frame cycle the way the web frame loop does and says whether it records it.
    fn run_frame(state: &mut WasmAutorunState) -> bool {
        state.begin_frame();
        if state.is_replaying() {
            state.next_playback_frame();
        }
        let record = state.should_record_frame();
        if record {
            state.record_frame(0, 0);
        }
        record
    }

    #[test]
    fn extend_from_beginning_replays_every_frame_then_records() {
        let bytes = make_autorun_bytes(600, 2);
        let (mut state, pending) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        assert!(
            pending.is_none(),
            "the beginning is a power-on: nothing to restore"
        );
        assert_eq!(state.current_frame_index(), 0);
        for _ in 0..600 {
            assert!(state.is_replaying());
            assert!(
                !run_frame(&mut state),
                "a replayed frame is not recorded again"
            );
        }
        assert!(!state.is_replaying());
        assert!(
            run_frame(&mut state),
            "the first frame after the run is recorded"
        );
    }

    #[test]
    fn extend_from_checkpoint_restores_it_and_replays_the_rest() {
        // Three checkpoints, so the chosen first one is not the second-to-last one that
        // extend used to restore whatever was chosen.
        let bytes = make_autorun_bytes(900, 3);
        let (mut state, pending) = WasmAutorunState::new_playback(&bytes, Some(0), true).unwrap();
        assert_eq!(pending, Some(b"state0".to_vec()));
        assert_eq!(state.current_frame_index(), 300);
        assert!(state.is_replaying());
        assert!(state.is_recording());
        for _ in 300..900 {
            assert!(!run_frame(&mut state));
        }
        assert!(!state.is_replaying());
        assert_eq!(
            state.current_frame_index(),
            900,
            "the frame index counts the replayed frames"
        );
        assert!(run_frame(&mut state));
    }

    #[test]
    fn extend_from_the_last_checkpoint_records_at_once() {
        let bytes = make_autorun_bytes(900, 3);
        let (mut state, pending) = WasmAutorunState::new_playback(&bytes, Some(2), true).unwrap();
        assert_eq!(pending, Some(b"state2".to_vec()));
        assert!(!state.is_replaying());
        assert!(run_frame(&mut state));
    }

    #[test]
    fn finalizing_an_extend_keeps_checkpoints_in_frame_order() {
        let bytes = make_autorun_bytes(600, 2);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        for _ in 0..610 {
            run_frame(&mut state);
        }
        let out = state.finalize_recording(0, vec![]);
        let file = parse_autorun_bytes(&out).unwrap();
        let frames: Vec<u32> = file.checkpoints.iter().map(|c| c.frame_index).collect();
        assert!(frames.windows(2).all(|w| w[0] <= w[1]), "{frames:?}");
        assert_eq!(file.frames.len(), 610);
    }

    #[test]
    fn extend_checkpoint_out_of_range_returns_error() {
        let bytes = make_autorun_bytes(600, 2);
        assert!(WasmAutorunState::new_playback(&bytes, Some(5), true).is_err());
    }

    #[test]
    fn extend_does_not_record_the_last_replayed_frame() {
        let bytes = make_autorun_bytes(2, 0);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        assert!(!run_frame(&mut state));
        assert!(
            !run_frame(&mut state),
            "the last replayed frame is the run's, not a new one"
        );
        assert!(run_frame(&mut state));
        assert_eq!(state.total_frames(), 3);
    }

    #[test]
    fn pure_playback_is_replaying_and_never_records() {
        let bytes = make_autorun_bytes(3, 1);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        assert!(state.is_replaying());
        assert!(!run_frame(&mut state));
    }

    #[test]
    fn a_fresh_recording_is_not_replaying_and_records() {
        let mut state = WasmAutorunState::new_recording();
        assert!(!state.is_replaying());
        assert!(run_frame(&mut state));
    }

    // ── CRC check ───────────────────────────────────────────────────────────

    #[test]
    fn check_playback_checkpoint_detects_mismatch() {
        let file = AutorunFile {
            version: AUTORUN_VERSION,
            frames: vec![AutorunFrame {
                player1: 0,
                player2: 0,
            }],
            checkpoints: vec![AutorunCheckpoint {
                frame_index: 0,
                screen_crc: 0x1234,
                state_bytes: vec![],
            }],
        };
        let bytes = autorun_to_v3_bytes(&file);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        state.begin_frame();
        state.next_playback_frame();
        let result = state.check_playback_checkpoint(0xBAD0);
        assert_eq!(result, Some(false));
        assert_eq!(state.crc_mismatches(), 1);
    }

    #[test]
    fn check_playback_checkpoint_matching_crc_no_mismatch() {
        let file = AutorunFile {
            version: AUTORUN_VERSION,
            frames: vec![AutorunFrame {
                player1: 0,
                player2: 0,
            }],
            checkpoints: vec![AutorunCheckpoint {
                frame_index: 0,
                screen_crc: 0x5678,
                state_bytes: vec![],
            }],
        };
        let bytes = autorun_to_v3_bytes(&file);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        state.begin_frame();
        state.next_playback_frame();
        let result = state.check_playback_checkpoint(0x5678);
        assert_eq!(result, Some(true));
        assert_eq!(state.crc_mismatches(), 0);
        assert_eq!(state.total_checkpoints_verified(), 1);
    }

    // ── is_playback_finished ─────────────────────────────────────────────────

    #[test]
    fn playback_not_finished_before_frames_exhausted() {
        let bytes = make_autorun_bytes(3, 0);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        assert!(!state.is_playback_finished());
        state.begin_frame();
        state.next_playback_frame();
        assert!(!state.is_playback_finished());
    }

    #[test]
    fn playback_finished_when_all_frames_consumed() {
        let bytes = make_autorun_bytes(2, 0);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, false).unwrap();
        state.begin_frame();
        state.next_playback_frame();
        state.begin_frame();
        state.next_playback_frame();
        assert!(state.is_playback_finished());
    }

    #[test]
    fn playback_finished_is_false_for_recording_mode() {
        let mut state = WasmAutorunState::new_recording();
        // Drive frame_index well past 0 by recording frames
        state.begin_frame();
        state.record_frame(0, 0);
        state.begin_frame();
        state.record_frame(0, 0);
        assert!(!state.is_playback_finished());
    }

    #[test]
    fn playback_finished_is_false_for_extend_mode() {
        // Extend mode uses Record mode internally; playback_finished must stay false
        let bytes = make_autorun_bytes(2, 1);
        let (mut state, _) = WasmAutorunState::new_playback(&bytes, None, true).unwrap();
        // Drain the pre-recorded frames
        state.begin_frame();
        state.next_playback_frame();
        state.begin_frame();
        state.next_playback_frame();
        assert!(!state.is_playback_finished());
    }

    // ── version compatibility ────────────────────────────────────────────────

    #[test]
    fn parse_autorun_bytes_accepts_v2_non_rle_format() {
        // A v2 autorun file has per-frame entries without RLE compression.
        // parse_autorun_bytes should accept v2 and normalize to v3 in memory.
        let v2_json = serde_json::json!({
            "version": 2,
            "frames": [
                {"player1": 4, "player2": 0},
                {"player1": 4, "player2": 0},
                {"player1": 7, "player2": 1}
            ],
            "checkpoints": []
        });
        let bytes = serde_json::to_vec(&v2_json).unwrap();
        let file = parse_autorun_bytes(&bytes).expect("should accept v2 format");
        assert_eq!(file.version, AUTORUN_VERSION);
        assert_eq!(file.frames.len(), 3);
        assert_eq!(file.frames[0].player1, 4);
        assert_eq!(file.frames[2].player1, 7);
        assert_eq!(file.frames[2].player2, 1);
    }

    #[test]
    fn parse_autorun_bytes_accepts_v3_rle_format() {
        // A v3 autorun file on disk uses RLE-encoded frames (with `repeat` field).
        // parse_autorun_bytes should decode RLE and expand to per-frame entries.
        let v3_json = serde_json::json!({
            "version": 3,
            "frames": [
                {"player1": 0, "player2": 0, "repeat": 3},
                {"player1": 1, "player2": 0, "repeat": 1}
            ],
            "checkpoints": []
        });
        let bytes = serde_json::to_vec(&v3_json).unwrap();
        let file = parse_autorun_bytes(&bytes).expect("should accept v3 RLE format");
        assert_eq!(file.version, AUTORUN_VERSION);
        assert_eq!(file.frames.len(), 4);
        assert_eq!(file.frames[0].player1, 0);
        assert_eq!(file.frames[3].player1, 1);
    }

    #[test]
    fn finalize_recording_produces_v3_rle_json() {
        // finalize_recording should produce v3 JSON with RLE-encoded frames,
        // matching the native save format.
        let mut state = WasmAutorunState::new_recording();
        // Record 3 identical frames + 1 different frame
        state.record_frame(0, 0);
        state.record_frame(0, 0);
        state.record_frame(0, 0);
        state.record_frame(1, 0);

        let bytes = state.finalize_recording(0xDEAD, b"end".to_vec());
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

        // The frames array should use RLE encoding (2 entries, not 4)
        let frames = json["frames"].as_array().unwrap();
        assert_eq!(
            frames.len(),
            2,
            "should have 2 RLE entries, not 4 per-frame entries"
        );
        assert_eq!(frames[0]["repeat"], 3);
        assert_eq!(frames[0]["player1"], 0);
        assert_eq!(frames[1]["repeat"], 1);
        assert_eq!(frames[1]["player1"], 1);
    }

    // ── which console a run was recorded on (nr-gghl.2) ─────────────────────

    fn run_with_state(state_bytes: Vec<u8>) -> Vec<u8> {
        autorun_to_v3_bytes(&AutorunFile {
            version: AUTORUN_VERSION,
            frames: vec![
                AutorunFrame {
                    player1: 0,
                    player2: 0
                };
                300
            ],
            checkpoints: vec![
                AutorunCheckpoint {
                    frame_index: 0,
                    screen_crc: 0,
                    state_bytes: vec![],
                },
                AutorunCheckpoint {
                    frame_index: 299,
                    screen_crc: 0,
                    state_bytes,
                },
            ],
        })
    }

    fn app() -> crate::platform::app_context::AppContext {
        crate::platform::app_context::AppContext::new_with_config(Default::default())
    }

    #[test]
    fn recorded_system_names_the_console_of_the_checkpoint_state() {
        use crate::platform::emulator::{Emulator, SystemType};
        let nes_state = crate::nes::console::Nes::new(app())
            .save_state()
            .to_bytes()
            .unwrap();
        let gba_state = crate::gba::Gba::new(app()).save_state_bytes().unwrap();
        assert_eq!(
            recorded_system(&run_with_state(nes_state.clone())),
            Some(SystemType::Nes)
        );
        assert_eq!(
            recorded_system(&run_with_state(gba_state.clone())),
            Some(SystemType::Gba)
        );
        // Neither core takes the other's state for its own.
        assert!(crate::gba::console::save_state::GbaSaveState::from_bytes(&nes_state).is_err());
        assert!(crate::nes::console::SaveState::from_bytes(&gba_state).is_err());
    }

    #[test]
    fn recorded_system_is_unknown_without_a_state_it_recognises() {
        use crate::platform::emulator::Emulator;
        assert_eq!(recorded_system(&run_with_state(vec![])), None);
        assert_eq!(
            recorded_system(&run_with_state(b"not a state".to_vec())),
            None
        );
        // A 32 KB ROM-only Game Boy cartridge with a valid header checksum.
        let mut rom = vec![0u8; 0x8000];
        rom[0x014D] = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        let mut gb = crate::gb::GameBoy::new(app());
        gb.load_rom(&rom, "gb.gb").unwrap();
        let gb_state = gb.save_state_bytes().unwrap();
        assert_eq!(recorded_system(&run_with_state(gb_state)), None);
        let mut snes = crate::snes::console::Snes::new(app());
        snes.load_rom(
            &crate::snes::test_support::minimal_lorom(b"RUN TEST"),
            "snes.sfc",
        )
        .unwrap();
        let snes_state = snes.save_state_bytes().unwrap();
        assert_eq!(recorded_system(&run_with_state(snes_state)), None);
        assert_eq!(recorded_system(b"hello"), None);
    }

    // ── a GBA pad in a run frame (nr-gghl.2; the desktop's encoding, nr-gghl.1) ──

    #[test]
    fn gba_buttons_round_trip_through_a_run_frame() {
        // Button ids: 0 A … 7 Right, 8 L, 9 R. L and R go in the second player's byte.
        assert_eq!(gba_frame_from_buttons(1 << 8), (0, 0b01));
        assert_eq!(gba_frame_from_buttons(1 << 9), (0, 0b10));
        assert_eq!(gba_frame_from_buttons(1 | (1 << 7)), (0b1000_0001, 0));
        for mask in 0..1024u16 {
            let (p1, p2) = gba_frame_from_buttons(mask);
            assert_eq!(gba_buttons_from_frame(p1, p2), mask);
        }
        assert_eq!(
            gba_buttons_from_frame(0, 0xFF),
            0b11 << 8,
            "unused bits are dropped"
        );
    }
}
