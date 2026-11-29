//! J.Y. Company ASIC – the one core behind mappers 090 / 160 / 209 / 211 / 281 / 282
//!
//! Specifications:
//! - Primary: <https://www.nesdev.org/wiki/J.Y._Company_ASIC>
//! - Fallback: <https://github.com/SourMesen/Mesen2/blob/master/Core/NES/Mappers/JyCompany/JyCompany.h>
//!
//! The J.Y. Company ASIC is used for their later single-game cartridges and multicarts.
//! It provides flexible PRG/CHR banking, four-way mirroring, a prescaler IRQ, and a
//! hardware multiplier.
//!
//! [`JyCompanyAsic`] is the ASIC; a [`JyBoard`] says only how a PCB wires its outer-bank
//! register at $D003. A change to the ASIC itself, such as an IRQ source, is made once here
//! for every board.
//!
//! **Mapper 209** is the standard implementation ([`Board209`], [`JyCompanyMapper`]), and
//! mapper 211 a duplicate of it. **Mapper 90** (and 160) inhibits ROM nametables and
//! Extended Mirroring via a PCB jumper; $D001 bit 3 is ignored there.
//! The other boards live in their own files: `mapper211.rs`, `mapper281.rs`, `mapper282.rs`.
//!
//! Known Limitations:
//! - ROM nametables ($D000 bits 5–6, $B004–$B007) are not implemented.
//! - MMC4-like automatic CHR bankswitching ($D003 bit 7) is not implemented.
//! - IRQ source 2 (PPU reads) is approximated by CHR address changes; it does not count
//!   nametable and attribute reads.

use std::marker::PhantomData;

use crate::nes::cartridge::BaseMapper;
use crate::nes::cartridge::NametableLayout;
use crate::nes::cartridge::common::A12RisingEdgeDetector;
use crate::nes::cartridge::mapper::{Mapper, MapperCapabilities, MapperContext};

#[derive(Clone, Copy, PartialEq)]
pub enum IrqSource {
    CpuClock = 0,
    PpuA12Rise = 1,
    PpuRead = 2,
    CpuWrite = 3,
}

impl IrqSource {
    fn from_u8(v: u8) -> Self {
        match v & 0x03 {
            0 => Self::CpuClock,
            1 => Self::PpuA12Rise,
            2 => Self::PpuRead,
            _ => Self::CpuWrite,
        }
    }

    fn to_u8(self) -> u8 {
        self as u8
    }
}

/// The PRG and CHR windows a board's outer-bank register ($D003) selects.
///
/// An inner bank number is masked by `*_mask` (shifted to the bank size in use) and ORed
/// with `*_base`, both in 8 KiB PRG pages and 1 KiB CHR pages.
#[derive(Clone, Copy)]
pub struct OuterWindows {
    pub prg_mask: u8,
    pub prg_base: u8,
    pub chr_mask: u16,
    pub chr_base: u16,
}

/// How a PCB wires the J.Y. Company ASIC: the meaning of its outer-bank register ($D003).
/// Everything else is the ASIC's.
pub trait JyBoard {
    /// The windows the outer-bank register selects.
    fn outer_windows(d003: u8) -> OuterWindows;
}

/// Set in the stored outer bank once $D003 has been written; the register itself has only
/// bits 0-5 (bit 7, MMC4-like mode, is not implemented). The spec gives no power-on value,
/// so a board can tell "never written" from a written 0, as Mesen2 does.
pub(super) const D003_WRITTEN: u8 = 0x40;

/// Mappers 090 / 160 / 209 / 211 (the $D003 layout the spec gives for 035/090/209/211):
/// a 512 KiB outer PRG bank selected by $D003 bits 1-2 (PRG A19-A20), and an outer CHR
/// bank of 256 KiB (bit 5 = 0: bit 0 is CHR A18) or 512 KiB (bit 5 = 1: bit 0 ignored),
/// with bits 3-4 selecting CHR A19-A20.
///
/// Until $D003 is first written CHR keeps the whole 16-bit bank number, as Mesen2 does.
///
/// With bit 5 set this follows the spec, not Mesen2: Mesen2 stops masking CHR altogether
/// there (`_chrBlockMode = (value & 0x20) == 0`), while the spec masks to 512 KiB and keeps
/// bits 3-4 as CHR A19-A20.
pub struct Board209;

impl JyBoard for Board209 {
    fn outer_windows(d003: u8) -> OuterWindows {
        let outer_512k = (d003 as u16 >> 3) & 0x03;
        let (chr_mask, chr_base) = if d003 & D003_WRITTEN == 0 {
            (0xFFFF, 0)
        } else if d003 & 0x20 == 0 {
            (0x00FF, outer_512k << 9 | (d003 as u16 & 0x01) << 8)
        } else {
            (0x01FF, outer_512k << 9)
        };
        OuterWindows {
            prg_mask: 0x3F,
            prg_base: ((d003 >> 1) & 0x03) << 6,
            chr_mask,
            chr_base,
        }
    }
}

/// Mappers 090 / 160 / 209 – J.Y. Company ASIC on its standard board.
pub type JyCompanyMapper = JyCompanyAsic<Board209>;

impl JyCompanyMapper {
    /// Constructor for mapper 90 / 160 — extended mirroring inhibited by PCB jumper.
    pub fn new(ctx: MapperContext) -> Self {
        Self::with_jumper(ctx, true)
    }

    /// Constructor for mapper 209 — standard J.Y. Company ASIC, with Extended Mirroring.
    pub fn new_standard(ctx: MapperContext) -> Self {
        Self::with_jumper(ctx, false)
    }
}

/// The J.Y. Company ASIC on board `B`.
///
/// The state is `pub(super)` so each board's white-box tests can read it.
pub struct JyCompanyAsic<B: JyBoard> {
    pub(super) base: BaseMapper,

    // PRG state
    pub(super) prg_regs: [u8; 4],
    pub(super) prg_mode: u8,       // bits 0-1 from $D000
    pub(super) last_bank_sw: bool, // $D000 bit 2: true = $8003 switchable
    pub(super) prg_at_6000: bool,  // $D000 bit 7

    // CHR state
    pub(super) chr_low: [u8; 8],  // $9000-$9007 LSB
    pub(super) chr_high: [u8; 8], // $A000-$A007 MSB
    pub(super) chr_mode: u8,      // $D000 bits 3-4

    /// Outer bank ($D003) bits 0-5, with [`D003_WRITTEN`] once it has been written; read
    /// through [`JyBoard::outer_windows`].
    pub(super) outer_bank: u8,

    // Mirroring
    /// $D001 bits 0-1.
    pub(super) mirror_reg: u8,
    /// $D001 bit 3, unless the mapper-90 jumper inhibits it.
    pub(super) extended_mirroring: bool,
    /// $B000-$B003 (per-nametable CIRAM select under Extended Mirroring).
    pub(super) nt_low: [u8; 4],
    /// `true` (mapper 90/160): Extended Mirroring is inhibited by PCB jumper.
    pub(super) inhibit_extended: bool,

