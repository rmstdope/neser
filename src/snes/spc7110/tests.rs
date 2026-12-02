use super::mesen2_vectors;
use super::*;

use super::fullsnes_streams::{STRING, rom_with_streams};

fn chip(rom: Vec<u8>) -> Spc7110 {
    Spc7110::new(Rc::new(rom), None, SnesVideoRegion::Ntsc)
}

fn write(chip: &mut Spc7110, offset: u16, value: u8) {
    assert!(chip.write_register(offset, value), "{offset:04X} exists");
}

fn read(chip: &mut Spc7110, offset: u16) -> u8 {
    chip.read_register(offset).expect("port exists")
}

/// Selects directory entry `index` (base 0) and starts it, as a game does.
fn start_decompression(chip: &mut Spc7110, index: u8) {
    write(chip, 0x4801, 0);
    write(chip, 0x4802, 0);
    write(chip, 0x4803, 0);
    write(chip, 0x4804, index);
    write(chip, 0x4805, 0);
    write(chip, 0x4806, 0);
}

fn decompress(chip: &mut Spc7110, index: u8, len: usize) -> Vec<u8> {
    start_decompression(chip, index);
    (0..len).map(|_| read(chip, 0x4800)).collect()
}

#[test]
fn decompresses_the_fullsnes_mode_0_example() {
    let mut chip = chip(rom_with_streams(0x1000));
    assert_eq!(decompress(&mut chip, 0, 64), STRING);
}

#[test]
fn decompresses_the_fullsnes_mode_1_example() {
    let mut chip = chip(rom_with_streams(0x1000));
    assert_eq!(decompress(&mut chip, 1, 64), STRING);
}

#[test]
fn decompresses_the_fullsnes_mode_2_example() {
    let mut chip = chip(rom_with_streams(0x1000));
    assert_eq!(decompress(&mut chip, 2, 64), STRING);
}

#[test]
fn reads_are_zero_until_a_decompression_has_started() {
    let mut chip = chip(rom_with_streams(0x1000));
    assert_eq!(read(&mut chip, 0x4800), 0);
    assert_eq!(read(&mut chip, 0x480C), 0);
    start_decompression(&mut chip, 0);
    assert_eq!(read(&mut chip, 0x480C), 0x80);
    assert_eq!(read(&mut chip, 0x4800), b'T');
}

#[test]
fn each_4800_read_counts_the_length_counter_down() {
    let mut chip = chip(rom_with_streams(0x1000));
    start_decompression(&mut chip, 0);
    write(&mut chip, 0x4809, 0x02);
    write(&mut chip, 0x480A, 0x01);
    assert_eq!(read(&mut chip, 0x4809), 0x02);
    assert_eq!(read(&mut chip, 0x480A), 0x01);

    read(&mut chip, 0x4800);
    read(&mut chip, 0x4800);
    read(&mut chip, 0x4800);

    assert_eq!(read(&mut chip, 0x4809), 0xFF);
    assert_eq!(read(&mut chip, 0x480A), 0x00);
}

#[test]
fn the_target_offset_skips_that_many_units_when_flag_bit_1_is_set() {
    let mut chip = chip(rom_with_streams(0x1000));
    write(&mut chip, 0x480B, 0x02);
    write(&mut chip, 0x4801, 0);
    write(&mut chip, 0x4802, 0);
    write(&mut chip, 0x4803, 0);
    write(&mut chip, 0x4804, 0);
    write(&mut chip, 0x4805, 8); // skip one 8-pixel unit
    write(&mut chip, 0x4806, 0);

    let bytes: Vec<u8> = (0..8).map(|_| read(&mut chip, 0x4800)).collect();
    assert_eq!(bytes, STRING[8..16]);
}

#[test]
fn a_directory_entry_with_mode_3_does_not_start() {
    let mut rom = rom_with_streams(0x1000);
    rom[PROGRAM_ROM_SIZE] = 3;
    let mut chip = chip(rom);
    start_decompression(&mut chip, 0);
    assert_eq!(read(&mut chip, 0x480C), 0);
}

