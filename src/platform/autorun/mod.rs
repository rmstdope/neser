pub use replay::{
    recalculate_console_checkpoint_crcs, recalculate_rom_checkpoint_crcs, replay_checkpoint_crcs,
};
#[allow(unused_imports)] // Used by autorun features
pub use types::{
    AUTORUN_VERSION, AutorunCheckpoint, AutorunFile, AutorunFormat, AutorunFrame, AutorunMode,
    CHECKPOINT_INTERVAL_FRAMES, StateConverter,
};
#[allow(unused_imports)]
pub(crate) use utils::{
    AutorunFileV2, AutorunFileV3OnDisk, AutorunFileV3Ser, AutorunRleFrame, decode_rle_frames,
    encode_rle_frames,
};
#[allow(unused_imports)]
pub use utils::{
    BINARY_MAGIC, PACKED_STATE_MAGIC, autorun_from_bytes, autorun_path_for_rom, autorun_to_bytes,
    backup_autorun_file, convert_autorun_file, crc32, load_autorun_file, pack_state,
    save_autorun_file, trim_recording, unpack_state,
};
mod replay;
#[cfg(feature = "native")]
pub mod state;

mod types;
mod utils;
