//! Super Nintendo debugging support: the desktop debugger for the main 65816
//! CPU (nr-hhfy.1) — its disassembler, controller, snapshot and window.

pub mod controller;
pub mod disasm;
pub mod input;
pub mod persist;
pub mod snapshot;
pub mod spc_disasm;
pub mod spc_snapshot;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;
#[cfg(feature = "native")]
pub mod ui;