    // IRQ
    pub(super) irq_enabled: bool,
    pub(super) irq_pending: bool,
    pub(super) irq_source: IrqSource,
    pub(super) irq_count_dir: u8, // bits 6-7 of $C001 (1=up, 2=down, 0/3=disabled)
    pub(super) irq_small_prescaler: bool, // $C001 bit 2
    pub(super) irq_prescaler: u8,
    pub(super) irq_counter: u8,
    pub(super) irq_xor: u8,

    // Hardware multiplier
    pub(super) mul_a: u8,
    pub(super) mul_b: u8,

    // A12 detector for PPU-A12 IRQ source
    pub(super) a12: A12RisingEdgeDetector,

    board: PhantomData<B>,
}

impl<B: JyBoard> JyCompanyAsic<B> {
    const PRG_BANK_SIZE: usize = 0x2000;
    const CHR_BANK_SIZE: usize = 0x0400;

    /// The ASIC on board `B`; `inhibit_extended` is the mapper-90 jumper.
    pub(super) fn with_jumper(ctx: MapperContext, inhibit_extended: bool) -> Self {
        let capabilities = MapperCapabilities {
            has_irq: true,
            has_chr_banking: true,
            has_dynamic_mirroring: true,
            prg_bank_size_kb: 8,
            chr_bank_size_kb: 1,
            ..Default::default()
        };
        let mut base = BaseMapper::new(&ctx, capabilities);
        base.configure_prg_banking(Self::PRG_BANK_SIZE);
        base.configure_chr_banking(Self::CHR_BANK_SIZE);
        base.set_mirroring(NametableLayout::Vertical);

        let mut m = Self {
            base,
            prg_regs: [0; 4],
            prg_mode: 0,
            last_bank_sw: false,
            prg_at_6000: false,
            chr_low: [0; 8],
            chr_high: [0; 8],
            chr_mode: 0,
            outer_bank: 0,
            mirror_reg: 0,
            extended_mirroring: false,
            nt_low: [0; 4],
            inhibit_extended,
            irq_enabled: false,
            irq_pending: false,
            irq_source: IrqSource::CpuClock,
            irq_count_dir: 0,
            irq_small_prescaler: false,
            irq_prescaler: 0,
            irq_counter: 0,
            irq_xor: 0,
            mul_a: 0,
            mul_b: 0,
            a12: A12RisingEdgeDetector::new(0),
            board: PhantomData,
        };
        m.update_banks();
        m
    }

    /// $D001 bit 3, unless the mapper-90 jumper inhibits Extended Mirroring.
    fn extended_mirroring_bit(&self, d001: u8) -> bool {
        !self.inhibit_extended && (d001 & 0x08) != 0
    }

    fn chr_bank(&self, index: usize) -> u16 {
        let lo = self.chr_low[index] as u16;
        let hi = self.chr_high[index] as u16;
        (hi << 8) | lo
    }

    /// Returns the PRG register at `index` as a 7-bit bank number.
    ///
    /// In mode 3 (inverted), the 7-bit value has its bits reversed before use.
    fn prg_reg(&self, index: usize) -> i16 {
        let r = (self.prg_regs[index] & 0x7F) as u16;
        if (self.prg_mode & 0x03) == 3 {
            let reversed = ((r & 0x01) << 6)
                | ((r & 0x02) << 3)
                | (r & 0x04)
                | ((r & 0x08) >> 3)
                | ((r & 0x10) >> 2)
                | ((r & 0x20) >> 4)
                | ((r & 0x40) >> 6);
            reversed as i16
        } else {
            r as i16
        }
    }

    /// The first 8 KiB page of bank `r` of `1 << shift` pages, inside the outer window.
    fn prg_bank(w: OuterWindows, r: i16, shift: u32) -> i16 {
        let inner = r & (w.prg_mask >> shift) as i16;
        let outer = (w.prg_base >> shift) as i16;
        (inner | outer) << shift
    }

    fn update_prg(&mut self) {
        let w = B::outer_windows(self.outer_bank);
        // The bank size in 8 KiB pages, as a shift: 32 KiB, 16 KiB, and 8 KiB in modes 2-3.
        let shift = match self.prg_mode & 0x03 {
            0 => 2,
            1 => 1,
            _ => 0,
        };
        // The bank ending at $FFFF: $8003 when switchable, else the last bank within the
        // outer bank.
        let last = if self.last_bank_sw {
            Self::prg_bank(w, self.prg_reg(3), shift)
        } else {
            Self::prg_bank(w, 0x7F, shift)
        };
        match shift {
            2 => {
                for i in 0..4 {
                    self.base.select_prg_page(i, last + i as i16);
                }
            }
            1 => {
                // $8001 holds the 16 KiB bank at $8000.
                let lo = Self::prg_bank(w, self.prg_reg(1), 1);
                self.base.select_prg_page(0, lo);
                self.base.select_prg_page(1, lo + 1);
                self.base.select_prg_page(2, last);
                self.base.select_prg_page(3, last + 1);
            }
            _ => {
                for i in 0..3 {
                    let page = Self::prg_bank(w, self.prg_reg(i), 0);
                    self.base.select_prg_page(i, page);
                }
                self.base.select_prg_page(3, last);
            }
        }

        if self.prg_at_6000 {
            // $8003 shifted to the bank size and right-filled with 1s, as an 8 KiB page.
            let fill = (1i16 << shift) - 1;
            let page = Self::prg_bank(w, (self.prg_reg(3) << shift) | fill, 0);
            self.base.configure_prg_6000_banking();
            self.base.select_prg_6000_page(page);
        } else {
            self.base.disable_prg_6000_banking();
        }
    }

    fn update_chr(&mut self) {
        let OuterWindows {
            chr_mask, chr_base, ..
        } = B::outer_windows(self.outer_bank);
        let bank = |m: &Self, index: usize, shift: u32| -> u16 {
            ((m.chr_bank(index) & (chr_mask >> shift)) | (chr_base >> shift)) << shift
        };
        match self.chr_mode {
            0 => {
                // 8KB mode
                let b = bank(self, 0, 3);
                for i in 0..8 {
                    self.base
                        .select_chr_page(i, b.wrapping_add(i as u16) as i16);
                }
            }
            1 => {
                // 4KB mode: banks at indices 0 and 4
                let b0 = bank(self, 0, 2);
                let b1 = bank(self, 4, 2);
                for i in 0..4 {
                    self.base
                        .select_chr_page(i, b0.wrapping_add(i as u16) as i16);
                    self.base
                        .select_chr_page(4 + i, b1.wrapping_add(i as u16) as i16);
                }
            }
            2 => {
                // 2KB mode: indices 0, 2, 4, 6
                for slot in 0..4 {
                    let b = bank(self, slot * 2, 1);
                    self.base.select_chr_page(slot * 2, b as i16);
                    self.base
                        .select_chr_page(slot * 2 + 1, b.wrapping_add(1) as i16);
                }
            }
            _ => {
                // 1KB mode: all 8 registers
                for i in 0..8 {
                    self.base.select_chr_page(i, bank(self, i, 0) as i16);
                }
            }
        }
    }

