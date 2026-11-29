//! Mapper 211 – J.Y. Company ASIC (extended-mirroring variant)
//!
//! Specifications:
//! - Primary: <https://www.nesdev.org/wiki/INES_Mapper_211> (redirects to J.Y. Company ASIC)
//! - Primary: <https://www.nesdev.org/wiki/J.Y._Company_ASIC>
//! - Fallback: <https://github.com/SourMesen/Mesen2/blob/master/Core/NES/Mappers/JyCompany/JyCompany.h>
//!
//! Mapper 211 is a variant of the J.Y. Company ASIC (mappers 90/209/211).
//! Unlike mapper 90, the ROM-nametable jumper is NOT present, so extended
//! (per-nametable CIRAM) mirroring is available via $D001 bit 3.  The outer
//! PRG/CHR bank size is 512 KiB, identical to mappers 90 and 209.
//!
//! Per NesDev, mapper 211 is a functional duplicate of mapper 209 with correct
//! emulation (the distinction between 209 and 211 was a historical artefact).
//!
//! # Hardware overview
//! - PRG-ROM: 4 × 8 KiB independently-bankable slots ($8000–$FFFF).
//! - CHR-ROM: 8 × 1 KiB independently-bankable slots ($0000–$1FFF).
//! - Mirroring: standard (V/H/single) or extended per-nametable via $D001 bit 3
//!   and $B000–$B003 registers.
//! - IRQ: flexible prescaler counter; CPU clock, PPU A12, PPU read, or CPU write.
//! - Hardware multiplier at $5800/$5801.
//!
//! # Register map
//!
//! | Address      | Mask   | Effect                                              |
//! |--------------|--------|-----------------------------------------------------|
//! | $5000        | $FFFF  | Jumper register (read, returns 0)                   |
//! | $5800/$5801  | $F803  | Hardware multiplier                                 |
//! | $8000–$8003  | $F803  | PRG bank registers 0–3 (bits 6:0 = 8 KiB page)     |
//! | $9000–$9007  | $F807  | CHR bank LSB registers 0–7                          |
//! | $A000–$A007  | $F807  | CHR bank MSB registers 0–7                          |
//! | $B000–$B003  | $F807  | Nametable low regs (extended mirroring)              |
//! | $C000        | $F007  | IRQ enable/disable                                  |
//! | $C001        | $F007  | IRQ mode                                            |
//! | $C002        | $F007  | IRQ disable + ack                                   |
//! | $C003        | $F007  | IRQ enable                                          |
//! | $C004        | $F007  | IRQ prescaler (XOR'd with $C006)                    |
//! | $C005        | $F007  | IRQ counter  (XOR'd with $C006)                     |
//! | $C006        | $F007  | IRQ XOR register                                    |
//! | $D000        | $F803  | Mode select (PRG/CHR modes, PRG at $6000)           |
//! | $D001        | $F803  | Mirroring / extended-mirroring enable ($D001 bit 3) |
//! | $D003        | $F803  | (unused for 211; no outer bank)                     |
//!
//! The ASIC is [`JyCompanyAsic`] in `jy_company.rs`; this file is the board wiring.

use super::jy_company::{JyBoard, JyCompanyAsic};
use crate::nes::cartridge::mapper::MapperContext;
// The tests below take these through `use super::*`.
#[cfg(test)]
use crate::nes::cartridge::{NametableLayout, mapper::Mapper};

/// Mapper 211 board: Extended Mirroring ($D001 bit 3, $B000–$B003) and PRG at $6000 are
/// wired; no outer bank.
pub struct Board211;

impl JyBoard for Board211 {
    const EXTENDED_MIRRORING: bool = true;
    const PRG_AT_6000: bool = true;
}

/// Mapper 211 – J.Y. Company ASIC (extended-mirroring variant)
pub type Mapper211 = JyCompanyAsic<Board211>;

