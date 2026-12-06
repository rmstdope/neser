//! The console: the VR4300 and the physical bus the RCP presents to it.
//!
//! Specification: n64brew `Memory map`. [`SystemBus`] owns everything the CPU can address:
//! RDRAM, the RSP's DMEM and IMEM, the RCP register windows, the cartridge, PIF RAM. The
//! register blocks of hardware not built yet (RSP, RDP, VI, AI, SI, RI) are stubs, each named
//! below with the bead that replaces it.

use crate::n64::bus::Bus;
use crate::n64::cartridge::Cartridge;
use crate::n64::cpu::Vr4300;
use crate::n64::mi::{Mi, Source};
use crate::n64::pi::Pi;

/// RDRAM as the console boots with it: the 4 MiB on the board plus the Expansion Pak's 4 MiB.
pub const RDRAM_SIZE: usize = 8 * 1024 * 1024;
const DMEM_SIZE: usize = 0x2000;
const ISVIEWER_BASE: u32 = 0x13FF_0000;

/// ISViewer: the debug window homebrew prints through (libdragon's `isviewer`): a 512-byte text
/// buffer at 0x13FF0020, and a length word at 0x13FF0014 whose write flushes that many bytes.
#[derive(Debug, Clone, Default)]
struct IsViewer {
    buffer: Vec<u8>,
    output: String,
}

pub struct SystemBus {
    pub rdram: Vec<u8>,
    /// DMEM then IMEM (0x04000000..0x04002000).
    pub sp_mem: Vec<u8>,
    pub cartridge: Cartridge,
    pub mi: Mi,
    pub pi: Pi,
    /// PIF RAM, 0x1FC007C0..0x1FC00800.
    pub pif_ram: [u8; 64],
    /// RI, AI, SI, RDP and the RSP's registers: reads return what was last written until the hardware
    /// behind them is built (nr-qwhh.6, .7, .9, .10, .11).
    stub_regs: std::collections::BTreeMap<u32, u32>,
    /// VI registers, 0x04400000..0x04400038; nr-qwhh.9 replaces them with the video interface.
    pub vi_regs: [u32; 14],
    pub vi_line_reads: u64,
    isviewer: IsViewer,
}

impl SystemBus {
    pub fn new(cartridge: Cartridge) -> Self {
        Self {
            rdram: vec![0; RDRAM_SIZE],
            sp_mem: vec![0; DMEM_SIZE],
            cartridge,
            mi: Mi::new(),
            pi: Pi::new(),
            pif_ram: [0; 64],
            stub_regs: Default::default(),
            vi_regs: [0; 14],
            vi_line_reads: 0,
            isviewer: IsViewer {
                buffer: vec![0; 0x200],
                output: String::new(),
            },
        }
    }

    /// Everything the program has printed through ISViewer.
    pub fn isviewer_output(&self) -> &str {
        &self.isviewer.output
    }

    /// The frame buffer the program set up through VI: (RDRAM offset, width in pixels).
    pub fn frame_buffer(&self) -> (usize, usize) {
        (
            (self.vi_regs[1] & 0x00FF_FFFF) as usize,
            self.vi_regs[2] as usize,
        )
    }

    /// Advances the RCP by `cycles` CPU cycles: the PI transfer, and with it the PI interrupt.
    pub fn tick(&mut self, cycles: u64) {
        if let Some(t) = self.pi.tick(cycles) {
            for i in 0..t.length {
                let byte = self.cart_byte(t.cart_addr.wrapping_add(i));
                if let Some(slot) = self
                    .rdram
                    .get_mut(((t.dram_addr + i) & 0x00FF_FFFF) as usize)
                {
                    *slot = byte;
                }
            }
            self.mi.raise(Source::Pi);
        }
    }

    /// The byte at a PI bus address: the cartridge ROM from 0x10000000, else the open bus's.
    fn cart_byte(&self, pi_addr: u32) -> u8 {
        match pi_addr
            .checked_sub(0x1000_0000)
            .and_then(|a| self.cartridge.rom().get(a as usize))
        {
            Some(&b) => b,
            None => open_bus(pi_addr & !1).to_be_bytes()[(pi_addr & 1) as usize],
        }
    }

    fn read_cart(&self, addr: u32) -> u32 {
        let a = addr & !3;
        match (a - 0x1000_0000) as usize {
            offset if offset < self.cartridge.rom().len() => {
                u32::from_be_bytes(self.cartridge.rom()[offset..offset + 4].try_into().unwrap())
            }
            _ => open_bus(a),
        }
    }
}

/// What a PI read finds where no device answers: the low 16 address bits in both halves.
fn open_bus(addr: u32) -> u32 {
    (addr & 0xFFFF) * 0x0001_0001
}

