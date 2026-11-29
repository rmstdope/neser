//! Mapper 282 – J.Y. Company ASIC (outer-bank variant, 256 KiB PRG with different $D003 layout)
//!
//! Specifications:
//! - Primary: <https://www.nesdev.org/wiki/NES_2.0_Mapper_282> (HTTP 403 via Cloudflare)
//! - Mirror: <https://nesdev-wiki.nes.science/wikipages/NES_2_0_Mapper_282.xhtml>
//! - ASIC reference: <https://nesdev-wiki.nes.science/wikipages/J_Y__Company_ASIC.xhtml>
//!
//! Mapper 282 is the J.Y. Company ASIC used for several J.Y. multicarts:
//! - 1997 Super HIK 18-in-1 (JY-101)
//! - 1997 Super HIK 21-in-1 (JY-105)
//! - 1998 Super HIK 5-in-1 (JY-114)
//! - Super 25-in-1 Final Fight (SC-128)
//!
//! Each cartridge has 1 MiB each of PRG-ROM and CHR-ROM.
//!
//! The only difference from mapper 281 is the $D003 register layout:
//!
//! # Outer Bank Register ($D003) layout for Mapper 282
//!
//! ```text
//! 7654 3210
//! ..LM CPPc
//!    | |||+- bit 0 (c): Select 256 KiB outer CHR-ROM bank (CHR A18), ignored if L=1
//!    | |++-- bits 2:1 (PP): Select outer PRG-ROM bank (256 KiB windows, A18-A19)
//!    | +---- bit 3 (C): Select 512 KiB outer CHR-ROM bank when M=1 and L=1
//!    +------ bit 4 (M): 0=ignore bit 3, 1=obey bit 3
//!   +------- bit 5 (L): CHR outer bank size: 0=256 KiB (use c), 1=512 KiB (ignore c, use C/M)
//! ```
//!
//! # PRG banking
//!
//! - PRG outer bank = bits 2:1 (PP) of $D003
//! - `prg_page = (inner_reg & 0x1F) | (PP << 5)`
//!
//! # CHR banking
//!
//! - If L=0 (bit 5 clear): 256 KiB CHR windows; `c` (bit 0) selects which window
//!   - `chr_page = (chr_reg & 0xFF) | (c << 8)`
//! - If L=1 (bit 5 set): 512 KiB CHR windows; when M=1 `C` (bit 3) selects window
//!   - `effective_c = if M { C } else { 0 }`
//!   - `chr_page = (chr_reg & 0x1FF) | (effective_c << 9)`
//!
//! All other registers (PRG modes, CHR modes, IRQ, mirroring, multiplier) are identical
//! to the J.Y. Company ASIC specification.
//!
//! The ASIC is [`JyCompanyAsic`] in `jy_company.rs`; this file is the board wiring.

use super::jy_company::{JyBoard, JyCompanyAsic, OuterWindows};
use crate::nes::cartridge::mapper::MapperContext;
// The tests below take these through `use super::*`.
#[cfg(test)]
use crate::nes::cartridge::{NametableLayout, mapper::Mapper};

/// Mapper 282 board: Extended Mirroring wired, and the mapper-282 $D003 layout above.
pub struct Board282;

impl JyBoard for Board282 {
    const EXTENDED_MIRRORING: bool = true;

    fn outer_windows(d003: u8) -> Option<OuterWindows> {
        // PRG: bits 2:1 (PP) select the 256 KiB window.
        let prg_base = ((d003 >> 1) & 0x03) << 5;
        // CHR: bit 5 (L) selects the window size.
        let (chr_mask, chr_base) = if d003 & 0x20 == 0 {
            // 256 KiB windows; bit 0 (c) selects which.
            (0x00FF, (d003 as u16 & 0x01) << 8)
        } else {
            // 512 KiB windows; bit 3 (C) selects which when bit 4 (M) is set.
            let m = (d003 >> 4) & 0x01;
            let c = (d003 >> 3) & 0x01;
            (0x01FF, ((c & m) as u16) << 9)
        };
        Some(OuterWindows {
            prg_mask: 0x1F,
            prg_base,
            chr_mask,
            chr_base,
        })
    }
}

/// Mapper 282 – J.Y. Company ASIC with mapper-282-specific outer-bank register
pub type Mapper282 = JyCompanyAsic<Board282>;

impl Mapper282 {
    pub fn new(ctx: MapperContext) -> Self {
        Self::with_jumper(ctx, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::mapper::{MapperContext, create_mapper};
    use crate::nes::cartridge::test_helpers::{banked_data, banked_data_with_upper_marker};

    // PRG: needs at least 64+32=96 banks to test outer PP=2 (base=64, inner mask=0x1F → max 95)
    // CHR (256KB mode): needs at least 256+256=512 banks (outer c=1 → base=256)
    // CHR (512KB mode): needs at least 512+512=1024 banks (outer C=1,M=1,L=1 → base=512)
    const PRG_8K_BANKS: usize = 97; // prime to avoid modulo aliasing
    const CHR_1K_BANKS: usize = 1031; // > 1024, prime-ish to avoid modulo aliasing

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

    fn make_mapper() -> Mapper282 {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
    }

    // ── Registration ─────────────────────────────────────────────────

    #[test]
    fn mapper_282_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            282,
            banked_data(8 * 1024, PRG_8K_BANKS),
            banked_data_with_upper_marker(1024, CHR_1K_BANKS),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 282 must be registered in the factory"
        );
    }

