//! The Epson RTC-4513 real-time clock on Far East of Eden Zero's board, reached through the
//! SPC7110's `$4840-$4842`.
//!
//! fullsnes "SNES Cart SPC7110 with RTC-4513 Real Time Clock" gives the usage (raise CE, send
//! a command nibble `3` = write or `C` = read, send the start index, then transfer nibbles,
//! the index auto-incrementing and wrapping `F` to `0`, lower CE) and the register table. The
//! chip counts on its own 32.768 kHz crystal; here the clock advances once per second of
//! master clock, like the S-RTC ([`crate::snes::srtc`]), starting from the host time.
//!
//! The calendar is its own BCD one rather than [`SrtcTime::tick_second`]: this chip has
//! two-digit years (a leap year every fourth), and WRAP and HOLD act on its nibble registers.
//!
//! Modelled: BCD seconds to years with month lengths and leap years (two-digit years, so
//! every fourth year), the weekday, HOLD, STOP, RESET, 30ADJ, the WRAP flag. Not modelled:
//! the 12-hour mode (the clock starts in 24-hour mode and the games set it), the alarm
//! interrupt flag (always 0), and persisting the time across runs. Which of these a game
//! needs beyond the games' own use is unknown; Mesen2 models even less (its own comment:
//! "Partial implementation").

use crate::snes::ppu::SnesVideoRegion;
use crate::snes::srtc::SrtcTime;
use serde::{Deserialize, Serialize};

/// Register `$D` bits.
const D_30ADJ: u8 = 0x08;
const D_HOLD: u8 = 0x01;
/// Register `$F` bits.
const F_RESET: u8 = 0x01;
const F_STOP: u8 = 0x02;
const F_TEST: u8 = 0x08;
const F_24_HOUR: u8 = 0x04;

/// The registers whose bit 3 is the read-only WRAP flag (fullsnes register table).
const WRAP_REGISTERS: [usize; 5] = [0x3, 0x5, 0x7, 0x9, 0xC];

/// Everything the chip holds, saved in save states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rtc4513 {
    regs: [u8; 16],
    /// `$4840` bit 0: chip enable.
    enabled: bool,
    /// The command nibble (`3` write, `C` read) once received.
    mode: Option<u8>,
    /// The next register index once received.
    index: Option<u8>,
    /// Time changed while CE was high (reset when CE goes low).
    wrap: bool,
    /// A second elapsed while HOLD was set; applied when HOLD clears.
    held_second: bool,
    clocks: u32,
    clocks_per_second: u32,
}

impl Rtc4513 {
    pub fn new(start: SrtcTime, region: SnesVideoRegion) -> Self {
        let clocks_per_second = match region {
            SnesVideoRegion::Ntsc => 21_477_272,
            SnesVideoRegion::Pal => 21_281_370,
        };
        let year = (start.year % 100) as u8;
        let mut regs = [0u8; 16];
        let pairs = [
            (0, start.second),
            (2, start.minute),
            (4, start.hour),
            (6, start.day),
            (8, start.month),
            (10, year),
        ];
        for (index, value) in pairs {
            regs[index] = value % 10;
            regs[index + 1] = value / 10;
        }
        regs[12] = start.weekday % 7;
        regs[15] = F_24_HOUR;
        Self {
            regs,
            enabled: false,
            mode: None,
            index: None,
            wrap: false,
            held_second: false,
            clocks: 0,
            clocks_per_second,
        }
    }

    /// `$4840` (CE), `$4841` (data), `$4842` (status) reads; `None` elsewhere.
    pub fn read(&mut self, offset: u16) -> Option<u8> {
        match offset {
            // CE reads back here; Mesen2 returns 0 for every `$4840` read. Nothing is known to
            // read it, and fullsnes lists the port as a plain enable.
            0x4840 => Some(u8::from(self.enabled)),
            0x4841 => Some(self.read_data()),
            0x4842 => Some(0x80), // always ready: the transfer is instant
            _ => None,
        }
    }

    /// As [`Rtc4513::read`] without advancing the index (the debugger's view).
    pub fn peek(&self, offset: u16) -> Option<u8> {
        match offset {
            0x4840 => Some(u8::from(self.enabled)),
            0x4841 => Some(match (self.mode, self.index) {
                (Some(0xC), Some(index)) => self.register(usize::from(index)),
                _ => 0,
            }),
            0x4842 => Some(0x80),
            _ => None,
        }
    }

