//! Mapper 292 – BMW8544 / Dragon Fighter (Thin Chen / JY)
//!
//! Specification: NESdev wiki, NES 2.0 Mapper 292 (rev 22336)
//! (https://www.nesdev.org/wiki/NES_2.0_Mapper_292): §Banks, §Extra Registers,
//! §Effective CHR banks and §Errata.
//!
//! Hardware summary:
//! - PCB: BMW8544 / UNIF UNL-DRAGONFIGHTER
//! - PRG-ROM: Up to 512 KiB, standard MMC3 R6/R7 banking. NESdev Errata: "the PRG-ROM
//!   bank at CPU $8000-$9FFF is not determined by any extra register".
//! - CHR-ROM: Fixed-layout custom banking (§Effective CHR banks):
//!   - $0000–$07FF: 2 KiB bank = `Extra Data #0 XOR (MMC3 R0 >> 1)`
//!   - $0800–$0FFF: 2 KiB bank = `((Extra Data #1 << 1) & 0x80) XOR (MMC3 R1 >> 1)`
//!   - $1000–$1FFF: 4 KiB bank = `Extra Data #1 & 0x3F`
//!   - CHR A10 is always PPU A10. With MMC3 CHR inversion ($8000 bit 7) set,
//!     R2/R3 stand in for R0 and R4/R5 for R1; $1000–$1FFF is unaffected.
//! - Mirroring: Programmable via MMC3 ($A000 write)
//! - IRQ: Standard MMC3 scanline counter (A12 rising-edge)
//! - PRG-RAM: None ($6000–$7FFF is the extra-register window)
//!
//! Extra registers (§Extra Registers), active only while PRG-RAM is enabled in
//! the MMC3's A001 register (bit 7):
//! - Write to $6000–$7FFF: Extra Index Register `[ABR. ....]`; R (bit 5) picks
//!   Extra Data Register #0 or #1 for the next $6000–$7FFF read. A/B are always 1
//!   in the game and their effect is unverified, so they are not modelled.
//! - Every CPU write the mapper sees updates the write latch, enabled or not.
//! - Read from $6000–$7FFF (returns open bus): copies the latch into Extra Data
//!   Register #R.
//! - A001's enable bit powers on set, as the inner MMC3's does on a board with
//!   PRG-RAM, and survives reset like every other MMC3 register.
//!
//! Known Limitations:
//! - The latch only tracks writes in $4020–$FFFF (mapper device range).
//!   Hardware intercepts all 65536 CPU writes, but neser's mapper interface
//!   only delivers writes for addresses $4020 and above. Games that rely on
//!   writes to CPU RAM ($0000–$401F) before reading $6000–$7FFF may behave
//!   differently on hardware.

use std::cell::Cell;

use crate::nes::cartridge::base_mapper::BaseMapper;
use crate::nes::cartridge::mmc3::MMC3Mapper;
use crate::nes::cartridge::{Mapper, MapperCapabilities};

/// Mapper 292 – BMW8544 (Dragon Fighter protected MMC3 variant)
pub struct Mapper292 {
    inner: MMC3Mapper,

    /// Extra Index Register `[ABR. ....]`; only R (bit 5) is acted on.
    extra_index: u8,
    /// Data of the last CPU write the mapper saw.
    latch: u8,
    /// MMC3 A001 bit 7. The inner MMC3 is built without PRG-RAM and so never
    /// reports it enabled; the extra registers need the bit itself.
    prg_ram_enabled: bool,
    /// Extra Data Registers #0 and #1, filled by $6000–$7FFF reads (hence `Cell`).
    extra_data: [Cell<u8>; 2],
}

impl Mapper292 {
    const MAPPER_NUMBER: u16 = 292;
    /// Extra Index Register R bit: which Extra Data Register the next read fills.
    const INDEX_R: u8 = 0x20;

    pub fn new(mut ctx: crate::nes::cartridge::mapper::MapperContext) -> Self {
        // This board has no PRG-RAM ($6000-$7FFF is not RAM), whatever the header says
        // (NESdev INES_Mapper_292).
        ctx.set_board_prg_ram(0);
        let prg_ram_banks_8k = ctx.header_prg_ram_banks_8k();
        // Dragon Fighter has no PRG-RAM; $6000–$7FFF is the extra-register window.
        // Pass prg_ram_banks_8k = 0 so the inner MMC3 does not allocate PRG-RAM.
        let inner = MMC3Mapper::new_with_irq_mode(
            ctx.prg_rom,
            ctx.chr_rom,
            ctx.mirroring,
            false,
            prg_ram_banks_8k,
        );
        Self {
            inner,
            extra_index: 0,
            latch: 0,
            prg_ram_enabled: true,
            extra_data: [Cell::new(0), Cell::new(0)],
        }
    }

