//! Registry-wide save-state round trip (nr-5q9j).
//!
//! Every registered mapper is driven with the same pseudo-random register, PRG-RAM, CHR and
//! nametable writes, saved the way `Bus::capture_mapper_state` saves it, loaded into a fresh
//! mapper the way `Bus::restore_mapper_state` loads it, and the two are then read back through
//! everything the CPU and PPU can observe. A RAM store or register a mapper forgets to put in
//! its snapshot shows up here as a read that differs, without anyone remembering to test it.

use super::NametableLayout;
use super::mapper::{Mapper, MapperContext, create_mapper, supported_mappers};

/// Small deterministic generator so a failure reproduces from the mapper id alone.
struct XorShift(u64);

impl XorShift {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n)) as u32
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

/// One cartridge shape: the PRG-ROM and CHR-ROM a mapper is built over.
#[derive(Clone, Copy, Debug)]
enum Chr {
    Rom,
    Ram,
}

const PRG_ROM_SIZE: usize = 256 * 1024;
const CHR_ROM_SIZE: usize = 256 * 1024;
/// Rounds per mapper; each one is saved, loaded and compared, so a store that is only
/// reachable under some register setting is compared while that setting holds.
const ROUNDS: u32 = 8;
const OPEN_BUS: u8 = 0xA5;

fn context(id: u16, submapper: u8, chr: Chr) -> MapperContext {
    // Every byte names its own address, so a wrong bank reads back a different value.
    let prg_rom: Vec<u8> = (0..PRG_ROM_SIZE)
        .map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8)
        .collect();
    let chr_rom: Vec<u8> = match chr {
        Chr::Rom => (0..CHR_ROM_SIZE)
            .map(|i| (i ^ (i >> 7) ^ (i >> 13) ^ 0x5A) as u8)
            .collect(),
        Chr::Ram => Vec::new(),
    };
    MapperContext::new_for_test(id, prg_rom, chr_rom, NametableLayout::Horizontal)
        .with_submapper(submapper)
        .with_prg_ram_banks(4)
}

fn build(id: u16, submapper: u8, chr: Chr) -> Box<dyn Mapper> {
    create_mapper(context(id, submapper, chr))
        .unwrap_or_else(|e| panic!("mapper {id} should be created: {e}"))
}

/// One round of writes chosen by `rng`: every CPU address from $4020 to $FFFF once, so every
/// register a mapper decodes is written whatever its address, interleaved with writes to
/// PRG-RAM, CHR ($0000-$1FFF) and the nametables ($2000-$2FFF).
fn scramble(mapper: &mut dyn Mapper, rng: &mut XorShift) {
    for addr in 0x4020..=0xFFFFu16 {
        mapper.write_prg(addr, rng.byte());
        if addr % 8 == 0 {
            let value = rng.byte();
            match rng.below(4) {
                0 => mapper.write_prg(0x6000 + rng.below(0x2000) as u16, value),
                1 | 2 => mapper.write_chr(rng.below(0x2000) as u16, value),
                _ => {
                    let _ = mapper.write_nametable(0x2000 + rng.below(0x1000) as u16, value);
                }
            }
        }
    }
}

/// Save `original` and load it into a mapper of the same board that has run with other
/// writes first, as `Bus::restore_mapper_state` loads into the running mapper: a field the
/// snapshot misses, or a restore that does not overwrite it, keeps the other run's value.
fn save_and_load(
    original: &dyn Mapper,
    id: u16,
    submapper: u8,
    chr: Chr,
    other_run: &mut XorShift,
) -> Box<dyn Mapper> {
    let prg_ram = original.prg_ram_snapshot();
    let chr_ram = original.chr_ram_snapshot();
    let registers = original.registers_snapshot();
    let mut restored = build(id, submapper, chr);
    scramble(restored.as_mut(), other_run);
    restored.restore_prg_ram(&prg_ram);
    restored.restore_chr_ram(&chr_ram);
    restored.restore_registers(&registers);
    restored
}