impl Bus for SystemBus {
    fn read32(&mut self, addr: u32) -> u32 {
        let a = (addr & !3) as usize;
        match addr {
            0..=0x007F_FFFF => u32::from_be_bytes(self.rdram[a..a + 4].try_into().unwrap()),
            0x0400_0000..=0x0400_1FFF => {
                let a = a - 0x0400_0000;
                u32::from_be_bytes(self.sp_mem[a..a + 4].try_into().unwrap())
            }
            // SP_STATUS: no RSP yet (nr-qwhh.6), so it always reads as halted, which is what a
            // program waiting for the RSP to finish needs to carry on.
            0x0404_0010 => 1,
            0x0430_0000..=0x043F_FFFF => self.mi.read(addr),
            0x0440_0000..=0x044F_FFFF => {
                let reg = ((addr - 0x0440_0000) / 4) as usize;
                if reg == 4 {
                    // VI_V_CURRENT_LINE: with no video interface (nr-qwhh.9) every read sees the
                    // next half-line, so a ROM polling for a frame gets there after enough reads.
                    self.vi_line_reads += 1;
                    (self.vi_line_reads % 525) as u32
                } else {
                    self.vi_regs.get(reg).copied().unwrap_or(0)
                }
            }
            0x0460_0000..=0x046F_FFFF => self.pi.read(addr),
            0x0400_2000..=0x04FF_FFFF | 0x03F0_0000..=0x03FF_FFFF => {
                self.stub_regs.get(&(addr & !3)).copied().unwrap_or(0)
            }
            0x13FF_0020..=0x13FF_021F => {
                let a = (addr - 0x13FF_0020) as usize & !3;
                u32::from_be_bytes(self.isviewer.buffer[a..a + 4].try_into().unwrap())
            }
            0x1000_0000..=0x1FBF_FFFF => self.read_cart(addr),
            0x1FC0_07C0..=0x1FC0_07FF => {
                let a = (addr - 0x1FC0_07C0) as usize & !3;
                u32::from_be_bytes(self.pif_ram[a..a + 4].try_into().unwrap())
            }
            0x0500_0000..=0x0FFF_FFFF | 0x1FD0_0000..=0x7FFF_FFFF => open_bus(addr),
            _ => 0,
        }
    }

    fn write32(&mut self, addr: u32, value: u32) {
        let a = (addr & !3) as usize;
        match addr {
            0..=0x007F_FFFF => self.rdram[a..a + 4].copy_from_slice(&value.to_be_bytes()),
            0x0400_0000..=0x0400_1FFF => {
                let a = a - 0x0400_0000;
                self.sp_mem[a..a + 4].copy_from_slice(&value.to_be_bytes());
            }
            0x0430_0000..=0x043F_FFFF => self.mi.write(addr, value),
            0x0440_0000..=0x0440_0037 => self.vi_regs[((addr - 0x0440_0000) / 4) as usize] = value,
            0x0460_0000..=0x046F_FFFF => {
                if self.pi.write(addr, value) {
                    self.mi.clear(Source::Pi);
                }
            }
            0x0400_2000..=0x04FF_FFFF | 0x03F0_0000..=0x03FF_FFFF => {
                self.stub_regs.insert(addr & !3, value);
            }
            0x13FF_0014 => {
                let len = (value as usize).min(self.isviewer.buffer.len());
                let text = String::from_utf8_lossy(&self.isviewer.buffer[..len]).into_owned();
                self.isviewer.output.push_str(&text);
            }
            0x13FF_0020..=0x13FF_021F => {
                let a = (addr - ISVIEWER_BASE - 0x20) as usize & !3;
                self.isviewer.buffer[a..a + 4].copy_from_slice(&value.to_be_bytes());
            }
            0x1FC0_07C0..=0x1FC0_07FF => {
                let a = (addr - 0x1FC0_07C0) as usize & !3;
                self.pif_ram[a..a + 4].copy_from_slice(&value.to_be_bytes());
            }
            // The cartridge ROM and the open bus take writes and drop them.
            _ => {}
        }
    }
}

/// The console: CPU and bus, stepped together.
pub struct N64 {
    pub cpu: Vr4300,
    pub bus: SystemBus,
}

impl N64 {
    /// A console with `cartridge` inserted, not yet booted (see [`crate::n64::boot`]).
    pub fn new(cartridge: Cartridge) -> Self {
        Self {
            cpu: Vr4300::new(),
            bus: SystemBus::new(cartridge),
        }
    }

