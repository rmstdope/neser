//! What the CPU waits for outside its caches (nr-99pa.10.4): uncached reads by where they land,
//! and the write buffer that uncached stores are posted through.

use super::Vr4300;
use super::cp0::STATUS;
use crate::n64::bus::Bus;
use crate::n64::cartridge::Cartridge;
use crate::n64::system::SystemBus;

const KSEG0: u64 = 0xFFFF_FFFF_8000_0000;
const KSEG1: u64 = 0xFFFF_FFFF_A000_0000;
const PROGRAM: u32 = 0x1000;
/// In the first MiB, where the program also is.
const DATA: u32 = 0x2_0000;

const LW: u32 = 0x23;
const LD: u32 = 0x37;
const SW: u32 = 0x2B;
const SWL: u32 = 0x2A;
const SD: u32 = 0x3F;
const SC: u32 = 0x38;
const LWC1: u32 = 0x31;

fn i(op: u32, rs: u32, rt: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16)
}

struct Rig {
    cpu: Vr4300,
    bus: SystemBus,
}

impl Rig {
    fn new() -> Self {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        Self {
            cpu: Vr4300::new(),
            bus: SystemBus::new(Cartridge::from_bytes(&rom).unwrap()),
        }
    }

    /// The cycles the program `words` takes, run from a warm instruction cache with r2 at
    /// physical `address` through kseg1.
    fn cycles(&mut self, address: u32, words: &[u32]) -> u64 {
        for (n, &word) in words.iter().enumerate() {
            self.bus.write32(PROGRAM + 4 * n as u32, word);
        }
        // The line a run before this one filled would still hold its program.
        self.cpu.flush_caches(&mut self.bus);
        self.cpu.warm_icache(&mut self.bus);
        self.cpu.set_gpr(2, KSEG1 + u64::from(address));
        self.cpu.reset_to(KSEG0 + u64::from(PROGRAM));
        let before = self.cpu.cycles();
        for _ in words {
            self.cpu.step_raw(&mut self.bus).unwrap();
        }
        self.cpu.cycles() - before
    }

    fn load(&mut self, address: u32) -> u64 {
        self.cycles(address, &[i(LW, 2, 3)])
    }

    /// The video interface on, showing a frame buffer at `origin`.
    fn show(&mut self, origin: u32) {
        self.bus.write32(0x0440_0000, 0x3202);
        self.bus.write32(0x0440_0004, origin);
    }

    /// The cartridge's PI domain as a retail ROM header sets it.
    fn retail_cartridge_timing(&mut self) {
        self.bus.write32(0x0460_0014, 0x40);
        self.bus.write32(0x0460_0018, 0x12);
        self.bus.write32(0x0460_001C, 0x07);
        self.bus.write32(0x0460_0020, 0x03);
    }
}

#[test]
fn an_uncached_load_from_rdram_takes_thirty_two_cycles() {
    let mut rig = Rig::new();
    assert_eq!(rig.load(DATA), 32);
    rig.cpu.cp0_mut().write(STATUS, 1 << 29); // COP1 usable
    assert_eq!(rig.cycles(DATA, &[i(LWC1, 2, 0)]), 32, "an FPU load too");
}

#[test]
fn an_uncached_load_of_a_doubleword_takes_thirty_five_cycles() {
    assert_eq!(Rig::new().cycles(DATA, &[i(LD, 2, 3)]), 35);
}

#[test]
fn the_bank_the_video_interface_reads_answers_four_cycles_later() {
    let mut rig = Rig::new();
    rig.show(0x0010_0000);
    assert_eq!(rig.load(0x0010_8000), 36, "the frame buffer's MiB");
    assert_eq!(rig.load(DATA), 32, "another MiB");
    rig.bus.write32(0x0440_0000, 0);
    assert_eq!(rig.load(0x0010_8000), 32, "the video interface off");
}

#[test]
fn an_rcp_register_or_memory_load_takes_twenty_two_cycles() {
    let mut rig = Rig::new();
    for address in [
        0x03F0_0000,
        0x0400_0000,
        0x0404_0010,
        0x0410_000C,
        0x0430_0004,
        0x0440_0010,
        0x0450_000C,
        0x0460_0010,
        0x0470_000C,
        0x0480_0018,
    ] {
        assert_eq!(rig.load(address), 22, "{address:08x}");
    }
}

#[test]
fn a_cartridge_load_takes_what_the_domains_timing_says() {
    let mut rig = Rig::new();
    rig.retail_cartridge_timing();
    // 144 RCP cycles.
    assert_eq!(rig.load(0x1000_0000), 216);
}

#[test]
fn a_load_the_cartridge_latch_answers_takes_a_register_loads_time() {
    let mut rig = Rig::new();
    rig.retail_cartridge_timing();
    rig.bus.write32(0x1000_0000, 0x1234_5678);
    assert_eq!(rig.load(0x1000_0040), 22);
    assert_eq!(rig.cpu.gpr(3), 0x1234_5678);
}

#[test]
fn a_pif_load_waits_for_the_serial_bus() {
    assert_eq!(Rig::new().load(0x1FC0_07C0), 2961);
}

#[test]
fn four_uncached_stores_cost_a_cycle_each_and_the_fifth_waits() {
    assert_eq!(Rig::new().cycles(DATA, &[i(SW, 2, 3); 4]), 4);
    // The first leaves 18 cycles after it was posted.
    assert_eq!(Rig::new().cycles(DATA, &[i(SW, 2, 3); 5]), 19);
    assert_eq!(Rig::new().cycles(DATA, &[i(SD, 2, 3); 5]), 19);
}

#[test]
fn an_unaligned_store_is_one_write_though_the_bus_reads_and_writes() {
    assert_eq!(Rig::new().cycles(DATA, &[i(SWL, 2, 3); 5]), 19);
}

#[test]
fn a_store_conditional_that_stores_nothing_waits_for_nothing() {
    let mut rig = Rig::new();
    assert_eq!(rig.cycles(DATA, &[i(SC, 2, 3); 8]), 8);
}

#[test]
fn an_uncached_load_waits_behind_the_stores_still_in_the_buffer() {
    // The store leaves at cycle 19; the load, issued at 2, waits 17 and then takes 32.
    assert_eq!(Rig::new().cycles(DATA, &[i(SW, 2, 3), i(LW, 2, 3)]), 50);
}

#[test]
fn a_register_store_leaves_the_buffer_sooner_than_an_rdram_store() {
    assert_eq!(
        Rig::new().cycles(0x0430_000C, &[i(SW, 2, 0), i(LW, 2, 3)]),
        1 + 22 + 7
    );
}

#[test]
fn a_data_cache_fill_waits_behind_the_stores_still_in_the_buffer() {
    let mut rig = Rig::new();
    rig.cpu.set_gpr(1, KSEG0 + u64::from(DATA) + 0x100);
    // 1 for the store, then a 17 cycle wait and the 42 of a missing load's 1 and fill.
    let miss = rig.cycles(DATA, &[i(LW, 1, 3)]);
    let mut rig = Rig::new();
    rig.cpu.set_gpr(1, KSEG0 + u64::from(DATA) + 0x100);
    assert_eq!(rig.cycles(DATA, &[i(SW, 2, 3), i(LW, 1, 3)]), 1 + 17 + miss);
}

#[test]
fn an_uncached_instruction_fetch_takes_as_long_as_a_load() {
    let mut rig = Rig::new();
    rig.cpu.reset_to(KSEG1 + u64::from(PROGRAM));
    rig.cpu.step_raw(&mut rig.bus).unwrap();
    assert_eq!(rig.cpu.cycles(), 32);
}
