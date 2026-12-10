//! The parallel interface (PI): the cartridge bus, and its DMA from cartridge to RDRAM.
//!
//! Specification: n64brew `Parallel Interface`, registers at 0x04600000. A write to PI_WR_LEN
//! starts a cartridge-to-RDRAM transfer of `length + 1` bytes; PI_STATUS says it is busy, and on
//! completion sets its interrupt flag and MI's PI bit. Implemented: the transfer's blocks, the
//! misalignment and odd-length behaviour ([`plan_dma`]). A write to PI_RD_LEN starts the other
//! direction, RDRAM to the cartridge bus (the SRAM is the one device here that keeps what it is
//! sent), of `length + 1` bytes rounded up to whole 16-bit words. Each transfer is timed by the
//! domain its PI address falls in: domain 2 for 0x05000000..0x05FFFFFF and 0x08000000..0x0FFFFFFF
//! (the 64DD registers and the SRAM), domain 1 elsewhere (n64brew, "Domains").

const DRAM_ADDR: u32 = 0;
const CART_ADDR: u32 = 1;
const RD_LEN: u32 = 2;
const WR_LEN: u32 = 3;
const STATUS: u32 = 4;

pub const STATUS_DMA_BUSY: u32 = 1;
pub const STATUS_INTERRUPT: u32 = 1 << 3;

/// A DMA the PI is carrying out: where from, where to, how many bytes, and how long it still takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Transfer {
    pub cart_addr: u32,
    pub dram_addr: u32,
    pub length: u32,
    /// Whether the bytes go from RDRAM to the cartridge bus (PI_RD_LEN) rather than back.
    #[serde(default)]
    pub to_cart: bool,
    remaining_cycles: u64,
}

/// One write-back to RDRAM: `len` bytes from PI address `cart` to RDRAM offset `dram`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    pub dram: u32,
    pub cart: u32,
    pub len: u32,
}

/// Where a finished DMA's bytes go and where the address registers end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmaPlan {
    pub chunks: Vec<Chunk>,
    pub dram_end: u32,
    pub cart_end: u32,
}

/// How the PI moves `length` bytes (n64brew, "DMA Transfers", and the hardware observations of
/// nemu64-test "cart_memory"): blocks of at most 128 bytes through an internal buffer, none crossing
/// a 2 KiB RDRAM page. An odd block's last 16-bit PI word brings one byte more. The first block is
/// fetched into the buffer from the RDRAM address's misalignment `m` on and fits 128 - `m` bytes,
/// but the hardware counts its end from the buffer's start: it writes back `size - m` bytes, or
/// 128 - 2`m` when it fills the buffer, leaving a hole of `m` bytes before the block's end. The RDRAM
/// address is rounded up to 8 bytes after the first block and at the end. A first block cut short
/// inside its first 8-byte word (a destination within 8 bytes of its page's end) leaves the
/// misalignment to the next block, which then opens the hole.
pub fn plan_dma(dram_addr: u32, cart_addr: u32, length: u32) -> DmaPlan {
    let (mut dram, mut cart, mut left) = (dram_addr, cart_addr, length);
    // The misalignment the buffer still carries: it stays until a block fills the buffer, so a first
    // block cut short by the end of its page, within 8 bytes of it, leaves the next one to open the
    // hole (nemu64-test, "end of page"; "cross page" is a longer first block and has none).
    let mut pending = dram & 7;
    let mut first = true;
    let mut chunks = Vec::new();
    while left > 0 {
        let d = if first { dram & 7 } else { 0 };
        let page_left = 0x800 - (dram & 0x7FF);
        let cap = 128 - pending;
        let size = left.min(page_left).min(cap);
        let fetched = size + (size & 1);
        let carried = first || pending > 0;
        let full = pending + fetched >= 128;
        let (written, advance) = if !carried {
            (fetched, fetched)
        } else if full {
            (cap - d, size)
        } else if first {
            (size - d.min(size), size - d.min(size))
        } else {
            (fetched, fetched)
        };
        if written > 0 {
            chunks.push(Chunk {
                dram,
                cart,
                len: written,
            });
        }
        cart = cart.wrapping_add(fetched);
        dram = if carried {
            (dram + advance + 7) & !7
        } else {
            dram + advance
        };
        // A first block that leaves its first 8-byte word has used the misalignment up; one cut
        // short inside that word (a destination within 8 bytes of its page's end) has not.
        if full || d + size > 8 {
            pending = 0;
        }
        left -= size;
        first = false;
    }
    DmaPlan {
        chunks,
        // Whatever the last block was, the RDRAM address register ends rounded up to 8 bytes
        // (nemu64-test "small sizes").
        dram_end: (dram + 7) & !7,
        cart_end: cart,
    }
}