    // ── Power-on state ────────────────────────────────────────────────

    #[test]
    fn prg_window3_fixed_to_last_bank_at_poweron() {
        let mapper = make_mapper();
        // Default mode 0 (32KB), last_bank_sw=false → fixed last 32KB block
        // outer_bank=0 → PP=0 → base=0, last 32KB = banks 28-31, window 3 = bank 31
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "Window 3 ($E000) must be fixed to last bank at power-on"
        );
    }

    // ── PRG outer bank: mapper 282 uses bits 2:1 (PP) ─────────────────

    #[test]
    fn prg_outer_bank_d003_bits_1_2_shift_prg_window() {
        let mut mapper = make_mapper();
        // 8KB mode (prg_mode=2), last_bank_sw=true → all slots switchable
        mapper.write_prg(0xD000, 0x06); // prg_mode=2 | last_bank_sw
        mapper.write_prg(0x8000, 0); // inner reg = 0

        // D003 = 0x00 → PP = bits[2:1] = 0 → base = 0 → page 0
        assert_eq!(mapper.read_prg(0x8000), 0, "PP=0 → PRG page 0");

        // D003 = 0x02 → PP = (0x02 >> 1) & 0x03 = 1 → base = 1 << 5 = 32
        mapper.write_prg(0xD003, 0x02);
        assert_eq!(
            mapper.read_prg(0x8000),
            32,
            "PP=1 (D003=0x02) → PRG page 32"
        );

        // D003 = 0x04 → PP = (0x04 >> 1) & 0x03 = 2 → base = 2 << 5 = 64
        mapper.write_prg(0xD003, 0x04);
        assert_eq!(
            mapper.read_prg(0x8000),
            64,
            "PP=2 (D003=0x04) → PRG page 64"
        );

        // D003 = 0x06 → PP = (0x06 >> 1) & 0x03 = 3 → base = 3 << 5 = 96
        // PRG_8K_BANKS=97, so page 96 maps to bank 96
        mapper.write_prg(0xD003, 0x06);
        assert_eq!(
            mapper.read_prg(0x8000),
            96,
            "PP=3 (D003=0x06) → PRG page 96"
        );
    }

    #[test]
    fn prg_outer_bank_bit0_does_not_affect_prg() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x06); // 8KB mode, last_bank_sw=1
        mapper.write_prg(0x8000, 0);

        // D003 = 0x01: bit 0 = c (CHR only), PP = bits[2:1] = 0 → PRG base = 0
        mapper.write_prg(0xD003, 0x01);
        assert_eq!(
            mapper.read_prg(0x8000),
            0,
            "bit 0 (c) of D003 must NOT affect PRG outer bank"
        );
    }

    #[test]
    fn prg_outer_bank_mask_prevents_crossing_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x06); // 8KB mode, last_bank_sw=1
        // D003=0x02 → PP=1 → base=32, mask=0x1F
        // reg=0x7F → inner = 0x7F & 0x1F = 31 → page = 32 | 31 = 63
        mapper.write_prg(0xD003, 0x02);
        mapper.write_prg(0x8000, 0x7F);
        assert_eq!(
            mapper.read_prg(0x8000),
            63,
            "PRG reg masked to 0x1F; PP=1, inner=31 → page 63"
        );
    }

    // ── CHR outer bank: mapper 282 $D003 L/M/C/c bits ────────────────

    #[test]
    fn chr_outer_bank_l0_bit0_selects_256kb_chr_window() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0x9000, 0x00); // LSB = 0
        mapper.write_prg(0xA000, 0x00); // MSB = 0 → bank 0

        // L=0, c=0 → chr_base=0, page=0, marker=0
        mapper.write_prg(0xD003, 0x00);
        assert_eq!(
            mapper.read_chr(0x0000),
            0,
            "L=0, c=0 → CHR page 0 (marker=0)"
        );

        // L=0, c=1 → chr_base = 1<<8 = 256, page=256, marker=1
        mapper.write_prg(0xD003, 0x01);
        assert_eq!(
            mapper.read_chr(0x0000),
            1,
            "L=0, c=1 (D003 bit 0) → CHR page 256 (marker=1)"
        );
    }

    #[test]
    fn chr_outer_bank_l0_bit0_is_masked_from_inner_register() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        // L=0, c=1 → chr_mask=0xFF, chr_base=256
        // inner reg = 0xFF → page = (0xFF & 0xFF) | 256 = 511 → marker = 511>>8 = 1
        mapper.write_prg(0xD003, 0x01);
        mapper.write_prg(0x9000, 0xFF);
        mapper.write_prg(0xA000, 0x00);
        assert_eq!(
            mapper.read_chr(0x0000),
            1,
            "L=0, c=1, inner=0xFF → page 511 (still in 256 KiB window, marker=1)"
        );
    }

    #[test]
    fn chr_outer_bank_l1_m1_c1_selects_512kb_window() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0x9000, 0x00);
        mapper.write_prg(0xA000, 0x00); // inner = 0

        // L=1(bit5=0x20), M=1(bit4=0x10), C=1(bit3=0x08) → value=0x38
        // effective_c=1, mask=0x1FF, base=512 → page=512, marker=512>>8=2
        mapper.write_prg(0xD003, 0x38);
        assert_eq!(
            mapper.read_chr(0x0000),
            2,
            "L=1, M=1, C=1 (D003=0x38) → CHR page 512 (marker=2)"
        );
    }

    #[test]
    fn chr_outer_bank_l1_m0_c_ignored_stays_at_base0() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0x9000, 0x00);
        mapper.write_prg(0xA000, 0x00);

        // L=1(0x20), M=0, C=1(0x08) → value=0x28
        // effective_c=0 (M=0 → ignore C), base=0, mask=0x1FF → page=0, marker=0
        mapper.write_prg(0xD003, 0x28);
        assert_eq!(
            mapper.read_chr(0x0000),
            0,
            "L=1, M=0 → C is ignored; CHR page 0 (marker=0)"
        );
    }

    #[test]
    fn chr_outer_bank_l1_inner_reg_spans_512kb_window() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data_with_upper_marker(1024, CHR_1K_BANKS);
        let mut mapper = Mapper282::new(MapperContext::new_for_test(
            282,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        // L=1, M=0 (effective_c=0) → base=0, mask=0x1FF
        // inner = 0x1FF → page = 0x1FF & 0x1FF = 511 → marker = 511>>8 = 1
        mapper.write_prg(0xD003, 0x20); // L=1, M=0
        mapper.write_prg(0x9000, 0xFF);
        mapper.write_prg(0xA000, 0x01); // MSB=1 → bank_low16 = 0x01FF = 511
        assert_eq!(
            mapper.read_chr(0x0000),
            1,
            "L=1, inner=0x1FF → page 511 (mask=0x1FF; marker=1)"
        );
    }

    // ── Mirroring ─────────────────────────────────────────────────────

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
        assert!(!mapper.extended_mirroring);
        mapper.write_prg(0xD001, 0x08);
        assert!(
            mapper.extended_mirroring,
            "$D001 bit 3 must enable extended mirroring"
        );
    }

    // ── IRQ ───────────────────────────────────────────────────────────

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
        mapper.write_prg(0xC001, 0x44); // dir=1(up), small_prescaler, cpu clock source
        mapper.write_prg(0xC004, 0xF8); // prescaler value (masked 0x07 → 0)
        mapper.write_prg(0xC005, 0xFF); // counter = 0xFF (wraps to 0 → fires)
        mapper.write_prg(0xC003, 0); // enable IRQ
        for _ in 0..8 {
            mapper.cpu_cycle();
        }
        assert!(
            mapper.irq_pending(),
            "IRQ must fire after prescaler overflow"
        );
    }

    // ── Multiplier ────────────────────────────────────────────────────

    #[test]
    fn multiplier_5800_5801_product() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 7);
        mapper.write_prg(0x5801, 11);
        assert_eq!(mapper.read_prg_open_bus(0x5800, 0xFF), 77);
        assert_eq!(mapper.read_prg_open_bus(0x5801, 0xFF), 0);
    }

    // ── Snapshot / restore ────────────────────────────────────────────

    #[test]
    fn snapshot_restore_roundtrip_preserves_all_state() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x12); // prg_mode=2, chr_mode=2
        mapper.write_prg(0xD001, 0x01); // mirror_reg=1 (Horizontal)
        mapper.write_prg(0xD003, 0x02); // outer_bank (PP=1)
        mapper.write_prg(0x8001, 5);
        mapper.write_prg(0x9002, 7);
        mapper.write_prg(0xA003, 2);
        mapper.write_prg(0xC001, 0x44);
        mapper.write_prg(0xC004, 0x10);
        mapper.write_prg(0xC005, 0x20);
        mapper.write_prg(0xC003, 0);
        mapper.write_prg(0x5800, 3);
        mapper.write_prg(0x5801, 9);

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
        mapper.write_prg(0x8000, 5);
        mapper.restore_registers(&[0u8; 34]);
        assert_eq!(
            mapper.prg_regs[0], 5,
            "state must be unchanged after short restore"
        );
    }

    // ── nr-u0c7: characterization of behaviour the shared core must keep ──

    #[test]
    fn snapshot_is_35_bytes_with_outer_bank_at_index_3() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD003, 0x24);
        let snap = mapper.registers_snapshot();
        assert_eq!(snap.len(), 35);
        assert_eq!(snap[3], 0x24);
    }
}
