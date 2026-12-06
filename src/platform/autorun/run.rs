//! The in-memory half of a run: its frames and checkpoints, and the cursor through them.
//!
//! Both frontends drive one of these. The desktop's [`AutorunState`](super::state) puts a file
//! around it; the web's `WasmAutorunState` puts the page's bytes around it. A change to how a
//! run records, checkpoints or plays back is made here once (nr-y42r).

use crate::platform::autorun::{
    AutorunCheckpoint, AutorunFile, AutorunFrame, AutorunMode, CHECKPOINT_INTERVAL_FRAMES,
};

/// A run being recorded or replayed, wholly in memory.
pub struct AutorunRun {
    autorun: AutorunFile,
    /// Index of the *next* frame to be emulated. In playback, this advances through the stored
    /// frames. In record, it counts newly recorded frames.
    frame_index: usize,
    /// True while in extend-record mode and still replaying the existing recording.
    extending_playback: bool,
    mode: AutorunMode,
    /// Index of the next checkpoint to verify during playback.
    playback_checkpoint_idx: usize,
    crc_mismatches: usize,
    total_checkpoints_verified: usize,
    /// Set when `next_playback_frame` returned a pre-recorded frame this frame cycle.
    current_frame_prerecorded: bool,
}

impl AutorunRun {
    /// A run over `autorun`, starting at `frame_index` with `playback_checkpoint_idx` the next
    /// checkpoint to verify.
    pub fn new(
        autorun: AutorunFile,
        mode: AutorunMode,
        frame_index: usize,
        playback_checkpoint_idx: usize,
        extending_playback: bool,
    ) -> Self {
        Self {
            autorun,
            frame_index,
            extending_playback,
            mode,
            playback_checkpoint_idx,
            crc_mismatches: 0,
            total_checkpoints_verified: 0,
            current_frame_prerecorded: false,
        }
    }

    /// An empty recording from power-on.
    pub fn new_recording() -> Self {
        Self::new(
            AutorunFile {
                version: crate::platform::autorun::AUTORUN_VERSION,
                frames: Vec::new(),
                checkpoints: Vec::new(),
            },
            AutorunMode::Record,
            0,
            0,
            false,
        )
    }

    /// The run's frames and checkpoints.
    pub fn file(&self) -> &AutorunFile {
        &self.autorun
    }

    /// Signal the start of a new frame cycle, before any [`Self::next_playback_frame`]. Clears
    /// the pre-recorded flag so [`Self::current_frame_was_prerecorded`] reflects this frame only.
    pub fn begin_frame(&mut self) {
        self.current_frame_prerecorded = false;
    }

    /// True if this frame cycle's inputs came from the run.
    pub fn current_frame_was_prerecorded(&self) -> bool {
        self.current_frame_prerecorded
    }

    /// The next frame to play back; `None` when the run is exhausted.
    pub fn next_playback_frame(&mut self) -> Option<AutorunFrame> {
        let frame = self.autorun.frames.get(self.frame_index)?.clone();
        self.frame_index += 1;
        self.current_frame_prerecorded = true;
        Some(frame)
    }

    /// Record a new frame. Returns `true` if a checkpoint should be captured right after it.
    pub fn record_frame(&mut self, player1: u8, player2: u8) -> bool {
        self.autorun.frames.push(AutorunFrame { player1, player2 });
        self.frame_index += 1;
        (self.frame_index as u32).is_multiple_of(CHECKPOINT_INTERVAL_FRAMES)
    }

    /// Store a checkpoint for the frame just recorded.
    pub fn record_checkpoint(&mut self, screen_crc: u32, state_bytes: Vec<u8>) {
        self.autorun.checkpoints.push(AutorunCheckpoint {
            frame_index: (self.frame_index - 1) as u32,
            screen_crc,
            state_bytes,
        });
    }

