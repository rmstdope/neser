//! How long the VR4300 waits on the bus for an uncached access (nr-99pa.10.4). n64brew says that
//! it waits and gives few figures, so most are hardware measurements: nemu64-test's `timing` set
//! and rasky's `n64-systembench` (whose figures include 2 cycles of its own). Every figure is a
//! whole instruction, its own issue cycle included, as those measure it.
//!
//! Not modelled: RDRAM rows and refresh, and what the RCP's own DMAs take of the bus.

use crate::n64::pi::Domain;

/// An RDRAM read of up to 32 bits (nemu64-test, "Load from uncached (with VI disabled)").
const RDRAM_READ: u64 = 32;
/// A 64-bit RDRAM read (n64-systembench "RDRAM U64R", 3 more than "U32R").
const RDRAM_READ_64: u64 = 35;
/// What a read of the 1 MiB bank the video interface shows costs on top while it is on
/// (nemu64-test, "Load from uncached (with VI enabled)": 36 against 32). No document says why.
const VI_BANK_EXTRA: u64 = 4;
/// A read of an RCP register, an RDRAM register or SP memory (n64-systembench "RCP I/O R", which
/// reads a VI register). n64brew `Memory map` says 5 or 6 cycles, which the measurement does not
/// bear out; no other region has been measured.
pub const RCP_READ: u64 = 22;
/// A read of PIF ROM or RAM over the serial bus: 1974 RCP cycles (n64-systembench "SI I/O R").
const PIF_READ: u64 = 2961;
/// The RCP cycles of a cartridge read on top of the domain's own, which make 144 with a retail
/// header's timing (n64-systembench "PI I/O R").
const PI_READ_OVERHEAD_RCP: u64 = 33;
/// The same for the time a cartridge write keeps the PI busy, which makes 134 (n64-systembench
/// "PI I/O W"). A domain with every timing register 0 stays busy long enough for the CPU to see
/// it, as nemu64-test's "cart-writing: check PI.STATUS IOBUSY" expects of one.
const PI_WRITE_OVERHEAD_RCP: u64 = 23;

/// CPU cycles an RDRAM write takes to leave the write buffer: n64brew `MIPS Interface` measures
/// 1 MiB of 64-bit uncached stores at 25.7 ms, 18.4 cycles each.
const RDRAM_WRITE_DRAIN: u64 = 18;
/// CPU cycles any other write takes to leave it. Not measured: an estimate of 5 RCP cycles.
const RCP_WRITE_DRAIN: u64 = 8;

/// Where the RDRAM registers start: below is RDRAM.
const RDRAM_REGISTERS: u32 = 0x03F0_0000;

/// An RDRAM read of `size` bytes, `vi_bank` when the video interface shows a picture from the
/// same bank. The extra for that bank was measured on a 32-bit read only; a 64-bit one is assumed
/// to pay it too.
pub fn rdram_read(size: u64, vi_bank: bool) -> u64 {
    let read = if size == 8 { RDRAM_READ_64 } else { RDRAM_READ };
    read + if vi_bank { VI_BANK_EXTRA } else { 0 }
}

/// The RCP cycles a word on the cartridge bus behind `domain` takes: the address's latency, then
/// two halfwords, each a pulse and a release (n64brew `Parallel Interface`).
fn cartridge_word(domain: Domain) -> u64 {
    let halfword = u64::from(domain.pwd) + 1 + u64::from(domain.rls) + 1;
    u64::from(domain.lat) + 1 + 2 * halfword
}

/// A cartridge-bus read, in CPU cycles.
pub fn cartridge_read(domain: Domain) -> u64 {
    (cartridge_word(domain) + PI_READ_OVERHEAD_RCP) * 3 / 2
}

/// How long a cartridge-bus write keeps the PI busy, in CPU cycles.
pub fn cartridge_write_busy(domain: Domain) -> u64 {
    (cartridge_word(domain) + PI_WRITE_OVERHEAD_RCP) * 3 / 2
}

/// A read of physical `address` anywhere else.
pub fn register_read(address: u32) -> u64 {
    match address {
        0x1FC0_0000..=0x1FCF_FFFF => PIF_READ,
        RDRAM_REGISTERS..=0x04FF_FFFF => RCP_READ,
        // Nothing answers: the console would hang.
        _ => 1,
    }
}

/// CPU cycles a write to physical `address` takes to leave the write buffer.
pub fn write_drain(address: u32) -> u64 {
    if address < RDRAM_REGISTERS {
        RDRAM_WRITE_DRAIN
    } else {
        RCP_WRITE_DRAIN
    }
}
