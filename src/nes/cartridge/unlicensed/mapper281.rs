//! Mapper 281 – J.Y. Company ASIC (outer-bank variant)
//!
//! Specifications:
//! - Primary: <https://www.nesdev.org/wiki/NES_2.0_Mapper_281> (HTTP 403 via Cloudflare)
//! - Fallback: Mesen (libretro) `Core/JyCompany.h`
//!   <https://github.com/libretro/Mesen/blob/master/Core/JyCompany.h>
//!
//! Mapper 281 is the J.Y. Company ASIC with an outer-bank register at $D003
//! that selects a 32-bank PRG window and a 256-bank CHR window.
//! Unlike mapper 90, extended mirroring is NOT inhibited.
//!
//! # Hardware overview
//!
//! - PRG-ROM: 4 × 8 KiB independently-bankable slots covering $8000–$FFFF.
//!   Outer bank (bits 0-1 of $D003) selects a 32-bank window:
//!   `prg_page = (reg & 0x1F) | ((outer & 0x03) << 5)`
//! - CHR-ROM: 8 × 1 KiB independently-bankable slots covering $0000–$1FFF.
//!   Outer bank (bits 0-1 of $D003) selects a 256-bank window:
//!   `chr_page = (reg & 0xFF) | ((outer & 0x03) << 8)`
//! - Mirroring: programmable via $D001; extended (per-nametable) mirroring via
//!   $D001 bit 3 and $B000–$B003.
//! - IRQ: prescaler-based counter; CPU clock, PPU A12, PPU read, or CPU write sources.
//! - Hardware multiplier at $5800/$5801.
//!
//! # Register map
//!
//! | Address   | Bits | Effect                                     |
//! |-----------|------|--------------------------------------------|
//! | $8000–$8003 | [6:0] | PRG bank registers 0–3 (8 KiB page)     |
//! | $9000–$9007 | [7:0] | CHR bank LSB registers 0–7               |
//! | $A000–$A007 | [7:0] | CHR bank MSB registers 0–7               |
//! | $B000–$B003 | [0]   | Nametable low regs (extended mirroring)  |
//! | $C000     | [0]   | IRQ: 1=enable, 0=disable+ack             |
//! | $C001     | [7:6] | IRQ count dir; [2] small prescaler; [1:0] source |
//! | $C002     | –     | IRQ disable + ack                        |
//! | $C003     | –     | IRQ enable                               |
//! | $C004     | [7:0] | IRQ prescaler (XOR'd)                    |
//! | $C005     | [7:0] | IRQ counter (XOR'd)                      |
//! | $C006     | [7:0] | IRQ XOR register                         |
//! | $D000     | [1:0] PRG mode; [4:3] CHR mode; [7] PRG at $6000 | |
//! | $D001     | [1:0] mirroring; [3] extended mirroring enable   | |
//! | $D003     | [5:0] | Outer bank (bits 0–1 select PRG/CHR window) |
//! | $5800     | [7:0] | Multiplier input A / result low byte     |
//! | $5801     | [7:0] | Multiplier input B / result high byte    |
//!
//! The ASIC is [`JyCompanyAsic`] in `jy_company.rs`; this file is the board wiring.

use super::jy_company::{JyBoard, JyCompanyAsic, OuterWindows};
use crate::nes::cartridge::mapper::MapperContext;
// The tests below take these through `use super::*`.
#[cfg(test)]
use crate::nes::cartridge::{NametableLayout, mapper::Mapper};

/// Mapper 281 board: Extended Mirroring wired, and an outer bank at $D003 whose bits 0-1
/// select both a 32-bank PRG window and a 256-bank CHR window.
pub struct Board281;

impl JyBoard for Board281 {
    fn outer_windows(d003: u8) -> OuterWindows {
        OuterWindows {
            prg_mask: 0x1F,
            prg_base: (d003 & 0x03) << 5,
            chr_mask: 0x00FF,
            chr_base: (d003 as u16 & 0x03) << 8,
        }
    }
}

