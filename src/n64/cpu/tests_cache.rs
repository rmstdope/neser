//! The caches and CACHE, against the VR4300 manual's CACHE chapter and nemu64-test's behaviour.

use super::{Exception, Vr4300};
use crate::n64::bus::Bus;

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read32(&mut self, addr: u32) -> u32 {
        let a = addr as usize;
        u32::from_be_bytes(self.0[a..a + 4].try_into().unwrap())
    }
    fn write32(&mut self, addr: u32, value: u32) {
        let a = addr as usize;
        self.0[a..a + 4].copy_from_slice(&value.to_be_bytes());
    }
}

const KSEG0: u64 = 0xFFFF_FFFF_8000_0000;
const KSEG1: u64 = 0xFFFF_FFFF_A000_0000;
const PROGRAM: u32 = 0x1000;
const SCRATCH: u32 = 0x800;
const DATA: u32 = 0x2000;

fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
}

const LW: u32 = 0x23;
const SW: u32 = 0x2B;
const CACHE: u32 = 0x2F;

/// A CPU with r1 = DATA in kseg0 and r2 = DATA in kseg1; `step` runs one instruction at a time.
struct Rig {
    cpu: Vr4300,
    ram: Ram,
    next: u32,
}

impl Rig {
    fn new() -> Self {
        let mut cpu = Vr4300::new();
        cpu.set_gpr(1, KSEG0 + DATA as u64);
        cpu.set_gpr(2, KSEG1 + DATA as u64);
        Rig {
            cpu,
            ram: Ram(vec![0; 0x10000]),
            next: SCRATCH,
        }
    }

    /// Runs `word` uncached (from kseg1), so the program itself never touches the I-cache.
    fn exec(&mut self, word: u32) -> Result<(), Exception> {
        self.ram.write32(self.next, word);
        self.cpu.reset_to(KSEG1 + self.next as u64);
        self.cpu.step_raw(&mut self.ram)
    }

    fn cache(&mut self, op: u32) {
        self.exec(i(CACHE, 1, op, 0)).unwrap();
    }

    fn lw(&mut self) -> u32 {
        self.exec(i(LW, 1, 3, 0)).unwrap();
        self.cpu.gpr(3) as u32
    }

    fn sw_cached(&mut self, v: u64) {
        self.cpu.set_gpr(4, v);
        self.exec(i(SW, 1, 4, 0)).unwrap();
    }

    fn tag_lo(&self) -> u32 {
        self.cpu.cp0().tag_lo()
    }
}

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

#[test]
fn kseg0_is_cached_and_kseg1_is_uncached() {
    let cpu = Vr4300::new();
    assert_eq!(cpu.translate(KSEG0 + 0x40, false), Ok((0x40, true)));
    assert_eq!(cpu.translate(KSEG1 + 0x40, false), Ok((0x40, false)));
}

#[test]
fn cached_lw_is_stale_after_an_uncached_store_until_hit_invalidate() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 0x0102_0304);
    assert_eq!(t.lw(), 0x0102_0304);
    t.ram.write32(DATA, 0xAABB_CCDD);
    assert_eq!(t.lw(), 0x0102_0304);
    t.cache(D_HIT_INVALIDATE);
    assert_eq!(t.lw(), 0xAABB_CCDD);
}

#[test]
fn a_cached_store_reaches_ram_only_on_hit_writeback() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 0xAAAA_AAAA);
    t.lw();
    t.sw_cached(0xBBBB_BBBB);
    assert_eq!(t.ram.read32(DATA), 0xAAAA_AAAA);
    t.cache(D_HIT_WRITEBACK);
    assert_eq!(t.ram.read32(DATA), 0xBBBB_BBBB);
    // The line stays valid: the store is still what a cached load sees.
    t.ram.write32(DATA, 0);
    assert_eq!(t.lw(), 0xBBBB_BBBB);
}

#[test]
fn a_store_miss_allocates_the_line() {
    let mut t = Rig::new();
    t.ram.write32(DATA + 4, 0x1234_5678);
    t.sw_cached(0x9999_9999);
    // The rest of the line was loaded, and RAM has not seen the store.
    assert_eq!(t.ram.read32(DATA), 0);
    t.cpu.set_gpr(1, KSEG0 + DATA as u64 + 4);
    assert_eq!(t.lw(), 0x1234_5678);
}

