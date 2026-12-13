//! The VR4300's caches and the CACHE instruction (nr-qwhh.13).
//!
//! The instruction cache is 16 KiB of 32-byte lines and the data cache 8 KiB of 16-byte lines,
//! both direct mapped and indexed by virtual address (instruction bits 13:5, data bits 12:4); a
//! line's tag is the physical address >> 12. The data cache is write-back and write-allocate.
//! Nothing keeps RAM and the caches coherent but the program: a store through an uncached address
//! is not seen by a cached load of the line until CACHE invalidates it, and a cached store reaches
//! RAM only when its line is written back. The dirty flag is set only by a store and cleared only by
//! a fill or a hit write back: invalidating, or CACHE store tag, leave it as it was, so a dirty line
//! made invalid and valid again by hand is still written back (nr-tdsc). Timing and parity are not
//! modelled; the cycles of a fill and of a write-back caused by an access are (nr-99pa.10.3).
//!
//! The one pipeline effect that is: the instruction fetch runs ahead of the stores before it. A line
//! fill therefore does not see an uncached store of the last 3 instructions or a write back of the
//! last 2 (`RecentWrites`), and a CACHE invalidate does not stop the next fetch from the line
//! (nemu64-test, "icache: Self-modifying code within basic block").

use super::decode::Decoded;
use super::{Exception, Vr4300};
use crate::n64::bus::Bus;

const LINES: usize = 512;

/// CPU cycles a line costs over RDRAM, each way: an instruction line fill, a data line fill and a
/// data line's write-back. The specification gives no figure. nemu64-test ("Timing: Load Miss",
/// measured on a console) has a data load that misses take a median of 41 to 43 cycles in all, one
/// of them the load's own, with an average above that of 42: a fill is 41, and `SLOW_FILLS` in
/// every `SLOW_FILL_CYCLE` take a cycle more, a deterministic stand-in for the RDRAM refresh and
/// the VI reads that hold a fill up now and then on the console. An instruction line is ares's 48
/// (`ICache::Line::fill`), which no test measures.
const I_LINE_CYCLES: u64 = 48;
const D_LINE_CYCLES: u64 = 41;
const SLOW_FILL_CYCLE: u8 = 5;
const SLOW_FILLS: u8 = 2;

/// Instructions an uncached store, and one that writes a data cache line back, stay invisible to
/// an instruction fetch, and one that the CACHE invalidate of an instruction line does not reach.
const UNCACHED_STORE_DELAY: u64 = 3;
const WRITE_BACK_DELAY: u64 = 2;
const INVALIDATE_DELAY: u64 = 2;
/// Memory below this is RDRAM, where a read has no side effects.
const RDRAM_END: u32 = 0x0080_0000;
const LOG: usize = 16;

#[derive(Debug, Clone, Copy, Default)]
struct LateWrite {
    addr: u32,
    old: u32,
    /// The instruction count when it was stored, and how many instructions it stays invisible.
    stamp: u64,
    delay: u64,
    seq: u64,
}

/// The RDRAM words the last few instructions stored, with what they held before.
#[derive(Debug, Clone, Default)]
pub struct RecentWrites {
    entries: [LateWrite; LOG],
    next: usize,
    seq: u64,
}

impl RecentWrites {
    fn note(&mut self, addr: u32, old: u32, now: u64, delay: u64) {
        self.seq += 1;
        self.entries[self.next] = LateWrite {
            addr,
            old,
            stamp: now,
            delay,
            seq: self.seq,
        };
        self.next = (self.next + 1) % LOG;
    }

    /// The word at `addr` as an instruction fetch at instruction `now` sees it, when a store has
    /// not reached it yet: what it held before the oldest such store.
    fn as_fetched(&self, addr: u32, now: u64) -> Option<u32> {
        self.entries
            .iter()
            .filter(|e| e.addr == addr && e.delay > now.wrapping_sub(e.stamp) && e.stamp <= now)
            .min_by_key(|e| e.seq)
            .map(|e| e.old)
    }
}