    /// One CPU step, then the RCP catches up and MI drives the CPU's interrupt line.
    pub fn step(&mut self) {
        let before = self.cpu.cycles();
        self.cpu.step(&mut self.bus);
        self.bus.tick(self.cpu.cycles() - before);
        self.cpu.set_interrupt_line(0, self.bus.mi.line());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cart(fill: impl Fn(&mut Vec<u8>)) -> Cartridge {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        fill(&mut rom);
        Cartridge::from_bytes(&rom).unwrap()
    }

    fn bus() -> SystemBus {
        SystemBus::new(cart(|_| {}))
    }

    #[test]
    fn rdram_round_trips_every_access_width() {
        let mut b = bus();
        b.write64(0x100, 0x0123_4567_89AB_CDEF);
        assert_eq!(b.read64(0x100), 0x0123_4567_89AB_CDEF);
        assert_eq!(b.read32(0x104), 0x89AB_CDEF);
        assert_eq!(b.read16(0x106), 0xCDEF);
        assert_eq!(b.read8(0x101), 0x23);
        b.write8(0x103, 0xFF);
        assert_eq!(b.read32(0x100), 0x0123_45FF);
    }

    #[test]
    fn rdram_ends_where_the_installed_memory_does() {
        let mut b = bus();
        b.write32(0x007F_FFFC, 7);
        assert_eq!(b.read32(0x007F_FFFC), 7);
        b.write32(0x0080_0000, 9);
        assert_eq!(b.read32(0x0080_0000), 0);
    }

    #[test]
    fn rsp_dmem_and_imem_are_one_8k_window() {
        let mut b = bus();
        b.write32(0x0400_0000, 1);
        b.write32(0x0400_1FFC, 2);
        assert_eq!(b.sp_mem[3], 1);
        assert_eq!(b.read32(0x0400_1FFC), 2);
    }

    #[test]
    fn cartridge_rom_reads_big_endian_at_0x10000000() {
        let mut b = SystemBus::new(cart(|r| r[0x100..0x104].copy_from_slice(&[1, 2, 3, 4])));
        assert_eq!(b.read32(0x1000_0100), 0x0102_0304);
        assert_eq!(b.read16(0x1000_0102), 0x0304);
        assert_eq!(b.read8(0x1000_0101), 2);
    }

    #[test]
    fn writes_to_the_rom_are_dropped() {
        let mut b = bus();
        b.write32(0x1000_0100, 0xFFFF_FFFF);
        assert_eq!(b.read32(0x1000_0100), 0);
    }

    #[test]
    fn reads_past_the_rom_see_the_open_bus() {
        // n64brew, "Open bus behavior": the low 16 address bits in both halves.
        let mut b = bus();
        assert_eq!(b.read32(0x1000_DCB8), 0xDCB8_DCB8);
        assert_eq!(b.read32(0x0600_1234), 0x1234_1234);
    }

    #[test]
    fn pif_ram_is_the_last_64_bytes_of_the_pif_window() {
        let mut b = bus();
        b.write32(0x1FC0_07FC, 0xAABB_CCDD);
        assert_eq!(b.pif_ram[60..], [0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(b.read32(0x1FC0_07FC), 0xAABB_CCDD);
    }

    #[test]
    fn mi_registers_are_reached_through_the_bus() {
        let mut b = bus();
        assert_eq!(b.read32(0x0430_0004), 0x0202_0102);
    }

    #[test]
    fn a_pi_dma_copies_the_cartridge_to_rdram_and_raises_the_pi_interrupt() {
        let mut b = SystemBus::new(cart(|r| {
            for (i, byte) in r[0x1000..0x1040].iter_mut().enumerate() {
                *byte = i as u8 + 1;
            }
        }));
        b.write32(0x0460_0000, 0x2000);
        b.write32(0x0460_0004, 0x1000_1000);
        b.write32(0x0460_000C, 0x3F);
        assert_eq!(b.read32(0x0460_0010) & 1, 1);
        assert_eq!(
            b.read32(0x2000),
            0,
            "nothing arrives before the transfer ends"
        );
        b.tick(1_000_000);
        assert_eq!(b.read32(0x0460_0010), 8);
        assert_eq!(b.read32(0x2000), 0x0102_0304);
        assert_eq!(b.read32(0x2000 + 0x3C), 0x3D3E_3F40);
        assert_eq!(b.read32(0x0430_0008) & 0x10, 0x10);
    }

    #[test]
    fn clearing_the_pi_status_interrupt_lowers_mi_s_pi_bit() {
        let mut b = bus();
        b.write32(0x0460_000C, 7);
        b.tick(1_000_000);
        b.write32(0x0460_0010, 2);
        assert_eq!(b.read32(0x0430_0008), 0);
        assert_eq!(b.read32(0x0460_0010), 0);
    }

    #[test]
    fn dma_past_the_end_of_the_rom_reads_the_open_bus() {
        let mut b = bus();
        b.write32(0x0460_0004, 0x1000_4000);
        b.write32(0x0460_000C, 3);
        b.tick(1_000_000);
        assert_eq!(b.read16(0), 0x4000);
    }

    #[test]
    fn isviewer_prints_the_buffer_up_to_the_length_written() {
        let mut b = bus();
        b.write32(0x13FF_0020, u32::from_be_bytes(*b"Hi!\n"));
        b.write32(0x13FF_0014, 4);
        assert_eq!(b.isviewer_output(), "Hi!\n");
    }

    #[test]
    fn an_unmasked_mi_interrupt_raises_cp0_interrupt_line_0() {
        let mut n = N64::new(cart(|_| {}));
        n.bus.write32(0x0430_000C, 1 << 9); // PI interrupt on
        n.bus.write32(0x0460_000C, 7);
        n.bus.tick(1_000_000);
        n.step();
        assert_ne!(n.cpu.cp0().cause() & (1 << 10), 0);
        n.bus.write32(0x0460_0010, 2);
        n.step();
        assert_eq!(n.cpu.cp0().cause() & (1 << 10), 0);
    }
}