#[test]
fn hit_writeback_invalidate_writes_back_and_drops_the_line() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 1);
    t.lw();
    t.sw_cached(2);
    t.cache(D_HIT_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 2);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), DATA >> 12 << 8);
}

#[test]
fn hit_invalidate_discards_a_dirty_line() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 1);
    t.lw();
    t.sw_cached(2);
    t.cache(D_HIT_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 1);
}

#[test]
fn index_writeback_invalidate_writes_dirty_lines_to_the_tag_address() {
    let mut t = Rig::new();
    t.lw();
    t.sw_cached(7);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 7);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo() >> 6 & 3, 0);
}

#[test]
fn a_conflicting_line_writes_the_dirty_victim_back() {
    let mut t = Rig::new();
    t.lw();
    t.sw_cached(7);
    // 8 KiB further: the same index, another tag.
    t.cpu.set_gpr(1, KSEG0 + DATA as u64 + 0x2000);
    t.lw();
    assert_eq!(t.ram.read32(DATA), 7);
}

#[test]
fn create_dirty_exclusive_makes_a_dirty_line_without_loading() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 0x5555_5555);
    t.cache(D_CREATE_DIRTY_EXCLUSIVE);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo() >> 6 & 3, 3);
    t.sw_cached(0xC0FFEE);
    t.cache(D_HIT_WRITEBACK);
    assert_eq!(t.ram.read32(DATA), 0xC0FFEE);
}

#[test]
fn dcache_store_tag_then_load_tag_round_trips_and_is_never_dirty() {
    let mut t = Rig::new();
    let tag = (DATA >> 12 << 8) | (3 << 6);
    t.cpu.cp0_mut().set_tag_lo(tag);
    t.cache(D_INDEX_STORE_TAG);
    t.cpu.cp0_mut().set_tag_lo(0);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), tag);
    t.ram.write32(DATA, 9);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 9);
    // Invalidating keeps the tag.
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), DATA >> 12 << 8);
}

/// Runs the instruction at `PROGRAM` through the I-cache (from kseg0).
fn fetch_at(t: &mut Rig) -> u32 {
    t.cpu.reset_to(KSEG0 + PROGRAM as u64);
    t.cpu.step_raw(&mut t.ram).unwrap();
    t.cpu.gpr(5) as u32
}

const ORI_R5: u32 = 0x3400_0000 | (5 << 16);

#[test]
fn fetch_stays_stale_after_an_uncached_patch_until_hit_invalidate() {
    let mut t = Rig::new();
    t.ram.write32(PROGRAM, ORI_R5 | 0x1111);
    assert_eq!(fetch_at(&mut t), 0x1111);
    t.ram.write32(PROGRAM, ORI_R5 | 0x2222);
    assert_eq!(fetch_at(&mut t), 0x1111);
    t.cpu.set_gpr(1, KSEG0 + PROGRAM as u64);
    t.cache(I_HIT_INVALIDATE);
    assert_eq!(fetch_at(&mut t), 0x2222);
}

#[test]
fn icache_fill_loads_the_line_and_index_invalidate_drops_it() {
    let mut t = Rig::new();
    t.cpu.set_gpr(1, KSEG0 + PROGRAM as u64);
    t.ram.write32(PROGRAM, ORI_R5 | 0x3333);
    t.cache(I_FILL);
    t.ram.write32(PROGRAM, ORI_R5 | 0x4444);
    assert_eq!(fetch_at(&mut t), 0x3333);
    t.cache(I_INDEX_INVALIDATE);
    assert_eq!(fetch_at(&mut t), 0x4444);
}

#[test]
fn a_loaded_state_runs_what_its_instruction_lines_hold() {
    let mut t = Rig::new();
    t.cpu.set_gpr(1, KSEG0 + PROGRAM as u64);
    t.ram.write32(PROGRAM, ORI_R5 | 0x3333);
    t.cache(I_FILL);
    t.ram.write32(PROGRAM, ORI_R5 | 0x4444);
    let state = postcard::to_allocvec(&t.cpu).unwrap();
    t.cpu = postcard::from_bytes(&state).unwrap();
    assert_eq!(fetch_at(&mut t), 0x3333);
}

