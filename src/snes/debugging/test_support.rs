//! A runnable SNES for the debugger's unit tests.

use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::test_support::{minimal_lorom, snes_test_app_context};

/// Where the test code starts: the reset vector's target.
pub const CODE: u32 = 0x00_8000;

/// A LoROM whose reset vector runs `code` from `$00:8000`, with an 8 KiB
/// battery SRAM when `sram` is set.
pub fn lorom_with_code(code: &[u8], sram: bool) -> Vec<u8> {
    let mut rom = minimal_lorom(b"DEBUGGER TEST");
    rom[..code.len()].copy_from_slice(code);
    if sram {
        rom[0x7FC0 + 0x16] = 0x02; // ROM + RAM + battery
        rom[0x7FC0 + 0x18] = 0x03; // 8 KiB
    }
    rom
}

/// An SNES with no SRAM about to run `code` from [`CODE`] in emulation mode.
pub fn snes_running(code: &[u8]) -> Snes {
    snes_with_rom(&lorom_with_code(code, false))
}

/// An SNES that has just loaded `rom`.
pub fn snes_with_rom(rom: &[u8]) -> Snes {
    let mut snes = Snes::new(snes_test_app_context());
    snes.load_rom(rom, "test.sfc").expect("valid ROM");
    snes
}
