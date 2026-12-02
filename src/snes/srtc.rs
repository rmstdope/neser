//! The Sharp S-RTC real-time clock (Daikaijuu Monogatari II), fullsnes "SNES Cart S-RTC".
//!
//! The chip answers two 4-bit ports, `$2800` (read) and `$2801` (write), at
//! `$00-$3F/$80-$BF`. fullsnes gives the sequence `0E 04 0D 0E 00 <12 digits> 0D` to set the
//! time and then `0F <13 digits>` per read, and the digit layout, but says the exact meaning
//! of the command nibbles is unknown. Mesen2 has no S-RTC; what follows is implementation-
//! backed (ares `sfc/coprocessor/sharprtc`), not spec-confirmed:
//!
//! - writing `$0E` enters command mode; there `$00` starts a 12-digit time write, `$04`
//!   clears the time and goes idle, anything else goes idle; `$0D` always returns to read mode
//!   and rewinds the read index; `$0F` is ignored.
//! - in read mode the first read returns `$0F`, then the 13 digits (seconds lo/hi, minutes
//!   lo/hi, hours lo/hi, day lo/hi, month, year lo/hi, century, weekday), then `$0F` again and
//!   the cycle restarts. In every other mode a read returns 0.
//! - the weekday is computed when the 12th digit is written (0 = Sunday).
//!
//! The clock runs on emulated time: one second per master-clock-rate clocks of the video
//! region. It starts at the time given to [`Srtc::new`] (the loader passes the host's clock).

use crate::snes::ppu::SnesVideoRegion;
use serde::{Deserialize, Serialize};

/// A calendar time as the chip holds it. `year` counts from 0 (996 is 1996, 1000 is 2000);
/// the chip's century digit is `year / 100` (9 = 19xx, 10 = 20xx).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SrtcTime {
    pub second: u8,
    pub minute: u8,
    pub hour: u8,
    pub day: u8,
    pub month: u8,
    pub year: u16,
    pub weekday: u8,
}

impl Default for SrtcTime {
    /// 1996-01-01 00:00:00, the year the game was released (a Monday).
    fn default() -> Self {
        Self {
            second: 0,
            minute: 0,
            hour: 0,
            day: 1,
            month: 1,
            year: 996,
            weekday: 1,
        }
    }
}

