//! Super Nintendo debugging support: the desktop debugger for the main 65816
//! CPU (nr-hhfy.1) — its disassembler, controller, snapshot and window.

pub mod controller;
pub mod disasm;
pub mod input;
pub mod ppu_viewer;
pub mod snapshot;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;
#[cfg(feature = "native")]
pub mod ui;