/// Mapper 281 – J.Y. Company ASIC with outer-bank register
pub type Mapper281 = JyCompanyAsic<Board281>;

impl Mapper281 {
    pub fn new(ctx: MapperContext) -> Self {
        Self::with_jumper(ctx, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::mapper::{MapperContext, create_mapper};
    use crate::nes::cartridge::test_helpers::{banked_data, banked_data_with_upper_marker};

    // Non-power-of-two bank counts to catch modulo-wrapping false-passes
    // PRG: needs at least 64+32=96 banks to test outer bank 2 (base=64, reg up to 31 → max 95)
    // CHR: needs at least 512+256=768 banks to test outer bank 2 (base=512)
    const PRG_8K_BANKS: usize = 97; // prime to avoid modulo aliasing
    const CHR_1K_BANKS: usize = 769; // prime-ish to avoid modulo aliasing

    /// nr-55b: IRQ source 1 counts every PPU A12 rise, unfiltered. With sprites at $1000,
    /// each of the eight sprite slots fetches two garbage nametable bytes (A12 low) and then
    /// its pattern bytes (A12 high), within a few CPU cycles: eight rises per line. With
    /// prescaler mask $07 counting down, one line steps the counter once, 0 → $FF.
    #[test]
    fn a12_irq_source_counts_every_rise_between_sprite_slot_nametable_fetches() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC001, 0x85); // count down, prescaler mask $07, source A12 rise
        mapper.write_prg(0xC004, 0x00);
        mapper.write_prg(0xC005, 0x00);
        mapper.write_prg(0xC003, 0x00);
        for slot in 0..8u16 {
            mapper.ppu_nametable_address(0x2000);
            mapper.ppu_nametable_address(0x2000);
            mapper.ppu_address_changed(0x1000 | (slot << 4));
            mapper.ppu_address_changed(0x1008 | (slot << 4));
            mapper.cpu_cycle();
            mapper.cpu_cycle();
        }
        assert!(
            mapper.irq_pending(),
            "eight rises must step the counter once"
        );
    }

    fn make_mapper() -> Mapper281 {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        Mapper281::new(MapperContext::new_for_test(
            281,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
    }

    // ── Registration ────────────────────────────────────────────────

    #[test]
    fn mapper_281_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            281,
            banked_data(8 * 1024, PRG_8K_BANKS),
            banked_data_with_upper_marker(1024, CHR_1K_BANKS),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 281 must be registered in the factory"
        );
    }

    // ── Power-on state ───────────────────────────────────────────────

    #[test]
    fn prg_window3_fixed_to_last_bank_at_poweron() {
        let mapper = make_mapper();
        // Default mode 0 (32KB), last_bank_sw=false → fixed last 32KB block
        // With outer_bank=0: last bank in 32-bank window = banks 28-31, window 3 = bank 31
        assert_eq!(
            mapper.read_prg(0xE000),
            31,
            "Window 3 ($E000) must be fixed to the last bank of outer bank 0 at power-on"
        );
    }

    // ── PRG outer bank windowing ──────────────────────────────────────

    #[test]
    fn prg_outer_bank_d003_bit0_shifts_window_by_32() {
        let mut mapper = make_mapper();
        // Set 8KB mode (prg_mode=2), last_bank_sw=true so $8000 is fully switchable
        mapper.write_prg(0xD000, 0x06); // prg_mode=2, last_bank_sw=1, chr_mode=0
        // Set prg_reg[0] = 0 (inner = 0)
        mapper.write_prg(0x8000, 0);
        // Outer bank = 0 → base = 0, page = (0 & 0x1F) | 0 = 0
        assert_eq!(
            mapper.read_prg(0x8000),
            0,
            "With outer_bank=0, reg=0 → PRG page 0"
        );
        // Now set outer bank = 1 → base = (1 & 0x03) << 5 = 32
        mapper.write_prg(0xD003, 1);
        assert_eq!(
            mapper.read_prg(0x8000),
            32,
            "With outer_bank=1, reg=0 → PRG page 32"
        );
    }

