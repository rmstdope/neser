//! Super Nintendo debugging support: the desktop debugger for the main 65816
//! CPU (nr-hhfy.1) — its disassembler, controller, snapshot and window.

pub mod controller;
pub mod disasm;
pub mod input;
#[cfg(feature = "native")]
pub(crate) mod panels;
pub mod persist;
pub mod ppu_viewer;
#[cfg(feature = "native")]
pub mod ppu_viewer_ui;
pub mod snapshot;
pub mod spc_disasm;
pub mod spc_snapshot;
#[cfg(feature = "native")]
pub mod spc_ui;
#[cfg(feature = "native")]
pub mod spc_window;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;
#[cfg(feature = "native")]
pub mod ui;
#[cfg(all(test, feature = "native"))]
pub(crate) mod ui_test_support;