/// The bus for one instruction's execution: every access goes to `bus`, and each RDRAM store is
/// noted in `log` for the instruction fetches that follow it.
pub struct LoggedBus<'a, B: Bus> {
    pub bus: &'a mut B,
    pub log: &'a mut RecentWrites,
    pub now: u64,
}

impl<B: Bus> LoggedBus<'_, B> {
    fn note(&mut self, addr: u32, words: u32, delay: u64) {
        for n in 0..words {
            let a = addr + 4 * n;
            if a < RDRAM_END {
                let old = self.bus.read32(a);
                self.log.note(a, old, self.now, delay);
            }
        }
    }
}

impl<B: Bus> Bus for LoggedBus<'_, B> {
    fn elapse(&mut self, cycles: u64) {
        self.bus.elapse(cycles);
    }
    fn read_wait(&mut self, addr: u32, size: u64) -> u64 {
        self.bus.read_wait(addr, size)
    }
    fn write_drain(&mut self, addr: u32) -> u64 {
        self.bus.write_drain(addr)
    }
    fn read32(&mut self, addr: u32) -> u32 {
        self.bus.read32(addr)
    }
    fn read16(&mut self, addr: u32) -> u16 {
        self.bus.read16(addr)
    }
    fn read8(&mut self, addr: u32) -> u8 {
        self.bus.read8(addr)
    }
    fn read64(&mut self, addr: u32) -> u64 {
        self.bus.read64(addr)
    }
    fn write32(&mut self, addr: u32, value: u32) {
        self.note(addr & !3, 1, UNCACHED_STORE_DELAY);
        self.bus.write32(addr, value);
    }
    fn write32_writeback(&mut self, addr: u32, value: u32) {
        self.note(addr & !3, 1, WRITE_BACK_DELAY);
        self.bus.write32(addr, value);
    }
    fn write16(&mut self, addr: u32, value: u16) {
        self.note(addr & !3, 1, UNCACHED_STORE_DELAY);
        self.bus.write16(addr, value);
    }
    fn write8(&mut self, addr: u32, value: u8) {
        self.note(addr & !3, 1, UNCACHED_STORE_DELAY);
        self.bus.write8(addr, value);
    }
    fn write64(&mut self, addr: u32, value: u64) {
        self.note(addr & !7, 2, UNCACHED_STORE_DELAY);
        self.bus.write64(addr, value);
    }
    fn store8(&mut self, addr: u32, register: u64) {
        self.note(addr & !3, 1, UNCACHED_STORE_DELAY);
        self.bus.store8(addr, register);
    }
    fn store16(&mut self, addr: u32, register: u64) {
        self.note(addr & !3, 1, UNCACHED_STORE_DELAY);
        self.bus.store16(addr, register);
    }
}

/// An instruction line, each of its words held decoded (nr-99pa.14). It saves as the words
/// alone, and is decoded again when a state is loaded.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(into = "SavedILine", from = "SavedILine")]
pub(super) struct ILine {
    valid: bool,
    tag: u32,
    words: [Decoded; 8],
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedILine {
    valid: bool,
    tag: u32,
    data: [u32; 8],
}

impl From<ILine> for SavedILine {
    fn from(line: ILine) -> Self {
        Self {
            valid: line.valid,
            tag: line.tag,
            data: line.words.map(Decoded::word),
        }
    }
}

impl From<SavedILine> for ILine {
    fn from(saved: SavedILine) -> Self {
        Self {
            valid: saved.valid,
            tag: saved.tag,
            words: saved.data.map(Decoded::new),
        }
    }
}

#[cfg(test)]
impl ILine {
    pub(super) fn holding(valid: bool, tag: u32, data: [u32; 8]) -> Self {
        SavedILine { valid, tag, data }.into()
    }