    /// Compute the 1KB CHR bank index and intra-bank offset for a PPU address,
    /// following NESdev §Effective CHR banks.
    fn chr_1k_bank_and_offset(&self, ppu_addr: u16) -> (usize, usize) {
        let addr = (ppu_addr & 0x1FFF) as usize;
        let a10 = (addr >> 10) & 1;
        let offset = addr & 0x3FF;

        if addr < 0x1000 {
            // MMC3 A11–A17 for this address: R0/R1, or R2–R5 under CHR inversion.
            let mmc3_2k = self.inner.raw_chr_1k_bank(ppu_addr) >> 1;
            let extra = if addr < 0x0800 {
                // chrBank2K = extraRegister[0] ^ (mmc3Register[0] >> 1)
                self.extra_data[0].get()
            } else {
                // chrBank2K = ((extraRegister[1] << 1) & 0x80) ^ (mmc3Register[1] >> 1)
                (self.extra_data[1].get() << 1) & 0x80
            };
            ((mmc3_2k ^ extra as usize) * 2 + a10, offset)
        } else {
            // chrBank4K = extraRegister[1] & 0x3F; CHR A11 = PPU A11
            let bank_4k = (self.extra_data[1].get() & 0x3F) as usize;
            (bank_4k * 4 + ((addr >> 10) & 3), offset)
        }
    }

    /// A $6000–$7FFF read copies the latch into Extra Data Register #R.
    fn fill_extra_data(&self) {
        if !self.prg_ram_enabled {
            return;
        }
        let r = usize::from(self.extra_index & Self::INDEX_R != 0);
        self.extra_data[r].set(self.latch);
    }
}

impl Mapper for Mapper292 {
    fn base(&self) -> &BaseMapper {
        &self.inner.base
    }

    fn base_mut(&mut self) -> &mut BaseMapper {
        &mut self.inner.base
    }

    fn mmc3_delegate(&self) -> Option<&MMC3Mapper> {
        Some(&self.inner)
    }

    fn mmc3_delegate_mut(&mut self) -> Option<&mut MMC3Mapper> {
        Some(&mut self.inner)
    }

    fn mapper_number(&self) -> u16 {
        Self::MAPPER_NUMBER
    }

    fn read_prg(&self, addr: u16) -> u8 {
        match addr {
            0x6000..=0x7FFF => {
                // Protection region: no PRG-RAM; return 0 (open-bus side effect
                // is handled by read_prg_open_bus, not here)
                0
            }
            _ => self.inner.read_prg(addr),
        }
    }

    fn read_prg_open_bus(&self, addr: u16, open_bus: u8) -> u8 {
        if (0x6000..=0x7FFF).contains(&addr) {
            self.fill_extra_data();
            open_bus
        } else {
            self.inner.read_prg_open_bus(addr, open_bus)
        }
    }

    fn write_prg(&mut self, addr: u16, value: u8) {
        // Every write the mapper sees updates the latch, enabled or not
        self.latch = value;

        if (0x6000..=0x7FFF).contains(&addr) {
            // Extra Index Register: filled only while A001 enables PRG-RAM
            if self.prg_ram_enabled {
                self.extra_index = value;
            }
        } else {
            if addr & 0xE001 == 0xA001 {
                self.prg_ram_enabled = value & 0x80 != 0;
            }
            // $8000–$FFFF: delegate to MMC3 for bank registers / IRQ / mirroring
            self.inner.write_prg(addr, value);
        }
    }

    fn read_chr(&mut self, ppu_addr: u16) -> u8 {
        let (bank_1k, offset) = self.chr_1k_bank_and_offset(ppu_addr);
        self.inner.read_chr_1k_at(bank_1k, offset)
    }

    fn write_chr(&mut self, ppu_addr: u16, value: u8) {
        let (bank_1k, offset) = self.chr_1k_bank_and_offset(ppu_addr);
        self.inner.write_chr_1k_at(bank_1k, offset, value);
    }

    fn wram_size(&self) -> usize {
        0
    }

