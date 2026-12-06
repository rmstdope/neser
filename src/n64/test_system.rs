//! Throwaway scaffolding for the CPU's tests: a flat bus and a stand-in for the console's boot.
//! nr-qwhh.5 replaces both with the real memory map and the simulated boot.

use crate::n64::bus::Bus;
use crate::n64::cpu::Vr4300;

pub const RDRAM_SIZE: usize = 8 * 1024 * 1024;
const ROM_BASE: u32 = 0x1000_0000;

/// 8 MiB of RDRAM, a cartridge ROM at 0x10000000, and a sink for everything else: writes are
/// ignored and reads return 0, which is what the test ROMs' register pokes need.
pub struct RdramBus {
    pub rdram: Vec<u8>,
    pub rom: Vec<u8>,
    /// Reads of VI_V_CURRENT_LINE (0x04400010): a ROM polling it for the next scanline, which never
    /// comes without a video interface, has finished its work.
    pub vi_line_reads: u64,
}

impl RdramBus {
    pub fn new() -> Self {
        Self {
            rdram: vec![0; RDRAM_SIZE],
            rom: Vec::new(),
            vi_line_reads: 0,
        }
    }
}

impl Bus for RdramBus {
    fn read32(&mut self, addr: u32) -> u32 {
        if addr == 0x0440_0010 {
            self.vi_line_reads += 1;
        }
        let a = addr as usize;
        if a + 4 <= RDRAM_SIZE {
            u32::from_be_bytes(self.rdram[a..a + 4].try_into().unwrap())
        } else if (ROM_BASE..0x1FC0_0000).contains(&addr) {
            let a = (addr - ROM_BASE) as usize;
            match self.rom.get(a..a + 4) {
                Some(b) => u32::from_be_bytes(b.try_into().unwrap()),
                None => 0,
            }
        } else {
            0
        }
    }

    fn write32(&mut self, addr: u32, value: u32) {
        let a = addr as usize;
        if a + 4 <= RDRAM_SIZE {
            self.rdram[a..a + 4].copy_from_slice(&value.to_be_bytes());
        }
    }
}

/// What the IPL3 boot code does for a cartridge, minus the checks: copy the first megabyte after the
/// header (from ROM offset 0x1000) to the entry point and jump there.
pub fn boot_hle(rom: &[u8]) -> (Vr4300, RdramBus) {
    let mut bus = RdramBus::new();
    bus.rom = rom.to_vec();
    assert!(
        rom.len() >= 0x1000,
        "a ROM is at least a header and its boot code long"
    );
    let entry = u32::from_be_bytes(rom[8..12].try_into().unwrap());
    let phys = (entry & 0x1FFF_FFFF) as usize;
    let len = (rom.len() - 0x1000).min(0x10_0000);
    bus.rdram[phys..phys + len].copy_from_slice(&rom[0x1000..0x1000 + len]);
    let mut cpu = Vr4300::new();
    cpu.reset_to(entry as i32 as i64 as u64);
    (cpu, bus)
}
