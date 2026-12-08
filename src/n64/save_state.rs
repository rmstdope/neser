//! The N64's save state: the whole machine but its cartridge, with the console wrapper's place in
//! the frame and in the sound. It is JSON, as every console's, deflated: 8 MiB of RDRAM alone is
//! tens of megabytes of JSON.

use serde::{Deserialize, Serialize};

use crate::platform::autorun::{pack_state, unpack_state};
use crate::platform::save_state::{check_version, from_bytes, to_bytes};

/// Bump when a saved struct changes in a way an older state would be misread.
const VERSION: u32 = 1;

/// `M` is `&N64` when saving, so the machine is not copied, and `N64` when loading.
#[derive(Serialize, Deserialize)]
pub(crate) struct N64SaveState<M> {
    version: u32,
    /// The cartridge the state was made with.
    pub rom_crc32: u32,
    pub machine: M,
    pub frames_seen: u64,
    pub frame_ready: bool,
    pub cycles_since_frame: u64,
    pub picture: Vec<u8>,
    /// The bits of an `f64`: JSON does not bring every float back to its last digit.
    pub resample_phase_bits: u64,
    pub last_frame: (f32, f32),
}

impl<M> N64SaveState<M> {
    pub(crate) fn new(rom_crc32: u32, machine: M) -> Self {
        Self {
            version: VERSION,
            rom_crc32,
            machine,
            frames_seen: 0,
            frame_ready: false,
            cycles_since_frame: 0,
            picture: Vec::new(),
            resample_phase_bits: 0,
            last_frame: (0.0, 0.0),
        }
    }

    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, String>
    where
        M: Serialize,
    {
        let json = to_bytes(self).map_err(|e| e.to_string())?;
        Ok(pack_state(&json))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, String>
    where
        M: serde::de::DeserializeOwned,
    {
        let state: Self = from_bytes(&unpack_state(bytes)?).map_err(|e| e.to_string())?;
        check_version(state.version, &[VERSION]).map_err(|e| e.to_string())?;
        Ok(state)
    }
}
