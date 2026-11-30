//! A runnable GBA for the debugger's unit tests.

use crate::gba::Gba;
use crate::gba::cartridge::header::{
    COMPLEMENT_CHECK_OFFSET, FIXED_BYTE_OFFSET, FIXED_BYTE_VALUE, compute_complement_check,
};
use crate::gba::cpu::CpuMode;
use crate::platform::app_context::AppContext;
use crate::platform::config::Config;
use crate::platform::emulator::Emulator;

/// Where the test code starts: right after the cartridge header.
pub const CODE: u32 = 0x0800_00C0;
/// `b .` in Thumb.
pub const LOOP: u16 = 0xE7FE;
/// `mov r0, #0` in Thumb.
pub const MOV_R0_0: u16 = 0x2000;

/// A GBA with the embedded BIOS whose CPU sits at [`CODE`] in Thumb state,
/// System mode, interrupts masked, about to run `code`.
pub fn gba_running_thumb(code: &[u16]) -> Gba {
    let bytes: Vec<u8> = code.iter().flat_map(|hw| hw.to_le_bytes()).collect();
    gba_running(&bytes, true)
}

/// As [`gba_running_thumb`], in ARM state.
pub fn gba_running_arm(code: &[u32]) -> Gba {
    let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    gba_running(&bytes, false)
}

/// A 1 KiB ROM with a valid header and nothing after it.
pub fn minimal_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x400];
    rom[FIXED_BYTE_OFFSET] = FIXED_BYTE_VALUE;
    rom[COMPLEMENT_CHECK_OFFSET] = compute_complement_check(&rom);
    rom
}

fn gba_running(code: &[u8], thumb: bool) -> Gba {
    let mut config = Config::default();
    config.gba.bios_path = Some("embedded".to_string());
    let mut gba = Gba::new(AppContext::new_with_config(config));
    let mut rom = minimal_rom();
    rom[0xC0..0xC0 + code.len()].copy_from_slice(code);
    gba.load_rom(&rom, "test.gba").expect("valid ROM");
    let cpu = gba.cpu_mut();
    cpu.regs.switch_mode(CpuMode::System);
    cpu.regs.set_thumb(thumb);
    cpu.regs.r[15] = CODE;
    gba
}
