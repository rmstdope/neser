//! The SPC7110 data-decompression chip (Far East of Eden Zero, Momotaro Dentetsu Happy, Super
//! Power League 4), with the optional RTC-4513 clock ([`rtc4513`]).
//!
//! fullsnes "SNES Cart SPC7110 ..." gives the port list, the 1 MiB program ROM plus up to
//! 4 MiB of data ROM, the multiply/divide unit and the decompression algorithm (see
//! [`decompressor`]), but most port semantics are marked "reportedly" or "unknown". Where it
//! is silent this follows Mesen2 (`Core/SNES/Coprocessors/SPC7110/Spc7110.cpp`), and each
//! such choice says so:
//!
//! - `$00-$3F/$80-$BF:$8000-$FFFF` and `$C0-$CF` are the program ROM (fullsnes: "Exception
//!   Handlers", "Program ROM (1MByte) (HiROM)"); `$D0-$DF`, `$E0-$EF`, `$F0-$FF` are 1 MiB
//!   windows of the data ROM selected by `$4831`, `$4832`, `$4833`. SRAM (8 KiB) answers at
//!   `$6000-$7FFF` of the system banks. Everything else on the board is open bus.
//! - `$50:0000-$FFFF` reads as `$4800` and `$58:xxxx` as `$4808` (fullsnes: "reportedly").
//! - `$4840-$4842` are open bus on a board without the RTC (Mesen2 reads `0`); only the
//!   multiplicand's low 16 bits (`$4820-$4821`) are used (fullsnes; Mesen2 multiplies all 32).
//! - The chip is instant: decompression and the multiply/divide unit take no time.
//! - `$4830` (SRAM enable) is stored, but SRAM is always writable.
//! - `$480C` stays "ready" once a decompression has started, and `$482E` only selects signed
//!   arithmetic (fullsnes: "reportedly").

pub mod decompressor;
pub mod rtc4513;

use crate::snes::ppu::SnesVideoRegion;
use crate::snes::srtc::SrtcTime;
use decompressor::Spc7110Decompressor;
use rtc4513::Rtc4513;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// The program ROM, at the start of the image.
const PROGRAM_ROM_SIZE: usize = 0x10_0000;

/// Everything the chip holds, saved in save states.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Spc7110State {
    // Decompression ($4801-$480C).
    directory_base: u32,
    directory_index: u8,
    target_offset: u16,
    data_length_counter: u16,
    skip_bytes: u8,
    decomp_flags: u8,
    decomp_mode: u8,
    src_address: u32,
    decomp_offset: u32,
    decomp_status: u8,
    decomp_buffer: [u8; 32],
    decompressor: Spc7110Decompressor,
    // Multiply/divide ($4820-$482F).
    dividend: u32,
    multiplier: u16,
    divisor: u16,
    mult_div_result: u32,
    remainder: u16,
    alu_state: u8,
    alu_flags: u8,
    // Memory mapping ($4830-$4834).
    sram_enabled: u8,
    data_rom_banks: [u8; 3],
    data_rom_size: u8,
    // Direct data ROM access ($4810-$481A).
    read_base: u32,
    read_offset: u16,
    read_step: u16,
    read_mode: u8,
    read_buffer: u8,
    rtc: Option<Rtc4513>,
}

impl Spc7110State {
    /// The state after /RES: banks 0, 1, 2 mapped, everything else zero (Mesen2
    /// `Spc7110::Reset`). The clock keeps running through a reset.
    fn reset(rtc: Option<Rtc4513>) -> Self {
        Self {
            directory_base: 0,
            directory_index: 0,
            target_offset: 0,
            data_length_counter: 0,
            skip_bytes: 0,
            decomp_flags: 0,
            decomp_mode: 0,
            src_address: 0,
            decomp_offset: 0,
            decomp_status: 0,
            decomp_buffer: [0; 32],
            decompressor: Spc7110Decompressor::default(),
            dividend: 0,
            multiplier: 0,
            divisor: 0,
            mult_div_result: 0,
            remainder: 0,
            alu_state: 0,
            alu_flags: 0,
            sram_enabled: 0,
            data_rom_banks: [0, 1, 2],
            data_rom_size: 0,
            read_base: 0,
            read_offset: 0,
            read_step: 0,
            read_mode: 0,
            read_buffer: 0,
            rtc,
        }
    }
}

pub struct Spc7110 {
    rom: Rc<Vec<u8>>,
    state: Spc7110State,
}