impl SrtcTime {
    /// The time for `seconds` since 1970-01-01 00:00:00 (UTC).
    pub fn from_unix_seconds(seconds: u64) -> Self {
        let days = (seconds / 86_400) as i64;
        let rest = seconds % 86_400;
        let (year, month, day) = civil_from_days(days);
        Self {
            second: (rest % 60) as u8,
            minute: (rest / 60 % 60) as u8,
            hour: (rest / 3600) as u8,
            day,
            month,
            year: (year - 1000).clamp(0, 4095) as u16,
            weekday: weekday_of_days(days),
        }
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The `(year, month, day)` of `days` since 1970-01-01 (Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// 0 = Sunday; 1970-01-01 was a Thursday.
fn weekday_of_days(days: i64) -> u8 {
    (days + 4).rem_euclid(7) as u8
}

fn is_leap_year(year: u16) -> bool {
    let year = u32::from(year) + 1000;
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(month: u8, year: u16) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl SrtcTime {
    /// Digit `index` (0-12) of the 13-digit timestamp, as the chip returns it.
    fn digit(&self, index: u8) -> u8 {
        match index {
            0 => self.second % 10,
            1 => self.second / 10,
            2 => self.minute % 10,
            3 => self.minute / 10,
            4 => self.hour % 10,
            5 => self.hour / 10,
            6 => self.day % 10,
            7 => self.day / 10,
            8 => self.month,
            9 => (self.year % 10) as u8,
            10 => (self.year / 10 % 10) as u8,
            11 => (self.year / 100) as u8,
            _ => self.weekday,
        }
    }

    fn set_digit(&mut self, index: u8, value: u8) {
        match index {
            0 => self.second = self.second / 10 * 10 + value,
            1 => self.second = value * 10 + self.second % 10,
            2 => self.minute = self.minute / 10 * 10 + value,
            3 => self.minute = value * 10 + self.minute % 10,
            4 => self.hour = self.hour / 10 * 10 + value,
            5 => self.hour = value * 10 + self.hour % 10,
            6 => self.day = self.day / 10 * 10 + value,
            7 => self.day = value * 10 + self.day % 10,
            8 => self.month = value,
            9 => self.year = self.year / 10 * 10 + u16::from(value),
            10 => self.year = self.year / 100 * 100 + u16::from(value) * 10 + self.year % 10,
            11 => self.year = u16::from(value) * 100 + self.year % 100,
            _ => self.weekday = value,
        }
    }

    fn calculated_weekday(&self) -> u8 {
        let days = days_from_civil(
            1000 + i64::from(self.year),
            i64::from(self.month.clamp(1, 12)),
            i64::from(self.day.clamp(1, 31)),
        );
        weekday_of_days(days)
    }

    fn tick_second(&mut self) {
        self.second += 1;
        if self.second < 60 {
            return;
        }
        self.second = 0;
        self.minute += 1;
        if self.minute < 60 {
            return;
        }
        self.minute = 0;
        self.hour += 1;
        if self.hour < 24 {
            return;
        }
        self.hour = 0;
        self.weekday = (self.weekday + 1) % 7;
        let days = days_in_month(self.month.clamp(1, 12), self.year);
        self.day += 1;
        if self.day <= days {
            return;
        }
        self.day = 1;
        self.month += 1;
        if self.month <= 12 {
            return;
        }
        self.month = 1;
        self.year = (self.year + 1) % 4096;
    }
}

/// The host's current time: UTC on native, the browser's local time on the web.
pub fn host_time() -> SrtcTime {
    #[cfg(target_arch = "wasm32")]
    {
        let now = js_sys::Date::new_0();
        let year = i64::from(now.get_full_year());
        let days = days_from_civil(
            year,
            i64::from(now.get_month()) + 1,
            i64::from(now.get_date()),
        );
        SrtcTime {
            second: now.get_seconds() as u8,
            minute: now.get_minutes() as u8,
            hour: now.get_hours() as u8,
            day: now.get_date() as u8,
            month: now.get_month() as u8 + 1,
            year: (year - 1000).clamp(0, 4095) as u16,
            weekday: weekday_of_days(days),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        SrtcTime::from_unix_seconds(seconds)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ready,
    Command,
    Read,
    Write,
}

/// Everything the chip holds, saved in save states.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SrtcState {
    mode: Mode,
    index: i8,
    time: SrtcTime,
    clocks: u32,
}

pub struct Srtc {
    state: SrtcState,
    clocks_per_second: u32,
}

impl Srtc {
    pub fn new(start: SrtcTime, region: SnesVideoRegion) -> Self {
        let clocks_per_second = match region {
            SnesVideoRegion::Ntsc => 21_477_272,
            SnesVideoRegion::Pal => 21_281_370,
        };
        Self {
            state: SrtcState {
                mode: Mode::Read,
                index: -1,
                time: start,
                clocks: 0,
            },
            clocks_per_second,
        }
    }

    /// Reads `$2800` (`addr & 1 == 0`) or `$2801` (write-only: returns `open_bus`).
    pub fn read(&mut self, addr: u32, open_bus: u8) -> u8 {
        let value = self.peek(addr, open_bus);
        if addr & 1 == 0 && self.state.mode == Mode::Read {
            self.state.index = match self.state.index {
                ..=-1 => 0,
                0..=12 => self.state.index + 1,
                _ => -1,
            };
        }
        value
    }

    /// What [`Self::read`] would return, without moving the read index.
    pub fn peek(&self, addr: u32, open_bus: u8) -> u8 {
        if addr & 1 != 0 {
            return open_bus;
        }
        if self.state.mode != Mode::Read {
            return 0;
        }
        match self.state.index {
            0..=12 => self.state.time.digit(self.state.index as u8),
            _ => 0x0F,
        }
    }

    pub fn write(&mut self, addr: u32, value: u8) {
        if addr & 1 == 0 {
            return;
        }
        let value = value & 0x0F;
        let state = &mut self.state;
        match value {
            0x0D => {
                state.mode = Mode::Read;
                state.index = -1;
            }
            0x0E => state.mode = Mode::Command,
            0x0F => {}
            _ if state.mode == Mode::Command => match value {
                0x00 => {
                    state.mode = Mode::Write;
                    state.index = 0;
                }
                0x04 => {
                    state.mode = Mode::Ready;
                    state.index = -1;
                    state.time = SrtcTime {
                        second: 0,
                        minute: 0,
                        hour: 0,
                        day: 0,
                        month: 0,
                        year: 0,
                        weekday: 0,
                    };
                }
                _ => state.mode = Mode::Ready,
            },
            _ if state.mode == Mode::Write && (0..12).contains(&state.index) => {
                state.time.set_digit(state.index as u8, value);
                state.index += 1;
                if state.index == 12 {
                    state.time.weekday = state.time.calculated_weekday();
                }
            }
            _ => {}
        }
    }

    pub fn tick_master_clock(&mut self) {
        self.state.clocks += 1;
        if self.state.clocks >= self.clocks_per_second {
            self.state.clocks = 0;
            self.state.time.tick_second();
        }
    }

    pub fn time(&self) -> SrtcTime {
        self.state.time
    }

    pub fn capture_state(&self) -> SrtcState {
        self.state.clone()
    }

    pub fn restore_state(&mut self, state: &SrtcState) {
        self.state = state.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip() -> Srtc {
        Srtc::new(SrtcTime::default(), SnesVideoRegion::Ntsc)
    }

    fn send(chip: &mut Srtc, nibbles: &[u8]) {
        for &n in nibbles {
            chip.write(0x2801, n);
        }
    }

    /// The fullsnes sequence setting 1998-03-27 14:25:36 (digits are low digit first).
    const SET_TIME: [u8; 12] = [6, 3, 5, 2, 4, 1, 7, 2, 3, 8, 9, 9];

    fn set_time(chip: &mut Srtc) {
        send(chip, &[0x0E, 0x04, 0x0D, 0x0E, 0x00]);
        send(chip, &SET_TIME);
        send(chip, &[0x0D]);
    }

    fn read_frame(chip: &mut Srtc) -> Vec<u8> {
        (0..15).map(|_| chip.read(0x2800, 0xF0) & 0x0F).collect()
    }

    #[test]
    fn set_time_sequence_reads_back_as_15_13_digits_and_15() {
        let mut chip = chip();
        set_time(&mut chip);
        // weekday: 1998-03-27 was a Friday (5)
        assert_eq!(
            read_frame(&mut chip),
            [15, 6, 3, 5, 2, 4, 1, 7, 2, 3, 8, 9, 9, 5, 15]
        );
        // and the cycle restarts
        assert_eq!(chip.read(0x2800, 0) & 0x0F, 15);
    }

    #[test]
    fn year_digits_are_year_lo_year_hi_then_century() {
        let mut chip = chip();
        set_time(&mut chip);
        assert_eq!(chip.time().year, 998);
        assert_eq!(chip.time().month, 3);
    }

    #[test]
    fn reads_return_zero_unless_in_read_mode() {
        let mut chip = chip();
        send(&mut chip, &[0x0E]);
        assert_eq!(chip.read(0x2800, 0xFF), 0);
        send(&mut chip, &[0x00]);
        assert_eq!(chip.read(0x2800, 0xFF), 0);
    }

    #[test]
    fn d_rewinds_the_read_index() {
        let mut chip = chip();
        set_time(&mut chip);
        for _ in 0..5 {
            chip.read(0x2800, 0);
        }
        send(&mut chip, &[0x0D]);
        assert_eq!(chip.read(0x2800, 0) & 0x0F, 15);
        assert_eq!(chip.read(0x2800, 0) & 0x0F, 6);
    }

    #[test]
    fn f_is_ignored_and_unknown_commands_go_idle() {
        let mut chip = chip();
        send(&mut chip, &[0x0E, 0x0F, 0x00]);
        assert_eq!(chip.read(0x2800, 0), 0); // still in write mode after the ignored $0F
        let mut other = self::chip();
        send(&mut other, &[0x0E, 0x07]);
        assert_eq!(other.read(0x2800, 0), 0); // idle
        send(&mut other, &[0x0D]);
        assert_eq!(other.read(0x2800, 0) & 0x0F, 15);
    }

    #[test]
    fn command_4_clears_the_time() {
        let mut chip = chip();
        send(&mut chip, &[0x0E, 0x04]);
        let t = chip.time();
        assert_eq!((t.day, t.month, t.year, t.hour), (0, 0, 0, 0));
    }

    #[test]
    fn write_only_port_reads_open_bus_and_peek_does_not_advance() {
        let mut chip = chip();
        set_time(&mut chip);
        assert_eq!(chip.read(0x2801, 0xA5), 0xA5);
        assert_eq!(chip.peek(0x2800, 0) & 0x0F, 15);
        assert_eq!(chip.peek(0x2800, 0) & 0x0F, 15);
        assert_eq!(chip.read(0x2800, 0) & 0x0F, 15);
        assert_eq!(chip.read(0x2800, 0) & 0x0F, 6);
    }

    #[test]
    fn one_second_of_master_clocks_advances_the_seconds() {
        let mut chip = chip();
        for _ in 0..21_477_272 - 1 {
            chip.tick_master_clock();
        }
        assert_eq!(chip.time().second, 0);
        chip.tick_master_clock();
        assert_eq!(chip.time().second, 1);
    }

    fn at(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Srtc {
        Srtc::new(
            SrtcTime {
                second,
                minute,
                hour,
                day,
                month,
                year,
                weekday: 0,
            },
            SnesVideoRegion::Ntsc,
        )
    }

    fn tick_one_second(chip: &mut Srtc) {
        for _ in 0..21_477_272 {
            chip.tick_master_clock();
        }
    }

    #[test]
    fn rolls_over_minute_hour_day_month_and_year() {
        let mut chip = at(999, 12, 31, 23, 59, 59);
        tick_one_second(&mut chip);
        let t = chip.time();
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute, t.second),
            (1000, 1, 1, 0, 0, 0)
        );
    }

    #[test]
    fn leap_years_follow_the_gregorian_rule() {
        let mut chip = at(1000, 2, 28, 23, 59, 59); // 2000 is a leap year
        tick_one_second(&mut chip);
        assert_eq!((chip.time().month, chip.time().day), (2, 29));
        let mut chip = at(900, 2, 28, 23, 59, 59); // 1900 is not
        tick_one_second(&mut chip);
        assert_eq!((chip.time().month, chip.time().day), (3, 1));
    }

    #[test]
    fn weekday_advances_with_the_day() {
        let mut chip = at(996, 1, 1, 23, 59, 59);
        let mut state = chip.capture_state();
        state.time.weekday = 6;
        chip.restore_state(&state);
        tick_one_second(&mut chip);
        assert_eq!(chip.time().weekday, 0);
    }

    #[test]
    fn from_unix_seconds_matches_known_dates() {
        let t = SrtcTime::from_unix_seconds(0);
        assert_eq!((t.year, t.month, t.day, t.weekday), (970, 1, 1, 4));
        let t = SrtcTime::from_unix_seconds(951_827_696); // 2000-02-29 12:34:56 UTC, a Tuesday
        assert_eq!(
            (
                t.year, t.month, t.day, t.hour, t.minute, t.second, t.weekday
            ),
            (1000, 2, 29, 12, 34, 56, 2)
        );
    }

    #[test]
    fn state_round_trips() {
        let mut chip = chip();
        set_time(&mut chip);
        chip.read(0x2800, 0);
        chip.read(0x2800, 0);
        let saved = chip.capture_state();
        let mut other = self::chip();
        other.restore_state(&saved);
        assert_eq!(other.capture_state(), saved);
        assert_eq!(other.read(0x2800, 0) & 0x0F, 3);
    }
}