    fn read_data(&mut self) -> u8 {
        match (self.mode, self.index) {
            (Some(0xC), Some(index)) => {
                self.index = Some((index + 1) & 0x0F);
                self.register(usize::from(index))
            }
            _ => 0,
        }
    }

    fn register(&self, index: usize) -> u8 {
        let value = self.regs[index];
        if WRAP_REGISTERS.contains(&index) {
            (value & 0x07) | (u8::from(self.wrap) << 3)
        } else {
            value
        }
    }

    pub fn write(&mut self, offset: u16, value: u8) {
        match offset {
            0x4840 => self.write_enable(value & 1 != 0),
            0x4841 => self.write_data(value & 0x0F),
            _ => {}
        }
    }

    fn write_enable(&mut self, enable: bool) {
        self.enabled = enable;
        if !enable {
            self.mode = None;
            self.index = None;
            self.wrap = false;
            // RESET and TEST clear when CE goes low (fullsnes register table).
            self.regs[15] &= !(F_RESET | F_TEST);
        }
    }

    fn write_data(&mut self, nibble: u8) {
        if self.mode.is_none() {
            self.mode = Some(nibble);
        } else if self.index.is_none() {
            self.index = Some(nibble);
        } else if self.mode == Some(0x3)
            && let Some(index) = self.index
        {
            self.index = Some((index + 1) & 0x0F);
            self.write_register(usize::from(index), nibble);
        }
    }

    fn write_register(&mut self, index: usize, nibble: u8) {
        self.regs[index] = if WRAP_REGISTERS.contains(&index) {
            nibble & 0x07
        } else {
            nibble
        };
        match index {
            0xD => {
                if nibble & D_30ADJ != 0 {
                    self.adjust_30_seconds();
                    self.regs[0xD] &= !D_30ADJ;
                }
                if nibble & D_HOLD == 0 && self.held_second {
                    self.held_second = false;
                    self.tick_second();
                }
            }
            0xF if nibble & F_RESET != 0 => {
                self.regs[0] = 0;
                self.regs[1] = 0;
            }
            _ => {}
        }
    }

    /// 30ADJ: seconds to zero, and one minute up when they were 30 or more.
    fn adjust_30_seconds(&mut self) {
        let seconds = self.regs[0] + (self.regs[1] & 0x07) * 10;
        self.regs[0] = 0;
        self.regs[1] &= 0x08;
        if seconds >= 30 {
            self.increment_minute();
        }
    }

    /// One master clock; the time advances every second's worth.
    pub fn tick_master_clock(&mut self) {
        self.clocks += 1;
        if self.clocks < self.clocks_per_second {
            return;
        }
        self.clocks = 0;
        if self.regs[15] & (F_STOP | F_RESET) != 0 {
            return;
        }
        if self.regs[0xD] & D_HOLD != 0 {
            self.held_second = true;
            return;
        }
        self.tick_second();
    }

    fn tick_second(&mut self) {
        if self.enabled {
            self.wrap = true;
        }
        let seconds = self.regs[0] + (self.regs[1] & 0x07) * 10 + 1;
        if seconds < 60 {
            self.regs[0] = seconds % 10;
            self.regs[1] = (self.regs[1] & 0x08) | (seconds / 10);
        } else {
            self.regs[0] = 0;
            self.regs[1] &= 0x08;
            self.increment_minute();
        }
    }

    fn increment_minute(&mut self) {
        let minutes = self.regs[2] + (self.regs[3] & 0x07) * 10 + 1;
        if minutes < 60 {
            self.regs[2] = minutes % 10;
            self.regs[3] = (self.regs[3] & 0x08) | (minutes / 10);
        } else {
            self.regs[2] = 0;
            self.regs[3] &= 0x08;
            self.increment_hour();
        }
    }

    fn increment_hour(&mut self) {
        let hours = self.regs[4] + (self.regs[5] & 0x03) * 10 + 1;
        if hours < 24 {
            self.regs[4] = hours % 10;
            self.regs[5] = (self.regs[5] & 0x0C) | (hours / 10);
        } else {
            self.regs[4] = 0;
            self.regs[5] &= 0x0C;
            self.increment_day();
        }
    }

