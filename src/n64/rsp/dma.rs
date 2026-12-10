//! The RSP's DMA engine: RDRAM <-> DMEM/IMEM, with the register file's double buffering.
//!
//! Specification: n64brew `Reality Signal Processor/Interface`, "DMA transfers". Transfers are
//! 8-byte aligned, linear in DMEM/IMEM (one bank, wrapping at 4 KiB) and strided in RDRAM
//! (`count` rows of `len` bytes, `skip` bytes between rows). All registers are double-buffered:
//! reads return the running (or last finished) transfer; writes are pending until a length
//! register starts the transfer, or queues it behind a running one.

/// One programmed transfer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Transfer {
    /// Bit 12 selects IMEM, bits 11..3 the address.
    pub spaddr: u32,
    pub ramaddr: u32,
    /// Raw length register: skip[31:20], count[19:12], len[11:0].
    pub len_reg: u32,
    /// RDRAM -> SP memory (SP_DMA_RDLEN) rather than the reverse.
    pub to_sp: bool,
}

impl Transfer {
    fn row_bytes(&self) -> u32 {
        (self.len_reg & 0xFF8) + 8
    }
    fn rows(&self) -> u32 {
        ((self.len_reg >> 12) & 0xFF) + 1
    }
    fn skip(&self) -> u32 {
        (self.len_reg >> 20) & 0xFF8
    }
    pub fn total_bytes(&self) -> u32 {
        self.row_bytes() * self.rows()
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Dma {
    /// What a write to SP_DMA_SPADDR / RAMADDR has latched, not yet in use.
    pub pending_spaddr: u32,
    pub pending_ramaddr: u32,
    /// The running transfer's registers (and the last finished one's), as reads see them.
    pub current: Transfer,
    /// A transfer waiting for the running one to end.
    queued: Option<Transfer>,
    /// CPU cycles until the running transfer ends; 0 when idle.
    busy_cycles: u64,
}

impl Dma {
    pub fn is_busy(&self) -> bool {
        self.busy_cycles > 0
    }
    pub fn is_full(&self) -> bool {
        self.queued.is_some()
    }

    /// SP_DMA_SPADDR / SP_DMA_RAMADDR reads: the running transfer's pointers.
    pub fn spaddr(&self) -> u32 {
        self.current.spaddr
    }
    pub fn ramaddr(&self) -> u32 {
        self.current.ramaddr
    }
    pub fn len_reg(&self) -> u32 {
        self.current.len_reg
    }

    /// A write to a length register: start the transfer, queue it, or drop it when one is queued
    /// already. Returns the transfer if it started (its data already moved).
    pub fn program(
        &mut self,
        len_reg: u32,
        to_sp: bool,
        sp: &mut [u8],
        rdram: &mut [u8],
    ) -> Option<Transfer> {
        let t = Transfer {
            spaddr: self.pending_spaddr,
            ramaddr: self.pending_ramaddr,
            len_reg,
            to_sp,
        };
        if self.is_busy() {
            if self.queued.is_none() {
                self.queued = Some(t);
            }
            None
        } else {
            self.start(t, sp, rdram);
            Some(t)
        }
    }

    fn start(&mut self, t: Transfer, sp: &mut [u8], rdram: &mut [u8]) {
        let mut end = t;
        copy(&t, sp, rdram, &mut end);
        self.current = end;
        // About 3.7 bytes per CPU cycle plus a small fixed overhead (n64brew).
        self.busy_cycles = 12 + (t.total_bytes() as u64 * 10).div_ceil(37);
    }

    /// Advances the engine; a queued transfer starts as the running one ends, and is returned.
    pub fn tick(&mut self, cycles: u64, sp: &mut [u8], rdram: &mut [u8]) -> Option<Transfer> {
        if self.busy_cycles == 0 {
            return None;
        }
        if cycles < self.busy_cycles {
            self.busy_cycles -= cycles;
            return None;
        }
        self.busy_cycles = 0;
        let t = self.queued.take()?;
        self.start(t, sp, rdram);
        Some(t)
    }
}

/// Moves the data and leaves in `end` the registers as they read afterwards: both pointers one
/// past the last byte moved, the length field 0xFF8, the row count 0, the skip unchanged.
fn copy(t: &Transfer, sp: &mut [u8], rdram: &mut [u8], end: &mut Transfer) {
    let bank = (t.spaddr & 0x1000) as usize;
    let mut sp_addr = (t.spaddr & 0xFF8) as usize;
    let mut ram = (t.ramaddr & 0x00FF_FFF8) as usize;
    for _ in 0..t.rows() {
        for _ in 0..t.row_bytes() {
            let s = bank + (sp_addr & 0xFFF);
            if let Some(r) = rdram.get_mut(ram) {
                if t.to_sp {
                    sp[s] = *r;
                } else {
                    *r = sp[s];
                }
            } else if t.to_sp {
                sp[s] = 0;
            }
            sp_addr += 1;
            ram += 1;
        }
        ram += t.skip() as usize;
    }
    end.spaddr = bank as u32 | (sp_addr as u32 & 0xFFF);
    end.ramaddr = (ram as u32) & 0x00FF_FFFF;
    end.len_reg = (t.len_reg & 0xFFF0_0000) | 0xFF8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dma(spaddr: u32, ramaddr: u32) -> Dma {
        Dma {
            pending_spaddr: spaddr,
            pending_ramaddr: ramaddr,
            ..Dma::default()
        }
    }

    fn mems() -> (Vec<u8>, Vec<u8>) {
        (vec![0; 0x2000], (0..=255u8).cycle().take(0x4000).collect())
    }

    #[test]
    fn a_linear_read_copies_whole_8_byte_words_and_leaves_the_pointers_past_the_end() {
        let (mut sp, mut ram) = mems();
        let mut d = dma(0x10, 0x100);
        d.program(0x0F, true, &mut sp, &mut ram); // 16 bytes
        assert_eq!(sp[0x10..0x20], ram[0x100..0x110]);
        assert_eq!(sp[0x0F], 0);
        assert_eq!(sp[0x20], 0);
        assert_eq!((d.spaddr(), d.ramaddr(), d.len_reg()), (0x20, 0x110, 0xFF8));
    }

    #[test]
    fn a_length_below_8_still_moves_8_bytes() {
        let (mut sp, mut ram) = mems();
        let mut d = Dma::default();
        d.program(0, true, &mut sp, &mut ram);
        assert_eq!(sp[..8], ram[..8]);
        assert_eq!(sp[8], 0);
    }

    #[test]
    fn rows_are_separated_by_skip_in_rdram_only() {
        let (mut sp, mut ram) = mems();
        let mut d = dma(0, 0x200);
        // 2 rows (count 1) of 8 bytes, skip 0x18.
        d.program((0x18 << 20) | (1 << 12) | 7, true, &mut sp, &mut ram);
        assert_eq!(sp[0..8], ram[0x200..0x208]);
        assert_eq!(sp[8..16], ram[0x220..0x228]);
        assert_eq!(
            d.len_reg(),
            (0x18 << 20) | 0xFF8,
            "count back to 0, skip kept"
        );
    }

    #[test]
    fn a_write_transfer_copies_sp_memory_to_rdram() {
        let (mut sp, mut ram) = mems();
        sp[0x1008..0x1010].copy_from_slice(&[9; 8]);
        let mut d = dma(0x1008, 0); // IMEM
        d.pending_ramaddr = 0x400;
        d.program(7, false, &mut sp, &mut ram);
        assert_eq!(ram[0x400..0x408], [9; 8]);
    }

    #[test]
    fn a_transfer_wraps_inside_its_bank() {
        let (mut sp, mut ram) = mems();
        let mut d = dma(0xFF8, 0);
        d.program(15, true, &mut sp, &mut ram);
        assert_eq!(sp[0xFF8..0x1000], ram[0..8]);
        assert_eq!(sp[0..8], ram[8..16], "wrapped to the start of DMEM");
        assert_eq!(sp[0x1000], 0, "never into IMEM");
    }

    #[test]
    fn a_second_transfer_queues_behind_the_running_one() {
        let (mut sp, mut ram) = mems();
        let mut d = dma(0, 0);
        d.program(7, true, &mut sp, &mut ram);
        assert!(d.is_busy() && !d.is_full());
        d.pending_ramaddr = 0x800;
        d.pending_spaddr = 0x100;
        d.program(7, true, &mut sp, &mut ram);
        assert!(d.is_full());
        assert_eq!(sp[0x100], 0, "not started yet");
        d.tick(1_000, &mut sp, &mut ram);
        assert_eq!(sp[0x100..0x108], ram[0x800..0x808]);
        assert!(!d.is_full());
        d.tick(1_000, &mut sp, &mut ram);
        assert!(!d.is_busy());
    }
}