#[test]
fn the_directory_index_selects_four_byte_entries_from_the_base() {
    let mut rom = rom_with_streams(0x1000);
    // Move the directory to 0x40 with the mode-2 entry as its second entry.
    let entry: Vec<u8> = rom[PROGRAM_ROM_SIZE + 8..PROGRAM_ROM_SIZE + 12].to_vec();
    rom[PROGRAM_ROM_SIZE + 0x44..PROGRAM_ROM_SIZE + 0x48].copy_from_slice(&entry);
    let mut chip = chip(rom);
    write(&mut chip, 0x4801, 0x40);
    write(&mut chip, 0x4802, 0);
    write(&mut chip, 0x4803, 0);
    write(&mut chip, 0x4804, 1);
    write(&mut chip, 0x4805, 0);
    write(&mut chip, 0x4806, 0);

    let bytes: Vec<u8> = (0..64).map(|_| read(&mut chip, 0x4800)).collect();
    assert_eq!(bytes, STRING);
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

/// nr-10g's lesson: an adaptive coder's rarely visited states need long, low-entropy streams,
/// not only random ones. Every mode is checked against Mesen2's `Spc7110Decomp` (compiled
/// with stub headers and fed the same input, through the same 8-pixel grouping into bytes)
/// on an all-zero stream, a sparse one (about one non-zero byte in 32) and a random one.
/// The fullsnes example streams above are 64 bytes long and visit few states.
#[test]
fn long_zero_sparse_and_random_streams_decode_as_mesen2_does() {
    for &(mode, name, input, len, hash, head) in mesen2_vectors::MESEN2_VECTORS {
        let mut rom = vec![0u8; PROGRAM_ROM_SIZE + 0x2000];
        rom[PROGRAM_ROM_SIZE] = mode;
        rom[PROGRAM_ROM_SIZE + 3] = 0x10;
        let input = from_hex(input);
        rom[PROGRAM_ROM_SIZE + 0x10..PROGRAM_ROM_SIZE + 0x10 + input.len()].copy_from_slice(&input);
        let mut chip = chip(rom);

        let bytes = decompress(&mut chip, 0, len);

        assert_eq!(
            bytes[..16],
            from_hex(head),
            "mode {mode} {name}: first bytes"
        );
        assert_eq!(fnv1a64(&bytes), hash, "mode {mode} {name}: whole output");
    }
}

// --- the multiply/divide unit ---------------------------------------------------------------

fn set_dividend(chip: &mut Spc7110, value: u32) {
    for (i, byte) in value.to_le_bytes().into_iter().enumerate() {
        write(chip, 0x4820 + i as u16, byte);
    }
}

fn set_multiplier(chip: &mut Spc7110, value: u16) {
    write(chip, 0x4824, value as u8);
    write(chip, 0x4825, (value >> 8) as u8); // starts the multiplication
}

fn set_divisor(chip: &mut Spc7110, value: u16) {
    write(chip, 0x4826, value as u8);
    write(chip, 0x4827, (value >> 8) as u8); // starts the division
}

fn result(chip: &mut Spc7110) -> u32 {
    u32::from_le_bytes([0x4828, 0x4829, 0x482A, 0x482B].map(|port| read(chip, port)))
}

fn remainder(chip: &mut Spc7110) -> u16 {
    u16::from_le_bytes([read(chip, 0x482C), read(chip, 0x482D)])
}

#[test]
fn unsigned_multiplication_is_16_by_16_to_32() {
    let mut chip = chip(rom_with_streams(0x1000));
    set_dividend(&mut chip, 0xAAAA_FFFF); // only the low 16 bits are the multiplicand
    set_multiplier(&mut chip, 0xFFFF);
    assert_eq!(result(&mut chip), 0xFFFE_0001);
}

#[test]
fn signed_multiplication_uses_signed_16_bit_operands() {
    let mut chip = chip(rom_with_streams(0x1000));
    write(&mut chip, 0x482E, 1);
    set_dividend(&mut chip, 0xFFFE); // -2
    set_multiplier(&mut chip, 3);
    assert_eq!(result(&mut chip), (-6i32) as u32);
}

#[test]
fn unsigned_division_gives_quotient_and_remainder() {
    let mut chip = chip(rom_with_streams(0x1000));
    set_dividend(&mut chip, 1_000_000);
    set_divisor(&mut chip, 7);
    assert_eq!(result(&mut chip), 142_857);
    assert_eq!(remainder(&mut chip), 1);
}

#[test]
fn signed_division_truncates_toward_zero_with_a_signed_remainder() {
    let mut chip = chip(rom_with_streams(0x1000));
    write(&mut chip, 0x482E, 1);
    set_dividend(&mut chip, (-100i32) as u32);
    set_divisor(&mut chip, 7);
    assert_eq!(result(&mut chip), (-14i32) as u32);
    assert_eq!(remainder(&mut chip), (-2i16) as u16);
}

#[test]
fn division_by_zero_gives_zero_and_the_low_dividend_as_remainder() {
    let mut chip = chip(rom_with_streams(0x1000));
    set_dividend(&mut chip, 0x1234_5678);
    set_divisor(&mut chip, 0);
    assert_eq!(result(&mut chip), 0);
    assert_eq!(remainder(&mut chip), 0x5678);
}

#[test]
fn the_most_negative_dividend_by_minus_one_does_not_panic() {
    let mut chip = chip(rom_with_streams(0x1000));
    write(&mut chip, 0x482E, 1);
    set_dividend(&mut chip, 0x8000_0000);
    set_divisor(&mut chip, 0xFFFF);
    assert_eq!(result(&mut chip), 0x8000_0000);
    assert_eq!(remainder(&mut chip), 0);
}

#[test]
fn the_unit_is_never_busy() {
    let mut chip = chip(rom_with_streams(0x1000));
    set_dividend(&mut chip, 100);
    set_divisor(&mut chip, 3);
    assert_eq!(read(&mut chip, 0x482F) & 0x80, 0);
}

// --- direct data ROM access -----------------------------------------------------------------

/// A data ROM whose byte `n` is `n as u8 ^ 0x5A` (so zero and the address never coincide).
fn counting_rom() -> Vec<u8> {
    let mut rom = vec![0u8; PROGRAM_ROM_SIZE + 0x10000];
    for (i, byte) in rom[PROGRAM_ROM_SIZE..].iter_mut().enumerate() {
        *byte = (i as u8) ^ 0x5A;
    }
    rom
}

fn set_base(chip: &mut Spc7110, base: u32) {
    write(chip, 0x4811, base as u8);
    write(chip, 0x4812, (base >> 8) as u8);
    write(chip, 0x4813, (base >> 16) as u8);
}

#[test]
fn writing_the_base_loads_the_read_buffer_and_4810_steps_by_one() {
    let mut chip = chip(counting_rom());
    set_base(&mut chip, 0x10);
    assert_eq!(read(&mut chip, 0x4810), 0x10 ^ 0x5A);
    assert_eq!(read(&mut chip, 0x4810), 0x11 ^ 0x5A);
    assert_eq!(read(&mut chip, 0x4811), 0x12);
}

#[test]
fn mode_bit_0_steps_by_the_step_register() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4816, 4);
    write(&mut chip, 0x4818, 0x01);
    set_base(&mut chip, 0x20);
    assert_eq!(read(&mut chip, 0x4810), 0x20 ^ 0x5A);
    assert_eq!(read(&mut chip, 0x4810), 0x24 ^ 0x5A);
}

