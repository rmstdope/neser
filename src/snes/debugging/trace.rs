//! 65816 execution trace: the instructions the debugger stepped, newest last.
//!
//! The ring buffer is the shared [`TraceRing`]; an entry keeps the bytes and
//! the text of the instruction as it was executed (with M and X as they were).

pub use crate::platform::debugging::trace_ring::{DEFAULT_TRACE_CAPACITY, TraceRing};

/// One executed instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEntry {
    /// 24-bit address (PB:PC) it ran from.
    pub pc: u32,
    pub bytes: Vec<u8>,
    pub text: String,
}

/// Bounded ring buffer of executed 65816 instructions.
pub type CpuTrace = TraceRing<TraceEntry>;