impl Mapper211 {
    pub fn new(ctx: MapperContext) -> Self {
        Self::with_jumper(ctx, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::mapper::{MapperContext, create_mapper};
    use crate::nes::cartridge::test_helpers::banked_data;

    const PRG_8K_BANKS: usize = 11;
    const CHR_1K_BANKS: usize = 13;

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

    fn make_mapper() -> Mapper211 {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data(1024, CHR_1K_BANKS);
        Mapper211::new(MapperContext::new_for_test(
            211,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
    }

    // ── Registration ──────────────────────────────────────────────────

    #[test]
    fn mapper_211_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            211,
            banked_data(8 * 1024, PRG_8K_BANKS),
            banked_data(1024, CHR_1K_BANKS),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 211 must be registered in the factory"
        );
    }

    // ── PRG banking – 8KB mode ────────────────────────────────────────

    #[test]
    fn prg_window3_fixed_to_last_bank_at_poweron() {
        let mapper = make_mapper();
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "Window 3 ($E000) must be fixed to last bank at power-on"
        );
    }

    #[test]
    fn prg_8k_write_8000_selects_window0() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02); // 8KB mode
        mapper.write_prg(0x8000, 3);
        assert_eq!(
            mapper.read_prg(0x8000),
            3,
            "$8000 write must select PRG window 0 in 8KB mode"
        );
    }

    #[test]
    fn prg_8k_write_8001_selects_window1() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02);
        mapper.write_prg(0x8001, 5);
        assert_eq!(mapper.read_prg(0xA000), 5);
    }

    #[test]
    fn prg_8k_write_8002_selects_window2() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02);
        mapper.write_prg(0x8002, 7);
        assert_eq!(mapper.read_prg(0xC000), 7);
    }

    #[test]
    fn prg_8k_last_bank_fixed_when_bit2_clear() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02); // 8KB mode, bit2=0 (fixed)
        mapper.write_prg(0x8003, 0);
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "Window 3 must remain fixed when $D000 bit 2 is clear"
        );
    }

    #[test]
    fn prg_8k_last_bank_switchable_when_bit2_set() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x06); // 8KB mode, bit2=1 (switchable)
        mapper.write_prg(0x8003, 3);
        assert_eq!(
            mapper.read_prg(0xE000),
            3,
            "Window 3 must be switchable when $D000 bit 2 is set"
        );
    }

    // ── PRG banking – 16KB mode ───────────────────────────────────────

    #[test]
    fn prg_16k_8001_selects_lower_half() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x01); // 16KB mode
        mapper.write_prg(0x8001, 2); // 16KB bank 2 → 8KB pages 4+5
        assert_eq!(mapper.read_prg(0x8000), 4);
        assert_eq!(mapper.read_prg(0xA000), 5);
    }

    // ── CHR banking – all modes ───────────────────────────────────────

    #[test]
    fn chr_1kb_mode_all_windows() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x18); // CHR mode = 3 (1KB)
        for i in 0u8..8 {
            let bank = (i as usize % CHR_1K_BANKS) as u8;
            mapper.write_prg(0x9000 + i as u16, bank);
        }
        for i in 0u8..8 {
            let expected = (i as usize % CHR_1K_BANKS) as u8;
            assert_eq!(
                mapper.read_chr(i as u16 * 0x400),
                expected,
                "CHR window {i} must map to bank {expected}"
            );
        }
    }

    #[test]
    fn chr_8kb_mode_single_bank() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x00); // CHR mode = 0 (8KB)
        mapper.write_prg(0x9000, 0); // select 8KB bank 0 → 1KB pages 0-7
        // In 8KB mode bank 0: slot 0 → 1KB page 0 (value 0), slot 7 → 1KB page 7 (value 7)
        assert_eq!(mapper.read_chr(0x0000), 0); // slot 0 = page 0
        assert_eq!(mapper.read_chr(0x1C00), 7); // slot 7 = page 7
    }

    // ── Mirroring – standard mode ─────────────────────────────────────

    #[test]
    fn mirroring_vertical_by_default() {
        let mapper = make_mapper();
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn mirroring_d001_bit1_0_is_vertical() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x00);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn mirroring_d001_bit1_1_is_horizontal() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x01);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
    }

    #[test]
    fn mirroring_d001_value2_is_single_screen_lower() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x02);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreen);
    }

    #[test]
    fn mirroring_d001_value3_is_single_screen_upper() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x03);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreenUpper);
    }

    // ── Mirroring – extended mode (mapper 211 specific) ───────────────

    #[test]
    fn extended_mirroring_enabled_by_d001_bit3() {
        let mut mapper = make_mapper();
        // Enable extended mirroring; set nt[0..3] = [0, 1, 0, 1] → Vertical
        mapper.write_prg(0xD001, 0x08); // extended_mirroring = true
        mapper.write_prg(0xB000, 0x00); // nt[0] bit0 = 0
        mapper.write_prg(0xB001, 0x01); // nt[1] bit0 = 1
        mapper.write_prg(0xB002, 0x00); // nt[2] bit0 = 0
        mapper.write_prg(0xB003, 0x01); // nt[3] bit0 = 1
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::Vertical,
            "Extended mirroring [0,1,0,1] must yield Vertical"
        );
    }

    #[test]
    fn extended_mirroring_horizontal_pattern() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x08);
        mapper.write_prg(0xB000, 0x00); // nt[0] = 0
        mapper.write_prg(0xB001, 0x00); // nt[1] = 0
        mapper.write_prg(0xB002, 0x01); // nt[2] = 1
        mapper.write_prg(0xB003, 0x01); // nt[3] = 1
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::Horizontal,
            "Extended mirroring [0,0,1,1] must yield Horizontal"
        );
    }

    #[test]
    fn extended_mirroring_single_screen_lower() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x08);
        for i in 0..4 {
            mapper.write_prg(0xB000 + i, 0x00); // all bank 0
        }
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::SingleScreen,
            "Extended mirroring [0,0,0,0] must yield SingleScreen"
        );
    }

    #[test]
    fn extended_mirroring_single_screen_upper() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x08);
        for i in 0..4 {
            mapper.write_prg(0xB000 + i, 0x01); // all bank 1
        }
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::SingleScreenUpper,
            "Extended mirroring [1,1,1,1] must yield SingleScreenUpper"
        );
    }

    #[test]
    fn extended_mirroring_disabled_reverts_to_mirror_reg() {
        let mut mapper = make_mapper();
        // First enable extended mirroring and set it up
        mapper.write_prg(0xD001, 0x08); // extended
        mapper.write_prg(0xB000, 0x00);
        mapper.write_prg(0xB001, 0x01);
        mapper.write_prg(0xB002, 0x00);
        mapper.write_prg(0xB003, 0x01);
        // Disable extended mirroring (keep mirror_reg = 1 = Horizontal)
        mapper.write_prg(0xD001, 0x01); // no bit3, mirror_reg = 1 → Horizontal
        assert_eq!(
            mapper.get_mirroring(),
            NametableLayout::Horizontal,
            "Disabling extended mirroring must revert to mirror_reg-based layout"
        );
    }

    // ── IRQ ───────────────────────────────────────────────────────────

    #[test]
    fn irq_not_pending_at_poweron() {
        let mapper = make_mapper();
        assert!(!mapper.irq_pending());
    }

    #[test]
    fn irq_fires_on_cpu_clock_source() {
        let mut mapper = make_mapper();
        // IRQ source = CPU clock (default), count up, prescaler = FF
        // With small prescaler bit clear, mask = 0xFF
        // Direction 1 (up), prescaler wraps after 256 ticks → counter++
        // Enable IRQ, set counter to 0xFE so it fires after 2 prescaler wraps
        mapper.write_prg(0xC001, 0x40); // direction = up, source = CPU clock
        mapper.write_prg(0xC006, 0x00); // xor = 0
        mapper.write_prg(0xC005, 0xFE); // counter = 0xFE, fires when it wraps (0xFF→0x00)
        mapper.write_prg(0xC004, 0xFF); // prescaler = 0xFF (wraps after 1 more tick)
        mapper.write_prg(0xC003, 0); // enable IRQ

        // tick 257 times: one more tick to wrap prescaler, then counter++, then 1 more wrap
        let mut fired = false;
        for _ in 0..10000 {
            mapper.cpu_cycle();
            if mapper.irq_pending() {
                fired = true;
                break;
            }
        }
        assert!(
            fired,
            "IRQ must fire after counter wraps with CPU clock source"
        );
    }

    #[test]
    fn irq_fires_on_a12_rise_source() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC001, 0x41); // direction=up, source=PPU A12
        mapper.write_prg(0xC006, 0x00);
        mapper.write_prg(0xC005, 0xFE);
        mapper.write_prg(0xC004, 0xFF);
        mapper.write_prg(0xC003, 0); // enable

        let mut fired = false;
        for _ in 0..10000 {
            mapper.cpu_cycle();
            mapper.ppu_address_changed(0x0000);
            for _ in 0..4 {
                mapper.cpu_cycle();
            }
            mapper.ppu_address_changed(0x1000); // A12 rise
            if mapper.irq_pending() {
                fired = true;
                break;
            }
        }
        assert!(fired, "IRQ must fire with PPU A12 source");
    }

    #[test]
    fn irq_c002_disables_and_acks() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC001, 0x40);
        mapper.write_prg(0xC005, 0xFF);
        mapper.write_prg(0xC004, 0xFF);
        mapper.write_prg(0xC003, 0);
        for _ in 0..10000 {
            mapper.cpu_cycle();
            if mapper.irq_pending() {
                break;
            }
        }
        assert!(mapper.irq_pending());
        mapper.write_prg(0xC002, 0);
        assert!(!mapper.irq_pending());
        assert!(!mapper.irq_enabled);
    }

    // ── Hardware multiplier ───────────────────────────────────────────

    #[test]
    fn multiplier_5800_5801_returns_product() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 12);
        mapper.write_prg(0x5801, 13);
        let lo = mapper.read_prg_open_bus(0x5800, 0xFF);
        let hi = mapper.read_prg_open_bus(0x5801, 0xFF);
        let product = (lo as u16) | ((hi as u16) << 8);
        assert_eq!(product, 12 * 13, "Multiplier must return 12×13=156");
    }

    #[test]
    fn multiplier_overflow_16bit() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 255);
        mapper.write_prg(0x5801, 255);
        let lo = mapper.read_prg_open_bus(0x5800, 0xFF);
        let hi = mapper.read_prg_open_bus(0x5801, 0xFF);
        let product = (lo as u16) | ((hi as u16) << 8);
        assert_eq!(product, 255 * 255, "Multiplier overflow must be handled");
    }

    // ── Snapshot / restore ────────────────────────────────────────────

    #[test]
    fn snapshot_restore_roundtrip() {
        let mut a = make_mapper();
        a.write_prg(0xD000, 0x02); // 8KB mode
        a.write_prg(0x8000, 2);
        a.write_prg(0x8001, 4);
        a.write_prg(0x8002, 6);
        a.write_prg(0x9000, 3);
        a.write_prg(0xD001, 0x09); // Horizontal + extended
        a.write_prg(0xB000, 0x00);
        a.write_prg(0xB001, 0x00);
        a.write_prg(0xB002, 0x01);
        a.write_prg(0xB003, 0x01);
        a.write_prg(0xC005, 7);
        a.write_prg(0xC003, 0); // enable IRQ

        let snap = a.registers_snapshot();
        let mut b = make_mapper();
        b.restore_registers(&snap);

        assert_eq!(b.read_prg(0x8000), a.read_prg(0x8000));
        assert_eq!(b.read_prg(0xA000), a.read_prg(0xA000));
        assert_eq!(b.read_prg(0xC000), a.read_prg(0xC000));
        assert_eq!(b.read_chr(0x0000), a.read_chr(0x0000));
        assert_eq!(b.get_mirroring(), a.get_mirroring());
        assert_eq!(b.irq_counter, a.irq_counter);
        assert_eq!(b.irq_enabled, a.irq_enabled);
        assert_eq!(b.extended_mirroring, a.extended_mirroring);
        assert_eq!(b.nt_low, a.nt_low);
    }

    // ── PRG at $6000 ──────────────────────────────────────────────────

    #[test]
    fn prg_at_6000_disabled_by_default() {
        let mapper = make_mapper();
        // Without prg_at_6000, $6000 should not return banked PRG-ROM
        assert!(!mapper.base.has_prg_6000_banking());
    }

    #[test]
    fn prg_at_6000_enables_6000_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x82); // 8KB mode + prg_at_6000 (bit 7)
        mapper.write_prg(0x8000, 3); // select bank 3 for reg 0
        // $6000 must now read bank 3
        assert_eq!(mapper.read_prg(0x6000), 3);
        assert!(mapper.base.has_prg_6000_banking());
    }

    #[test]
    fn prg_at_6000_disable_removes_6000_window() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x82); // enable
        assert!(mapper.base.has_prg_6000_banking());
        mapper.write_prg(0xD000, 0x02); // disable (bit 7 clear)
        assert!(!mapper.base.has_prg_6000_banking());
    }

    // ── Snapshot / restore – 30-byte (mapper 90/209) compatibility ────

    #[test]
    fn restore_registers_accepts_30_byte_snapshot() {
        let mut a = make_mapper();
        a.write_prg(0xD000, 0x02); // 8KB mode
        a.write_prg(0x8000, 2);
        a.write_prg(0xD001, 0x01); // horizontal

        // Build a 30-byte snapshot (mapper 90/209 format, no nt_low)
        let snap_34 = a.registers_snapshot();
        assert_eq!(snap_34.len(), 34);
        let snap_30 = snap_34[..30].to_vec();

        let mut b = make_mapper();
        b.restore_registers(&snap_30);

        assert_eq!(b.read_prg(0x8000), a.read_prg(0x8000));
        assert_eq!(b.get_mirroring(), a.get_mirroring());
        // extended_mirroring and nt_low default to initial values
        assert!(!b.extended_mirroring);
        assert_eq!(b.nt_low, [0u8; 4]);
    }

    #[test]
    fn restore_registers_rejects_snapshot_shorter_than_30_bytes() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x8000, 5);
        let bank_before = mapper.read_prg(0x8000);
        mapper.restore_registers(&[0u8; 29]);
        // State must be unchanged
        assert_eq!(mapper.read_prg(0x8000), bank_before);
    }

    // ── Reset ─────────────────────────────────────────────────────────

    #[test]
    fn reset_restores_defaults() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x09);
        mapper.write_prg(0x8000, 5);
        mapper.reset();
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "After reset, window 3 must be fixed to last bank"
        );
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
        assert!(!mapper.extended_mirroring);
        assert!(!mapper.irq_pending());
    }

    // ── nr-u0c7: characterization of behaviour the shared core must keep ──

    #[test]
    fn prg_32k_switchable_uses_8003_as_8k_page_base() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x04); // 32KB mode, $8003 switchable
        mapper.write_prg(0x8003, 4);
        assert_eq!(mapper.read_prg(0x8000), 4);
        assert_eq!(mapper.read_prg(0xE000), 7);
    }

    #[test]
    fn prg_at_6000_follows_reg0_in_32k_mode() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x80); // 32KB mode, last bank fixed, PRG at $6000
        mapper.write_prg(0x8000, 3);
        assert_eq!(mapper.read_prg(0x6000), 3);
    }

    /// nr-u0c7 review: a 30-byte snapshot whose $D001 byte has bit 3 set restores with
    /// Extended Mirroring off, and must stay off through another snapshot round trip.
    #[test]
    fn restore_of_30_byte_snapshot_keeps_extended_mirroring_off_across_round_trip() {
        let mut a = make_mapper();
        a.write_prg(0xD001, 0x09); // horizontal + extended mirroring bit
        let snap_30 = a.registers_snapshot()[..30].to_vec();

        let mut b = make_mapper();
        b.restore_registers(&snap_30);
        assert_eq!(b.get_mirroring(), NametableLayout::Horizontal);

        let mut c = make_mapper();
        c.restore_registers(&b.registers_snapshot());
        assert!(!c.extended_mirroring);
        assert_eq!(c.get_mirroring(), NametableLayout::Horizontal);
    }
}
