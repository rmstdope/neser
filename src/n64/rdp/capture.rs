//! Records the first command list the RDP runs, so another RDP can be given the same work
//! (`n64_run --rdp-dump`; `scripts/reference_capture/compare_angrylion_n64.py` replays it through
//! angrylion, the tie-break between NESER and ares).

use crate::n64::rdram::Rdram;

/// The commands the RDP ran up to and including the first Sync Full, and RDRAM around them. RDRAM
/// is big-endian, as the console addresses it.
#[derive(Debug, Clone, Default)]
pub struct ListCapture {
    /// RDRAM as it was when the first command was about to run.
    pub rdram_before: Vec<u8>,
    /// Every command's 64-bit words, in the order they ran.
    pub commands: Vec<u64>,
    /// RDRAM as it was when the Sync Full had run; empty until then.
    pub rdram_after: Vec<u8>,
}

impl ListCapture {
    pub(crate) fn is_complete(&self) -> bool {
        !self.rdram_after.is_empty()
    }

    /// A command about to run.
    pub(crate) fn before_command(&mut self, words: &[u64], rdram: &Rdram) {
        if self.is_complete() {
            return;
        }
        if self.rdram_before.is_empty() {
            self.rdram_before = rdram.to_be_vec();
        }
        self.commands.extend_from_slice(words);
    }

    /// A Sync Full has run.
    pub(crate) fn sync_full(&mut self, rdram: &Rdram) {
        if !self.is_complete() {
            self.rdram_after = rdram.to_be_vec();
        }
    }
}
