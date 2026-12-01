//! Super Nintendo debugging support: the 65816 disassembler and, in later
//! modules, the desktop debugger for the main CPU.

pub mod controller;
pub mod disasm;
pub mod input;
pub mod snapshot;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;
#[cfg(feature = "native")]
pub mod ui;
