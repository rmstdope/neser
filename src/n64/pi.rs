//! The parallel interface (PI): the cartridge bus, and its DMA from cartridge to RDRAM.
//!
//! Specification: n64brew `Parallel Interface`, registers at 0x04600000. A write to PI_WR_LEN
//! starts a cartridge-to-RDRAM transfer of `length + 1` bytes; PI_STATUS says it is busy, and on
//! completion sets its interrupt flag and MI's PI bit. Implemented: the aligned case (RDRAM address
//! on 8 bytes, even PI address) and the odd-length extra byte. Not modelled: the misaligned-RDRAM
//! block bug and PI_RD_LEN (RDRAM to cartridge), which no cartridge here can receive.

const DRAM_ADDR: u32 = 0;
const CART_ADDR: u32 = 1;
const RD_LEN: u32 = 2;
const WR_LEN: u32 = 3;
const STATUS: u32 = 4;

pub const STATUS_DMA_BUSY: u32 = 1;
pub const STATUS_INTERRUPT: u32 = 1 << 3;

/// A DMA the PI is carrying out: where from, where to, how many bytes, and how long it still takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub cart_addr: u32,
    pub dram_addr: u32,
    pub length: u32,
    remaining_cycles: u64,
}

/// One bus domain's timing registers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Domain {
    pub lat: u32,
    pub pwd: u32,
    pub pgs: u32,
    pub rls: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Pi {
    dram_addr: u32,
    cart_addr: u32,
    status_interrupt: bool,
    pub dom1: Domain,
    pub dom2: Domain,
    transfer: Option<Transfer>,
    /// What a register write asks of the system: a transfer that has just started and a clear of
    /// the interrupt flag are the bus's to act on.
    pending_clear: bool,
}