#[test]
fn a_negative_step_needs_the_sign_extension_bit() {
    let mut zero_extended = chip(counting_rom());
    write(&mut zero_extended, 0x4816, 0xFF);
    write(&mut zero_extended, 0x4817, 0xFF);
    write(&mut zero_extended, 0x4818, 0x01);
    set_base(&mut zero_extended, 0x100);
    read(&mut zero_extended, 0x4810);
    // 0x100 + 0xFFFF, beyond the 64 KiB of data ROM that exists.
    assert_eq!(read(&mut zero_extended, 0x4810), 0);

    let mut sign_extended = chip(counting_rom());
    write(&mut sign_extended, 0x4816, 0xFF);
    write(&mut sign_extended, 0x4817, 0xFF);
    write(&mut sign_extended, 0x4818, 0x05);
    set_base(&mut sign_extended, 0x100);
    read(&mut sign_extended, 0x4810);
    assert_eq!(read(&mut sign_extended, 0x4810), 0xFF ^ 0x5A);
}

#[test]
fn mode_bit_1_reads_at_base_plus_offset() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4818, 0x02);
    set_base(&mut chip, 0x30);
    write(&mut chip, 0x4814, 0x05);
    write(&mut chip, 0x4815, 0x00);
    assert_eq!(read(&mut chip, 0x4810), 0x35 ^ 0x5A);
}