    pub(super) fn entry(&self, n: usize) -> Decoded {
        self.words[n]
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct DLine {
    valid: bool,
    dirty: bool,
    tag: u32,
    data: [u32; 4],
}

/// The line index of an access: the page-offset bits come from the physical address (equal to the
/// virtual ones), the bits above from the virtual address, which is what makes two mappings of
/// one page alias.
fn index(vaddr: u64, paddr: u32, shift: u32, mask: u32) -> usize {
    ((((paddr & 0xFFF) | (vaddr as u32 & 0x3000)) >> shift) & mask) as usize
}

fn dindex(vaddr: u64, paddr: u32) -> usize {
    index(vaddr, paddr, 4, 0x1FF)
}

fn iindex(vaddr: u64, paddr: u32) -> usize {
    index(vaddr, paddr, 5, 0x1FF)
}

/// The physical address of the line at `index` holding `tag`.
fn line_address(tag: u32, index: usize, shift: u32) -> u32 {
    (tag << 12) | (((index as u32) << shift) & 0xFFF)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ICache {
    lines: Vec<ILine>,
    /// Cycles the fills since the last `take_penalty` cost.
    #[serde(skip)]
    penalty: u64,
    /// The line the last CACHE invalidate took away: its index, tag and the instruction count.
    #[serde(skip)]
    invalidated: Option<(usize, u32, u64)>,
}

impl ICache {
    pub(super) fn is_whole(&self) -> bool {
        self.lines.len() == LINES
    }

    pub fn new() -> Self {
        Self {
            lines: vec![ILine::default(); LINES],
            penalty: 0,
            invalidated: None,
        }
    }

    /// The cycles the fetches since the last call spent filling lines.
    #[inline]
    pub(super) fn take_penalty(&mut self) -> u64 {
        std::mem::take(&mut self.penalty)
    }

    pub(super) fn forget_invalidate(&mut self) {
        self.invalidated = None;
    }

    fn fill(
        &mut self,
        bus: &mut impl Bus,
        index: usize,
        paddr: u32,
        log: Option<&RecentWrites>,
        now: u64,
    ) {
        let base = paddr & !0x1F;
        let line = &mut self.lines[index];
        for (n, entry) in line.words.iter_mut().enumerate() {
            let addr = base + 4 * n as u32;
            let mut word = bus.read32(addr);
            if let Some(old) = log.and_then(|l| l.as_fetched(addr, now)) {
                word = old;
            }
            *entry = Decoded::new(word);
        }
        line.tag = paddr >> 12;
        line.valid = true;
    }

    /// The line holding the instruction at `paddr`, if one does: its index, for [`Self::entry`].
    #[inline]
    pub(super) fn hit(&self, vaddr: u64, paddr: u32) -> Option<usize> {
        let index = iindex(vaddr, paddr);
        let line = &self.lines[index];
        (line.valid && line.tag == paddr >> 12).then_some(index)
    }

    /// Word `word` (0..8) of line `line`.
    #[inline]
    pub(super) fn entry(&self, line: usize, word: usize) -> Decoded {
        self.lines[line].words[word]
    }

    /// The instruction at `paddr`, filling the line on a miss.
    #[inline]
    pub(super) fn fetch(
        &mut self,
        bus: &mut impl Bus,
        vaddr: u64,
        paddr: u32,
        log: Option<&RecentWrites>,
        now: u64,
    ) -> Decoded {
        let index = iindex(vaddr, paddr);
        let line = &self.lines[index];
        if !(line.valid && line.tag == paddr >> 12) {
            self.miss(bus, index, paddr, log, now);
        }
        self.lines[index].words[((paddr >> 2) & 7) as usize]
    }

    /// Fills the line the fetch missed, unless it is one to be fetched from all the same.
    #[cold]
    fn miss(
        &mut self,
        bus: &mut impl Bus,
        index: usize,
        paddr: u32,
        log: Option<&RecentWrites>,
        now: u64,
    ) {
        // A line a CACHE invalidate has only just reached is still fetched from.
        let stale = matches!(self.invalidated, Some((i, tag, at))
            if i == index && tag == paddr >> 12 && now.wrapping_sub(at) < INVALIDATE_DELAY);
        if !stale {
            self.penalty += I_LINE_CYCLES;
            self.fill(bus, index, paddr, log, now);
        }
    }
}

impl Default for ICache {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DCache {
    lines: Vec<DLine>,
    /// Data line fills so far, modulo `SLOW_FILL_CYCLE`.
    #[serde(default)]
    fills: u8,
    /// Cycles the fills and write-backs since the last `take_penalty` cost.
    #[serde(skip)]
    penalty: u64,
}

impl DCache {
    pub(super) fn is_whole(&self) -> bool {
        self.lines.len() == LINES
    }

    pub fn new() -> Self {
        Self {
            lines: vec![DLine::default(); LINES],
            fills: 0,
            penalty: 0,
        }
    }

    /// The cycles the accesses since the last call spent on fills and write-backs.
    #[inline]
    pub(super) fn take_penalty(&mut self) -> u64 {
        std::mem::take(&mut self.penalty)
    }

    fn hits(&self, index: usize, paddr: u32) -> bool {
        let line = &self.lines[index];
        line.valid && line.tag == paddr >> 12
    }

    /// Writes the line out if it is valid and dirty, leaving the dirty flag as it was.
    fn flush(&mut self, bus: &mut impl Bus, index: usize) {
        let line = &self.lines[index];
        if line.valid && line.dirty {
            let base = line_address(line.tag, index, 4);
            for (n, word) in line.data.iter().enumerate() {
                bus.write32_writeback(base + 4 * n as u32, *word);
            }
        }
    }

    /// Writes the line back if it is valid and dirty, and marks it clean.
    fn write_back(&mut self, bus: &mut impl Bus, index: usize) {
        self.flush(bus, index);
        self.lines[index].dirty = false;
    }

    /// Makes the line for `paddr` the one at `index`: writes the victim back, then loads it (or,
    /// for create dirty exclusive, leaves the data as it was). The new line is clean.
    fn allocate(&mut self, bus: &mut impl Bus, index: usize, paddr: u32, load: bool) {
        if self.lines[index].valid && self.lines[index].dirty {
            self.penalty += D_LINE_CYCLES;
        }
        self.write_back(bus, index);
        let base = paddr & !0xF;
        let line = &mut self.lines[index];
        if load {
            self.fills = (self.fills + 1) % SLOW_FILL_CYCLE;
            self.penalty += D_LINE_CYCLES + u64::from(self.fills >= SLOW_FILL_CYCLE - SLOW_FILLS);
            for (n, word) in line.data.iter_mut().enumerate() {
                *word = bus.read32(base + 4 * n as u32);
            }
        }
        line.tag = paddr >> 12;
        line.valid = true;
        line.dirty = false;
    }
}

/// The bus as a cached load or store sees it: through the data cache.
pub struct CachedData<'a, B: Bus> {
    cache: &'a mut DCache,
    bus: &'a mut B,
    vaddr: u64,
}

impl<'a, B: Bus> CachedData<'a, B> {
    pub fn new(cache: &'a mut DCache, bus: &'a mut B, vaddr: u64) -> Self {
        Self { cache, bus, vaddr }
    }

    fn line(&mut self, addr: u32) -> usize {
        let index = dindex(self.vaddr, addr);
        if !self.cache.hits(index, addr) {
            self.cache.allocate(self.bus, index, addr, true);
        }
        index
    }
}

impl<B: Bus> Bus for CachedData<'_, B> {
    fn read32(&mut self, addr: u32) -> u32 {
        let index = self.line(addr);
        self.cache.lines[index].data[((addr >> 2) & 3) as usize]
    }

    fn write32(&mut self, addr: u32, value: u32) {
        let index = self.line(addr);
        let line = &mut self.cache.lines[index];
        line.data[((addr >> 2) & 3) as usize] = value;
        line.dirty = true;
    }
}

/// The bus as a load or store sees it: through the data cache when `CACHED`, and else as it is.
/// It borrows the cache and the bus apart, so neither has to leave the CPU for an access.
pub(super) struct DataPort<'a, B: Bus, const CACHED: bool> {
    cache: &'a mut DCache,
    bus: &'a mut B,
    vaddr: u64,
}

impl<'a, B: Bus, const CACHED: bool> DataPort<'a, B, CACHED> {
    #[inline(always)]
    pub(super) fn new(cache: &'a mut DCache, bus: &'a mut B, vaddr: u64) -> Self {
        Self { cache, bus, vaddr }
    }

