//! ROM-level coverage for the SPC7110 (nr-vhd).
//!
//! No SPC7110 test ROM exists (none is vendored, and none is published), and the three games
//! are commercial ROMs. A hand-built fixture drives the chip the way they do instead:
//! 65816 code picks a directory entry through `$4801-$4806`, then a fixed-address DMA copies
//! the decompressed bytes from `$50:0000` into WRAM through WMDATA. The compressed streams
//! are the three examples of fullsnes "SNES Cart SPC7110 Notes", each of which decompresses
//! to the same 64-byte string. The fixture also reads the data ROM through its bank register
//! and the direct-read port, multiplies, and uses SRAM.

use super::fixture_rom::FixtureRom;
use super::rom_runner::{RunConfig, RunExitReason, run_rom};
use crate::snes::spc7110::fullsnes_streams::{STRING, rom_with_streams};

const PROGRAM_ROM: usize = 0x10_0000;

/// Re-lays a [`FixtureRom`] (a 64 KiB LoROM whose code sits in bank 0 at `$8000-$FFFF`) as a
/// 3 MiB SPC7110 HiROM image: bank 0's upper half is the same `$00:8000-$FFFF`, the header
/// moves to `$FFC0` with map mode `$3A` and chipset `$F5`, and the data ROM carries the
/// fullsnes streams.
fn spc7110_image(lorom: &[u8]) -> Vec<u8> {
    let mut image = rom_with_streams(0x20_0000);
    image[..PROGRAM_ROM].fill(0);
    image[0x8000..0x1_0000].copy_from_slice(&lorom[..0x8000]);
    let header = 0xFFC0;
    image[header - 1] = 0x00; // custom chip subtype: SPC7110
    image[header + 0x15] = 0x3A; // HiROM/64K banks + SPC7110
    image[header + 0x16] = 0xF5; // ROM + custom chip + RAM + battery
    image[header + 0x17] = 0x0C;
    image[header + 0x18] = 0x03; // 8 KiB SRAM
    image
}

fn build_spc7110_fixture() -> Vec<u8> {
    let mut fixture = FixtureRom::new(b"SPC7110 FIXTURE");

    for mode in 0..3u16 {
        let dest = 0x1000 + mode * 0x100;
        // Directory base 0, entry `mode`, then the $4806 write that starts decompression.
        fixture.store_imm_abs(0x4801, 0x00);
        fixture.store_imm_abs(0x4802, 0x00);
        fixture.store_imm_abs(0x4803, 0x00);
        fixture.store_imm_abs(0x4804, mode as u8);
        fixture.store_imm_abs(0x4805, 0x00);
        fixture.store_imm_abs(0x4806, 0x00);
        // DMAP $08: A->B, fixed A-bus address; B-bus $80 = WMDATA; source $50:0000.
        fixture.setup_gpdma(0, 0x08, 0x80, 0x50_0000, 64);
        fixture.store_imm_abs(0x2181, (dest & 0xFF) as u8);
        fixture.store_imm_abs(0x2182, (dest >> 8) as u8);
        fixture.store_imm_abs(0x2183, 0x00);
        fixture.trigger_gpdma(0x01);
        for (i, &byte) in STRING.iter().enumerate() {
            fixture.lda_abs(dest + i as u16);
            fixture.branch_fail_if_ne(byte);
        }
    }

    // The data windows: MiB 0 of the data ROM holds the mode-0 stream's first byte ($68) at
    // $100 and MiB 1 is empty; $4831 swaps what window D shows.
    fixture.lda_long(0xD0_0100);
    fixture.branch_fail_if_ne(0x68);
    fixture.store_imm_abs(0x4831, 0x01);
    fixture.lda_long(0xD0_0100);
    fixture.branch_fail_if_ne(0x00);

    // Direct data ROM read: base $000100, no step options, reads $68 then the next byte.
    fixture.store_imm_abs(0x4811, 0x00);
    fixture.store_imm_abs(0x4812, 0x01);
    fixture.store_imm_abs(0x4813, 0x00);
    fixture.lda_abs(0x4810);
    fixture.branch_fail_if_ne(0x68);
    fixture.lda_abs(0x4811);
    fixture.branch_fail_if_ne(0x01);

    // 7 * 6 = 42.
    fixture.store_imm_abs(0x4820, 7);
    fixture.store_imm_abs(0x4821, 0);
    fixture.store_imm_abs(0x4824, 6);
    fixture.store_imm_abs(0x4825, 0);
    fixture.lda_abs(0x4828);
    fixture.branch_fail_if_ne(42);

    // Battery SRAM at $6000.
    fixture.store_imm_abs(0x6000, 0xA5);
    fixture.lda_abs(0x6000);
    fixture.branch_fail_if_ne(0xA5);

    fixture.pass_marker_and_idle();
    spc7110_image(&fixture.build())
}

#[test]
fn spc7110_fixture_decompresses_and_maps_through_real_cpu_code() {
    let result = run_rom(
        &build_spc7110_fixture(),
        "spc7110-fixture.sfc",
        RunConfig::new(0, 30),
    );
    assert!(
        result.passed && result.exit_reason == RunExitReason::PassMarker,
        "SPC7110 fixture should pass: {result:?}"
    );
}
