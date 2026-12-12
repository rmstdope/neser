//! The physical bus the VR4300 runs against.
//!
//! Addresses are 32-bit physical addresses, data is big-endian. The CPU translates virtual to
//! physical itself; the bus only knows the memory map. nr-qwhh.5 provides the console's real map;
//! until then the tests use [`crate::n64::test_system::RdramBus`].

/// A big-endian physical memory bus. Implementors provide the 32-bit accesses; the narrower and
/// wider ones default to compositions of them.
pub trait Bus {
    fn read32(&mut self, addr: u32) -> u32;
    fn write32(&mut self, addr: u32, value: u32);

    /// A word the data cache writes back to memory. The same as [`Bus::write32`] to memory; the
    /// CPU's instruction fetch tells the two apart (`cpu::cache::LoggedBus`).
    fn write32_writeback(&mut self, addr: u32, value: u32) {
        self.write32(addr, value);
    }

    /// The CPU has spent `cycles` before the access it makes next (a cache line fill), which the
    /// bus is told of again as part of the instruction's cycles when the instruction is over: a
    /// timed device sees the time as it is when the access reaches it (nr-99pa.10.3).
    fn elapse(&mut self, _cycles: u64) {}

    /// The cycles the CPU waits, past the instruction's own, for an uncached read of `size` bytes
    /// at `addr` (nr-99pa.10.4).
    fn read_wait(&mut self, _addr: u32, _size: u64) -> u64 {
        0
    }

    /// The cycles an uncached write to `addr` takes to leave the CPU's write buffer.
    fn write_drain(&mut self, _addr: u32) -> u64 {
        0
    }

    fn read8(&mut self, addr: u32) -> u8 {
        let word = self.read32(addr & !3);
        (word >> ((3 - (addr & 3)) * 8)) as u8
    }

    fn read16(&mut self, addr: u32) -> u16 {
        let word = self.read32(addr & !3);
        (word >> ((2 - (addr & 2)) * 8)) as u16
    }

    fn read64(&mut self, addr: u32) -> u64 {
        let hi = self.read32(addr & !7) as u64;
        let lo = self.read32((addr & !7) + 4) as u64;
        (hi << 32) | lo
    }

    fn write8(&mut self, addr: u32, value: u8) {
        let shift = (3 - (addr & 3)) * 8;
        let word = self.read32(addr & !3);
        self.write32(
            addr & !3,
            (word & !(0xFF << shift)) | ((value as u32) << shift),
        );
    }

    fn write16(&mut self, addr: u32, value: u16) {
        let shift = (2 - (addr & 2)) * 8;
        let word = self.read32(addr & !3);
        self.write32(
            addr & !3,
            (word & !(0xFFFF << shift)) | ((value as u32) << shift),
        );
    }

    /// SB: `register` is the whole source register. Memory takes the low byte; the RCP's register
    /// windows take the whole shifted word instead, so the register's upper bits reach them
    /// (n64brew `Memory map`, "Physical Memory Map accesses").
    fn store8(&mut self, addr: u32, register: u64) {
        self.write8(addr, register as u8);
    }

    /// SH, as [`Bus::store8`].
    fn store16(&mut self, addr: u32, register: u64) {
        self.write16(addr, register as u16);
    }

    fn write64(&mut self, addr: u32, value: u64) {
        self.write32(addr & !7, (value >> 32) as u32);
        self.write32((addr & !7) + 4, value as u32);
    }
}