/// A byte of the data ROM (the image past the 1 MiB program ROM), `0` beyond `limit`.
fn data_rom_byte(rom: &[u8], limit: usize, addr: u32) -> u8 {
    let addr = addr as usize;
    if addr >= limit {
        return 0;
    }
    rom.get(PROGRAM_ROM_SIZE + addr).copied().unwrap_or(0)
}

impl Spc7110 {
    /// `rtc` is the clock's start time on a board with the RTC-4513.
    pub fn new(rom: Rc<Vec<u8>>, rtc: Option<SrtcTime>, region: SnesVideoRegion) -> Self {
        let rtc = rtc.map(|start| Rtc4513::new(start, region));
        Self {
            rom,
            state: Spc7110State::reset(rtc),
        }
    }

    /// The /RES line: registers and banks back to power-on, the clock untouched.
    pub fn reset(&mut self) {
        let rtc = self.state.rtc.take();
        self.state = Spc7110State::reset(rtc);
    }

    pub fn tick_master_clock(&mut self) {
        if let Some(rtc) = self.state.rtc.as_mut() {
            rtc.tick_master_clock();
        }
    }

    pub fn capture_state(&self) -> Spc7110State {
        self.state.clone()
    }

    pub fn restore_state(&mut self, state: &Spc7110State) {
        self.state = state.clone();
    }

    fn real_data_rom_size(&self) -> usize {
        self.rom.len().saturating_sub(PROGRAM_ROM_SIZE)
    }

    /// How much of the data ROM answers: the size `$4834` configures (1, 2, 4 or 8 MiB),
    /// capped at what the image holds (Mesen2 `ReadDataRom`).
    fn data_rom_limit(&self) -> usize {
        (0x10_0000usize << (self.state.data_rom_size & 3)).min(self.real_data_rom_size())
    }

    fn read_data_rom(&self, addr: u32) -> u8 {
        data_rom_byte(&self.rom, self.data_rom_limit(), addr)
    }

    // --- The memory map -------------------------------------------------------------------

    /// The ROM byte at `addr`: program ROM, or the data ROM through the bank registers.
    /// `None` where the board has no ROM (open bus).
    pub fn rom_read(&self, addr: u32) -> Option<u8> {
        let bank = (addr >> 16) as u8;
        let offset = (addr & 0xFFFF) as usize;
        let index = match bank {
            0x00..=0x3F | 0x80..=0xBF if offset >= 0x8000 => {
                ((usize::from(bank & 0x3F) << 16) | offset) & (PROGRAM_ROM_SIZE - 1)
            }
            0xC0..=0xCF => (usize::from(bank & 0x0F) << 16) | offset,
            0xD0..=0xFF => {
                let data_size = self.real_data_rom_size();
                if data_size == 0 {
                    return None;
                }
                let window = usize::from(bank >> 4) - 0xD;
                let selected = usize::from(self.state.data_rom_banks[window]) * 0x10_0000;
                PROGRAM_ROM_SIZE
                    + selected % data_size
                    + ((usize::from(bank & 0x0F) << 16) | offset)
            }
            _ => return None,
        };
        self.rom.get(index).copied()
    }

    /// The SRAM offset for `addr` (`$6000-$7FFF` of the system banks), or `None`.
    pub fn sram_offset(addr: u32) -> Option<usize> {
        let bank = (addr >> 16) as u8;
        let offset = (addr & 0xFFFF) as usize;
        (matches!(bank, 0x00..=0x3F | 0x80..=0xBF) && (0x6000..0x8000).contains(&offset))
            .then_some(offset & 0x1FFF)
    }

    /// The register `addr` decodes to: `$4800-$4842` of the system banks, plus the
    /// decompressed-data windows `$50` (as `$4800`) and `$58` (as `$4808`).
    pub fn register_offset(addr: u32) -> Option<u16> {
        let bank = (addr >> 16) as u8;
        let offset = (addr & 0xFFFF) as u16;
        match bank {
            0x50 => Some(0x4800),
            0x58 => Some(0x4808),
            0x00..=0x3F | 0x80..=0xBF if (0x4800..=0x4842).contains(&offset) => Some(offset),
            _ => None,
        }
    }

    // --- Registers --------------------------------------------------------------------------