#[test]
fn a_line_keeps_each_word_decoded_and_saves_the_words_alone() {
    let line = super::cache::ILine::holding(true, 7, [ORI_R5 | 1; 8]);
    let saved = postcard::to_allocvec(&line).unwrap();
    assert_eq!(
        saved,
        postcard::to_allocvec(&(true, 7u32, [ORI_R5 | 1; 8])).unwrap()
    );
    let loaded: super::cache::ILine = postcard::from_bytes(&saved).unwrap();
    assert_eq!(loaded.entry(3), super::decode::Decoded::new(ORI_R5 | 1));
}

#[test]
fn icache_hit_writeback_pushes_the_line_to_ram() {
    let mut t = Rig::new();
    t.cpu.set_gpr(1, KSEG0 + PROGRAM as u64);
    t.ram.write32(PROGRAM, ORI_R5 | 0x4444);
    fetch_at(&mut t);
    t.ram.write32(PROGRAM, ORI_R5 | 0x5555);
    t.cache(I_HIT_WRITEBACK);
    assert_eq!(t.ram.read32(PROGRAM), ORI_R5 | 0x4444);
    assert_eq!(fetch_at(&mut t), 0x4444);
}

#[test]
fn icache_tags_load_store_and_invalidate_keeps_the_tag() {
    let mut t = Rig::new();
    t.cpu.set_gpr(1, KSEG0 + PROGRAM as u64);
    let tag = (PROGRAM >> 12 << 8) | (2 << 6);
    t.cpu.cp0_mut().set_tag_lo(tag);
    t.cache(I_INDEX_STORE_TAG);
    t.cpu.cp0_mut().set_tag_lo(0);
    t.cache(I_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), tag);
    t.cache(I_INDEX_INVALIDATE);
    t.cache(I_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), PROGRAM >> 12 << 8);
}

#[test]
fn uncached_accesses_bypass_the_caches() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 1);
    t.exec(i(LW, 2, 3, 0)).unwrap();
    t.ram.write32(DATA, 2);
    t.exec(i(LW, 2, 3, 0)).unwrap();
    assert_eq!(t.cpu.gpr(3), 2);
}

#[test]
fn invalidating_keeps_the_dirty_flag_so_store_tag_can_revive_a_dirty_line() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 1);
    t.lw();
    t.sw_cached(0x0123_4567);
    t.cache(D_HIT_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 0x0123_4567);
    t.ram.write32(DATA, 0);
    // Make the line valid again by hand (state 3 at TagLo bits 7:6, tag = DATA >> 12).
    t.cpu.cp0_mut().set_tag_lo(((DATA >> 12) << 8) | (3 << 6));
    t.cache(D_INDEX_STORE_TAG);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 0x0123_4567);
}

#[test]
fn store_tag_neither_sets_nor_clears_dirty_and_clean_state_is_valid() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 7);
    t.lw();
    // A clean line marked "dirty" by store tag is still clean: nothing is written back.
    t.cpu.cp0_mut().set_tag_lo(((DATA >> 12) << 8) | (3 << 6));
    t.cache(D_INDEX_STORE_TAG);
    t.ram.write32(DATA, 9);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 9);
    // State 2 (clean) makes a line valid, as 3 does.
    t.cpu.cp0_mut().set_tag_lo(((DATA >> 12) << 8) | (2 << 6));
    t.cache(D_INDEX_STORE_TAG);
    t.ram.write32(DATA, 11);
    assert_eq!(t.lw(), 7);
}

#[test]
fn index_invalidate_retags_the_line_with_the_operand() {
    let mut t = Rig::new();
    t.lw();
    t.cpu.set_gpr(1, KSEG0 + DATA as u64 + 0x2000);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), ((DATA + 0x2000) >> 12) << 8);
}

#[test]
fn create_dirty_exclusive_leaves_a_clean_line_that_is_not_written_back() {
    let mut t = Rig::new();
    t.ram.write32(DATA, 5);
    t.cache(D_CREATE_DIRTY_EXCLUSIVE);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    assert_eq!(t.ram.read32(DATA), 5);
}

