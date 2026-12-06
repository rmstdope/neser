//! What the integration tests share: a console booted from a ROM image, the way the headless
//! runner does it.

use crate::n64::boot::simulate_boot;
use crate::n64::cartridge::Cartridge;
use crate::n64::system::N64;

/// A console with `rom` inserted and booted.
pub fn boot_rom(rom: &[u8]) -> N64 {
    let mut n64 = N64::new(Cartridge::from_bytes(rom).expect("a Nintendo 64 image"));
    simulate_boot(&mut n64);
    n64
}