    fn update_mirroring(&mut self) {
        let layout = if self.extended_mirroring {
            // Per-nametable: bit 0 of each $B000-$B003 selects CIRAM A (0) or B (1),
            // translated to the nearest standard layout.
            match self.nt_low.map(|v| v & 0x01) {
                [0, 0, 0, 0] => NametableLayout::SingleScreen,
                [1, 1, 1, 1] => NametableLayout::SingleScreenUpper,
                [0, 0, 1, 1] => NametableLayout::Horizontal,
                [0, 1, 0, 1] => NametableLayout::Vertical,
                _ => NametableLayout::Horizontal,
            }
        } else {
            match self.mirror_reg & 0x03 {
                0 => NametableLayout::Vertical,
                1 => NametableLayout::Horizontal,
                2 => NametableLayout::SingleScreen,
                _ => NametableLayout::SingleScreenUpper,
            }
        };
        self.base.set_mirroring(layout);
    }

    fn update_banks(&mut self) {
        self.update_prg();
        self.update_chr();
    }

    fn tick_irq(&mut self) {
        if self.irq_count_dir == 0 || self.irq_count_dir == 3 {
            return; // counting disabled
        }
        let mask: u8 = if self.irq_small_prescaler { 0x07 } else { 0xFF };
        let mut prescaler = self.irq_prescaler & mask;
        let mut clocked = false;
        if self.irq_count_dir == 1 {
            prescaler = prescaler.wrapping_add(1);
            if (prescaler & mask) == 0 {
                clocked = true;
            }
        } else {
            // direction == 2 (decrease)
            prescaler = prescaler.wrapping_sub(1);
            if prescaler == 0 {
                clocked = true;
            }
        }
        self.irq_prescaler = (self.irq_prescaler & !mask) | (prescaler & mask);
        if clocked {
            if self.irq_count_dir == 1 {
                self.irq_counter = self.irq_counter.wrapping_add(1);
                if self.irq_counter == 0 && self.irq_enabled {
                    self.irq_pending = true;
                }
            } else {
                self.irq_counter = self.irq_counter.wrapping_sub(1);
                if self.irq_counter == 0xFF && self.irq_enabled {
                    self.irq_pending = true;
                }
            }
        }
    }
}

impl<B: JyBoard> Mapper for JyCompanyAsic<B> {
    fn base(&self) -> &BaseMapper {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseMapper {
        &mut self.base
    }

    fn read_prg_open_bus(&self, addr: u16, open_bus: u8) -> u8 {
        match addr {
            0x5000..=0x5FFF => match addr & 0xF803 {
                0x5000 => 0x00,
                0x5800 => ((self.mul_a as u16) * (self.mul_b as u16)) as u8,
                0x5801 => (((self.mul_a as u16) * (self.mul_b as u16)) >> 8) as u8,
                _ => open_bus,
            },
            _ => self
                .base
                .read_prg_open_bus(addr, open_bus, |a| self.read_prg(a)),
        }
    }

    fn write_prg(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            match addr & 0xF803 {
                0x5800 => self.mul_a = value,
                0x5801 => self.mul_b = value,
                _ => {}
            }
            return;
        }
        match addr & 0xF007 {
            0x8000..=0x8003 => {
                self.prg_regs[(addr & 0x03) as usize] = value & 0x7F;
                self.update_prg();
            }
            0x9000..=0x9007 => {
                self.chr_low[(addr & 0x07) as usize] = value;
                self.update_chr();
            }
            0xA000..=0xA007 => {
                self.chr_high[(addr & 0x07) as usize] = value;
                self.update_chr();
            }
            0xB000..=0xB003 => {
                self.nt_low[(addr & 0x03) as usize] = value;
                self.update_mirroring();
            }
            0xC000 => {
                if (value & 0x01) != 0 {
                    self.irq_enabled = true;
                } else {
                    self.irq_enabled = false;
                    self.irq_pending = false;
                }
            }
            0xC001 => {
                self.irq_count_dir = (value >> 6) & 0x03;
                self.irq_small_prescaler = (value & 0x04) != 0;
                self.irq_source = IrqSource::from_u8(value);
            }
            0xC002 => {
                self.irq_enabled = false;
                self.irq_pending = false;
            }
            0xC003 => {
                self.irq_enabled = true;
            }
            0xC004 => {
                self.irq_prescaler = value ^ self.irq_xor;
            }
            0xC005 => {
                self.irq_counter = value ^ self.irq_xor;
            }
            0xC006 => {
                self.irq_xor = value;
            }
            0xD000 => {
                self.prg_mode = value & 0x03;
                self.last_bank_sw = (value & 0x04) != 0;
                self.chr_mode = (value >> 3) & 0x03;
                self.prg_at_6000 = (value & 0x80) != 0;
                // bits 5 and 6 (ROM nametables) are accepted but not acted upon
                self.update_banks();
            }
            0xD001 => {
                self.mirror_reg = value & 0x03;
                self.extended_mirroring = self.extended_mirroring_bit(value);
                self.update_mirroring();
            }
            0xD003 => {
                self.outer_bank = value & 0x3F | D003_WRITTEN;
                self.update_banks();
            }
            _ => {}
        }
    }

    fn irq_pending(&self) -> bool {
        self.irq_pending
    }

    fn ppu_nametable_address(&mut self, addr: u16) {
        // A nametable fetch drives A12 low, so the next pattern fetch from $1xxx is a rise.
        self.a12.update(addr);
    }

    fn ppu_address_changed(&mut self, addr: u16) {
        // Always track A12, regardless of which IRQ source is selected. Source 1 counts
        // every rise, unfiltered (eight per line with sprites at $1000), so the detector has
        // no debounce threshold.
        let a12_rose = self.a12.update(addr);

        if self.irq_source == IrqSource::PpuA12Rise && a12_rose {
            // IRQ source 1: tick on PPU A12 rising edge
            self.tick_irq();
        } else if self.irq_source == IrqSource::PpuRead {
            // IRQ source 2: tick on PPU activity (approximated here by address changes)
            self.tick_irq();
        }
    }

    fn cpu_cycle(&mut self) {
        self.a12.cpu_tick();
        if self.irq_source == IrqSource::CpuClock || self.irq_source == IrqSource::CpuWrite {
            self.tick_irq();
        }
    }

    /// 35 bytes: the outer bank at index 3 (with [`D003_WRITTEN`]), $B000-$B003 last.
    fn registers_snapshot(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(35);
        v.push(self.prg_mode | (self.last_bank_sw as u8) << 2 | (self.prg_at_6000 as u8) << 7);
        v.push(self.chr_mode);
        v.push(self.mirror_reg | (self.extended_mirroring as u8) << 3);
        v.push(self.outer_bank);
        v.push(self.irq_enabled as u8 | ((self.irq_pending as u8) << 1));
        v.push(
            self.irq_count_dir << 6
                | (self.irq_small_prescaler as u8) << 2
                | self.irq_source.to_u8(),
        );
        v.push(self.irq_prescaler);
        v.push(self.irq_counter);
        v.push(self.irq_xor);
        v.push(self.mul_a);
        v.push(self.mul_b);
        v.extend_from_slice(&self.prg_regs);
        v.extend_from_slice(&self.chr_low);
        v.extend_from_slice(&self.chr_high);
        v.extend_from_slice(&self.nt_low);
        v
    }