#[test]
fn mode_bit_4_applies_the_step_to_the_offset_instead_of_the_base() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4818, 0x12);
    set_base(&mut chip, 0x30);
    write(&mut chip, 0x4814, 0x00);
    write(&mut chip, 0x4815, 0x00);
    read(&mut chip, 0x4810);
    assert_eq!(read(&mut chip, 0x4811), 0x30, "base unchanged");
    assert_eq!(read(&mut chip, 0x4814), 0x01, "offset stepped");
}

#[test]
fn special_action_1_adds_the_offset_to_the_base_when_4814_is_written() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4818, 0x20);
    set_base(&mut chip, 0x40);
    write(&mut chip, 0x4814, 0x08);
    assert_eq!(read(&mut chip, 0x4811), 0x48);
    assert_eq!(read(&mut chip, 0x4810), 0x48 ^ 0x5A);
}

#[test]
fn special_action_2_adds_the_offset_when_4815_is_written() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4818, 0x40);
    set_base(&mut chip, 0x40);
    write(&mut chip, 0x4814, 0x08);
    assert_eq!(read(&mut chip, 0x4811), 0x40, "not yet");
    write(&mut chip, 0x4815, 0x00);
    assert_eq!(read(&mut chip, 0x4811), 0x48);
}

#[test]
fn special_action_3_adds_the_offset_when_481a_is_read() {
    let mut chip = chip(counting_rom());
    write(&mut chip, 0x4818, 0x60);
    set_base(&mut chip, 0x40);
    write(&mut chip, 0x4814, 0x08);
    write(&mut chip, 0x4815, 0x00);
    assert_eq!(read(&mut chip, 0x4811), 0x40);
    read(&mut chip, 0x481A);
    assert_eq!(read(&mut chip, 0x4811), 0x48);
}

#[test]
fn the_data_rom_reads_zero_beyond_its_configured_size() {
    // 64 KiB of data ROM: base 0x10000 is past it.
    let mut chip = chip(counting_rom());
    set_base(&mut chip, 0x1_0000);
    assert_eq!(read(&mut chip, 0x4810), 0);
}

// --- the memory map -------------------------------------------------------------------------

fn banked_rom() -> Vec<u8> {
    // 1 MiB program ROM (byte = low address byte ^ bank) + 4 MiB of data ROM where every
    // byte is its 1 MiB bank number + 1.
    let mut rom = vec![0u8; PROGRAM_ROM_SIZE + 0x40_0000];
    for (i, byte) in rom[..PROGRAM_ROM_SIZE].iter_mut().enumerate() {
        *byte = (i as u8) ^ ((i >> 16) as u8);
    }
    for (i, byte) in rom[PROGRAM_ROM_SIZE..].iter_mut().enumerate() {
        *byte = (i >> 20) as u8 + 1;
    }
    rom
}