#[test]
fn data_index_invalidate_keeps_the_tag_of_a_line_that_is_already_invalid() {
    let mut t = Rig::new();
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    t.cache(D_INDEX_LOAD_TAG);
    let before = t.tag_lo();
    t.cpu.set_gpr(1, KSEG0 + DATA as u64 + 0x2000);
    t.cache(D_INDEX_WRITEBACK_INVALIDATE);
    t.cache(D_INDEX_LOAD_TAG);
    assert_eq!(t.tag_lo(), before);
}

/// Self-modifying code within a basic block (nemu64-test "icache: Self-modifying code within basic
/// block"): the instruction fetch is ahead of the stores before it, so a store or write back
/// close enough to a line fill is not seen by it. `first` is placed at word 0, `generator` at word
/// `g`, and the word `t` is the ORI that sets r9 to 0x1111, which the store would change to
/// 0x2222. Returns r9 after the word `t` ran.
mod late_stores {
    use super::*;

    const NOP: u32 = 0;
    const ORI_NEW: u32 = (0x0D << 26) | (9 << 16) | 0x2222;
    const ORI_OLD: u32 = (0x0D << 26) | (9 << 16) | 0x1111;
    const CODE: u32 = 0x1000;

    fn run(first: u32, generator: u32, g: usize, t: usize) -> u64 {
        let mut ram = Ram(vec![0; 0x10000]);
        let mut words = vec![NOP; t + 1];
        words[0] = first;
        words[g] = generator;
        words[t] = ORI_OLD;
        for (n, w) in words.iter().enumerate() {
            ram.write32(CODE + 4 * n as u32, *w);
        }
        let mut cpu = Vr4300::new();
        cpu.set_gpr(3, KSEG1 + (CODE + 4 * t as u32) as u64);
        cpu.set_gpr(4, KSEG0 + (CODE + 4 * t as u32) as u64);
        cpu.set_gpr(6, KSEG0 + CODE as u64);
        cpu.set_gpr(5, ORI_NEW as u64);
        cpu.reset_to(KSEG0 + CODE as u64);
        for _ in 0..=t {
            cpu.step_raw(&mut ram).unwrap();
        }
        cpu.gpr(9)
    }

    const SW_UNCACHED: u32 = (0x2B << 26) | (3 << 21) | (5 << 16);
    const SW_CACHED: u32 = (0x2B << 26) | (4 << 21) | (5 << 16);
    const HIT_WRITEBACK: u32 = (0x2F << 26) | (4 << 21) | (25 << 16);
    const INDEX_INVALIDATE: u32 = (0x2F << 26) | (6 << 21);

    #[test]
    fn an_uncached_store_reaches_a_line_fill_three_instructions_later_but_not_two() {
        assert_eq!(run(NOP, SW_UNCACHED, 5, 8), 0x2222);
        assert_eq!(run(NOP, SW_UNCACHED, 6, 8), 0x1111);
        assert_eq!(run(NOP, SW_UNCACHED, 7, 8), 0x1111);
    }

    #[test]
    fn a_data_cache_write_back_reaches_a_line_fill_two_instructions_later_but_not_one() {
        assert_eq!(run(SW_CACHED, HIT_WRITEBACK, 6, 8), 0x2222);
        assert_eq!(run(SW_CACHED, HIT_WRITEBACK, 7, 8), 0x1111);
    }

    #[test]
    fn invalidating_a_line_does_not_stop_the_very_next_fetch_from_it() {
        assert_eq!(run(SW_UNCACHED, INDEX_INVALIDATE, 5, 7), 0x2222);
        assert_eq!(run(SW_UNCACHED, INDEX_INVALIDATE, 6, 7), 0x1111);
        assert_eq!(run(SW_UNCACHED, INDEX_INVALIDATE, 7, 8), 0x2222);
    }
}

/// What a line fill and a write-back cost (nr-99pa.10.3). nemu64-test measures a data cache load
/// miss at 41 to 42 cycles in all, one of them the load's own; ares charges a data line 40 and an
/// instruction line 48 (an implementation reference, the specification gives no figure).
mod costs {
    use super::*;

