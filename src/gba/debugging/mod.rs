//! Game Boy Advance debugging support.
//!
//! Provides ARM7TDMI disassembly, breakpoint management, and CPU execution
//! tracing for the desktop debugger window and the browser's debugger panel
//! (`wasm_gba_debugger`); only the egui window (`ui`) is desktop-only.
//!
//! See [`disasm`] for instruction formatting and [`trace`] for the execution
//! ring buffer. Address breakpoints use the shared
//! [`crate::platform::debugging::breakpoints::BreakpointList`] (parameterized
//! over the 32-bit ARM address space). [`controller::GbaDebuggerController`]
//! glues them together for both.

pub mod controller;
pub mod disasm;
pub mod input;
pub mod persist;
pub mod ppu_viewer;
#[cfg(feature = "native")]
pub mod ppu_viewer_ui;
pub mod snapshot;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;
#[cfg(feature = "native")]
pub mod ui;

#[allow(unused_imports)]
pub use controller::{GbaDebuggerController, GbaDebuggerUiAction};
#[allow(unused_imports)]
pub use disasm::{disasm_arm, disasm_thumb, disasm_thumb_with_next};
#[allow(unused_imports)]
pub use trace::{CpuTrace, DEFAULT_TRACE_CAPACITY, TraceEntry};