    fn increment_day(&mut self) {
        let day = self.regs[6] + (self.regs[7] & 0x03) * 10;
        let month = self.regs[8] + (self.regs[9] & 0x01) * 10;
        let year = self.regs[10] + self.regs[11] * 10;
        // The weekday cycles whatever the date holds.
        self.regs[12] = (self.regs[12] & 0x08) | (((self.regs[12] & 0x07) + 1) % 7);
        if day == 0 || !(1..=12).contains(&month) {
            return; // not a date: leave it alone
        }
        let length = match month {
            2 if year.is_multiple_of(4) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if day < length {
            self.set_day(day + 1);
            return;
        }
        self.set_day(1);
        if month < 12 {
            self.set_month(month + 1);
        } else {
            self.set_month(1);
            let year = (year + 1) % 100;
            self.regs[10] = year % 10;
            self.regs[11] = year / 10;
        }
    }

    fn set_day(&mut self, day: u8) {
        self.regs[6] = day % 10;
        self.regs[7] = (self.regs[7] & 0x0C) | (day / 10);
    }

    fn set_month(&mut self, month: u8) {
        self.regs[8] = month % 10;
        self.regs[9] = (self.regs[9] & 0x06) | (month / 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: u8, minute: u8, hour: u8, day: u8, month: u8, year: u16) -> Rtc4513 {
        Rtc4513::new(
            SrtcTime {
                second,
                minute,
                hour,
                day,
                month,
                year,
                weekday: 1,
            },
            SnesVideoRegion::Ntsc,
        )
    }

    fn pass_seconds(rtc: &mut Rtc4513, seconds: u32) {
        for _ in 0..u64::from(seconds) * u64::from(rtc.clocks_per_second) {
            rtc.tick_master_clock();
        }
    }

    /// CE high, command `C`, start index `index`, then `count` data nibbles, CE low.
    fn read_nibbles(rtc: &mut Rtc4513, index: u8, count: usize) -> Vec<u8> {
        rtc.write(0x4840, 1);
        rtc.write(0x4841, 0x0C);
        rtc.write(0x4841, index);
        let nibbles = (0..count).map(|_| rtc.read(0x4841).unwrap()).collect();
        rtc.write(0x4840, 0);
        nibbles
    }

    fn write_nibbles(rtc: &mut Rtc4513, index: u8, nibbles: &[u8]) {
        rtc.write(0x4840, 1);
        rtc.write(0x4841, 0x03);
        rtc.write(0x4841, index);
        for &nibble in nibbles {
            rtc.write(0x4841, nibble);
        }
        rtc.write(0x4840, 0);
    }

    #[test]
    fn starts_at_the_given_time_as_bcd_nibbles() {
        // 1996-03-27 12:34:56, year digits 9 and 6.
        let mut rtc = at(56, 34, 12, 27, 3, 996);

        assert_eq!(
            read_nibbles(&mut rtc, 0, 12),
            [6, 5, 4, 3, 2, 1, 7, 2, 3, 0, 6, 9]
        );
    }

    #[test]
    fn the_status_port_is_always_ready_and_ce_reads_back() {
        let mut rtc = at(0, 0, 0, 1, 1, 996);
        assert_eq!(rtc.read(0x4842), Some(0x80));
        rtc.write(0x4840, 1);
        assert_eq!(rtc.read(0x4840), Some(1));
        rtc.write(0x4840, 0);
        assert_eq!(rtc.read(0x4840), Some(0));
        assert_eq!(rtc.read(0x4843), None);
    }

    #[test]
    fn the_index_wraps_from_f_to_0_after_a_read_stream() {
        let mut rtc = at(0, 0, 0, 1, 1, 996);
        let all = read_nibbles(&mut rtc, 0xE, 4);
        // Registers E, F, then 0, 1.
        assert_eq!(all[2], 0);
        assert_eq!(all[3], 0);
    }

    #[test]
    fn a_read_without_a_command_returns_zero() {
        let mut rtc = at(5, 0, 0, 1, 1, 996);
        rtc.write(0x4840, 1);
        assert_eq!(rtc.read(0x4841), Some(0));
    }

    #[test]
    fn writes_set_registers_and_the_stream_auto_increments() {
        let mut rtc = at(0, 0, 0, 1, 1, 996);

        write_nibbles(&mut rtc, 0, &[9, 5, 9, 5]);

        assert_eq!(read_nibbles(&mut rtc, 0, 4), [9, 5, 9, 5]);
    }

    #[test]
    fn leaving_ce_low_restarts_the_command_sequence() {
        let mut rtc = at(0, 0, 0, 1, 1, 996);
        rtc.write(0x4840, 1);
        rtc.write(0x4841, 0x0C);
        rtc.write(0x4840, 0);

        // The command is forgotten: the next nibble is a command again.
        assert_eq!(read_nibbles(&mut rtc, 0, 1), [0]);
    }

    #[test]
    fn a_second_of_master_clock_advances_the_seconds() {
        let mut rtc = at(58, 59, 23, 31, 12, 999);

        pass_seconds(&mut rtc, 1);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [9, 5]);
        pass_seconds(&mut rtc, 1);
        // 2000-01-01 00:00:00: everything rolled over, the year to 00.
        assert_eq!(
            read_nibbles(&mut rtc, 0, 12),
            [0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0]
        );
    }

    #[test]
    fn february_has_29_days_in_a_leap_year_and_28_otherwise() {
        let mut leap = at(59, 59, 23, 28, 2, 996);
        pass_seconds(&mut leap, 1);
        assert_eq!(read_nibbles(&mut leap, 6, 4), [9, 2, 2, 0]);

        let mut common = at(59, 59, 23, 28, 2, 997);
        pass_seconds(&mut common, 1);
        assert_eq!(read_nibbles(&mut common, 6, 4), [1, 0, 3, 0]);
    }

    #[test]
    fn the_weekday_advances_with_the_day() {
        let mut rtc = at(59, 59, 23, 1, 1, 996); // weekday 1
        pass_seconds(&mut rtc, 1);
        assert_eq!(read_nibbles(&mut rtc, 0xC, 1), [2]);
    }

    #[test]
    fn hold_pauses_the_clock_and_a_second_is_added_on_release() {
        let mut rtc = at(10, 0, 0, 1, 1, 996);
        write_nibbles(&mut rtc, 0xD, &[D_HOLD]);

        pass_seconds(&mut rtc, 3);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [0, 1]);

        write_nibbles(&mut rtc, 0xD, &[0]);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [1, 1]);
    }

    #[test]
    fn stop_and_reset_stop_the_clock_and_reset_zeroes_the_seconds() {
        let mut rtc = at(10, 0, 0, 1, 1, 996);
        write_nibbles(&mut rtc, 0xF, &[F_24_HOUR | F_STOP]);
        pass_seconds(&mut rtc, 2);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [0, 1]);

        write_nibbles(&mut rtc, 0xF, &[F_24_HOUR | F_RESET]);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [0, 0]);
        // CE going low cleared RESET again, so the clock runs.
        assert_eq!(rtc.regs[15] & F_RESET, 0);
        pass_seconds(&mut rtc, 1);
        assert_eq!(read_nibbles(&mut rtc, 0, 2), [1, 0]);
    }

    #[test]
    fn adjust_30_rounds_to_the_minute() {
        let mut rtc = at(45, 10, 0, 1, 1, 996);
        write_nibbles(&mut rtc, 0xD, &[D_30ADJ]);
        assert_eq!(read_nibbles(&mut rtc, 0, 4), [0, 0, 1, 1]);
        // The bit clears itself.
        assert_eq!(rtc.regs[0xD] & D_30ADJ, 0);

        let mut early = at(29, 10, 0, 1, 1, 996);
        write_nibbles(&mut early, 0xD, &[D_30ADJ]);
        assert_eq!(read_nibbles(&mut early, 0, 4), [0, 0, 0, 1]);
    }

    #[test]
    fn wrap_is_set_when_time_changes_during_access_and_clears_on_ce_low() {
        let mut rtc = at(59, 59, 23, 1, 1, 996);
        rtc.write(0x4840, 1);
        pass_seconds(&mut rtc, 1);
        rtc.write(0x4841, 0x0C);
        rtc.write(0x4841, 3);
        assert_eq!(
            rtc.read(0x4841).unwrap() & 8,
            8,
            "minutes high carries WRAP"
        );
        rtc.write(0x4840, 0);

        assert_eq!(read_nibbles(&mut rtc, 3, 1)[0] & 8, 0);
    }

    #[test]
    fn peek_does_not_advance_the_index() {
        let mut rtc = at(34, 0, 0, 1, 1, 996);
        rtc.write(0x4840, 1);
        rtc.write(0x4841, 0x0C);
        rtc.write(0x4841, 0);

        assert_eq!(rtc.peek(0x4841), Some(4));
        assert_eq!(rtc.peek(0x4841), Some(4));
        assert_eq!(rtc.read(0x4841), Some(4));
        assert_eq!(rtc.read(0x4841), Some(3));
    }
}
