//! Side-effect-free reads for the debugger, and the record of the last CPU
//! store that write breakpoints are judged against.
//!
//! [`GbaBus::debug_read8`] answers "what is at this address?" for the
//! debugger's memory view, watches and disassembly: `None` where nothing
//! exists in the GBA memory map (GBATek, "GBA Memory Map"), the real bytes
//! everywhere else. It never disturbs open-bus state, the BIOS lock or a
//! save chip's command state machine.

use super::addressing::vram_offset;
use super::gba_bus::GbaBus;
use super::memory::{BIOS_SIZE, EWRAM_SIZE, IWRAM_SIZE, OAM_SIZE, PRAM_SIZE};
use crate::gba::cpu::bus::Bus;

impl GbaBus {
    /// Non-mutating byte read, as [`GbaBus::peek16`]: open-bus state is kept.
    pub fn peek8(&mut self, addr: u32) -> u8 {
        let prev = self.last_bus_value;
        let prev_bios = self.bios_open_bus_value;
        let prev_executing_bios = self.executing_bios;
        let value = self.read8(addr);
        self.last_bus_value = prev;
        self.bios_open_bus_value = prev_bios;
        self.executing_bios = prev_executing_bios;
        value
    }

    /// The byte at `addr` as the debugger shows it, or `None` where nothing
    /// exists: 00004000–01FFFFFF, 04000400–04FFFFFF, cartridge addresses past
    /// the ROM's size, save memory past its 64 KiB (0E010000–0FFFFFFF), and
    /// everything from 10000000 up.
    pub fn debug_read8(&mut self, addr: u32) -> Option<u8> {
        let a = addr as usize;
        match addr >> 24 {
            0x00 if a < BIOS_SIZE => self.bios.get(a).copied(),
            0x02 => Some(self.ewram[a % EWRAM_SIZE]),
            0x03 => Some(self.iwram[a % IWRAM_SIZE]),
            0x04 if addr & 0x00FF_FFFF < 0x400 => Some(self.peek8(addr)),
            0x05 => Some(self.pram[a % PRAM_SIZE]),
            0x06 => Some(self.vram[vram_offset(addr)]),
            0x07 => Some(self.oam[a % OAM_SIZE]),
            0x08..=0x0D => self.rom.get(a & 0x01FF_FFFF).copied(),
            // What the game reads there, whatever the save chip (cart_read8
            // has no side effects, unlike a Flash write sequence).
            0x0E if addr & 0x00FF_FFFF < 0x1_0000 => Some(self.cart_read8(addr & 0xFFFF)),
            _ => None,
        }
    }

    /// The address range the CPU stored to during the current instruction,
    /// as (start, length): every store of an `STM`/`PUSH` included (cleared
    /// by [`GbaBus::begin_cpu_instruction`]). DMA
    /// transfers and writes made outside an instruction are not recorded.
    pub fn last_cpu_write(&self) -> Option<(u32, u32)> {
        self.last_cpu_write
    }