/// The first observable difference between the two mappers, read in lockstep so a read
/// with side effects (a CHR latch, a status clear) happens identically to both.
fn first_difference(a: &mut dyn Mapper, b: &mut dyn Mapper) -> Option<String> {
    // The PPU lays `SingleScreen` and `SingleScreenLower` out identically, and the snapshot
    // byte encodes them the same, so compare mirroring as that byte.
    if a.get_mirroring().to_snapshot_byte() != b.get_mirroring().to_snapshot_byte() {
        return Some(format!(
            "mirroring {:?} != {:?}",
            a.get_mirroring(),
            b.get_mirroring()
        ));
    }
    for addr in 0x4020..=0xFFFFu16 {
        let (x, y) = (
            a.read_prg_open_bus(addr, OPEN_BUS),
            b.read_prg_open_bus(addr, OPEN_BUS),
        );
        if x != y {
            return Some(format!("CPU ${addr:04X}: {x:#04X} != {y:#04X}"));
        }
    }
    for addr in 0x0000..0x2000u16 {
        let (x, y) = (a.read_chr(addr), b.read_chr(addr));
        if x != y {
            return Some(format!("PPU ${addr:04X}: {x:#04X} != {y:#04X}"));
        }
    }
    for addr in 0x2000..0x3000u16 {
        let (x, y) = (a.read_nametable(addr), b.read_nametable(addr));
        if x != y {
            return Some(format!("PPU ${addr:04X}: {x:?} != {y:?}"));
        }
    }
    None
}

fn round_trip_failures(chr: Chr, submapper: u8) -> Vec<String> {
    let mut failures = Vec::new();
    for &id in supported_mappers() {
        let seed = u64::from(id) << 8 | u64::from(submapper);
        let outcome = std::panic::catch_unwind(|| {
            let mut rng = XorShift::new(seed);
            let mut other_run = XorShift::new(!seed);
            let mut original = build(id, submapper, chr);
            for round in 0..ROUNDS {
                scramble(original.as_mut(), &mut rng);
                let mut restored =
                    save_and_load(original.as_ref(), id, submapper, chr, &mut other_run);
                if let Some(diff) = first_difference(original.as_mut(), restored.as_mut()) {
                    return Some(format!("round {round}: {diff}"));
                }
            }
            None
        });
        match outcome {
            Ok(None) => {}
            Ok(Some(diff)) => failures.push(format!("mapper {id}.{submapper} ({chr:?}): {diff}")),
            Err(_) => failures.push(format!("mapper {id}.{submapper} ({chr:?}): panicked")),
        }
    }
    failures
}

/// One test per cartridge shape and submapper, so the harness runs them in parallel.
/// Submappers 0-3 cover every submapper a registered board distinguishes in practice; a
/// mapper that ignores the submapper simply runs the same board again.
macro_rules! round_trip_tests {
    ($($name:ident: $chr:expr, $submapper:expr;)*) => {
        $(
            #[test]
            fn $name() {
                let failures = round_trip_failures($chr, $submapper);
                assert!(failures.is_empty(), "{}", failures.join("\n"));
            }
        )*
    };
}

round_trip_tests! {
    every_mapper_with_chr_rom_reads_the_same_after_a_save_state_round_trip: Chr::Rom, 0;
    every_mapper_with_chr_ram_reads_the_same_after_a_save_state_round_trip: Chr::Ram, 0;
    every_submapper_1_with_chr_rom_reads_the_same_after_a_save_state_round_trip: Chr::Rom, 1;
    every_submapper_1_with_chr_ram_reads_the_same_after_a_save_state_round_trip: Chr::Ram, 1;
    every_submapper_2_with_chr_rom_reads_the_same_after_a_save_state_round_trip: Chr::Rom, 2;
    every_submapper_2_with_chr_ram_reads_the_same_after_a_save_state_round_trip: Chr::Ram, 2;
    every_submapper_3_with_chr_rom_reads_the_same_after_a_save_state_round_trip: Chr::Rom, 3;
    every_submapper_3_with_chr_ram_reads_the_same_after_a_save_state_round_trip: Chr::Ram, 3;
}
