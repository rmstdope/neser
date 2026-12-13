//! The audio interface (AI): plays 16-bit stereo samples DMA'd out of RDRAM.
//!
//! Specification: n64brew `Audio Interface`, registers at 0x04500000. A write to AI_LENGTH queues a
//! buffer; two can be queued (one playing, one waiting). The AI interrupt fires when a buffer
//! *starts* playing, so the CPU can queue the next while one plays. The DAC takes one stereo frame
//! per `DACRATE + 1` VI clocks; the samples it takes are collected for [`Ai::take_samples`].
//! Unmodelled: AI_BITRATE (accepted, no effect on what is played) and the COUNT, WC and BC clock read-backs of AI_STATUS.

use crate::n64::rdram::Rdram;

/// The NTSC video clock the DAC divides, in Hz (n64brew: DACRATE 1103 gives 44136 Hz).
pub const VI_CLOCK_NTSC: u64 = 48_681_812;
/// The VR4300 clock the RCP is stepped in, in Hz.
const CPU_CLOCK: u64 = 93_750_000;

const DRAM_ADDR: u32 = 0;
const LENGTH: u32 = 1;
const CONTROL: u32 = 2;
const STATUS: u32 = 3;
const DACRATE: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Buffer {
    addr: u32,
    len: u32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Ai {
    dram_addr: u32,
    dma_enable: bool,
    dac_rate: u32,
    current: Option<Buffer>,
    next: Option<Buffer>,
    /// CPU cycles accumulated, in units of 1/VI_CLOCK_NTSC cycle.
    phase: u64,
    /// An interrupt raised by a register write (a buffer starting at once), taken by the next tick.
    irq: bool,
    samples: Vec<(i16, i16)>,
}

impl Ai {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes of the current buffer still to play.
    fn remaining(&self) -> u32 {
        self.current.map_or(0, |b| b.len)
    }

    /// Reads the register at `addr` (mirrored every 0x20). The write-only ones read as AI_LENGTH.
    pub fn read(&self, addr: u32) -> u32 {
        match (addr >> 2) & 7 {
            // Bits 24 and 20 read as 1 in n64brew's register table (bit 25 mirrors AI_CONTROL).
            STATUS => {
                let full = self.next.is_some() as u32;
                let busy = self.current.is_some() as u32;
                full << 31 | busy << 30 | (self.dma_enable as u32) << 25 | 1 << 24 | 1 << 20 | full
            }
            _ => self.remaining(),
        }
    }

    /// Writes a register; returns whether the write acknowledged the AI interrupt.
    pub fn write(&mut self, addr: u32, value: u32) -> bool {
        match (addr >> 2) & 7 {
            DRAM_ADDR => self.dram_addr = value & 0x00FF_FFF8,
            LENGTH => self.queue(value & 0x3FFF8),
            CONTROL => self.dma_enable = value & 1 != 0,
            STATUS => return true,
            DACRATE => self.dac_rate = value & 0x3FFF,
            _ => {}
        }
        false
    }

    /// AI_LENGTH written: a zero length is ignored; the buffer starts at once if none plays, waits
    /// if one does, and is dropped if one already waits.
    fn queue(&mut self, len: u32) {
        if len == 0 {
            return;
        }
        let buffer = Buffer {
            addr: self.dram_addr,
            len,
        };
        if self.current.is_none() {
            self.current = Some(buffer);
            self.irq = true;
        } else if self.next.is_none() {
            self.next = Some(buffer);
        }
    }

    /// The RDRAM address the next frame comes from (the playing buffer's, advanced as it plays).
    pub fn current_address(&self) -> u32 {
        self.current.map_or(self.dram_addr, |b| b.addr)
    }

    /// The sample rate the DAC runs at, in Hz.
    pub fn sample_rate(&self) -> f64 {
        VI_CLOCK_NTSC as f64 / (self.dac_rate + 1) as f64
    }

    pub fn has_samples(&self) -> bool {
        !self.samples.is_empty()
    }

    /// A sample as if the DAC had played it, for tests that need some waiting.
    #[cfg(test)]
    pub(crate) fn push_sample(&mut self, sample: (i16, i16)) {
        self.samples.push(sample);
    }

    /// Hands over the stereo frames played since the last call.
    pub fn take_samples(&mut self) -> Vec<(i16, i16)> {
        std::mem::take(&mut self.samples)
    }

    /// How many CPU cycles until [`Self::tick`] next raises the interrupt or plays a frame;
    /// `u64::MAX` while nothing plays.
    pub fn cycles_to_event(&self) -> u64 {
        if self.irq {
            return 0;
        }
        if self.current.is_none() || !self.dma_enable {
            return u64::MAX;
        }
        let period = (self.dac_rate as u64 + 1) * CPU_CLOCK;
        period.saturating_sub(self.phase).div_ceil(VI_CLOCK_NTSC)
    }

    /// Advances the DAC by `cycles` CPU cycles, taking frames from `rdram`; returns whether the AI
    /// interrupt starts (a buffer began playing).
    pub fn tick(&mut self, cycles: u64, rdram: &Rdram) -> bool {
        let mut interrupt = std::mem::take(&mut self.irq);
        if self.current.is_none() || !self.dma_enable {
            self.phase = 0;
            return interrupt;
        }
        self.phase += cycles * VI_CLOCK_NTSC;
        let period = (self.dac_rate as u64 + 1) * CPU_CLOCK;
        while self.phase >= period {
            self.phase -= period;
            interrupt |= self.play_frame(rdram);
            if self.current.is_none() {
                self.phase = 0;
                break;
            }
        }
        interrupt
    }

    /// Plays one frame of the current buffer; moves on to the waiting one when it ends.
    fn play_frame(&mut self, rdram: &Rdram) -> bool {
        let Some(cur) = &mut self.current else {
            return false;
        };
        let at = (cur.addr & 0x00FF_FFFF) as usize;
        let word = |o: usize| rdram.get16(at + o).map_or(0, |half| half as i16);
        self.samples.push((word(0), word(2)));
        cur.addr = cur.addr.wrapping_add(4);
        cur.len -= 4;
        if cur.len > 0 {
            return false;
        }
        // A buffer that ends exactly on an 8 KiB page makes the next start 0x2000 further on
        // (n64brew, "Delayed-carry hardware bug").
        let carry = cur.addr & 0x1FFF == 0;
        self.current = self.next.take();
        if let Some(next) = &mut self.current {
            if carry {
                next.addr = next.addr.wrapping_add(0x2000) & 0x00FF_FFFF;
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPU_PER_SAMPLE_44100: u64 = 2127; // 93.75 MHz * 1104 / 48.681812 MHz = 2126.08, rounded up

    fn rdram() -> Rdram {
        Rdram::from((0..0x4000u32).map(|i| i as u8).collect::<Vec<u8>>())
    }

    fn started(addr: u32, len: u32) -> Ai {
        let mut ai = Ai::new();
        ai.write(0x10, 1103);
        ai.write(0x08, 1);
        ai.write(0x00, addr);
        ai.write(0x04, len);
        ai
    }

    #[test]
    fn address_and_length_drop_their_low_three_bits_and_reads_mirror_the_length() {
        let mut ai = Ai::new();
        ai.write(0x00, 0xFFFF_FFFF);
        ai.write(0x04, 0x1F);
        assert_eq!(ai.read(0x04), 0x18);
        assert_eq!(
            ai.read(0x00),
            0x18,
            "write-only registers read as the length"
        );
        assert_eq!(ai.read(0x14), 0x18);
    }

    #[test]
    fn the_sample_rate_is_the_video_clock_over_dacrate_plus_one() {
        let mut ai = Ai::new();
        // Krom writes (clock / 44100) - 1 = 1102 for "44100 Hz": the divisor is 1103, 44136 Hz.
        // (n64brew's example says 1103 gives 44136, but its text says one more, and the text and
        // Krom agree.)
        ai.write(0x10, 1102);
        assert_eq!(ai.sample_rate().round(), 44136.0);
    }

    #[test]
    fn status_shows_busy_full_and_enabled() {
        let mut ai = Ai::new();
        assert_eq!(ai.read(0x0C), 1 << 24 | 1 << 20);
        ai.write(0x08, 1);
        ai.write(0x04, 8);
        assert_eq!(ai.read(0x0C) & 0xC000_0001, 1 << 30);
        assert_eq!(ai.read(0x0C) >> 25 & 1, 1);
        ai.write(0x04, 8);
        assert_eq!(ai.read(0x0C) & 0xC000_0001, 0xC000_0001);
    }

    #[test]
    fn a_buffer_plays_one_frame_per_dac_period_with_its_content() {
        let ram = rdram();
        let mut ai = started(0x100, 16);
        assert!(ai.tick(0, &ram), "the interrupt fires as the buffer starts");
        assert!(!ai.tick(CPU_PER_SAMPLE_44100 * 2, &ram));
        let got = ai.take_samples();
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            (i16::from_be_bytes([0, 1]), i16::from_be_bytes([2, 3]))
        );
        assert_eq!(ai.read(0x04), 8, "AI_LENGTH reads the bytes left");
        ai.tick(CPU_PER_SAMPLE_44100 * 10, &ram);
        assert_eq!(
            ai.take_samples().len(),
            2,
            "then it stops: nothing is invented"
        );
        assert_eq!(ai.read(0x0C) >> 30 & 1, 0);
    }

    #[test]
    fn nothing_plays_while_dma_is_disabled() {
        let ram = rdram();
        let mut ai = started(0, 16);
        ai.write(0x08, 0);
        ai.tick(1_000_000, &ram);
        assert!(ai.take_samples().is_empty());
        ai.write(0x08, 1);
        ai.tick(1_000_000, &ram);
        assert_eq!(ai.take_samples().len(), 4);
    }

    #[test]
    fn the_waiting_buffer_starts_when_the_first_ends_and_interrupts_again() {
        let ram = rdram();
        let mut ai = started(0, 8);
        ai.write(0x00, 0x100);
        ai.write(0x04, 8);
        ai.write(0x00, 0x200);
        ai.write(0x04, 8); // a third: dropped
        assert!(ai.tick(0, &ram));
        assert!(ai.tick(CPU_PER_SAMPLE_44100 * 2, &ram), "the second starts");
        ai.tick(CPU_PER_SAMPLE_44100 * 10, &ram);
        let s = ai.take_samples();
        assert_eq!(s.len(), 4);
        assert_eq!(s[2].0, i16::from_be_bytes([0, 1]), "frame from 0x100");
        assert_eq!(ai.read(0x0C) >> 30 & 1, 0);
    }

    #[test]
    fn a_buffer_ending_on_an_8k_page_pushes_the_next_one_0x2000_on() {
        let mut ram = Rdram::new(0x6000);
        ram.copy_from_be(0, &rdram().be(0..0x4000));
        ram.set8(0x4000, 0x55); // where the next buffer is really read from
        let mut ai = started(0x1FF8, 8);
        ai.write(0x00, 0x2000);
        ai.write(0x04, 8);
        ai.tick(CPU_PER_SAMPLE_44100 * 4, &ram);
        let s = ai.take_samples();
        assert_eq!(s[2].0, 0x5500);
    }

    #[test]
    fn the_status_write_acknowledges_the_interrupt() {
        let mut ai = Ai::new();
        assert!(ai.write(0x0C, 0));
        assert!(!ai.write(0x10, 5));
    }

    #[test]
    fn a_zero_length_queues_nothing() {
        let mut ai = Ai::new();
        ai.write(0x04, 0);
        assert_eq!(ai.read(0x0C) >> 30 & 1, 0);
    }

    #[test]
    fn cycles_to_event_is_now_for_a_pending_interrupt_then_the_next_frame() {
        let ram = rdram();
        assert_eq!(Ai::new().cycles_to_event(), u64::MAX);
        let mut ai = started(0, 64);
        assert_eq!(ai.cycles_to_event(), 0);
        ai.tick(1, &ram);
        for _ in 0..5 {
            let due = ai.cycles_to_event();
            ai.take_samples();
            ai.tick(due - 1, &ram);
            assert!(ai.take_samples().is_empty());
            ai.tick(1, &ram);
            assert_eq!(ai.take_samples().len(), 1);
        }
    }
}