    #[inline(always)]
    fn cached(&mut self) -> CachedData<'_, B> {
        CachedData::new(self.cache, self.bus, self.vaddr)
    }
}

macro_rules! port {
    ($($name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)?;)*) => {
        impl<B: Bus, const CACHED: bool> Bus for DataPort<'_, B, CACHED> {
            $(
                #[inline(always)]
                fn $name(&mut self, $($arg: $type),*) $(-> $out)? {
                    if CACHED {
                        self.cached().$name($($arg),*)
                    } else {
                        self.bus.$name($($arg),*)
                    }
                }
            )*
        }
    };
}

port! {
    read8(addr: u32) -> u8;
    read16(addr: u32) -> u16;
    read32(addr: u32) -> u32;
    read64(addr: u32) -> u64;
    write32(addr: u32, value: u32);
    write64(addr: u32, value: u64);
    store8(addr: u32, register: u64);
    store16(addr: u32, register: u64);
}

// CACHE operations: the instruction's rt field is `operation << 2 | cache`, cache 0 the
// instruction cache and 1 the data cache.
const I_INDEX_INVALIDATE: u32 = 0;
const D_INDEX_WRITEBACK_INVALIDATE: u32 = 1;
const I_INDEX_LOAD_TAG: u32 = 4;
const D_INDEX_LOAD_TAG: u32 = 5;
const I_INDEX_STORE_TAG: u32 = 8;
const D_INDEX_STORE_TAG: u32 = 9;
const D_CREATE_DIRTY_EXCLUSIVE: u32 = 13;
const I_HIT_INVALIDATE: u32 = 16;
const D_HIT_INVALIDATE: u32 = 17;
const I_FILL: u32 = 20;
const D_HIT_WRITEBACK_INVALIDATE: u32 = 21;
const I_HIT_WRITEBACK: u32 = 24;
const D_HIT_WRITEBACK: u32 = 25;

