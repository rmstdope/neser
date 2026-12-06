//! Nintendo 64 emulation.
//!
//! The N64 is emulated low-level. This module grows one hardware block at a time (nr-qwhh): so far
//! the VR4300's integer core ([`cpu`]) and the physical bus it runs against ([`bus`]).

pub mod boot;
pub mod bus;
pub mod cartridge;
pub mod cpu;
#[cfg(test)]
mod integration_tests;
pub mod mi;
pub mod pi;
pub mod system;
#[cfg(test)]
mod test_system;