#[test]
fn program_rom_is_at_c0_and_in_the_upper_half_of_the_system_banks() {
    let chip = chip(banked_rom());
    assert_eq!(chip.rom_read(0xC0_1234), Some(0x34));
    assert_eq!(chip.rom_read(0xC3_1234), Some(0x34 ^ 3));
    assert_eq!(chip.rom_read(0x03_9234), Some(0x34 ^ 3));
    assert_eq!(chip.rom_read(0x83_9234), Some(0x34 ^ 3));
    // Banks past the 1 MiB program ROM mirror it.
    assert_eq!(chip.rom_read(0x13_9234), Some(0x34 ^ 3));
    assert_eq!(chip.rom_read(0x03_1234), None, "the lower half is not ROM");
    assert_eq!(chip.rom_read(0x40_0000), None);
    assert_eq!(chip.rom_read(0x70_0000), None);
}

#[test]
fn the_data_windows_default_to_banks_0_1_and_2() {
    let chip = chip(banked_rom());
    assert_eq!(chip.rom_read(0xD0_0000), Some(1));
    assert_eq!(chip.rom_read(0xDF_FFFF), Some(1));
    assert_eq!(chip.rom_read(0xE0_0000), Some(2));
    assert_eq!(chip.rom_read(0xF0_0000), Some(3));
    assert_eq!(chip.rom_read(0xFF_FFFF), Some(3));
}

#[test]
fn the_bank_registers_select_each_window_independently() {
    let mut chip = chip(banked_rom());
    write(&mut chip, 0x4831, 3);
    write(&mut chip, 0x4832, 0);
    write(&mut chip, 0x4833, 1);
    assert_eq!(chip.rom_read(0xD5_0000), Some(4));
    assert_eq!(chip.rom_read(0xE5_0000), Some(1));
    assert_eq!(chip.rom_read(0xF5_0000), Some(2));
    assert_eq!(read(&mut chip, 0x4831), 3);
    assert_eq!(read(&mut chip, 0x4833), 1);
}

#[test]
fn a_bank_register_beyond_the_data_rom_wraps_by_the_data_rom_size() {
    let mut rom = banked_rom();
    rom.truncate(PROGRAM_ROM_SIZE + 0x20_0000); // 2 MiB of data ROM
    let mut chip = chip(rom);
    write(&mut chip, 0x4831, 3); // 3 MiB mod 2 MiB = bank 1
    assert_eq!(chip.rom_read(0xD0_0000), Some(2));
}

#[test]
fn bank_registers_keep_three_bits() {
    let mut chip = chip(banked_rom());
    write(&mut chip, 0x4831, 0xFF);
    assert_eq!(read(&mut chip, 0x4831), 7);
}

#[test]
fn reset_restores_the_banks_and_the_rest_of_the_registers() {
    let mut chip = chip(banked_rom());
    write(&mut chip, 0x4831, 3);
    write(&mut chip, 0x4801, 9);
    write(&mut chip, 0x4834, 2);
    chip.reset();
    assert_eq!(chip.capture_state(), Spc7110State::reset(None));
}

#[test]
fn sram_is_8_kib_at_6000_of_the_system_banks() {
    assert_eq!(Spc7110::sram_offset(0x00_6000), Some(0));
    assert_eq!(Spc7110::sram_offset(0x3F_7FFF), Some(0x1FFF));
    assert_eq!(Spc7110::sram_offset(0x80_6123), Some(0x123));
    assert_eq!(Spc7110::sram_offset(0x00_8000), None);
    assert_eq!(Spc7110::sram_offset(0x00_5FFF), None);
    assert_eq!(Spc7110::sram_offset(0x70_6000), None);
}