    const D_LINE: u64 = 41;
    const I_LINE: u64 = 48;
    /// The same index, one 8 KiB way further: the line that evicts `DATA`'s.
    const ALIAS: u32 = DATA + 0x2000;

    fn cycles_of_lw(t: &mut Rig) -> u64 {
        let before = t.cpu.cycles();
        t.lw();
        t.cpu.cycles() - before
    }

    #[test]
    fn a_load_that_misses_the_data_cache_spends_the_line_fill() {
        let mut t = Rig::new();
        assert_eq!(cycles_of_lw(&mut t), 1 + D_LINE);
    }

    #[test]
    fn a_load_that_hits_costs_nothing_extra() {
        let mut t = Rig::new();
        t.lw();
        assert_eq!(cycles_of_lw(&mut t), 1);
    }

    #[test]
    fn a_store_that_misses_allocates_the_line_at_the_same_cost() {
        let mut t = Rig::new();
        let before = t.cpu.cycles();
        t.sw_cached(7);
        assert_eq!(t.cpu.cycles() - before, 1 + D_LINE);
    }

    #[test]
    fn evicting_a_dirty_line_adds_its_write_back() {
        let mut t = Rig::new();
        t.sw_cached(7);
        t.cpu.set_gpr(1, KSEG0 + ALIAS as u64);
        assert_eq!(cycles_of_lw(&mut t), 1 + 2 * D_LINE);
    }

    #[test]
    fn evicting_a_clean_line_adds_no_write_back() {
        let mut t = Rig::new();
        t.lw();
        t.cpu.set_gpr(1, KSEG0 + ALIAS as u64);
        assert_eq!(cycles_of_lw(&mut t), 1 + D_LINE);
    }

    #[test]
    fn a_cache_instructions_own_write_back_is_not_charged_to_a_later_load() {
        let mut t = Rig::new();
        t.sw_cached(7);
        // Create Dirty Exclusive over the other way's address evicts the dirty line.
        t.cpu.set_gpr(1, KSEG0 + ALIAS as u64);
        t.cache(D_CREATE_DIRTY_EXCLUSIVE);
        assert_eq!(cycles_of_lw(&mut t), 1, "a hit");
    }

    #[test]
    fn an_uncached_load_has_no_line_fill() {
        let mut t = Rig::new();
        let before = t.cpu.cycles();
        t.exec(i(LW, 2, 3, 0)).unwrap();
        assert_eq!(t.cpu.cycles() - before, 1);
    }

    #[test]
    fn an_instruction_fetch_that_misses_spends_the_line_fill_once_per_line() {
        let mut ram = Ram(vec![0; 0x10000]);
        let mut cpu = Vr4300::new();
        cpu.reset_to(KSEG0 + PROGRAM as u64);
        let before = cpu.cycles();
        cpu.step_raw(&mut ram).unwrap();
        assert_eq!(cpu.cycles() - before, 1 + I_LINE);
        // The other seven words of the 32-byte line are in the cache.
        let before = cpu.cycles();
        for _ in 0..7 {
            cpu.step_raw(&mut ram).unwrap();
        }
        assert_eq!(cpu.cycles() - before, 7);
        // The next line is a miss again.
        let before = cpu.cycles();
        cpu.step_raw(&mut ram).unwrap();
        assert_eq!(cpu.cycles() - before, 1 + I_LINE);
    }

    #[test]
    fn two_data_line_fills_in_five_take_a_cycle_more() {
        let mut t = Rig::new();
        let mut costs = Vec::new();
        for n in 0..7 {
            t.cpu.set_gpr(1, KSEG0 + (DATA + 16 * n) as u64);
            costs.push(cycles_of_lw(&mut t));
        }
        let (a, b) = (1 + D_LINE, 2 + D_LINE);
        assert_eq!(costs, [a, a, b, b, a, a, a]);
    }

    #[test]
    fn the_fill_cycles_run_count_too() {
        let mut t = Rig::new();
        let count = t.cpu.cp0().cycles();
        t.lw();
        // `step_raw` leaves the instruction's own cycle to `step`; the fill is a stall before it.
        assert_eq!(t.cpu.cp0().cycles() - count, D_LINE);
    }
}
