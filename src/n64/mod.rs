//! Nintendo 64 emulation.
//!
//! The N64 is emulated low-level. This module grows one hardware block at a time (nr-qwhh): so far
//! the VR4300 ([`cpu`]), the console's physical memory map ([`system`], with [`mi`], [`pi`] and the audio interface [`ai`]), cartridge
//! images ([`cartridge`]), the RSP ([`rsp`]), the simulated boot ([`boot`]), the video interface ([`vi`]) and a headless
//! runner ([`headless`]), with the speed benchmark's scenes ([`bench`]) and the lockstep check ([`lockstep`]).

pub mod ai;
pub mod bench;
pub mod boot;
#[cfg(test)]
mod boot_compressed_tests;
pub mod bus;
mod bus_timing;
pub mod cartridge;
pub mod config;
pub mod console;
pub mod cpu;
pub mod flash;
pub mod headless;
#[cfg(test)]
mod integration_tests;
pub mod lockstep;
pub mod mi;
pub mod pi;
mod pixel;
pub mod rdp;
pub mod rdram;
pub mod rsp;
mod save_state;
pub mod si;
pub mod system;
#[cfg(test)]
mod test_system;
pub mod vi;