    #[test]
    fn prg_outer_bank_d003_bit1_shifts_window_by_64() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x06); // 8KB mode, last_bank_sw=1
        mapper.write_prg(0x8000, 0);
        mapper.write_prg(0xD003, 2); // outer = 2 → base = (2 & 0x03) << 5 = 64
        assert_eq!(
            mapper.read_prg(0x8000),
            64,
            "With outer_bank=2, reg=0 → PRG page 64"
        );
    }

    #[test]
    fn prg_outer_bank_mask_prevents_crossing_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x06); // 8KB mode, last_bank_sw=1
        // outer = 1 → base = 32, mask = 0x1F
        // reg = 0xFF (max) → inner = 0xFF & 0x1F = 31 → page = 32 | 31 = 63
        mapper.write_prg(0xD003, 1);
        mapper.write_prg(0x8000, 0x7F); // 0x7F & 0x1F = 0x1F = 31
        assert_eq!(
            mapper.read_prg(0x8000),
            63, // 32 + 31 = 63
            "PRG reg masked to 0x1F within outer window; outer=1, reg=31 → page 63"
        );
    }

    #[test]
    fn prg_8k_mode2_reg_selects_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02); // prg_mode=2 (8KB), last_bank_sw=0
        mapper.write_prg(0x8001, 5);
        assert_eq!(
            mapper.read_prg(0xA000),
            5,
            "$8001 selects PRG window 1 in 8KB mode"
        );
    }

    // ── CHR outer bank windowing ──────────────────────────────────────

    #[test]
    fn chr_outer_bank_d003_bit0_shifts_chr_window_by_256() {
        // Use upper-marker CHR data so bank 256 has distinct marker byte
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper281::new(MapperContext::new_for_test(
            281,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0x9000, 0x00); // LSB = 0
        mapper.write_prg(0xA000, 0x00); // MSB = 0 → bank 0
        // outer_bank=0 → chr_base=0, page = (0 & 0xFF) | 0 = 0
        // bank 0 marker byte = 0 (upper bits of bank index)
        assert_eq!(
            mapper.read_chr(0x0000),
            0,
            "With outer_bank=0, chr_reg=0 → CHR page 0 (marker=0)"
        );
        // outer_bank=1 → chr_base = (1 & 0x03) << 8 = 256
        // page = (0 & 0xFF) | 256 = 256 → marker = 256 >> 8 = 1
        mapper.write_prg(0xD003, 1);
        assert_eq!(
            mapper.read_chr(0x0000),
            1,
            "With outer_bank=1, chr_reg=0 → CHR page 256 (marker=1)"
        );
    }

    #[test]
    fn chr_outer_bank_mask_is_0xff() {
        // CHR mask = 0xFF: inner register can span 0-255 within outer window
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper281::new(MapperContext::new_for_test(
            281,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0xD003, 2); // outer=2 → chr_base = (2 & 0x03) << 8 = 512
        // reg = 255 → page = (255 & 0xFF) | 512 = 767 → marker = 767 >> 8 = 2
        mapper.write_prg(0x9000, 0xFF);
        mapper.write_prg(0xA000, 0x00); // MSB=0 → full bank = 0x00FF = 255
        assert_eq!(
            mapper.read_chr(0x0000),
            2, // marker for page 767 = 767 >> 8 = 2 (within window 2)
            "CHR mask=0xFF: reg=255 with outer=2 → page 767, marker=2"
        );
    }

    // ── Mirroring ────────────────────────────────────────────────────

    #[test]
    fn mirroring_default_is_vertical() {
        let mapper = make_mapper();
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn mirroring_d001_selects_mode() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x00);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
        mapper.write_prg(0xD001, 0x01);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
        mapper.write_prg(0xD001, 0x02);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreen);
        mapper.write_prg(0xD001, 0x03);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreenUpper);
    }

    #[test]
    fn extended_mirroring_enabled_by_d001_bit3() {
        let mut mapper = make_mapper();
        // Before: extended_mirroring is false
        assert!(!mapper.extended_mirroring);
        mapper.write_prg(0xD001, 0x08); // bit 3 set
        assert!(
            mapper.extended_mirroring,
            "$D001 bit 3 must enable extended mirroring"
        );
    }

    // ── IRQ ──────────────────────────────────────────────────────────

    #[test]
    fn irq_not_pending_at_poweron() {
        let mapper = make_mapper();
        assert!(!mapper.irq_pending());
    }

    #[test]
    fn irq_c003_enables_irq() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC003, 0);
        assert!(mapper.irq_enabled);
    }

    #[test]
    fn irq_c002_disables_and_acks() {
        let mut mapper = make_mapper();
        mapper.irq_enabled = true;
        mapper.irq_pending = true;
        mapper.write_prg(0xC002, 0);
        assert!(!mapper.irq_enabled);
        assert!(!mapper.irq_pending());
    }

    #[test]
    fn irq_fires_on_cpu_clock_prescaler_overflow() {
        let mut mapper = make_mapper();
        // count_dir=1 (up), small_prescaler=true (mask=0x07), cpu clock source
        mapper.write_prg(0xC001, 0x44); // dir=1, small_prescaler=1, source=CpuClock
        mapper.write_prg(0xC004, 0xF8); // prescaler = 0xF8 ^ 0 = 0xF8; masked to 0xF8 & 0x07 = 0
        mapper.write_prg(0xC005, 0xFF); // counter = 0xFF (will overflow to 0 → fire)
        mapper.write_prg(0xC003, 0); // enable IRQ
        // Need 8 clocks for prescaler to overflow (0 → 8 → fire → counter 0xFF+1=0 → irq)
        for _ in 0..8 {
            mapper.cpu_cycle();
        }
        assert!(
            mapper.irq_pending(),
            "IRQ must fire after prescaler overflow"
        );
    }

    // ── Multiplier ───────────────────────────────────────────────────

    #[test]
    fn multiplier_5800_5801_product() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 7);
        mapper.write_prg(0x5801, 11);
        assert_eq!(mapper.read_prg_open_bus(0x5800, 0xFF), 77);
        assert_eq!(mapper.read_prg_open_bus(0x5801, 0xFF), 0);
    }

    // ── Snapshot / restore ────────────────────────────────────────────────────

    #[test]
    fn snapshot_restore_roundtrip_preserves_all_state() {
        let mut mapper = make_mapper();
        // Configure distinctive state across all register groups
        mapper.write_prg(0xD000, 0x12); // prg_mode=2, chr_mode=2
        mapper.write_prg(0xD001, 0x01); // mirror_reg=1 (Horizontal)
        mapper.write_prg(0xD003, 0x01); // outer_bank=1
        mapper.write_prg(0x8001, 5); // prg_regs[1] = 5
        mapper.write_prg(0x9002, 7); // chr_low[2] = 7
        mapper.write_prg(0xA003, 2); // chr_high[3] = 2
        mapper.write_prg(0xC001, 0x44); // irq_count_dir=1, small_prescaler, cpu clock source
        mapper.write_prg(0xC004, 0x10); // irq_prescaler = 0x10
        mapper.write_prg(0xC005, 0x20); // irq_counter = 0x20
        mapper.write_prg(0xC003, 0); // enable IRQ
        mapper.write_prg(0x5800, 3); // mul_a = 3
        mapper.write_prg(0x5801, 9); // mul_b = 9

        let snap = mapper.registers_snapshot();
        assert_eq!(snap.len(), 35, "snapshot must be exactly 35 bytes");

        let mut restored = make_mapper();
        restored.restore_registers(&snap);

        assert_eq!(restored.prg_mode, mapper.prg_mode, "prg_mode mismatch");
        assert_eq!(restored.chr_mode, mapper.chr_mode, "chr_mode mismatch");
        assert_eq!(
            restored.mirror_reg, mapper.mirror_reg,
            "mirror_reg mismatch"
        );
        assert_eq!(
            restored.outer_bank, mapper.outer_bank,
            "outer_bank mismatch"
        );
        assert_eq!(
            restored.irq_enabled, mapper.irq_enabled,
            "irq_enabled mismatch"
        );
        assert_eq!(
            restored.irq_prescaler, mapper.irq_prescaler,
            "irq_prescaler mismatch"
        );
        assert_eq!(
            restored.irq_counter, mapper.irq_counter,
            "irq_counter mismatch"
        );
        assert_eq!(restored.mul_a, mapper.mul_a, "mul_a mismatch");
        assert_eq!(restored.mul_b, mapper.mul_b, "mul_b mismatch");
        assert_eq!(restored.prg_regs, mapper.prg_regs, "prg_regs mismatch");
        assert_eq!(restored.chr_low, mapper.chr_low, "chr_low mismatch");
        assert_eq!(restored.chr_high, mapper.chr_high, "chr_high mismatch");
        assert_eq!(restored.nt_low, mapper.nt_low, "nt_low mismatch");
        assert_eq!(
            restored.get_mirroring(),
            mapper.get_mirroring(),
            "mirroring mismatch"
        );
    }

    #[test]
    fn restore_with_short_data_is_noop() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 5); // prg_regs[0] = 5
        mapper.restore_registers(&[0u8; 29]); // shorter than any layout → ignored
        assert_eq!(
            mapper.prg_regs[0], 5,
            "state must be unchanged after short restore"
        );
    }

    // ── nr-u0c7: characterization of behaviour the shared core must keep ──

    #[test]
    fn snapshot_is_35_bytes_with_outer_bank_at_index_3() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD003, 0x02);
        let snap = mapper.registers_snapshot();
        assert_eq!(snap.len(), 35);
        assert_eq!(snap[3], 0x02 | super::super::jy_company::D003_WRITTEN);
    }

    #[test]
    fn prg_32k_switchable_selects_32k_bank_within_outer_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x04); // 32KB mode, $8003 switchable
        mapper.write_prg(0xD003, 1); // outer window base 32
        mapper.write_prg(0x8003, 1); // 32KB bank 1 of the window → pages 36-39
        assert_eq!(mapper.read_prg(0x8000), 36);
        assert_eq!(mapper.read_prg(0xE000), 39);
    }

    #[test]
    fn prg_16k_switchable_banks_stay_within_outer_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x05); // 16KB mode, $8003 switchable
        mapper.write_prg(0xD003, 1);
        mapper.write_prg(0x8001, 2); // pages 36, 37
        mapper.write_prg(0x8003, 3); // pages 38, 39
        assert_eq!(mapper.read_prg(0x8000), 36);
        assert_eq!(mapper.read_prg(0xA000), 37);
        assert_eq!(mapper.read_prg(0xC000), 38);
        assert_eq!(mapper.read_prg(0xE000), 39);
    }

    #[test]
    fn prg_8k_fixed_last_bank_is_last_of_outer_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02); // 8KB mode, last bank fixed
        mapper.write_prg(0xD003, 1);
        assert_eq!(mapper.read_prg(0xE000), 63);
    }

    #[test]
    fn prg_32k_fixed_bank_is_last_of_outer_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD003, 1); // power-on 32KB mode, last bank fixed; outer bank 1
        assert_eq!(mapper.read_prg(0x8000), 60);
        assert_eq!(mapper.read_prg(0xE000), 63);
    }
}