    /// Append the run's last checkpoint, on the frame just run, as a recording is finished.
    pub fn push_final_checkpoint(&mut self, screen_crc: u32, state_bytes: Vec<u8>) {
        self.autorun.checkpoints.push(AutorunCheckpoint {
            frame_index: self.frame_index.saturating_sub(1) as u32,
            screen_crc,
            state_bytes,
        });
    }

    /// Verify the just-completed frame's checkpoint, if it has one: `Some(true)` on a CRC match,
    /// `Some(false)` on a mismatch, `None` if no checkpoint falls on it.
    pub fn check_playback_checkpoint(&mut self, screen_crc: u32) -> Option<bool> {
        let current = (self.frame_index - 1) as u32;
        let mut matched = None;
        while let Some(cp) = self.autorun.checkpoints.get(self.playback_checkpoint_idx)
            && cp.frame_index == current
        {
            let ok = screen_crc == cp.screen_crc;
            if !ok {
                self.crc_mismatches += 1;
            }
            self.total_checkpoints_verified += 1;
            self.playback_checkpoint_idx += 1;
            matched = Some(ok);
        }
        matched
    }

    /// Whether the frame just played has a checkpoint still to verify.
    pub fn playback_checkpoint_due(&self) -> bool {
        self.autorun
            .checkpoints
            .get(self.playback_checkpoint_idx)
            .is_some_and(|cp| cp.frame_index as usize + 1 == self.frame_index)
    }

    /// True while in extend mode and still replaying the existing recording.
    pub fn is_extending_playback(&self) -> bool {
        self.extending_playback && self.frame_index < self.autorun.frames.len()
    }

    pub fn mode(&self) -> AutorunMode {
        self.mode
    }

    pub fn current_frame_index(&self) -> usize {
        self.frame_index
    }

    pub fn total_frames(&self) -> usize {
        self.autorun.frames.len()
    }

    pub fn total_checkpoints(&self) -> usize {
        self.autorun.checkpoints.len()
    }

    pub fn crc_mismatches(&self) -> usize {
        self.crc_mismatches
    }

    pub fn total_checkpoints_verified(&self) -> usize {
        self.total_checkpoints_verified
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkpoint_is_due_on_every_interval_and_stores_the_frame_just_run() {
        let mut run = AutorunRun::new_recording();
        for i in 1..=CHECKPOINT_INTERVAL_FRAMES {
            let due = run.record_frame(1, 2);
            assert_eq!(due, i == CHECKPOINT_INTERVAL_FRAMES);
        }
        run.record_checkpoint(0xABCD, vec![9]);
        run.record_frame(0, 0);
        run.push_final_checkpoint(0x1234, vec![8]);
        let cps = &run.file().checkpoints;
        assert_eq!(cps[0].frame_index, CHECKPOINT_INTERVAL_FRAMES - 1);
        assert_eq!(cps[1].frame_index, CHECKPOINT_INTERVAL_FRAMES);
        assert_eq!(cps[1].screen_crc, 0x1234);
    }

    #[test]
    fn playback_yields_frames_flags_them_and_verifies_checkpoints() {
        let file = AutorunFile {
            version: crate::platform::autorun::AUTORUN_VERSION,
            frames: vec![
                AutorunFrame {
                    player1: 5,
                    player2: 0
                };
                2
            ],
            checkpoints: vec![AutorunCheckpoint {
                frame_index: 1,
                screen_crc: 7,
                state_bytes: vec![],
            }],
        };
        let mut run = AutorunRun::new(file, AutorunMode::Playback, 0, 0, false);
        run.begin_frame();
        assert!(!run.current_frame_was_prerecorded());
        assert_eq!(run.next_playback_frame().unwrap().player1, 5);
        assert!(run.current_frame_was_prerecorded());
        assert_eq!(run.check_playback_checkpoint(7), None);
        run.begin_frame();
        run.next_playback_frame();
        assert!(run.playback_checkpoint_due());
        assert_eq!(run.check_playback_checkpoint(8), Some(false));
        assert_eq!(
            (run.crc_mismatches(), run.total_checkpoints_verified()),
            (1, 1)
        );
        assert!(run.next_playback_frame().is_none());
    }
}