    /// A CPU read of a register. `None` for a port that does not exist (open bus).
    pub fn read_register(&mut self, offset: u16) -> Option<u8> {
        match offset {
            0x4800 => {
                self.state.data_length_counter = self.state.data_length_counter.wrapping_sub(1);
                Some(self.read_decompressed_byte())
            }
            0x4810 => {
                let value = self.state.read_buffer;
                self.increment_position_4810();
                Some(value)
            }
            0x481A => {
                if self.state.read_mode & 0x60 == 0x60 {
                    self.increment_position();
                }
                Some(0)
            }
            0x4840..=0x4842 => self.state.rtc.as_mut()?.read(offset),
            _ => self.peek_register(offset),
        }
    }

    /// A register's value without side effects (the debugger's view). The data ports `$4800`,
    /// `$4810` and `$481A` read `0` there.
    pub fn peek_register(&self, offset: u16) -> Option<u8> {
        let s = &self.state;
        Some(match offset {
            0x4800 | 0x4808 | 0x4810 | 0x481A => 0,
            0x4801 => s.directory_base as u8,
            0x4802 => (s.directory_base >> 8) as u8,
            0x4803 => (s.directory_base >> 16) as u8,
            0x4804 => s.directory_index,
            0x4805 => s.target_offset as u8,
            0x4806 => (s.target_offset >> 8) as u8,
            0x4807 => s.skip_bytes,
            0x4809 => s.data_length_counter as u8,
            0x480A => (s.data_length_counter >> 8) as u8,
            0x480B => s.decomp_flags,
            0x480C => s.decomp_status,
            0x4811 => s.read_base as u8,
            0x4812 => (s.read_base >> 8) as u8,
            0x4813 => (s.read_base >> 16) as u8,
            0x4814 => s.read_offset as u8,
            0x4815 => (s.read_offset >> 8) as u8,
            0x4816 => s.read_step as u8,
            0x4817 => (s.read_step >> 8) as u8,
            0x4818 => s.read_mode,
            0x4820 => s.dividend as u8,
            0x4821 => (s.dividend >> 8) as u8,
            0x4822 => (s.dividend >> 16) as u8,
            0x4823 => (s.dividend >> 24) as u8,
            0x4824 => s.multiplier as u8,
            0x4825 => (s.multiplier >> 8) as u8,
            0x4826 => s.divisor as u8,
            0x4827 => (s.divisor >> 8) as u8,
            0x4828 => s.mult_div_result as u8,
            0x4829 => (s.mult_div_result >> 8) as u8,
            0x482A => (s.mult_div_result >> 16) as u8,
            0x482B => (s.mult_div_result >> 24) as u8,
            0x482C => s.remainder as u8,
            0x482D => (s.remainder >> 8) as u8,
            0x482E => s.alu_flags,
            0x482F => s.alu_state,
            0x4830 => s.sram_enabled,
            0x4831 => s.data_rom_banks[0],
            0x4832 => s.data_rom_banks[1],
            0x4833 => s.data_rom_banks[2],
            0x4834 => s.data_rom_size,
            0x4840..=0x4842 => return s.rtc.as_ref()?.peek(offset),
            _ => return None,
        })
    }