/// Whether a PI address is timed by domain 2: the 64DD registers and the SRAM (n64brew
/// `Parallel Interface`, "Domains"; the mapping is fixed in the PI).
pub fn in_domain_2(pi_addr: u32) -> bool {
    matches!(pi_addr, 0x0500_0000..=0x05FF_FFFF | 0x0800_0000..=0x0FFF_FFFF)
}

/// One bus domain's timing registers.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Domain {
    pub lat: u32,
    pub pwd: u32,
    pub pgs: u32,
    pub rls: u32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Pi {
    dram_addr: u32,
    cart_addr: u32,
    status_interrupt: bool,
    io_busy: bool,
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
                let busy = self.transfer.is_some() as u32 | (self.io_busy as u32) << 1;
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
            // RDRAM to the cartridge moves whole 16-bit words (ares `pi/dma.cpp`).
            RD_LEN => self.start(((value & 0x00FF_FFFF) | 1) + 1, true),
            WR_LEN => self.start((value & 0x00FF_FFFF) + 1, false),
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

    /// Starts a transfer of `length` bytes, to the cartridge bus or from it. Ignored while one runs.
    fn start(&mut self, length: u32, to_cart: bool) {
        if self.transfer.is_some() {
            return;
        }
        // The cost: the latch, then one pulse-and-release per 16-bit word, in RCP clocks (62.5 MHz),
        // scaled to CPU cycles (93.75 MHz), in the timing of the address's domain.
        let d = if in_domain_2(self.cart_addr) {
            self.dom2
        } else {
            self.dom1
        };
        let rcp = (d.lat + 1) + (length as u64 / 2) as u32 * (d.pwd + 1 + d.rls + 1);
        self.transfer = Some(Transfer {
            cart_addr: self.cart_addr,
            dram_addr: self.dram_addr,
            length,
            to_cart,
            remaining_cycles: (rcp as u64 * 3 / 2).max(1),
        });
    }

    /// Advances a running transfer by `cycles`; returns it when it finishes, with the interrupt
    /// flag set and the address registers moved past it. The caller performs the copy [`plan_dma`]
    /// describes.
    pub fn tick(&mut self, cycles: u64) -> Option<Transfer> {
        let t = self.transfer.as_mut()?;
        if cycles < t.remaining_cycles {
            t.remaining_cycles -= cycles;
            return None;
        }
        let done = self.transfer.take()?;
        if done.to_cart {
            self.cart_addr = done.cart_addr.wrapping_add(done.length);
            self.dram_addr = done.dram_addr.wrapping_add(done.length) & 0x00FF_FFFE;
        } else {
            let plan = plan_dma(done.dram_addr, done.cart_addr, done.length);
            self.cart_addr = plan.cart_end;
            self.dram_addr = plan.dram_end & 0x00FF_FFFE;
        }
        self.status_interrupt = true;
        Some(done)
    }

    /// CPU cycles until the running transfer completes; `u64::MAX` with none.
    pub fn cycles_to_event(&self) -> u64 {
        self.transfer
            .as_ref()
            .map_or(u64::MAX, |t| t.remaining_cycles)
    }

    /// Whether the PI is busy with a write to the cartridge bus (PI_STATUS bit 1).
    pub fn set_io_busy(&mut self, busy: bool) {
        self.io_busy = busy;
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
    fn rd_len_starts_a_transfer_to_the_cartridge_of_an_even_length() {
        let mut pi = Pi::new();
        pi.write(BASE, 0x200);
        pi.write(BASE + 4, 0x0800_0000);
        pi.write(BASE + 8, 4); // 5 bytes, taken as 6
        assert_eq!(pi.read(BASE + 0x10) & 1, 1);
        let t = run_to_end(&mut pi);
        assert!(t.to_cart);
        assert_eq!(
            (t.cart_addr, t.dram_addr, t.length),
            (0x0800_0000, 0x200, 6)
        );
        assert_eq!(pi.read(BASE + 0x10), STATUS_INTERRUPT);
        assert_eq!(pi.read(BASE), 0x206);
        assert_eq!(pi.read(BASE + 4), 0x0800_0006);
        pi.write(BASE + 12, 3);
        assert!(!run_to_end(&mut pi).to_cart, "WR_LEN reads the cartridge");
    }

    #[test]
    fn domain_2_addresses_take_domain_2_timing() {
        let cycles = |cart: u32| {
            let mut pi = Pi::new();
            pi.write(BASE + 0x24, 0xFF); // domain 2 LAT: slow
            pi.write(BASE + 4, cart);
            pi.write(BASE + 12, 1);
            pi.cycles_to_event()
        };
        assert!(cycles(0x0800_0000) > cycles(0x1000_0000));
        assert!(cycles(0x0500_0000) > cycles(0x1000_0000));
        assert_eq!(cycles(0x0600_0000), cycles(0x1000_0000));
    }

    fn written(dram: u32, len: u32) -> u32 {
        plan_dma(dram, 0, len).chunks.iter().map(|c| c.len).sum()
    }

    #[test]
    fn an_odd_length_writes_one_byte_more_from_127_and_from_129() {
        // Aligned RDRAM: n64brew's examples.
        for (len, moved) in [(125, 125), (126, 126), (127, 128), (129, 130), (131, 132)] {
            assert_eq!(written(0, len), moved, "length {len}");
        }
    }

    #[test]
    fn a_misaligned_first_block_fits_128_minus_the_misalignment() {
        let plan = plan_dma(6, 0, 1024);
        assert_eq!(
            plan.chunks[0],
            Chunk {
                dram: 6,
                cart: 0,
                // The block holds 122 bytes but writes back 128 - 2 * 6: a hole at its end.
                len: 116
            }
        );
        // The RDRAM address is realigned for the next block.
        assert_eq!(
            plan.chunks[1],
            Chunk {
                dram: 128,
                cart: 122,
                len: 128
            }
        );
    }

    #[test]
    fn a_misaligned_odd_first_block_reaching_the_buffer_end_writes_one_more() {
        // nemu64-test: misalignment 6 fills the first block at 122 bytes (121 round up to 122),
        // writes 116 of them; below that it writes `size - 6`.
        assert_eq!(plan_dma(6, 0, 121).chunks[0].len, 116);
        assert_eq!(plan_dma(6, 0, 119).chunks[0].len, 113);
        assert_eq!(plan_dma(6, 0, 6).chunks, vec![]);
    }

    #[test]
    fn a_first_block_cut_short_by_its_page_leaves_the_hole_to_the_next_full_block() {
        // nemu64-test "misaligned, end of page", misalignment 2 at 6 bytes before the page's end:
        // the first block writes 6 - 2 = 4 bytes, the next (page start) fits 126 and writes all of
        // them, a hole of 2 follows, and the data after lands 2 bytes lower.
        let plan = plan_dma(0x7FA, 0, 224);
        let lens: Vec<(u32, u32, u32)> = plan
            .chunks
            .iter()
            .map(|c| (c.dram, c.cart, c.len))
            .collect();
        assert_eq!(lens, vec![(0x7FA, 0, 4), (0x800, 6, 126), (0x880, 132, 92)]);
    }

    #[test]
    fn a_first_block_lost_whole_to_the_page_end_still_opens_the_hole_after_it() {
        // Misalignment 6, 2 bytes before the page's end: nothing of the first block is written.
        let plan = plan_dma(0x7FE, 0, 123);
        let lens: Vec<(u32, u32, u32)> = plan
            .chunks
            .iter()
            .map(|c| (c.dram, c.cart, c.len))
            .collect();
        assert_eq!(lens, vec![(0x800, 2, 122)]);
    }

    #[test]
    fn blocks_stop_at_the_end_of_a_2_kib_rdram_page() {
        let plan = plan_dma(0x7E0, 0, 64);
        assert_eq!(plan.chunks.len(), 2);
        assert_eq!(plan.chunks[0].len, 0x20);
        assert_eq!(plan.chunks[1].dram, 0x800);
    }

    #[test]
    fn the_registers_end_past_the_transfer_rounded_up() {
        let plan = plan_dma(0x100, 0x1000_1000, 64);
        assert_eq!((plan.dram_end, plan.cart_end), (0x140, 0x1000_1040));
        assert_eq!(plan_dma(0x100, 0x1000_1000, 5).cart_end, 0x1000_1006);
        assert_eq!(plan_dma(0, 0, 0x81).dram_end, 0x88);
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
    fn cycles_to_event_is_the_cycle_the_transfer_completes_on() {
        let mut pi = Pi::new();
        assert_eq!(pi.cycles_to_event(), u64::MAX);
        pi.write(BASE + 12, 0x7F);
        let due = pi.cycles_to_event();
        assert!(pi.tick(due - 1).is_none());
        assert_eq!(pi.cycles_to_event(), 1);
        assert!(pi.tick(1).is_some());
        assert_eq!(pi.cycles_to_event(), u64::MAX);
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