    fn wram_snapshot(&self) -> Vec<u8> {
        Vec::new()
    }

    fn load_wram_snapshot(&mut self, _data: &[u8]) {}

    fn registers_snapshot(&self) -> Vec<u8> {
        let mut snap = self.inner.registers_snapshot();
        let data1 = self.extra_data[1].get();
        snap.push(self.extra_index);
        snap.push(self.latch);
        snap.push(self.extra_data[0].get());
        // Extra Data #1 is kept split as the older layout stored it (bit 6
        // shifted to bit 7, then bits 5:0), so older snapshots still load.
        snap.push((data1 & 0x40) << 1);
        snap.push(data1 & 0x3F);
        snap.push(self.prg_ram_enabled as u8);
        snap
    }

    fn restore_registers(&mut self, data: &[u8]) {
        // The inner MMC3's own bytes, then 6 extra (5 before the A001 flag).
        let mmc3_len = self.inner.registers_snapshot().len();
        if data.len() >= mmc3_len + 5 {
            let (mmc3_data, extra) = data.split_at(mmc3_len);
            self.inner.restore_registers(mmc3_data);
            self.extra_index = extra[0];
            self.latch = extra[1];
            self.extra_data[0].set(extra[2]);
            self.extra_data[1].set(((extra[3] >> 1) & 0x40) | (extra[4] & 0x3F));
            self.prg_ram_enabled = extra.get(5).is_none_or(|&b| b != 0);
        } else {
            // Snapshot predates mapper292 extra bytes; restore inner MMC3 state only
            self.inner.restore_registers(data);
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
        self.extra_index = 0;
        self.latch = 0;
        self.extra_data[0].set(0);
        self.extra_data[1].set(0);
    }

    fn capabilities(&self) -> MapperCapabilities {
        MapperCapabilities {
            has_irq: true,
            has_chr_banking: true,
            has_dynamic_mirroring: true,
            has_expansion_audio: false,
            max_prg_ram_kb: 0,
            prg_bank_size_kb: 8,
            chr_bank_size_kb: 1,
            ..Default::default()
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::NametableLayout;
    use crate::nes::cartridge::mapper::{MapperContext, create_mapper};
    use crate::nes::cartridge::test_helpers::banked_data;

    // PRG: 12 × 8KB = 96KB  (non-power-of-2 avoids wrap false-passes)
    const PRG_BANKS_8K: usize = 12;
    // CHR: 96 × 1KB (non-power-of-2)
    const CHR_BANKS_1K: usize = 96;

    fn make_mapper() -> Box<dyn Mapper> {
        let prg = banked_data(8 * 1024, PRG_BANKS_8K);
        let chr = banked_data(1024, CHR_BANKS_1K);
        create_mapper(MapperContext::new_for_test(
            292,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
        .expect("Mapper 292 must be registered")
    }

    // ── Factory ──────────────────────────────────────────────────────────────

    #[test]
    fn mapper_292_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            292,
            banked_data(8 * 1024, PRG_BANKS_8K),
            banked_data(1024, CHR_BANKS_1K),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 292 must be registered in the factory"
        );
    }

    // ── PRG banking ───────────────────────────────────────────────────────────

    /// NESdev Mapper 292: "PRG banking ... work[s] as on a normal MMC3", so $8000–$9FFF
    /// follows MMC3 R6, both on the CPU bus and through `read_prg`.
    #[test]
    fn prg_8000_follows_mmc3_r6_on_the_bus() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0b0000_0110); // select R6
        mapper.write_prg(0x8001, 4); // R6 = 4
        assert_eq!(
            mapper.read_prg_open_bus(0x8000, 0xFF),
            4,
            "the CPU bus at $8000 must follow MMC3 R6"
        );
        assert_eq!(
            mapper.read_prg(0x8000),
            4,
            "read_prg at $8000 must follow MMC3 R6"
        );
    }

    /// NESdev Mapper 292, Errata: "the PRG-ROM bank at CPU $8000-$9FFF is not determined by
    /// any extra register". A $6000–$7FFF write leaves $8000–$9FFF on the MMC3 R6 bank.
    #[test]
    fn extra_register_write_does_not_bank_8000_on_the_bus() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0b0000_0110); // select R6
        mapper.write_prg(0x8001, 4); // R6 = 4
        mapper.write_prg(0x6000, 0x03);
        for addr in [0x8000, 0x9FFF] {
            assert_eq!(
                mapper.read_prg_open_bus(addr, 0xFF),
                4,
                "the CPU bus at ${addr:04X} must stay on MMC3 R6 after a $6000 write"
            );
            assert_eq!(
                mapper.read_prg(addr),
                4,
                "read_prg at ${addr:04X} must stay on MMC3 R6 after a $6000 write"
            );
        }
    }

    /// $A000–$BFFF uses MMC3 R7 (unaffected by the Extra Index Register).
    #[test]
    fn mmc3_r7_selects_a000_prg_bank() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0b0000_0111); // select R7
        mapper.write_prg(0x8001, 5); // R7 = 5
        assert_eq!(
            mapper.read_prg(0xA000),
            5,
            "$A000 must follow MMC3 R7 bank selection"
        );
    }

    /// $E000–$FFFF is always fixed to the last PRG bank.
    #[test]
    fn e000_fixed_to_last_prg_bank() {
        let mapper = make_mapper();
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_BANKS_8K - 1) as u8,
            "$E000 must be fixed to the last PRG bank"
        );
    }

    // ── CHR banking – $0000–$07FF: Extra Data #0 XOR (MMC3 R0 >> 1) ────────────────────────────

    /// Power-on: Extra Data #0=0, R0=0 → 2KB bank 0 at $0000.
    #[test]
    fn power_on_chr_0000_maps_to_bank_0() {
        let mut mapper = make_mapper();
        assert_eq!(
            mapper.read_chr(0x0000),
            0,
            "At power-on PPU $0000 must read CHR bank 0 (Extra Data #0=0, R0=0)"
        );
    }

    /// MMC3 R0 selects the 2 KiB bank at $0000 (even-aligned, no XOR).
    #[test]
    fn mmc3_r0_selects_0000_bank_base() {
        let mut mapper = make_mapper();
        // Set R0 = 4 (even-aligned): base 2KB = 4/2 = 2 → 1KB bank 4 at $0000
        mapper.write_prg(0x8000, 0b0000_0000); // select R0
        mapper.write_prg(0x8001, 4); // R0 = 4
        assert_eq!(
            mapper.read_chr(0x0000),
            4, // CHR bank 4 = byte value 4 from banked_data
            "R0=4 must map $0000 to CHR 1KB bank 4"
        );
        assert_eq!(
            mapper.read_chr(0x0400),
            5, // 1KB bank 5 (second half of 2KB bank 2)
            "R0=4 must map $0400 to CHR 1KB bank 5"
        );
    }

    /// Extra Data #0 XORs the 2KB bank index from R0 for the $0000–$07FF region.
    #[test]
    fn extra_data_0_xors_0000_chr_bank() {
        let mut mapper = make_mapper();
        // R0 = 8 → base 2KB bank = 8/2 = 4
        mapper.write_prg(0x8000, 0b0000_0000); // R0
        mapper.write_prg(0x8001, 8);

        // Set Extra Index R=0, latch = 6
        // Extra Data #0 = 6 → actual 2KB bank = 4 XOR 6 = 2 → 1KB bank 4
        mapper.write_prg(0x6000, 0x00); // Extra Index R=0
        mapper.write_prg(0x6001, 0x06); // latch = 6 (any write in $6000-$FFFF)
        mapper.read_prg_open_bus(0x6000, 0xFF); // trigger the read → Extra Data #0=6

        // 2KB bank = 4 XOR 6 = 2; 1KB bank at $0000 = 2*2 = 4
        assert_eq!(
            mapper.read_chr(0x0000),
            4,
            "With R0=8, Extra Data #0=6: 2KB bank=(8/2)^6=2, 1KB bank=4 at $0000"
        );
    }

    // ── CHR banking – $0800–$0FFF: Extra Data #1 bit 6 is CHR A18 ────────────────────────────

    /// Power-on: Extra Data #1 = 0, R1 = 0 → bank 0 at $0800.
    #[test]
    fn power_on_chr_0800_maps_to_bank_0() {
        let mut mapper = make_mapper();
        assert_eq!(
            mapper.read_chr(0x0800),
            0,
            "At power-on PPU $0800 must read CHR bank 0"
        );
    }

    /// MMC3 R1 selects the 2 KiB bank at $0800.
    #[test]
    fn mmc3_r1_selects_0800_bank_base() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0b0000_0001); // R1
        mapper.write_prg(0x8001, 10); // R1 = 10 (even-aligned → 10/2=5)
        assert_eq!(
            mapper.read_chr(0x0800),
            10, // 1KB bank 10
            "R1=10 must map $0800 to CHR 1KB bank 10"
        );
    }

    /// Extra Data #1 bit 6 (as bit 7) XORs the 2KB bank index for $0800–$0FFF.
    #[test]
    fn extra_data_1_bit6_flips_0800_chr_a18() {
        let mut mapper = make_mapper();
        // R1 = 4 → base 2KB = 4/2 = 2
        mapper.write_prg(0x8000, 0b0000_0001); // R1
        mapper.write_prg(0x8001, 4);

        // Extra Index R=1, latch 0x40 → Extra Data #1 bit 6 set → CHR A18:
        // (0x40 << 1) = 0x80 → actual 2KB = 2 XOR 0x80 = 130
        // 130 % CHR_BANKS_1K/2 = 130 % 48 = 34 → 1KB bank = 68
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        // Use $C000 (IRQ latch) to set latch without changing CHR registers
        mapper.write_prg(0xC000, 0x40); // latch = 0x40 (bit6=1), Extra Index unchanged
        mapper.read_prg_open_bus(0x6000, 0xFF); // fills Extra Data #1 = 0x40

        let expected_2k = 2_usize ^ 0x80_usize; // = 130
        let chr_banks_2k = CHR_BANKS_1K / 2;
        let wrapped_2k = expected_2k % chr_banks_2k;
        let expected_1k = (wrapped_2k * 2) as u8;
        assert_eq!(
            mapper.read_chr(0x0800),
            expected_1k,
            "Extra Data #1 bit 6 must XOR bit 7 of the 2KB bank index for $0800"
        );
    }

    // ── CHR banking – $1000–$1FFF: Extra Data #1 bits 5:0 ──────────────────

    /// Power-on: Extra Data #1=0 → 4KB BG bank 0 at $1000.
    #[test]
    fn power_on_chr_1000_maps_to_bank_0() {
        let mut mapper = make_mapper();
        assert_eq!(
            mapper.read_chr(0x1000),
            0,
            "At power-on PPU $1000 must read CHR bank 0 (Extra Data #1=0)"
        );
    }

    /// Extra Data #1 selects the 4KB BG bank for $1000–$1FFF.
    #[test]
    fn extra_data_1_selects_1000_bank() {
        let mut mapper = make_mapper();
        // Set Extra Index R=1, latch = 5 → Extra Data #1 = 5 & 0x3F = 5
        // 4KB bank 5 → 1KB banks 20..23; $1000 → 1KB bank 20
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        mapper.write_prg(0x8001, 0x05); // latch = 5, Extra Index unchanged
        mapper.read_prg_open_bus(0x6000, 0xFF); // trigger → Extra Data #1=5

        assert_eq!(
            mapper.read_chr(0x1000),
            20, // 4KB bank 5 → 1KB bank 20 (5*4=20)
            "Extra Data #1=5 must map $1000 to 1KB CHR bank 20"
        );
        assert_eq!(
            mapper.read_chr(0x1400),
            21, // 1KB bank 21
            "Extra Data #1=5 must map $1400 to 1KB CHR bank 21"
        );
        assert_eq!(
            mapper.read_chr(0x1800),
            22, // 1KB bank 22
            "Extra Data #1=5 must map $1800 to 1KB CHR bank 22"
        );
        assert_eq!(
            mapper.read_chr(0x1C00),
            23, // 1KB bank 23
            "Extra Data #1=5 must map $1C00 to 1KB CHR bank 23"
        );
    }

    /// Only Extra Data #1 bits 5:0 select the $1000 bank; bit 6 is CHR A18 at $0800.
    #[test]
    fn extra_data_1_bits_5_0_select_1000_bank() {
        let mut mapper = make_mapper();
        // latch = 0x47 = 0b0100_0111; Extra Data #1 = 0x47 & 0x3F = 0x07
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        mapper.write_prg(0x8001, 0x47); // latch = 0x47, Extra Index unchanged
        mapper.read_prg_open_bus(0x6000, 0xFF);

        // 4KB bank 7 → 1KB bank 28 at $1000
        assert_eq!(
            mapper.read_chr(0x1000),
            28,
            "Extra Data #1 = 0x47 & 0x3F = 7 → 1KB bank 28 at $1000"
        );
    }

    // ── NESdev §Extra Registers: the R bit picks the Extra Data Register ───────────────────────────────

    /// When Extra Index R=0, reading $6000 fills Extra Data #0.
    #[test]
    fn read_with_index_r0_fills_extra_data_0() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0x00); // Extra Index R=0
        mapper.write_prg(0x6001, 0x07); // latch = 7
        mapper.read_prg_open_bus(0x6000, 0); // trigger

        // Verify Extra Data #0 was applied: R0=0 → base_2k=0; xor 7 → 2KB bank 7; 1KB bank 14
        assert_eq!(
            mapper.read_chr(0x0000),
            14,
            "Extra Data #0=7 with R0=0 → 2KB bank 7 → 1KB bank 14"
        );
    }

    /// When Extra Index R=1, reading $6000 fills Extra Data #1.
    #[test]
    fn read_with_index_r1_fills_extra_data_1() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        mapper.write_prg(0x8001, 0x03); // latch = 3, Extra Index unchanged
        mapper.read_prg_open_bus(0x6000, 0); // trigger

        // 4KB bank 3 → 1KB bank 12 at $1000
        assert_eq!(
            mapper.read_chr(0x1000),
            12,
            "Extra Data #1=3 → 4KB bank 3 → 1KB bank 12 at $1000"
        );
    }

    /// An extra-register read returns open bus value.
    #[test]
    fn extra_register_read_returns_open_bus() {
        let mapper = make_mapper();
        let open_bus = 0xAB;
        assert_eq!(
            mapper.read_prg_open_bus(0x6000, open_bus),
            open_bus,
            "Reading $6000 must return the open bus value"
        );
    }

    /// $6000–$7FFF writes do not produce readable PRG-RAM.
    #[test]
    fn extra_register_window_has_no_prg_ram() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xAA);
        assert_eq!(
            mapper.wram_size(),
            0,
            "Mapper 292 must have no PRG-RAM (wram_size = 0)"
        );
    }

    // ── NESdev "NES 2.0 Mapper 292" §Extra Registers: gated by MMC3 A001 ──────
    //
    // "There are four extra registers that are filled by writing or reading (!)
    // from the CPU $6000-$7FFF address range when PRG-RAM is enabled in the
    // MMC3's A001 register."

    /// A $6000–$7FFF read while A001 has PRG-RAM disabled fills no Extra Data Register.
    #[test]
    fn extra_data_registers_ignore_6000_reads_while_prg_ram_disabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // Extra Index Register: A=B=1, R=1
        mapper.write_prg(0xA001, 0x00); // MMC3 A001: PRG-RAM disabled
        mapper.write_prg(0xC000, 0x05); // latch = 5
        mapper.read_prg_open_bus(0x6000, 0xFF);

        assert_eq!(
            mapper.read_chr(0x1000),
            0,
            "with A001 bit 7 clear the read must not fill Extra Data Register #1"
        );
    }

    /// Re-enabling PRG-RAM in A001 makes $6000–$7FFF reads fill the register again.
    #[test]
    fn extra_data_registers_fill_again_once_prg_ram_is_reenabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // R=1
        mapper.write_prg(0xA001, 0x00); // disabled
        mapper.write_prg(0xA001, 0x80); // enabled again
        mapper.write_prg(0xC000, 0x05); // latch = 5
        mapper.read_prg_open_bus(0x6000, 0xFF);

        assert_eq!(
            mapper.read_chr(0x1000),
            20,
            "Extra Data Register #1 = 5 selects 4 KiB bank 5 (1 KiB bank 20) at $1000"
        );
    }

    /// A $6000–$7FFF write while PRG-RAM is disabled leaves the Extra Index Register as it was.
    #[test]
    fn extra_index_register_ignores_writes_while_prg_ram_disabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // R=1 while enabled
        mapper.write_prg(0xA001, 0x00); // disabled
        mapper.write_prg(0x6000, 0xC0); // R=0: must be ignored
        mapper.write_prg(0xA001, 0x80); // enabled again
        mapper.write_prg(0xC000, 0x05); // latch = 5
        mapper.read_prg_open_bus(0x6000, 0xFF);

        assert_eq!(
            mapper.read_chr(0x1000),
            20,
            "R must still be 1, so the read fills Extra Data Register #1 (bank 20 at $1000)"
        );
        assert_eq!(
            mapper.read_chr(0x0000),
            0,
            "Extra Data Register #0 must stay 0, so $0000 is unchanged"
        );
    }

    // ── NESdev "NES 2.0 Mapper 292" §Effective CHR banks: MMC3 CHR inversion ──
    //
    // "Note that when Bit 7 in the MMC3's index register is set, MMC3 registers
    // 2/3 instead of register 0 apply." (and 4/5 instead of register 1)

    /// With $8000 bit 7 set, PPU $0000–$07FF takes MMC3 A11–A17 from R2/R3.
    #[test]
    fn chr_inversion_takes_0000_bank_from_r2_and_r3() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0x82); // invert, select R2
        mapper.write_prg(0x8001, 6); // R2 = 6 → 2 KiB 3
        mapper.write_prg(0x8000, 0x83); // R3
        mapper.write_prg(0x8001, 9); // R3 = 9 → 2 KiB 4

        assert_eq!(
            mapper.read_chr(0x0000),
            6,
            "$0000: (R2>>1)=3, A10=0 → 1 KiB bank 6"
        );
        assert_eq!(
            mapper.read_chr(0x0400),
            9,
            "$0400: (R3>>1)=4, A10=1 → 1 KiB bank 9"
        );
    }

    /// With $8000 bit 7 set, PPU $0800–$0FFF takes MMC3 A11–A17 from R4/R5.
    #[test]
    fn chr_inversion_takes_0800_bank_from_r4_and_r5() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0x84); // invert, select R4
        mapper.write_prg(0x8001, 12); // R4 = 12 → 2 KiB 6
        mapper.write_prg(0x8000, 0x85); // R5
        mapper.write_prg(0x8001, 15); // R5 = 15 → 2 KiB 7

        assert_eq!(
            mapper.read_chr(0x0800),
            12,
            "$0800: (R4>>1)=6, A10=0 → 1 KiB bank 12"
        );
        assert_eq!(
            mapper.read_chr(0x0C00),
            15,
            "$0C00: (R5>>1)=7, A10=1 → 1 KiB bank 15"
        );
    }

    /// CHR A10 is PPU A10, never MMC3 register bit 0: an odd R2/R4 under
    /// inversion still maps the first 1 KiB of its 2 KiB bank at $0000/$0800.
    #[test]
    fn chr_a10_follows_ppu_a10_not_mmc3_register_bit_0() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 0x82); // invert, R2
        mapper.write_prg(0x8001, 7); // R2 = 7 → 2 KiB 3
        mapper.write_prg(0x8000, 0x84); // R4
        mapper.write_prg(0x8001, 13); // R4 = 13 → 2 KiB 6

        assert_eq!(
            mapper.read_chr(0x0000),
            6,
            "$0000: 2 KiB 3, A10=0 → bank 6, not 7"
        );
        assert_eq!(
            mapper.read_chr(0x0800),
            12,
            "$0800: 2 KiB 6, A10=0 → bank 12, not 13"
        );
    }

    /// CHR inversion does not move the 4 KiB Extra Data Register #1 bank off $1000.
    #[test]
    fn chr_inversion_leaves_1000_on_extra_data_register_1() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // R=1
        mapper.write_prg(0xC000, 0x03); // latch = 3
        mapper.read_prg_open_bus(0x6000, 0xFF);
        mapper.write_prg(0x8000, 0x80); // invert; R0 = 0

        assert_eq!(
            mapper.read_chr(0x1000),
            12,
            "$1000 stays 4 KiB bank 3 (1 KiB bank 12)"
        );
    }

    // ── Mirroring ─────────────────────────────────────────────────────────────

    #[test]
    fn initial_mirroring_from_header() {
        let mapper = make_mapper();
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::Vertical,
            "Power-on mirroring must match header"
        );
    }

    #[test]
    fn mmc3_mirroring_register_controls_mirroring() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xA000, 1); // horizontal
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
        mapper.write_prg(0xA000, 0); // vertical
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    // ── IRQ ───────────────────────────────────────────────────────────────────

    #[test]
    fn mmc3_irq_fires_after_a12_rising_edges() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC000, 1); // IRQ latch = 1
        mapper.write_prg(0xC001, 0); // reload
        mapper.write_prg(0xE001, 0); // enable

        for _ in 0..2 {
            mapper.ppu_address_changed(0x0FFF);
            for _ in 0..3 {
                mapper.cpu_cycle();
            }
            mapper.ppu_address_changed(0x1000);
        }
        assert!(
            mapper.irq_pending(),
            "MMC3 IRQ must fire after 2 A12 rising edges"
        );
    }

    // ── Save state ────────────────────────────────────────────────────────────

    #[test]
    fn registers_snapshot_round_trips() {
        let mut mapper = make_mapper();

        // Set up some state
        mapper.write_prg(0x8000, 0b0000_0110); // R6
        mapper.write_prg(0x8001, 3); // R6 = 3
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        mapper.write_prg(0x6001, 0x05); // latch = 5
        mapper.read_prg_open_bus(0x6000, 0); // trigger → Extra Data #1=5

        let snap = mapper.registers_snapshot();

        let mut mapper2 = make_mapper();
        mapper2.restore_registers(&snap);

        assert_eq!(
            mapper2.read_prg(0xA000), // R7=0 (default)
            mapper.read_prg(0xA000),
            "PRG bank state must survive snapshot round-trip"
        );
        assert_eq!(
            mapper2.read_chr(0x1000),
            mapper.read_chr(0x1000),
            "CHR Extra Data #1 state must survive snapshot round-trip"
        );
    }

    /// The A001 enable bit survives a snapshot round-trip, so a restored
    /// disabled board keeps ignoring $6000–$7FFF reads.
    #[test]
    fn registers_snapshot_keeps_prg_ram_disabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // R=1
        mapper.write_prg(0xA001, 0x00); // disabled
        let snap = mapper.registers_snapshot();

        let mut mapper2 = make_mapper();
        mapper2.restore_registers(&snap);
        mapper2.write_prg(0xC000, 0x05); // latch = 5
        mapper2.read_prg_open_bus(0x6000, 0xFF);

        assert_eq!(
            mapper2.read_chr(0x1000),
            0,
            "restored PRG-RAM-disabled state must keep the read from filling the register"
        );
    }

    /// A snapshot from before the A001 flag (five extra bytes) restores with
    /// PRG-RAM enabled and its CHR state intact.
    #[test]
    fn restore_registers_accepts_snapshot_without_a001_flag() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0xE0); // R=1
        mapper.write_prg(0xC000, 0x45); // latch: bit 6 set, bits 5:0 = 5
        mapper.read_prg_open_bus(0x6000, 0xFF);
        mapper.write_prg(0xA001, 0x00); // disabled; must not survive in an old snapshot
        let mut snap = mapper.registers_snapshot();
        snap.pop(); // the older layout ended before the A001 flag

        let mut mapper2 = make_mapper();
        mapper2.restore_registers(&snap);
        assert_eq!(
            mapper2.read_chr(0x1000),
            20,
            "Extra Data #1 bits 5:0 = 5 restored"
        );
        assert_eq!(
            mapper2.read_chr(0x0800),
            mapper.read_chr(0x0800),
            "Extra Data #1 bit 6 (CHR A18 at $0800) restored"
        );

        mapper2.write_prg(0xC000, 0x03); // latch = 3
        mapper2.read_prg_open_bus(0x6000, 0xFF);
        assert_eq!(
            mapper2.read_chr(0x1000),
            12,
            "an old snapshot restores PRG-RAM enabled"
        );
    }

    // ── Reset ─────────────────────────────────────────────────────────────────

    /// MMC3 registers survive reset, A001's PRG-RAM enable among them, so a
    /// board disabled before reset still ignores $6000–$7FFF reads after it.
    #[test]
    fn reset_keeps_a001_prg_ram_disabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xA001, 0x00); // disabled
        mapper.reset();
        mapper.write_prg(0x6000, 0xE0); // R=1: ignored while disabled
        mapper.write_prg(0xC000, 0x05); // latch = 5
        mapper.read_prg_open_bus(0x6000, 0xFF);

        assert_eq!(
            mapper.read_chr(0x1000),
            0,
            "still disabled after reset: no fill"
        );
    }

    #[test]
    fn reset_clears_extra_registers() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x6000, 0x20); // Extra Index R=1
        mapper.write_prg(0x6001, 0x05);
        mapper.read_prg_open_bus(0x6000, 0); // set Extra Data #1=5

        mapper.reset();

        assert_eq!(
            mapper.read_chr(0x1000),
            0,
            "After reset Extra Data #1 must be 0 → CHR bank 0 at $1000"
        );
    }
}