    /// A CPU write of a register; `false` for a port that does not exist.
    pub fn write_register(&mut self, offset: u16, value: u8) -> bool {
        let v = u32::from(value);
        match offset {
            // Decompression.
            0x4801 => self.state.directory_base = self.state.directory_base & 0xFF_FF00 | v,
            0x4802 => self.state.directory_base = self.state.directory_base & 0xFF_00FF | v << 8,
            0x4803 => self.state.directory_base = self.state.directory_base & 0x00_FFFF | v << 16,
            0x4804 => {
                self.state.directory_index = value;
                self.load_entry_header();
            }
            0x4805 => {
                self.state.target_offset = self.state.target_offset & 0xFF00 | u16::from(value)
            }
            0x4806 => {
                self.state.target_offset =
                    self.state.target_offset & 0x00FF | u16::from(value) << 8;
                self.begin_decompression();
            }
            0x4807 => self.state.skip_bytes = value,
            0x4808 => {}
            0x4809 => {
                self.state.data_length_counter =
                    self.state.data_length_counter & 0xFF00 | u16::from(value);
            }
            0x480A => {
                self.state.data_length_counter =
                    self.state.data_length_counter & 0x00FF | u16::from(value) << 8;
            }
            0x480B => self.state.decomp_flags = value & 0x03,
            // Direct data ROM access.
            0x4811 => self.state.read_base = self.state.read_base & 0xFF_FF00 | v,
            0x4812 => self.state.read_base = self.state.read_base & 0xFF_00FF | v << 8,
            0x4813 => {
                self.state.read_base = self.state.read_base & 0x00_FFFF | v << 16;
                self.fill_read_buffer();
            }
            0x4814 => {
                self.state.read_offset = self.state.read_offset & 0xFF00 | u16::from(value);
                if self.state.read_mode & 0x60 == 0x20 {
                    self.increment_position();
                }
            }
            0x4815 => {
                self.state.read_offset = self.state.read_offset & 0x00FF | u16::from(value) << 8;
                if self.state.read_mode & 0x02 != 0 {
                    self.fill_read_buffer();
                }
                if self.state.read_mode & 0x60 == 0x40 {
                    self.increment_position();
                }
            }
            0x4816 => self.state.read_step = self.state.read_step & 0xFF00 | u16::from(value),
            0x4817 => {
                self.state.read_step = self.state.read_step & 0x00FF | u16::from(value) << 8;
            }
            0x4818 => {
                self.state.read_mode = value & 0x7F;
                self.fill_read_buffer();
            }
            // Multiply/divide.
            0x4820 => self.state.dividend = self.state.dividend & 0xFFFF_FF00 | v,
            0x4821 => self.state.dividend = self.state.dividend & 0xFFFF_00FF | v << 8,
            0x4822 => self.state.dividend = self.state.dividend & 0xFF00_FFFF | v << 16,
            0x4823 => self.state.dividend = self.state.dividend & 0x00FF_FFFF | v << 24,
            0x4824 => self.state.multiplier = self.state.multiplier & 0xFF00 | u16::from(value),
            0x4825 => {
                self.state.multiplier = self.state.multiplier & 0x00FF | u16::from(value) << 8;
                self.multiply();
            }
            0x4826 => self.state.divisor = self.state.divisor & 0xFF00 | u16::from(value),
            0x4827 => {
                self.state.divisor = self.state.divisor & 0x00FF | u16::from(value) << 8;
                self.divide();
            }
            0x482E => self.state.alu_flags = value & 0x01,
            // Memory mapping.
            0x4830 => self.state.sram_enabled = value & 0x87,
            0x4831..=0x4833 => self.state.data_rom_banks[usize::from(offset - 0x4831)] = value & 7,
            0x4834 => self.state.data_rom_size = value & 7,
            // The clock.
            0x4840..=0x4842 => {
                if let Some(rtc) = self.state.rtc.as_mut() {
                    rtc.write(offset, value);
                }
            }
            _ => return false,
        }
        true
    }

    // --- Multiply/divide --------------------------------------------------------------------

    /// 16x16 -> 32 (fullsnes: multiplicand `$4820-$4821`, multiplier `$4824-$4825`). The
    /// busy flag never shows; bit 0 of `$482F` is set as Mesen2 does.
    fn multiply(&mut self) {
        let s = &mut self.state;
        s.mult_div_result = if s.alu_flags & 1 != 0 {
            i32::from(s.dividend as u16 as i16).wrapping_mul(i32::from(s.multiplier as i16)) as u32
        } else {
            u32::from(s.dividend as u16) * u32::from(s.multiplier)
        };
        s.alu_state = (s.alu_state | 0x01) & 0x7F;
    }

    /// 32 / 16 -> 32 quotient + 16 remainder. Division by zero gives quotient 0 and the
    /// dividend's low 16 bits as remainder (fullsnes: "reportedly", Mesen2 the same).
    fn divide(&mut self) {
        let s = &mut self.state;
        if s.divisor == 0 {
            s.mult_div_result = 0;
            s.remainder = s.dividend as u16;
        } else if s.alu_flags & 1 != 0 {
            let dividend = s.dividend as i32;
            let divisor = i32::from(s.divisor as i16);
            s.mult_div_result = dividend.wrapping_div(divisor) as u32;
            s.remainder = dividend.wrapping_rem(divisor) as u16;
        } else {
            s.mult_div_result = s.dividend / u32::from(s.divisor);
            s.remainder = (s.dividend % u32::from(s.divisor)) as u16;
        }
        s.alu_state &= 0x7F;
    }

    // --- Direct data ROM access ---------------------------------------------------------------

    /// Mode bits (`$4818`): 0 step by `$4816` instead of 1, 1 read at base + offset, 2
    /// sign-extend the step, 3 sign-extend the offset, 4 apply the step to the offset instead
    /// of the base, 5-6 the special actions (fullsnes "Direct Data ROM Access").
    fn fill_read_buffer(&mut self) {
        let s = &self.state;
        let mut offset = if s.read_mode & 0x02 != 0 {
            i32::from(s.read_offset)
        } else {
            0
        };
        if s.read_mode & 0x08 != 0 {
            offset = i32::from(offset as i16);
        }
        let addr = s.read_base.wrapping_add(offset as u32);
        self.state.read_buffer = self.read_data_rom(addr);
    }

