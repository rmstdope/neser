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
    /// DMEM then IMEM (0x04000000..0x04002000): the boot code leaves the memory size and the
    /// ROM's layout in the first words, which nemu64-test reads.
    pub sp_mem: Vec<u8>,
    /// ISViewer's 512-byte text buffer at 0x13FF0020 and what has been printed from it.
    isviewer_buffer: Vec<u8>,
    pub isviewer_output: String,
}

impl RdramBus {
    pub fn new() -> Self {
        Self {
            rdram: vec![0; RDRAM_SIZE],
            rom: Vec::new(),
            vi_line_reads: 0,
            sp_mem: vec![0; 0x2000],
            isviewer_buffer: vec![0; 0x200],
            isviewer_output: String::new(),
        }
    }
}

impl Bus for RdramBus {
    fn read32(&mut self, addr: u32) -> u32 {
        if addr == 0x0440_0010 {
            self.vi_line_reads += 1;
        }
        // SP_STATUS: no RSP yet (nr-qwhh.6), so it always reads as halted, which is what a program
        // waiting for the RSP to finish needs to carry on.
        if addr == 0x0404_0010 {
            return 1;
        }
        let a = addr as usize;
        if a + 4 <= RDRAM_SIZE {
            u32::from_be_bytes(self.rdram[a..a + 4].try_into().unwrap())
        } else if (0x0400_0000..0x0400_2000).contains(&addr) {
            let a = (addr - 0x0400_0000) as usize;
            u32::from_be_bytes(self.sp_mem[a..a + 4].try_into().unwrap())
        } else if (0x13FF_0020..0x13FF_0220).contains(&addr) {
            let a = (addr - 0x13FF_0020) as usize;
            u32::from_be_bytes(self.isviewer_buffer[a..a + 4].try_into().unwrap())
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
        } else if (0x0400_0000..0x0400_2000).contains(&addr) {
            let a = (addr - 0x0400_0000) as usize;
            self.sp_mem[a..a + 4].copy_from_slice(&value.to_be_bytes());
        } else if (0x13FF_0020..0x13FF_0220).contains(&addr) {
            let a = (addr - 0x13FF_0020) as usize;
            self.isviewer_buffer[a..a + 4].copy_from_slice(&value.to_be_bytes());
        } else if addr == 0x13FF_0014 {
            let len = (value as usize).min(self.isviewer_buffer.len());
            self.isviewer_output
                .push_str(&String::from_utf8_lossy(&self.isviewer_buffer[..len]));
        }
    }
}

/// What the IPL3 boot code does for a cartridge, minus the checks: copy the first megabyte after the
/// header (from ROM offset 0x1000) to the entry point and jump there.
pub fn boot_hle(rom: &[u8]) -> (Vr4300, RdramBus) {
    assert!(
        rom.len() >= 0x1000,
        "a ROM is at least a header and its boot code long"
    );
    let entry = u32::from_be_bytes(rom[8..12].try_into().unwrap());
    let phys = (entry & 0x1FFF_FFFF) as usize;
    let len = (rom.len() - 0x1000).min(0x10_0000);
    boot(rom, 0x1000, phys, len, entry)
}

/// The same for nemu64-test, which `nust64` builds as libdragon does: the linked image (RAM
/// 0x80000400 up) sits in the ROM 0x1900 bytes after its place in the ELF file, behind a boot stub
/// at 0x1000, so RAM 0x400 comes from ROM 0x1D00. The IPL3 jumps to the header's entry word.
/// `image_end` is where the linked image ends in RAM (`loaded_rom_end`): the bytes the ROM holds
/// past it are not part of the program, and RDRAM past it (the program's .bss) must read zero.
pub fn boot_libdragon(rom: &[u8], image_end: usize) -> (Vr4300, RdramBus) {
    let entry = u32::from_be_bytes(rom[8..12].try_into().unwrap());
    boot(rom, 0x1D00, 0x400, image_end - 0x400, entry)
}

fn boot(rom: &[u8], from: usize, phys: usize, len: usize, entry: u32) -> (Vr4300, RdramBus) {
    let mut bus = RdramBus::new();
    bus.rom = rom.to_vec();
    let len = len.min(RDRAM_SIZE - phys);
    bus.rdram[phys..phys + len].copy_from_slice(&rom[from..from + len]);
    // What libdragon's IPL3 leaves for nemu64-test in DMEM: the RDRAM size, and how far the ELF
    // image is offset between RAM and ROM (in 256-byte units, upper half of word 3).
    bus.sp_mem[0..4].copy_from_slice(&(RDRAM_SIZE as u32).to_be_bytes());
    let elf_offset = (from - phys) as u32;
    bus.sp_mem[12..16].copy_from_slice(&((elf_offset >> 8) << 16).to_be_bytes());
    let mut cpu = Vr4300::new();
    // The state the boot code leaves in CP0: CU0 and CU1 and FR set, nothing else.
    cpu.cp0_mut()
        .write(crate::n64::cpu::cp0::STATUS, 0x3400_0000);
    // libdragon's IPL3 leaves the stack at the top of RDRAM (the program's heap ends at 7 MiB).
    cpu.set_gpr(29, 0xFFFF_FFFF_8000_0000 | (RDRAM_SIZE as u64 - 0x10));
    cpu.reset_to(entry as i32 as i64 as u64);
    (cpu, bus)
}