impl Pi {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&self, addr: u32) -> u32 {
        match (addr >> 2) & 0x1F {
            DRAM_ADDR => self.dram_addr,
            CART_ADDR => self.cart_addr,
            RD_LEN | WR_LEN => 0x7F,
            STATUS => {
                let busy = self.transfer.is_some() as u32;
                busy | if self.status_interrupt {
                    STATUS_INTERRUPT
                } else {
                    0
                }
            }
            5 => self.dom1.lat,
            6 => self.dom1.pwd,
            7 => self.dom1.pgs,
            8 => self.dom1.rls,
            9 => self.dom2.lat,
            10 => self.dom2.pwd,
            11 => self.dom2.pgs,
            12 => self.dom2.rls,
            _ => 0,
        }
    }

    /// Writes a register; returns whether the write asked to clear the PI interrupt (the caller
    /// lowers MI's PI bit too).
    pub fn write(&mut self, addr: u32, value: u32) -> bool {
        match (addr >> 2) & 0x1F {
            DRAM_ADDR => self.dram_addr = value & 0x00FF_FFFE,
            CART_ADDR => self.cart_addr = value & !1,
            WR_LEN => self.start(value & 0x00FF_FFFF),
            STATUS => {
                if value & 1 != 0 {
                    self.transfer = None;
                }
                if value & 2 != 0 {
                    self.status_interrupt = false;
                    self.pending_clear = true;
                }
            }
            5 => self.dom1.lat = value & 0xFF,
            6 => self.dom1.pwd = value & 0xFF,
            7 => self.dom1.pgs = value & 0xF,
            8 => self.dom1.rls = value & 3,
            9 => self.dom2.lat = value & 0xFF,
            10 => self.dom2.pwd = value & 0xFF,
            11 => self.dom2.pgs = value & 0xF,
            12 => self.dom2.rls = value & 3,
            _ => {}
        }
        std::mem::take(&mut self.pending_clear)
    }

    /// Starts a cartridge-to-RDRAM transfer of `len_minus_one + 1` bytes. An odd length of 127 or of
    /// 129 and more moves one byte more (n64brew, "Internal process"). Ignored while one runs.
    fn start(&mut self, len_minus_one: u32) {
        if self.transfer.is_some() {
            return;
        }
        let mut length = len_minus_one + 1;
        if length % 2 == 1 && (length == 127 || length >= 129) {
            length += 1;
        }
        // The cost: the latch, then one pulse-and-release per 16-bit word, in RCP clocks (62.5 MHz),
        // scaled to CPU cycles (93.75 MHz).
        let d = self.dom1;
        let rcp = (d.lat + 1) + (length as u64 / 2) as u32 * (d.pwd + 1 + d.rls + 1);
        self.transfer = Some(Transfer {
            cart_addr: self.cart_addr,
            dram_addr: self.dram_addr,
            length,
            remaining_cycles: (rcp as u64 * 3 / 2).max(1),
        });
    }

    /// Advances an running transfer by `cycles`; returns it when it finishes, after the registers
    /// have moved past it and the interrupt flag is set. The caller performs the copy.
    pub fn tick(&mut self, cycles: u64) -> Option<Transfer> {
        let t = self.transfer.as_mut()?;
        if cycles < t.remaining_cycles {
            t.remaining_cycles -= cycles;
            return None;
        }
        let done = self.transfer.take()?;
        self.cart_addr = done.cart_addr.wrapping_add(done.length).wrapping_add(1) & !1;
        self.dram_addr = (done.dram_addr + done.length + 7) & !7 & 0x00FF_FFFF;
        self.status_interrupt = true;
        Some(done)
    }

    pub fn busy(&self) -> bool {
        self.transfer.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x0460_0000;

    fn run_to_end(pi: &mut Pi) -> Transfer {
        for _ in 0..1_000_000 {
            if let Some(t) = pi.tick(1) {
                return t;
            }
        }
        panic!("the transfer never finished");
    }

    #[test]
    fn dram_and_cart_addresses_lose_bit_zero() {
        let mut pi = Pi::new();
        pi.write(BASE + DRAM_ADDR * 4, 0xFFFF_FFFF);
        pi.write(BASE + CART_ADDR * 4, 0x1000_0001);
        assert_eq!(pi.read(BASE), 0x00FF_FFFE);
        assert_eq!(pi.read(BASE + 4), 0x1000_0000);
    }

    #[test]
    fn writing_wr_len_starts_a_busy_transfer_that_reads_back_0x7f() {
        let mut pi = Pi::new();
        pi.write(BASE + 12, 0x7F);
        assert_eq!(pi.read(BASE + 0x10) & 1, 1);
        assert_eq!(pi.read(BASE + 12), 0x7F);
    }

    #[test]
    fn finishing_sets_the_interrupt_flag_and_clears_busy() {
        let mut pi = Pi::new();
        pi.write(BASE + 12, 0x7F);
        run_to_end(&mut pi);
        assert_eq!(pi.read(BASE + 0x10), STATUS_INTERRUPT);
    }

    #[test]
    fn writing_status_bit_1_clears_the_interrupt_and_says_so() {
        let mut pi = Pi::new();
        pi.write(BASE + 12, 7);
        run_to_end(&mut pi);
        assert!(pi.write(BASE + 0x10, 2));
        assert_eq!(pi.read(BASE + 0x10), 0);
    }

    #[test]
    fn writing_status_bit_0_stops_a_transfer() {
        let mut pi = Pi::new();
        pi.write(BASE + 12, 0xFFF);
        pi.write(BASE + 0x10, 1);
        assert!(!pi.busy());
        assert_eq!(pi.tick(1_000_000), None);
    }

    #[test]
    fn registers_advance_past_the_transfer() {
        let mut pi = Pi::new();
        pi.write(BASE, 0x100);
        pi.write(BASE + 4, 0x1000_1000);
        pi.write(BASE + 12, 0x3F); // 64 bytes
        let t = run_to_end(&mut pi);
        assert_eq!(
            (t.cart_addr, t.dram_addr, t.length),
            (0x1000_1000, 0x100, 64)
        );
        assert_eq!(pi.read(BASE), 0x140);
        assert_eq!(pi.read(BASE + 4), 0x1000_1040);
    }

    #[test]
    fn an_odd_length_moves_one_byte_more_from_127_and_from_129() {
        for (len, moved) in [(125, 125), (126, 126), (127, 128), (129, 130), (131, 132)] {
            let mut pi = Pi::new();
            pi.write(BASE + 12, len - 1);
            assert_eq!(run_to_end(&mut pi).length, moved, "length {len}");
        }
    }

    #[test]
    fn a_second_length_write_while_busy_is_ignored() {
        let mut pi = Pi::new();
        pi.write(BASE + 12, 7);
        pi.write(BASE + 12, 0xFF);
        assert_eq!(run_to_end(&mut pi).length, 8);
    }

    #[test]
    fn domain_one_timing_registers_hold_their_field_widths() {
        let mut pi = Pi::new();
        pi.write(BASE + 0x14, 0x1FF);
        pi.write(BASE + 0x1C, 0xFF);
        pi.write(BASE + 0x20, 0xFF);
        assert_eq!(pi.read(BASE + 0x14), 0xFF);
        assert_eq!(pi.read(BASE + 0x1C), 0xF);
        assert_eq!(pi.read(BASE + 0x20), 3);
    }

    #[test]
    fn a_longer_transfer_takes_longer() {
        let cycles = |len: u32| {
            let mut pi = Pi::new();
            pi.write(BASE + 12, len - 1);
            let mut n = 0;
            while pi.tick(1).is_none() {
                n += 1;
            }
            n
        };
        assert!(cycles(1024) > cycles(8));
    }
}