    fn increment_position(&mut self) {
        let s = &mut self.state;
        let offset = if s.read_mode & 0x08 != 0 {
            i32::from(s.read_offset as i16) as u32
        } else {
            u32::from(s.read_offset)
        };
        s.read_base = s.read_base.wrapping_add(offset);
        self.fill_read_buffer();
    }

    fn increment_position_4810(&mut self) {
        let s = &mut self.state;
        let mut step = if s.read_mode & 0x01 != 0 {
            i32::from(s.read_step)
        } else {
            1
        };
        if s.read_mode & 0x04 != 0 {
            step = i32::from(step as i16);
        }
        if s.read_mode & 0x10 != 0 {
            s.read_offset = s.read_offset.wrapping_add(step as u16);
        } else {
            s.read_base = s.read_base.wrapping_add(step as u32) & 0xFF_FFFF;
        }
        self.fill_read_buffer();
    }

    // --- Decompression ------------------------------------------------------------------------

    /// `$4804` write: reads directory entry `base + index * 4` (fullsnes: mode, then the
    /// big-endian source pointer).
    fn load_entry_header(&mut self) {
        let address = self
            .state
            .directory_base
            .wrapping_add(u32::from(self.state.directory_index) * 4);
        let byte = |n: u32| u32::from(self.read_data_rom(address.wrapping_add(n)));
        let mode = (byte(0) & 3) as u8;
        let source = byte(1) << 16 | byte(2) << 8 | byte(3);
        self.state.decomp_mode = mode;
        self.state.src_address = source;
    }

    fn decode(&mut self) {
        let limit = self.data_rom_limit();
        let rom = &self.rom;
        self.state
            .decompressor
            .decode(&mut |addr| data_rom_byte(rom, limit, addr));
    }

    /// `$4806` write: starts the stream, skipping `$4805/6` units first when `$480B` bit 1
    /// asks for it.
    fn begin_decompression(&mut self) {
        if self.state.decomp_mode == 3 {
            return;
        }
        let limit = self.data_rom_limit();
        let rom = Rc::clone(&self.rom);
        let mut read = |addr| data_rom_byte(&rom, limit, addr);
        self.state.decompressor.init(
            u32::from(self.state.decomp_mode),
            self.state.src_address,
            &mut read,
        );
        self.decode();

        let seek = if self.state.decomp_flags & 0x02 != 0 {
            u32::from(self.state.target_offset)
        } else {
            0
        };
        for _ in 0..seek {
            self.decode();
        }
        self.state.decomp_status |= 0x80;
        self.state.decomp_offset = 0;
    }

    /// `$4800` read: the next decompressed byte. Eight pixels are decoded at a time and
    /// handed out as 8, 16 or 32 bytes of bit planes (1, 2 or 4 bits per pixel); `$480B`
    /// bit 0 makes the chip skip `$4807` units between groups (Mesen2).
    fn read_decompressed_byte(&mut self) -> u8 {
        if self.state.decomp_status & 0x80 == 0 {
            return 0;
        }
        let bpp = self.state.decompressor.bpp();
        if self.state.decomp_offset == 0 {
            for i in 0..8 {
                let result = self.state.decompressor.result();
                let buffer = &mut self.state.decomp_buffer;
                match bpp {
                    1 => buffer[i] = result as u8,
                    2 => {
                        buffer[i * 2] = result as u8;
                        buffer[i * 2 + 1] = (result >> 8) as u8;
                    }
                    _ => {
                        buffer[i * 2] = result as u8;
                        buffer[i * 2 + 1] = (result >> 8) as u8;
                        buffer[i * 2 + 16] = (result >> 16) as u8;
                        buffer[i * 2 + 17] = (result >> 24) as u8;
                    }
                }
                let seek = if self.state.decomp_flags & 0x01 != 0 {
                    u32::from(self.state.skip_bytes)
                } else {
                    1
                };
                for _ in 0..seek {
                    self.decode();
                }
            }
        }
        let data = self.state.decomp_buffer[self.state.decomp_offset as usize];
        self.state.decomp_offset = (self.state.decomp_offset + 1) & (bpp * 8 - 1);
        data
    }
}

#[cfg(test)]
pub(crate) mod fullsnes_streams;
#[cfg(test)]
mod mesen2_vectors;
#[cfg(test)]
mod tests;