/// TagLo: the physical address >> 12 at bits 27:8, the line's state at 7:6.
fn tag_lo(tag: u32, state: u32) -> u32 {
    ((tag & 0xF_FFFF) << 8) | (state << 6)
}

impl Vr4300 {
    /// Writes every dirty data line back and invalidates both caches: what a boot loader does
    /// (libdragon's IPL3 `cop0_clear_cache`) before it hands the machine to a program.
    pub fn flush_caches(&mut self, bus: &mut impl Bus) {
        for index in 0..LINES {
            self.dcache.write_back(bus, index);
            self.dcache.lines[index].valid = false;
            self.icache.lines[index].valid = false;
        }
    }

    /// CACHE `op` on `vaddr`. Index operations use only the address's index bits; the others
    /// translate it first, so they can raise TLB exceptions.
    pub(super) fn cache_op(
        &mut self,
        op: u32,
        vaddr: u64,
        bus: &mut impl Bus,
    ) -> Result<(), Exception> {
        if vaddr & 3 != 0 {
            return Err(Exception::AddressError {
                vaddr,
                store: false,
            });
        }
        let index_only = matches!(
            op,
            I_INDEX_INVALIDATE
                | D_INDEX_WRITEBACK_INVALIDATE
                | I_INDEX_LOAD_TAG
                | D_INDEX_LOAD_TAG
                | I_INDEX_STORE_TAG
                | D_INDEX_STORE_TAG
        );
        // For an index operation the physical address only supplies the index bits.
        let paddr = if index_only {
            vaddr as u32 & 0x1FFF_FFFF
        } else {
            self.translate(vaddr, false)?.0
        };
        let (di, ii) = (dindex(vaddr, paddr), iindex(vaddr, paddr));
        match op {
            I_INDEX_INVALIDATE => {
                // The line takes the operand's tag, valid or not (nemu64-test).
                let line = &mut self.icache.lines[ii];
                if line.valid {
                    self.icache.invalidated = Some((ii, line.tag, self.instr_count));
                }
                line.tag = paddr >> 12;
                line.valid = false;
            }
            I_INDEX_LOAD_TAG => {
                let line = &self.icache.lines[ii];
                let state = if line.valid { 2 } else { 0 };
                self.cp0.set_tag_lo(tag_lo(line.tag, state));
            }
            I_INDEX_STORE_TAG => {
                let t = self.cp0.tag_lo();
                let line = &mut self.icache.lines[ii];
                line.tag = (t >> 8) & 0xF_FFFF;
                line.valid = (t >> 6) & 2 != 0;
            }
            I_HIT_INVALIDATE | I_HIT_WRITEBACK => {
                let line = &mut self.icache.lines[ii];
                if line.valid && line.tag == paddr >> 12 {
                    if op == I_HIT_INVALIDATE {
                        self.icache.invalidated = Some((ii, line.tag, self.instr_count));
                        line.valid = false;
                    } else {
                        let base = line_address(line.tag, ii, 5);
                        for (n, entry) in line.words.iter().enumerate() {
                            bus.write32(base + 4 * n as u32, entry.word());
                        }
                    }
                }
            }
            I_FILL => self.icache.fill(bus, ii, paddr, None, 0),
            D_INDEX_WRITEBACK_INVALIDATE => {
                // Writes a dirty line out but does not clean it: the dirty flag survives while
                // the line is invalid. A valid line takes the operand's tag; an invalid one keeps
                // its own.
                self.dcache.flush(bus, di);
                let line = &mut self.dcache.lines[di];
                if line.valid {
                    line.tag = paddr >> 12;
                }
                line.valid = false;
            }
            D_INDEX_LOAD_TAG => {
                // 6 cycles in all (nemu64-test, `Timing: CPU register dependency`); no test
                // measures the other operations, which take one.
                self.cycles += 6 - 1;
                let line = &self.dcache.lines[di];
                let state = if line.valid { 3 } else { 0 };
                self.cp0.set_tag_lo(tag_lo(line.tag, state));
            }
            D_INDEX_STORE_TAG => {
                let t = self.cp0.tag_lo();
                let line = &mut self.dcache.lines[di];
                line.tag = (t >> 8) & 0xF_FFFF;
                // Clean and dirty are the same to a store, and so are invalid and the illegal 01;
                // the dirty flag is only ever set by a store.
                line.valid = (t >> 6) & 2 != 0;
            }
            D_CREATE_DIRTY_EXCLUSIVE => {
                // On the console the line this creates is not written back when it is evicted
                // later, and a line that hit keeps its flag (nemu64-test).
                if !self.dcache.hits(di, paddr) {
                    self.dcache.allocate(bus, di, paddr, false);
                    // A CACHE instruction's own transfers are not charged, here or to the
                    // next access (nr-99pa.10.3).
                    self.dcache.take_penalty();
                }
            }
            D_HIT_INVALIDATE => {
                if self.dcache.hits(di, paddr) {
                    self.dcache.lines[di].valid = false;
                }
            }
            D_HIT_WRITEBACK if self.dcache.hits(di, paddr) => self.dcache.write_back(bus, di),
            D_HIT_WRITEBACK_INVALIDATE if self.dcache.hits(di, paddr) => {
                self.dcache.flush(bus, di);
                self.dcache.lines[di].valid = false;
            }
            _ => {}
        }
        Ok(())
    }
}