    /// Widen the record to cover this store too: an `STM` or `PUSH` makes
    /// one store per register, and a breakpoint on any of them must fire.
    pub(super) fn record_cpu_write(&mut self, addr: u32, len: u32) {
        if !self.cpu_instruction_active {
            return;
        }
        self.last_cpu_write = Some(match self.last_cpu_write {
            None => (addr, len),
            Some((start, prev_len)) => {
                let lo = start.min(addr);
                let hi =
                    (u64::from(start) + u64::from(prev_len)).max(u64::from(addr) + u64::from(len));
                (lo, (hi - u64::from(lo)) as u32)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::gba::bus::GbaBus;
    use crate::gba::bus::dma::DmaBus;
    use crate::gba::cpu::bus::Bus;

    fn bus_with_rom(len: usize) -> GbaBus {
        let mut bus = GbaBus::new();
        let rom: Vec<u8> = (0..len).map(|i| i as u8).collect();
        bus.load_rom(&rom);
        bus
    }

    #[test]
    fn debug_read8_returns_none_between_bios_and_ewram() {
        let mut bus = bus_with_rom(16);
        assert!(bus.debug_read8(0x0000_3FFF).is_some());
        assert_eq!(bus.debug_read8(0x0000_4000), None);
        assert_eq!(bus.debug_read8(0x01FF_FFFF), None);
        assert!(bus.debug_read8(0x0200_0000).is_some());
    }

    #[test]
    fn debug_read8_shows_bios_bytes_even_when_bios_reads_are_locked() {
        let mut bus = GbaBus::new();
        let mut bios = vec![0u8; 0x4000];
        bios[0x10] = 0xAB;
        bus.load_bios(&bios);
        bus.lock_bios();
        assert_eq!(bus.debug_read8(0x0000_0010), Some(0xAB));
    }

    #[test]
    fn debug_read8_reads_ram_mirrors() {
        let mut bus = bus_with_rom(16);
        bus.write8(0x0200_0005, 0x11);
        bus.write8(0x0300_0006, 0x22);
        assert_eq!(bus.debug_read8(0x0204_0005), Some(0x11));
        assert_eq!(bus.debug_read8(0x0300_8006), Some(0x22));
    }

    #[test]
    fn debug_read8_io_ends_at_040003ff() {
        let mut bus = bus_with_rom(16);
        assert!(bus.debug_read8(0x0400_0000).is_some());
        assert!(bus.debug_read8(0x0400_03FF).is_some());
        assert_eq!(bus.debug_read8(0x0400_0400), None);
        assert_eq!(bus.debug_read8(0x04FF_FFFF), None);
    }

    #[test]
    fn debug_read8_palette_vram_oam_exist_across_their_regions() {
        let mut bus = bus_with_rom(16);
        assert!(bus.debug_read8(0x0500_0000).is_some());
        assert!(bus.debug_read8(0x05FF_FFFF).is_some());
        assert!(bus.debug_read8(0x0601_7FFF).is_some());
        assert!(bus.debug_read8(0x0700_03FF).is_some());
    }

    #[test]
    fn debug_read8_cartridge_ends_at_the_rom_size() {
        let mut bus = bus_with_rom(16);
        assert_eq!(bus.debug_read8(0x0800_0003), Some(3));
        assert_eq!(bus.debug_read8(0x0A00_0003), Some(3), "wait-state mirror");
        assert_eq!(bus.debug_read8(0x0800_0010), None);
    }

    #[test]
    fn debug_read8_has_nothing_from_10000000_up() {
        let mut bus = bus_with_rom(16);
        assert_eq!(bus.debug_read8(0x1000_0000), None);
        assert_eq!(bus.debug_read8(0xFFFF_FFFF), None);
    }

    #[test]
    fn debug_read8_shows_the_first_64k_of_save_memory() {
        let mut bus = bus_with_rom(16);
        bus.write8(0x0E00_0010, 0x5A);
        assert_eq!(bus.debug_read8(0x0E00_0010), Some(0x5A));
        assert_eq!(bus.debug_read8(0x0E01_0000), None);
        assert_eq!(bus.debug_read8(0x0F00_0000), None);
    }

    #[test]
    fn debug_read8_does_not_disturb_open_bus() {
        let mut bus = bus_with_rom(16);
        bus.write32(0x0300_0000, 0x1234_5678);
        let before = bus.peek32(0x0000_4000);
        let _ = bus.debug_read8(0x0800_0000);
        let _ = bus.debug_read8(0x0400_0006);
        assert_eq!(bus.peek32(0x0000_4000), before);
    }

    #[test]
    fn cpu_store_records_last_write_range() {
        let mut bus = bus_with_rom(16);
        bus.begin_cpu_instruction();
        bus.write32(0x0300_0001, 0);
        assert_eq!(bus.last_cpu_write(), Some((0x0300_0000, 4)));
        bus.begin_cpu_instruction();
        bus.write16(0x0300_0013, 0);
        assert_eq!(bus.last_cpu_write(), Some((0x0300_0012, 2)));
        bus.begin_cpu_instruction();
        bus.write8(0x0300_0021, 0);
        assert_eq!(bus.last_cpu_write(), Some((0x0300_0021, 1)));
        bus.end_cpu_instruction();
        bus.begin_cpu_instruction();
        assert_eq!(bus.last_cpu_write(), None, "cleared per instruction");
    }

    #[test]
    fn a_multi_register_store_records_the_whole_range() {
        let mut bus = bus_with_rom(16);
        bus.begin_cpu_instruction();
        bus.write32(0x0300_7F00, 0);
        bus.write32(0x0300_7F04, 0);
        bus.write32(0x0300_7F08, 0);
        assert_eq!(bus.last_cpu_write(), Some((0x0300_7F00, 12)));
    }

    #[test]
    fn writes_outside_a_cpu_instruction_or_by_dma_are_not_recorded() {
        let mut bus = bus_with_rom(16);
        bus.write32(0x0300_0000, 0);
        assert_eq!(bus.last_cpu_write(), None);
        bus.begin_cpu_instruction();
        bus.dma_write16(0x0300_0010, 0);
        bus.dma_write32(0x0300_0020, 0);
        assert_eq!(bus.last_cpu_write(), None);
    }
}