    /// Accepts the layout [`Self::registers_snapshot`] writes, and the two older ones
    /// without the outer bank that mappers 90/160/209 (30 bytes) and 211 (34 bytes, with
    /// $B000-$B003) wrote before nr-mxjk gave them one.
    fn restore_registers(&mut self, data: &[u8]) {
        let (o, has_nt) = match data.len() {
            35.. => (1, true),
            34 => (0, true),
            30..=33 => (0, false),
            _ => return,
        };
        let d0 = data[0];
        self.prg_mode = d0 & 0x03;
        self.last_bank_sw = (d0 & 0x04) != 0;
        self.prg_at_6000 = (d0 & 0x80) != 0;
        self.chr_mode = data[1];
        let d2 = data[2];
        self.mirror_reg = d2 & 0x03;
        self.outer_bank = if o == 1 { data[3] } else { 0 };
        let flags = data[3 + o];
        self.irq_enabled = (flags & 1) != 0;
        self.irq_pending = (flags & 2) != 0;
        let c1 = data[4 + o];
        self.irq_count_dir = (c1 >> 6) & 0x03;
        self.irq_small_prescaler = (c1 & 0x04) != 0;
        self.irq_source = IrqSource::from_u8(c1);
        self.irq_prescaler = data[5 + o];
        self.irq_counter = data[6 + o];
        self.irq_xor = data[7 + o];
        self.mul_a = data[8 + o];
        self.mul_b = data[9 + o];
        self.prg_regs.copy_from_slice(&data[10 + o..14 + o]);
        self.chr_low.copy_from_slice(&data[14 + o..22 + o]);
        self.chr_high.copy_from_slice(&data[22 + o..30 + o]);
        if has_nt {
            self.extended_mirroring = self.extended_mirroring_bit(d2);
            self.nt_low.copy_from_slice(&data[30 + o..34 + o]);
        } else {
            self.extended_mirroring = false;
            self.nt_low = [0; 4];
        }
        self.update_banks();
        self.update_mirroring();
    }

    fn reset(&mut self) {
        self.prg_regs = [0; 4];
        self.chr_low = [0; 8];
        self.chr_high = [0; 8];
        self.prg_mode = 0;
        self.last_bank_sw = false;
        self.prg_at_6000 = false;
        self.chr_mode = 0;
        self.outer_bank = 0;
        self.mirror_reg = 0;
        self.extended_mirroring = false;
        self.nt_low = [0; 4];
        self.irq_enabled = false;
        self.irq_pending = false;
        self.irq_source = IrqSource::CpuClock;
        self.irq_count_dir = 0;
        self.irq_small_prescaler = false;
        self.irq_prescaler = 0;
        self.irq_counter = 0;
        self.irq_xor = 0;
        self.mul_a = 0;
        self.mul_b = 0;
        self.a12 = A12RisingEdgeDetector::new(0);
        self.base.set_mirroring(NametableLayout::Vertical);
        self.update_banks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::mapper::{MapperContext, create_mapper};
    use crate::nes::cartridge::test_helpers::banked_data;

    // One 512 KiB outer bank, so its last bank is the last bank of the ROM.
    const PRG_8K_BANKS: usize = 64;
    const CHR_1K_BANKS: usize = 13;

    fn make_mapper() -> JyCompanyMapper {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data(1024, CHR_1K_BANKS);
        JyCompanyMapper::new(MapperContext::new_for_test(
            90,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
    }

    // ── Registration ────────────────────────────────────────────────

    #[test]
    fn mapper_90_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            90,
            banked_data(8 * 1024, PRG_8K_BANKS),
            banked_data(1024, CHR_1K_BANKS),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 90 must be registered in the factory"
        );
    }

    // ── PRG banking – 8KB mode (default) ────────────────────────────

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
        // force 8KB mode
        mapper.write_prg(0xD000, 0x02); // bits 0-1 = 2 (8KB mode)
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
        assert_eq!(mapper.read_prg(0xA000), 5, "$8001 selects window 1");
    }

