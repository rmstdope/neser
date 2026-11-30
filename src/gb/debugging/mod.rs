//! Game Boy debugger module.
//!
//! Provides disassembly, CPU tracing and interactive debugging with breakpoints and stepping for
//! the desktop and the web; the egui windows are desktop-only (`native`); the PPU viewer's pictures serve both.

#![allow(unused_imports)] // Debugger types exported for future UI integration

pub mod breakpoint_input;
pub mod control;
pub mod disasm;
pub mod ppu_viewer;
pub mod snapshot;
pub mod types;
#[cfg(feature = "native")]
pub mod ui;
pub mod web_session;

pub use control::GbDebuggerController;
pub use snapshot::{GbDebuggerViewState, snapshot, snapshot_with_disasm_state};

// Export disasm types (available without native feature)
pub use disasm::{GbCpuDisasmLineSnapshot, GbCpuDisasmWindowState};

pub use types::{
    GbCpuRegsSnapshot, GbCpuTraceLineSnapshot, GbDebuggerSnapshot, GbMemoryWatchEntrySnapshot,
};

// Export PPU viewer types
pub use ppu_viewer::{
    GbPpuViewerSnapshot, format_oam_entries, format_palette_info, render_bg_maps_rgba,
    render_tiles_rgba,
};

// Export UI types (native-only)
#[cfg(feature = "native")]
pub use ui::{
    BreakpointAddUiState, GbDebuggerUiAction, HexdumpUiState, WatchAddressUpdate, WatchlistUiState,
};

#[cfg(feature = "native")]
pub mod debugger_ui {
    pub use super::ui::*;
}