#[test]
fn register_offsets_decode_in_the_system_banks_and_the_50_and_58_windows() {
    assert_eq!(Spc7110::register_offset(0x00_4800), Some(0x4800));
    assert_eq!(Spc7110::register_offset(0xBF_4842), Some(0x4842));
    assert_eq!(Spc7110::register_offset(0x00_4843), None);
    assert_eq!(Spc7110::register_offset(0x00_47FF), None);
    assert_eq!(Spc7110::register_offset(0x40_4800), None);
    assert_eq!(Spc7110::register_offset(0x50_1234), Some(0x4800));
    assert_eq!(Spc7110::register_offset(0x58_FFFF), Some(0x4808));
    assert_eq!(Spc7110::register_offset(0x51_0000), None);
}

#[test]
fn nonexistent_ports_report_themselves() {
    let mut chip = chip(banked_rom());
    assert!(!chip.write_register(0x4819, 1));
    assert!(!chip.write_register(0x4835, 1));
    assert_eq!(chip.read_register(0x4819), None);
    assert_eq!(chip.read_register(0x4835), None);
}

#[test]
fn peeking_never_consumes_the_data_ports() {
    let mut chip = chip(rom_with_streams(0x1000));
    start_decompression(&mut chip, 0);
    let before = chip.capture_state();
    assert_eq!(chip.peek_register(0x4800), Some(0));
    assert_eq!(chip.peek_register(0x4810), Some(0));
    assert_eq!(chip.peek_register(0x481A), Some(0));
    assert_eq!(chip.capture_state(), before);
    assert_eq!(read(&mut chip, 0x4800), b'T', "the stream did not move");
}

// --- the clock ------------------------------------------------------------------------------

#[test]
fn a_board_without_the_rtc_has_no_clock_ports() {
    let mut chip = chip(banked_rom());
    assert_eq!(chip.read_register(0x4842), None);
    assert!(
        chip.write_register(0x4840, 1),
        "writes are accepted and ignored"
    );
}

#[test]
fn the_clock_is_reached_through_4840_to_4842() {
    let start = SrtcTime {
        second: 56,
        minute: 34,
        hour: 12,
        day: 27,
        month: 3,
        year: 996,
        weekday: 1,
    };
    let mut chip = Spc7110::new(Rc::new(banked_rom()), Some(start), SnesVideoRegion::Ntsc);
    write(&mut chip, 0x4840, 1);
    write(&mut chip, 0x4841, 0x0C);
    write(&mut chip, 0x4841, 0);
    assert_eq!(read(&mut chip, 0x4842), 0x80);
    assert_eq!(read(&mut chip, 0x4841), 6);
    assert_eq!(read(&mut chip, 0x4841), 5);
}

#[test]
fn the_clock_runs_on_the_master_clock_and_survives_a_reset() {
    let start = SrtcTime::default();
    let mut chip = Spc7110::new(Rc::new(banked_rom()), Some(start), SnesVideoRegion::Ntsc);
    for _ in 0..21_477_272u32 {
        chip.tick_master_clock();
    }
    chip.reset();
    write(&mut chip, 0x4840, 1);
    write(&mut chip, 0x4841, 0x0C);
    write(&mut chip, 0x4841, 0);
    assert_eq!(read(&mut chip, 0x4841), 1, "one second passed");
}

#[test]
fn the_state_round_trips() {
    let mut chip = chip(rom_with_streams(0x1000));
    start_decompression(&mut chip, 2);
    for _ in 0..5 {
        read(&mut chip, 0x4800);
    }
    let saved = chip.capture_state();

    let mut restored = Spc7110::new(
        Rc::new(rom_with_streams(0x1000)),
        None,
        SnesVideoRegion::Ntsc,
    );
    restored.restore_state(&saved);

    assert_eq!(restored.capture_state(), saved);
    let rest: Vec<u8> = (5..64).map(|_| read(&mut restored, 0x4800)).collect();
    assert_eq!(rest, STRING[5..]);
}