    #[test]
    fn prg_8k_write_8002_selects_window2() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02);
        mapper.write_prg(0x8002, 7);
        assert_eq!(mapper.read_prg(0xC000), 7, "$8002 selects window 2");
    }

    #[test]
    fn prg_8k_last_bank_fixed_when_bit2_clear() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x02); // 8KB mode, bit2=0 (fixed)
        mapper.write_prg(0x8003, 0);
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "Window 3 must remain fixed to last bank when $D000 bit 2 is clear"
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

    // ── PRG banking – 16KB mode ─────────────────────────────────────

    #[test]
    fn prg_16k_8001_selects_lower_half() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x01); // 16KB mode, last bank fixed
        mapper.write_prg(0x8001, 2); // selects 16KB bank 2 → 8KB pages 4+5
        assert_eq!(
            mapper.read_prg(0x8000),
            4,
            "16KB mode: low page of window 1 reg"
        );
        assert_eq!(
            mapper.read_prg(0xA000),
            5,
            "16KB mode: high page of window 1 reg"
        );
    }

    #[test]
    fn prg_16k_last_half_fixed_when_bit2_clear() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x01); // 16KB mode, bit2=0 (fixed)
        let total = PRG_8K_BANKS as u8;
        // Last two 8KB banks are PRG_8K_BANKS-2 and PRG_8K_BANKS-1
        assert_eq!(
            mapper.read_prg(0xC000),
            total - 2,
            "Fixed upper 16KB low page"
        );
        assert_eq!(
            mapper.read_prg(0xE000),
            total - 1,
            "Fixed upper 16KB high page"
        );
    }

    // ── PRG banking – 32KB mode ─────────────────────────────────────

    // ── CHR banking – 1KB mode (default power-on) ───────────────────

    #[test]
    fn chr_1k_write_9000_selects_window0() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x18); // chr_mode=3 (1KB)
        mapper.write_prg(0x9000, 5);
        assert_eq!(mapper.read_chr(0x0000), 5 % CHR_1K_BANKS as u8);
    }

    #[test]
    fn chr_1k_write_9007_selects_window7() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x18); // chr_mode=3
        mapper.write_prg(0x9007, 9);
        assert_eq!(
            mapper.read_chr(0x1C00),
            9 % CHR_1K_BANKS as u8,
            "$9007 must select 1KB window 7"
        );
    }

    #[test]
    fn chr_1k_msb_a000_extends_bank_number() {
        // Use upper-marker data so bank 256 (marker=1) differs from bank 0 (marker=0)
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = crate::nes::cartridge::test_helpers::banked_data_with_upper_marker(1024, 300);
        let mut mapper = JyCompanyMapper::new(MapperContext::new_for_test(
            90,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x18); // 1KB mode
        mapper.write_prg(0x9000, 0x00); // LSB = 0
        mapper.write_prg(0xA000, 0x01); // MSB = 1 → bank 256
        // Bank 256 marker = 256 >> 8 = 1; bank 0 marker = 0 >> 8 = 0
        assert_eq!(
            mapper.read_chr(0x0000),
            1,
            "MSB register must extend CHR bank number beyond 255"
        );
    }

    // ── CHR banking – 2KB mode ───────────────────────────────────────

    #[test]
    fn chr_2k_mode_maps_four_2kb_windows() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x10); // chr_mode=2 (2KB)
        // indices 0, 2, 4, 6
        mapper.write_prg(0x9000, 4); // 2KB bank 4 → 1KB pages 8+9
        assert_eq!(mapper.read_chr(0x0000), 8 % CHR_1K_BANKS as u8);
        assert_eq!(mapper.read_chr(0x0400), 9 % CHR_1K_BANKS as u8);
    }

    // ── CHR banking – 4KB mode ───────────────────────────────────────

    #[test]
    fn chr_4k_mode_maps_two_4kb_windows() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x08); // chr_mode=1 (4KB)
        mapper.write_prg(0x9000, 2); // 4KB bank 2 → 1KB pages 8-11
        assert_eq!(mapper.read_chr(0x0000), 8 % CHR_1K_BANKS as u8);
        assert_eq!(mapper.read_chr(0x0C00), 11 % CHR_1K_BANKS as u8);
    }

    // ── CHR banking – 8KB mode ───────────────────────────────────────

    #[test]
    fn chr_8k_mode_maps_single_8kb_window() {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data(1024, 16); // 16 1KB banks
        let mut mapper = JyCompanyMapper::new(MapperContext::new_for_test(
            90,
            prg,
            chr,
            NametableLayout::Vertical,
        ));
        mapper.write_prg(0xD000, 0x00); // chr_mode=0 (8KB), prg_mode=0
        // 8KB bank 1 → 1KB pages 8-15 (shift by 3)
        mapper.write_prg(0x9000, 1);
        for i in 0u16..8 {
            assert_eq!(
                mapper.read_chr(i * 0x400),
                (8 + i) as u8,
                "8KB mode: CHR page {i} should be {}",
                8 + i
            );
        }
    }

    // ── Mirroring ────────────────────────────────────────────────────

    #[test]
    fn mirroring_default_is_vertical() {
        let mapper = make_mapper();
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn mirroring_d001_0_is_vertical() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x00);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn mirroring_d001_1_is_horizontal() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x01);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
    }

    #[test]
    fn mirroring_d001_2_is_single_screen_lower() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x02);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreen);
    }

    #[test]
    fn mirroring_d001_3_is_single_screen_upper() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD001, 0x03);
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreenUpper);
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
    fn irq_c000_bit0_enables() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC000, 0x01);
        assert!(mapper.irq_enabled);
    }

    #[test]
    fn irq_c000_bit0_clear_disables_and_acks() {
        let mut mapper = make_mapper();
        mapper.irq_enabled = true;
        mapper.irq_pending = true;
        mapper.write_prg(0xC000, 0x00);
        assert!(!mapper.irq_enabled);
        assert!(!mapper.irq_pending());
    }

    #[test]
    fn irq_fires_on_cpu_clock_prescaler_overflow_count_up() {
        let mut mapper = make_mapper();
        // count_dir=1 (up), small_prescaler=true (mask=$07), cpu clock source
        mapper.write_prg(0xC001, 0x44); // dir=1, small_prescaler=1, source=cpu
        mapper.write_prg(0xC004, 0xFF); // prescaler = 0xFF ^ 0 = 0xFF
        mapper.write_prg(0xC005, 0xFE); // counter = 0xFE ^ 0 = 0xFE → needs 2 prescaler overflows
        mapper.write_prg(0xC003, 0); // enable

        // With small prescaler (mask $07), prescaler starts at 0xFF & 0x07 = 7.
        // Each overflow: prescaler 7 → 0 → counts as wrap. Need counter to reach 0.
        // counter starts 0xFE → needs 2 increments (overflows) to reach 0x00 and fire.
        // Each overflow takes 1 cpu tick (prescaler goes from 7 to 0 in 1 step is wrong)
        // Actually prescaler = 7, step +1 each tick, wraps 0→ overflow when (prescaler+1)&0x07==0.
        // Starting prescaler = 7, after 1 tick = (7+1)&0x07=0 → overflow! counter++
        // counter = 0xFF → after next overflow: 0x00 → FIRE
        // So: need 2 overflows = 2 cpu ticks each (prescaler starts at 7, each tick wraps)
        let mut fired = false;
        for _ in 0..256 {
            mapper.cpu_cycle();
            if mapper.irq_pending() {
                fired = true;
                break;
            }
        }
        assert!(
            fired,
            "IRQ must fire after prescaler overflows cause counter wrap"
        );
    }

    #[test]
    fn irq_fires_on_a12_rise_when_configured() {
        let mut mapper = make_mapper();
        // source=PpuA12Rise, dir=up, small_prescaler=true
        mapper.write_prg(0xC001, 0x45); // dir=1, small_prescaler=1, source=A12
        mapper.write_prg(0xC004, 0xFF); // prescaler starts at 7
        mapper.write_prg(0xC005, 0xFE); // counter = 0xFE
        mapper.write_prg(0xC003, 0); // enable

        let mut fired = false;
        for _ in 0..256 {
            // Simulate A12 rising edge: low → tick → high
            mapper.ppu_address_changed(0x0000);
            for _ in 0..4 {
                mapper.cpu_cycle();
            }
            mapper.ppu_address_changed(0x1000);
            if mapper.irq_pending() {
                fired = true;
                break;
            }
        }
        assert!(
            fired,
            "IRQ must fire on A12 rising edges when source=PpuA12Rise"
        );
    }

    /// nr-55b: Final Fight 3 counts PPU A12 rises (source 1, prescaler mask $07, counting
    /// down) to split the screen between the picture and the story text. The wiki's IRQ
    /// mode table says source 1 is "PPU A12 rise (unfiltered, eight per scanline)": with
    /// background at $0000 and sprites at $1000, each of the eight sprite slots fetches two
    /// garbage nametable bytes (A12 low) before its pattern bytes (A12 high). So the
    /// counter steps once per rendered line, and a counter of 2 wraps to $FF on line 1:
    /// pre-render 2→1, line 0 1→0, line 1 0→$FF.
    #[test]
    fn a12_irq_source_counts_eight_rises_per_rendered_scanline() {
        use crate::nes::cartridge::Cartridge;
        use crate::nes::console::TimingMode;
        use crate::nes::ppu::Ppu;
        use std::cell::RefCell;
        use std::rc::Rc;

        let mut mapper = make_mapper();
        mapper.write_prg(0xC001, 0x85); // count down, prescaler mask $07, source A12 rise
        mapper.write_prg(0xC004, 0x00); // prescaler 0
        mapper.write_prg(0xC005, 0x02); // counter 2
        mapper.write_prg(0xC003, 0x00); // enable
        let cart = Rc::new(RefCell::new(Cartridge::from_mapper_for_test(Box::new(
            mapper,
        ))));

        let mut ppu = Ppu::new_for_testing(TimingMode::Ntsc);
        ppu.set_cartridge(cart.clone());
        ppu.write_control(0x08); // background $0000, sprites $1000

        // Turn rendering on at the start of the pre-render line, then tick the mapper's
        // M2 once per three dots.
        while ppu.scanline() != 261 {
            ppu.run_ppu_cycles(1);
        }
        ppu.write_mask(0x18); // background and sprites on
        let mut irq_line = None;
        for dot in 0..(341 * 30) {
            ppu.run_ppu_cycles(1);
            if dot % 3 == 2 {
                cart.borrow_mut().mapper_mut().cpu_cycle();
            }
            if cart.borrow().mapper().irq_pending() {
                irq_line = Some(ppu.scanline());
                break;
            }
        }
        assert_eq!(
            irq_line,
            Some(1),
            "the counter must step once per line (eight unfiltered A12 rises), wrapping on line 1"
        );
    }

    #[test]
    fn irq_does_not_fire_when_disabled() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC001, 0x44); // up, cpu
        mapper.write_prg(0xC004, 0xFF);
        mapper.write_prg(0xC005, 0x00); // counter already at 0
        // Do NOT enable
        for _ in 0..1000 {
            mapper.cpu_cycle();
        }
        assert!(!mapper.irq_pending(), "IRQ must not fire when not enabled");
    }

    #[test]
    fn irq_xor_register_applied_to_prescaler_and_counter() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xC006, 0xAA); // set XOR
        mapper.write_prg(0xC004, 0xAA); // prescaler = 0xAA ^ 0xAA = 0x00
        mapper.write_prg(0xC005, 0xAB); // counter = 0xAB ^ 0xAA = 0x01
        assert_eq!(mapper.irq_prescaler, 0x00);
        assert_eq!(mapper.irq_counter, 0x01);
    }

    // ── Hardware multiplier ──────────────────────────────────────────

    #[test]
    fn multiplier_5800_5801_read_product() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 12);
        mapper.write_prg(0x5801, 25);
        let lo = mapper.read_prg_open_bus(0x5800, 0x00);
        let hi = mapper.read_prg_open_bus(0x5801, 0x00);
        let result = (hi as u16) << 8 | lo as u16;
        assert_eq!(
            result,
            12 * 25,
            "5800/5801 must return 16-bit product of operands"
        );
    }

    #[test]
    fn multiplier_handles_overflow_correctly() {
        let mut mapper = make_mapper();
        mapper.write_prg(0x5800, 0xFF);
        mapper.write_prg(0x5801, 0xFF);
        let lo = mapper.read_prg_open_bus(0x5800, 0x00);
        let hi = mapper.read_prg_open_bus(0x5801, 0x00);
        let result = (hi as u16) << 8 | lo as u16;
        assert_eq!(result, 0xFE01, "255 * 255 = 65025 = 0xFE01");
    }

    // ── Snapshot / restore ───────────────────────────────────────────

    #[test]
    fn snapshot_restore_roundtrip() {
        let mut a = make_mapper();
        a.write_prg(0xD000, 0x1A); // chr_mode=3, prg_mode=2, last_bank_sw=1
        a.write_prg(0x8000, 2);
        a.write_prg(0x8001, 4);
        a.write_prg(0x8002, 6);
        a.write_prg(0x9000, 3);
        a.write_prg(0x9001, 5);
        a.write_prg(0xD001, 0x01); // horizontal
        a.write_prg(0xC006, 0x11);
        a.write_prg(0xC005, 0x07);
        a.write_prg(0xC003, 0); // enable IRQ

        let snap = a.registers_snapshot();
        let mut b = make_mapper();
        b.restore_registers(&snap);

        assert_eq!(b.read_prg(0x8000), a.read_prg(0x8000));
        assert_eq!(b.read_prg(0xA000), a.read_prg(0xA000));
        assert_eq!(b.read_chr(0x0000), a.read_chr(0x0000));
        assert_eq!(b.get_mirroring(), a.get_mirroring());
        assert_eq!(b.irq_enabled, a.irq_enabled);
        assert_eq!(b.irq_counter, a.irq_counter);
    }

    // ── Reset ────────────────────────────────────────────────────────

    #[test]
    fn reset_restores_power_on_state() {
        let mut mapper = make_mapper();
        mapper.write_prg(0xD000, 0x1A);
        mapper.write_prg(0x8000, 5);
        mapper.write_prg(0xD001, 0x01);
        mapper.reset();
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
        assert_eq!(mapper.read_prg(0xE000), (PRG_8K_BANKS - 1) as u8);
    }

    // ── Mapper 90 extended-mirroring inhibit ─────────────────────────

    #[test]
    fn mapper_90_d001_upper_bits_are_masked() {
        let mut mapper = make_mapper(); // mapper 90, inhibit_extended=true
        // Write a value with bits 2-6 set; those bits should be masked to zero.
        mapper.write_prg(0xD001, 0xFF);
        assert_eq!(
            mapper.mirror_reg & !0x03,
            0,
            "Mapper 90 must mask $D001 bits 2-6 to zero"
        );
    }

    // ── Mapper 209 – registration and standard behaviour ─────────────

    fn make_mapper_209() -> JyCompanyMapper {
        let prg = banked_data(8 * 1024, PRG_8K_BANKS);
        let chr = banked_data(1024, CHR_1K_BANKS);
        JyCompanyMapper::new_standard(MapperContext::new_for_test(
            209,
            prg,
            chr,
            NametableLayout::Vertical,
        ))
    }

    #[test]
    fn mapper_209_is_registered() {
        let result = create_mapper(MapperContext::new_for_test(
            209,
            banked_data(8 * 1024, PRG_8K_BANKS),
            banked_data(1024, CHR_1K_BANKS),
            NametableLayout::Vertical,
        ));
        assert!(
            result.is_ok(),
            "Mapper 209 must be registered in the factory"
        );
    }

    #[test]
    fn mapper_209_standard_mirroring_bits_still_work() {
        let mut mapper = make_mapper_209();
        mapper.write_prg(0xD001, 0x01); // bits 0-1 = 1 → horizontal
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
        mapper.write_prg(0xD001, 0x02); // single-screen lower
        assert_eq!(mapper.get_mirroring(), NametableLayout::SingleScreen);
    }

    #[test]
    fn mapper_209_prg_banking_matches_mapper_90() {
        let mut m90 = make_mapper();
        let mut m209 = make_mapper_209();
        // Both should share the same PRG banking logic
        m90.write_prg(0xD000, 0x02); // 8KB mode
        m90.write_prg(0x8000, 3);
        m209.write_prg(0xD000, 0x02);
        m209.write_prg(0x8000, 3);
        assert_eq!(
            m209.read_prg(0x8000),
            m90.read_prg(0x8000),
            "Mapper 209 PRG banking must match mapper 90"
        );
    }

    #[test]
    fn mapper_209_last_prg_bank_fixed_at_power_on() {
        let mapper = make_mapper_209();
        assert_eq!(
            mapper.read_prg(0xE000),
            (PRG_8K_BANKS - 1) as u8,
            "Mapper 209 window 3 must be fixed to last bank at power-on"
        );
    }

    // ── nr-u0c7: characterization of the snapshot layout ───────────

    /// nr-u0c7: mappers 90/160/209/211/281/282 are one ASIC core on different boards, so an
    /// ASIC change (an IRQ source, say) is made once.
    #[test]
    fn every_jy_board_shares_one_core() {
        fn core<B: JyBoard>(_: &JyCompanyAsic<B>) {}
        let ctx = |n| {
            MapperContext::new_for_test(
                n,
                banked_data(8 * 1024, PRG_8K_BANKS),
                banked_data(1024, CHR_1K_BANKS),
                NametableLayout::Vertical,
            )
        };
        core(&JyCompanyMapper::new(ctx(90)));
        core(&JyCompanyMapper::new_standard(ctx(209)));
        core(&super::super::mapper211::Mapper211::new(ctx(211)));
        core(&super::super::mapper281::Mapper281::new(ctx(281)));
        core(&super::super::mapper282::Mapper282::new(ctx(282)));
    }

    // ── nr-mxjk: PRG banking as the NESdev J.Y. Company ASIC page specifies ──
    //
    // Every case runs on every board, on a 1 MiB PRG-ROM (128 pages, each filled with its
    // page number) so the last bank of the ROM differs from the last bank of an outer bank.

    use super::super::mapper211::Board211;
    use super::super::mapper281::Board281;
    use super::super::mapper282::Board282;

    const SPEC_PRG_PAGES: usize = 128;
    const SPEC_CHR_PAGES: usize = 1024;

    fn spec_board<B: JyBoard>(number: u16, jumper: bool) -> JyCompanyAsic<B> {
        JyCompanyAsic::with_jumper(
            MapperContext::new_for_test(
                number,
                banked_data(8 * 1024, SPEC_PRG_PAGES),
                crate::nes::cartridge::test_helpers::banked_data_with_upper_marker(
                    1024,
                    SPEC_CHR_PAGES,
                ),
                NametableLayout::Vertical,
            ),
            jumper,
        )
    }

    /// Runs `case` on every board with the 8 KiB page count of its outer PRG bank: 512 KiB
    /// for 90/160/209/211, 256 KiB for 281/282.
    fn on_every_board(case: impl Fn(&str, &mut dyn Mapper, u8)) {
        case("90", &mut spec_board::<Board209>(90, true), 64);
        case("209", &mut spec_board::<Board209>(209, false), 64);
        case("211", &mut spec_board::<Board211>(211, false), 64);
        case("281", &mut spec_board::<Board281>(281, false), 32);
        case("282", &mut spec_board::<Board282>(282, false), 32);
    }

    /// Spec: "$8003: Select 32 KiB PRG-ROM bank at CPU $8000-$FFFF if switchable last bank
    /// is selected via $D000 bit 2."
    #[test]
    fn prg_32k_switchable_8003_selects_a_32k_bank_on_every_board() {
        on_every_board(|board, m, _| {
            m.write_prg(0xD000, 0x04); // 32 KiB mode, $8003 switchable
            m.write_prg(0x8003, 4); // 32 KiB bank 4 = pages 16-19
            let got: Vec<u8> = (0..4).map(|i| m.read_prg(0x8000 + i * 0x2000)).collect();
            assert_eq!(got, [16, 17, 18, 19], "mapper {board}");
        });
    }

    /// Spec: "If $D000 bit 2 is clear, the 8/16/32 KiB bank at $E000/$C000/$8000-$FFFF is
    /// hard-wired to the last bank within the outer bank."
    #[test]
    fn fixed_bank_is_the_last_bank_within_the_outer_bank_on_every_board() {
        on_every_board(|board, m, outer_pages| {
            let last = outer_pages - 1;
            m.write_prg(0xD000, 0x02); // 8 KiB mode, last bank fixed
            assert_eq!(m.read_prg(0xE000), last, "mapper {board}, 8 KiB mode");
            m.write_prg(0xD000, 0x01); // 16 KiB mode
            assert_eq!(m.read_prg(0xC000), last - 1, "mapper {board}, 16 KiB mode");
            assert_eq!(m.read_prg(0xE000), last, "mapper {board}, 16 KiB mode");
            m.write_prg(0xD000, 0x00); // 32 KiB mode
            assert_eq!(m.read_prg(0x8000), last - 3, "mapper {board}, 32 KiB mode");
            assert_eq!(m.read_prg(0xE000), last, "mapper {board}, 32 KiB mode");
        });
    }

    /// Spec: "if register $D000 bit 7 is set, $8003 also selects an 8 KiB PRG-ROM bank at
    /// CPU $6000-$7FFF, which is $8003 in 8 KiB banking mode; $8003 SHL 1 OR 1 in 16 KiB
    /// banking mode; $8003 SHL 2 OR 3 in 32 KiB banking mode."
    #[test]
    fn prg_at_6000_maps_8003_on_every_board() {
        on_every_board(|board, m, _| {
            m.write_prg(0x8000, 9); // register 0 must play no part
            m.write_prg(0x8003, 5);
            m.write_prg(0xD000, 0x82); // 8 KiB mode, PRG at $6000
            assert_eq!(m.read_prg(0x6000), 5, "mapper {board}, 8 KiB mode");
            m.write_prg(0x8003, 3);
            m.write_prg(0xD000, 0x81); // 16 KiB mode
            assert_eq!(m.read_prg(0x6000), 7, "mapper {board}, 16 KiB mode");
            m.write_prg(0x8003, 1);
            m.write_prg(0xD000, 0x80); // 32 KiB mode
            assert_eq!(m.read_prg(0x6000), 7, "mapper {board}, 32 KiB mode");
        });
    }

    /// Spec, $D003 on mappers 035/090/209/211: bits 1-2 "Select 512 KiB outer PRG-ROM bank
    /// (PRG A19-A20)", and "The PRG-ROM bank selected via $8000-$8003 is always masked to
    /// the outer bank size".
    #[test]
    fn d003_selects_a_512k_outer_prg_bank_on_mappers_90_209_211() {
        let boards: [(&str, Box<dyn Mapper>); 3] = [
            ("90", Box::new(spec_board::<Board209>(90, true))),
            ("209", Box::new(spec_board::<Board209>(209, false))),
            ("211", Box::new(spec_board::<Board211>(211, false))),
        ];
        for (board, mut m) in boards {
            m.write_prg(0xD000, 0x02); // 8 KiB mode, last bank fixed
            m.write_prg(0x8000, 65); // masked to the 512 KiB outer bank: page 1
            assert_eq!(m.read_prg(0x8000), 1, "mapper {board}, outer bank 0");
            m.write_prg(0xD003, 0x02); // outer PRG bank 1
            assert_eq!(m.read_prg(0x8000), 65, "mapper {board}, outer bank 1");
            assert_eq!(m.read_prg(0xE000), 127, "mapper {board}, outer bank 1");
        }
    }

    /// Spec: "3: 8 KiB banking, but with bank numbers bits 0-6 reversed" — the reversed
    /// number is what the outer bank masks and what $6000 maps.
    #[test]
    fn prg_mode_3_reverses_bank_numbers_before_the_outer_bank_and_6000() {
        on_every_board(|board, m, outer_pages| {
            m.write_prg(0x8000, 0x40); // reversed: 1
            m.write_prg(0x8003, 0x20); // reversed: 2
            m.write_prg(0xD000, 0x83); // mode 3, last bank fixed, PRG at $6000
            assert_eq!(m.read_prg(0x8000), 1, "mapper {board}");
            assert_eq!(m.read_prg(0x6000), 2, "mapper {board}");
            assert_eq!(m.read_prg(0xE000), outer_pages - 1, "mapper {board}");
        });
    }

    /// Spec: mapper 211 "is a mere duplicate of INES Mapper 209 with correct emulation",
    /// so 209 honours Extended Mirroring ($D001 bit 3, $B000-$B003 bit 0); mapper 90's
    /// jumper inhibits it.
    #[test]
    fn mapper_209_honours_extended_mirroring_and_mapper_90_does_not() {
        for (board, jumper, want) in [
            ("209", false, NametableLayout::Vertical),
            ("90", true, NametableLayout::SingleScreenUpper),
        ] {
            let mut m = spec_board::<Board209>(if jumper { 90 } else { 209 }, jumper);
            for (i, v) in [0u8, 1, 0, 1].into_iter().enumerate() {
                m.write_prg(0xB000 + i as u16, v);
            }
            m.write_prg(0xD001, 0x0B); // Extended Mirroring on; MM = one-screen page 1
            assert_eq!(m.get_mirroring(), want, "mapper {board}");
        }
    }

    /// Every board's snapshot carries $D003 and the nametable registers, and an older
    /// snapshot without $D003 (30 bytes on 90/209, 34 on 211) still restores.
    #[test]
    fn snapshot_carries_the_outer_bank_and_old_layouts_still_restore() {
        on_every_board(|board, m, _| {
            m.write_prg(0xD000, 0x02);
            m.write_prg(0x8000, 3);
            m.write_prg(0xD003, 0x02);
            let snap = m.registers_snapshot();
            assert_eq!(snap.len(), 35, "mapper {board}");
            assert_eq!(snap[3], 0x02 | D003_WRITTEN, "mapper {board}");
            let page = m.read_prg(0x8000);

            m.reset();
            m.restore_registers(&snap);
            assert_eq!(m.read_prg(0x8000), page, "mapper {board}: round trip");

            let mut old: Vec<u8> = snap.clone();
            old.remove(3); // the layout before $D003 was stored: no outer bank
            for len in [30, 34] {
                m.reset();
                m.restore_registers(&old[..len]);
                assert_eq!(m.read_prg(0x8000), 3, "mapper {board}: {len}-byte layout");
            }
        });
    }

    // ── nr-zugk: the CHR half of $D003 on mappers 90/160/209/211 ──
    //
    // A 2 MiB CHR-ROM whose every 1 KiB page holds its 256 KiB block number (CHR A18-A20),
    // so a read tells which outer CHR bank the page came from.

    const OUTER_CHR_PAGES: usize = 2048;

    fn chr_board<B: JyBoard>(number: u16, jumper: bool) -> JyCompanyAsic<B> {
        JyCompanyAsic::with_jumper(
            MapperContext::new_for_test(
                number,
                banked_data(8 * 1024, SPEC_PRG_PAGES),
                crate::nes::cartridge::test_helpers::banked_data_with_upper_marker(
                    1024,
                    OUTER_CHR_PAGES,
                ),
                NametableLayout::Vertical,
            ),
            jumper,
        )
    }

    /// Runs `case` on mappers 90, 160, 209 and 211: the boards with the 035/090/209/211
    /// $D003 layout.
    fn on_d003_chr_boards(case: impl Fn(&str, &mut dyn Mapper)) {
        case("90", &mut chr_board::<Board209>(90, true));
        case("160", &mut chr_board::<Board209>(160, true));
        case("209", &mut chr_board::<Board209>(209, false));
        case("211", &mut chr_board::<Board211>(211, false));
    }

    /// 1 KiB CHR mode with $9000/$A000 = bank `bank`; returns the 256 KiB block PPU $0000
    /// reads from.
    fn block_at_0000(m: &mut dyn Mapper, d003: Option<u8>, bank: u16) -> u8 {
        m.write_prg(0xD000, 0x18); // 1 KiB CHR mode
        m.write_prg(0x9000, bank as u8);
        m.write_prg(0xA000, (bank >> 8) as u8);
        if let Some(v) = d003 {
            m.write_prg(0xD003, v);
        }
        m.read_chr(0x0000)
    }

    /// Spec, $D003 bit 5 = 0: "Mask $900x/$A00x to 256 KiB, use C", bit 0 "Select 256 KiB
    /// outer CHR-ROM bank (CHR A18)" and bits 3-4 "Select 512 KiB outer CHR-ROM bank
    /// (CHR A19-A20)".
    #[test]
    fn d003_with_l_clear_masks_chr_to_256k_and_selects_a18_to_a20() {
        on_d003_chr_boards(|board, m| {
            for (d003, want) in [(0x00, 0), (0x01, 1), (0x08, 2), (0x10, 4), (0x19, 7)] {
                // Bank $300 is block 3; masked to 256 KiB it is page 0 of the outer bank.
                let got = block_at_0000(m, Some(d003), 0x300);
                assert_eq!(got, want, "mapper {board}, $D003={d003:#04x}");
            }
        });
    }

    /// Spec, $D003 bit 5 = 1: "Mask $900x/$A00x to 512 KiB, ignore C"; bits 3-4 still
    /// select CHR A19-A20.
    #[test]
    fn d003_with_l_set_masks_chr_to_512k_and_ignores_c() {
        on_d003_chr_boards(|board, m| {
            for (d003, want) in [(0x20, 1), (0x21, 1), (0x28, 3), (0x30, 5), (0x39, 7)] {
                // Bank $300 masked to 512 KiB is $100: block 1 of the outer bank.
                let got = block_at_0000(m, Some(d003), 0x300);
                assert_eq!(got, want, "mapper {board}, $D003={d003:#04x}");
            }
        });
    }

    /// The mask and the outer bank apply at every CHR bank size: in 8 KiB mode, bank 64 is
    /// block 2, and 256 KiB holds 32 such banks.
    #[test]
    fn d003_masks_chr_in_8k_mode_too() {
        on_d003_chr_boards(|board, m| {
            m.write_prg(0xD000, 0x00); // 8 KiB CHR mode
            m.write_prg(0x9000, 64);
            m.write_prg(0xD003, 0x00);
            assert_eq!(m.read_chr(0x1C00), 0, "mapper {board}, outer bank 0");
            m.write_prg(0xD003, 0x01);
            assert_eq!(m.read_chr(0x1C00), 1, "mapper {board}, outer bank 1");
        });
    }

    /// The spec gives no power-on value for $D003. Mesen2 leaves CHR unmasked until $D003
    /// is first written, so a game with more than 256 KiB of CHR that never writes it
    /// reaches all of it; a reset returns to that state.
    #[test]
    fn chr_is_unmasked_until_d003_is_first_written() {
        on_d003_chr_boards(|board, m| {
            assert_eq!(block_at_0000(m, None, 0x300), 3, "mapper {board}, power-on");
            assert_eq!(
                block_at_0000(m, Some(0x00), 0x300),
                0,
                "mapper {board}, written"
            );
            m.reset();
            assert_eq!(
                block_at_0000(m, None, 0x300),
                3,
                "mapper {board}, after reset"
            );
        });
    }

    /// A snapshot keeps whether $D003 was written: a written $D003=0 masks after restore,
    /// and an unwritten one does not.
    #[test]
    fn snapshot_keeps_whether_d003_was_written() {
        on_d003_chr_boards(|board, m| {
            let unwritten = {
                block_at_0000(m, None, 0x300);
                m.registers_snapshot()
            };
            block_at_0000(m, Some(0x00), 0x300);
            let written = m.registers_snapshot();

            m.reset();
            m.restore_registers(&written);
            assert_eq!(m.read_chr(0x0000), 0, "mapper {board}, written");
            m.reset();
            m.restore_registers(&unwritten);
            assert_eq!(m.read_chr(0x0000), 3, "mapper {board}, unwritten");
        });
    }
}
