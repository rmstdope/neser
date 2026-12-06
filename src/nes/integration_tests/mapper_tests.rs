#[cfg(test)]
mod tests {
    use std::fs;

    use crate::nes::cartridge::Cartridge;
    use crate::nes::console::{Config, Nes, RamInitMode};
    use crate::nes::input::Button;
    use crate::nes::integration_tests::rom_test_runner::tests::run_nes_for_frames;
    use crate::platform::config::FrontendConfig;
    use crate::{
        setup_rom_console_test, setup_rom_crc_test, setup_rom_crc_test_with_input, setup_rom_test,
    };

    // bntest — BxROM (mapper 34) and AxROM (mapper 7) function tests
    // Verified output: PRG banks readable as hex digits, nametable mirroring pattern
    setup_rom_crc_test!(
        test_bntest_h,
        "roms/nes/automated_tests/bntest/bntest_h.nes",
        [(300, 3291074823)]
    );
    setup_rom_crc_test!(
        test_bntest_v,
        "roms/nes/automated_tests/bntest/bntest_v.nes",
        [(300, 4160665903)]
    );
    setup_rom_crc_test!(
        test_bntest_aorom,
        "roms/nes/automated_tests/bntest/bntest_aorom.nes",
        [(300, 1193424937)]
    );

    // FME-7 (Sunsoft FME-7, Mapper 69)
    // CRCs verified against expected screen output at frame 120.
    setup_rom_crc_test!(
        test_fme7acktest,
        "roms/nes/automated_tests/fme7acktest-r1/fme7acktest.nes",
        [(120, 4233388596)]
    );
    setup_rom_crc_test!(
        test_fme7ramtest,
        "roms/nes/automated_tests/fme7ramtest-r1/fme7ramtest.nes",
        [(120, 3645558466)]
    );

    // ================================================================
    // Holy Mapperel ROM Test Suite
    // PCB manufacturing test for multiple NES mappers.
    // Uses custom tile encoding (tiles 0x01-0x1A = A-Z).
    // Pass condition: "DETAILED TEST RESULT: 0000" in decoded nametable.
    // ================================================================

    /// Decode raw nametable tiles using holy-mapperel's tile encoding.
    /// Tiles 0x01-0x1A map to 'A'-'Z', tiles 0x20-0x7E are standard ASCII,
    /// tile 0x00 is space, everything else is '?'.
    fn decode_holymapperel_tiles(raw: &[u8]) -> String {
        raw.iter()
            .map(|&tile| {
                if (0x01..=0x1A).contains(&tile) {
                    (tile - 0x01 + b'A') as char
                } else if (0x20..=0x7E).contains(&tile) {
                    tile as char
                } else if tile == 0x00 {
                    ' '
                } else {
                    '?'
                }
            })
            .collect()
    }

    /// Read and decode holy-mapperel nametable text from the NES.
    fn read_holymapperel_console(nes: &Nes) -> String {
        let base_addr = nes.base_nametable_addr();
        let raw = nes.read_nametable_raw(base_addr, 32 * 30);
        decode_holymapperel_tiles(&raw)
            .as_bytes()
            .chunks(32)
            .map(|chunk| String::from_utf8_lossy(chunk).trim_end().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The longest a holy-mapperel ROM is run before its screen is read.
    const HOLYMAPPEREL_MAX_FRAMES: u32 = 60 * 30;

    /// The four hex digits after `DETAILED TEST RESULT: `, once all are drawn.
    ///
    /// Every holy-mapperel ROM here draws this line by frame ~400 and never
    /// changes it afterwards (only the `FLASH ID RESULT` bytes below it fill in
    /// later), so a test can stop as soon as it is complete.
    fn holymapperel_result_code(text: &str) -> Option<&str> {
        const LABEL: &str = "DETAILED TEST RESULT: ";
        let start = text.find(LABEL)? + LABEL.len();
        let code = text.get(start..start + 4)?;
        code.chars().all(|c| c.is_ascii_hexdigit()).then_some(code)
    }

    #[test]
    fn holymapperel_result_code_needs_all_four_digits() {
        assert_eq!(holymapperel_result_code("000 NROM\n32K PRG ROM"), None);
        assert_eq!(holymapperel_result_code("DETAILED TEST RESULT: 00"), None);
        assert_eq!(
            holymapperel_result_code("8K CHR ROM OK\nDETAILED TEST RESULT: 0000\nFLASH ID"),
            Some("0000")
        );
        assert_eq!(
            holymapperel_result_code("DETAILED TEST RESULT: 0010"),
            Some("0010")
        );
    }

    macro_rules! setup_holymapperel_test {
        ($test_name:ident, $rom_path:expr) => {
            setup_holymapperel_test!(@impl [] $test_name, $rom_path);
        };
        (ignored, $test_name:ident, $rom_path:expr) => {
            setup_holymapperel_test!(@impl [#[ignore]] $test_name, $rom_path);
        };
        (@impl [$($attr:tt)*] $test_name:ident, $rom_path:expr) => {
            #[test]
            $($attr)*
            fn $test_name() {
                let rom_data =
                    fs::read($rom_path).expect(concat!("ROM should load: ", $rom_path));
                let cartridge = Cartridge::load_from_file(
                    &rom_data,
                    $rom_path,
                    None,
                )
                .expect(concat!("ROM should parse: ", $rom_path));

                let mut config = Config {
                    frontend: FrontendConfig {
                        ram_init_mode: RamInitMode::Zero,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                config.nes.hardware_model =
                    crate::nes::console::HardwareModel::from_timing_mode(cartridge.rom_timing_mode());

                let mut nes =
                    Nes::new(crate::platform::app_context::AppContext::new_with_config(config));
                nes.insert_cartridge(cartridge);
                nes.reset(false);

                // Stop once the result is drawn rather than always running the cap.
                let mut frames = 0;
                let mut text = read_holymapperel_console(&nes);
                while frames < HOLYMAPPEREL_MAX_FRAMES && holymapperel_result_code(&text).is_none() {
                    run_nes_for_frames(&mut nes, 10);
                    frames += 10;
                    text = read_holymapperel_console(&nes);
                }
                let rom_name = $rom_path.split('/').last().unwrap();
                assert!(
                    text.contains("DETAILED TEST RESULT: 0000"),
                    "{} should pass with DETAILED TEST RESULT: 0000, but got:\n{}",
                    rom_name,
                    text
                );
            }
        };
    }

    // Mapper 0 (NROM)
    setup_holymapperel_test!(
        test_holymapperel_m0_p32k_c8k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M0_P32K_C8K_V.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m0_p32k_cr32k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M0_P32K_CR32K_V.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m0_p32k_cr8k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M0_P32K_CR8K_V.nes"
    );

    // Mapper 1 (SxROM / MMC1)
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c128k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C128K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c128k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C128K_S8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c128k_w8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C128K_W8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c32k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C32K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c32k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C32K_S8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_c32k_w8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_C32K_W8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p128k_cr8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P128K_CR8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p512k_cr8k_s32k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P512K_CR8K_S32K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p512k_cr8k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P512K_CR8K_S8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p512k_s32k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P512K_S32K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m1_p512k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M1_P512K_S8K.nes"
    );

    // Mapper 2 (UxROM)
    setup_holymapperel_test!(
        test_holymapperel_m2_p128k_cr8k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M2_P128K_CR8K_V.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m2_p128k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M2_P128K_V.nes"
    );

    // Mapper 3 (CNROM)
    setup_holymapperel_test!(
        test_holymapperel_m3_p32k_c32k_h,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M3_P32K_C32K_H.nes"
    );

    // Mapper 4 (TxROM / MMC3)
    setup_holymapperel_test!(
        test_holymapperel_m4_p128k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M4_P128K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m4_p128k_cr32k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M4_P128K_CR32K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m4_p128k_cr8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M4_P128K_CR8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m4_p256k_c256k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M4_P256K_C256K.nes"
    );

    // Mapper 7 (AxROM)
    setup_holymapperel_test!(
        test_holymapperel_m7_p128k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M7_P128K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m7_p128k_cr8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M7_P128K_CR8K.nes"
    );

    // Mapper 9 (PxROM / MMC2)
    setup_holymapperel_test!(
        test_holymapperel_m9_p128k_c64k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M9_P128K_C64K.nes"
    );

    // Mapper 10 (FxROM / MMC4)
    setup_holymapperel_test!(
        test_holymapperel_m10_p128k_c64k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M10_P128K_C64K_S8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m10_p128k_c64k_w8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M10_P128K_C64K_W8K.nes"
    );

    // Mapper 11 (Color Dreams)
    setup_holymapperel_test!(
        test_holymapperel_m11_p64k_c64k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M11_P64K_C64K_V.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m11_p64k_cr32k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M11_P64K_CR32K_V.nes"
    );

    // Mapper 28 (Action 53 / INL-ROM)
    setup_holymapperel_test!(
        test_holymapperel_m28_p512k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M28_P512K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m28_p512k_cr32k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M28_P512K_CR32K.nes"
    );

    // Mapper 34 (BNROM)
    setup_holymapperel_test!(
        test_holymapperel_m34_p128k_cr8k_h,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M34_P128K_CR8K_H.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m34_p128k_h,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M34_P128K_H.nes"
    );

    // Mapper 66 (GxROM)
    setup_holymapperel_test!(
        test_holymapperel_m66_p64k_c16k_v,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M66_P64K_C16K_V.nes"
    );

    // Mapper 69 (FME-7 / Sunsoft)
    setup_holymapperel_test!(
        test_holymapperel_m69_p128k_c64k_s8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M69_P128K_C64K_S8K.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m69_p128k_c64k_w8k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M69_P128K_C64K_W8K.nes"
    );

    // Mapper 78, Submapper 3 (IF-12 / Holy Diver)
    setup_holymapperel_test!(
        test_holymapperel_m78_3_p128k_c64k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M78.3_P128K_C64K.nes"
    );

    // Mapper 118 (TxSROM)
    setup_holymapperel_test!(
        test_holymapperel_m118_p128k_c64k,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M118_P128K_C64K.nes"
    );

    // Mapper 180 (UNROM variant / Crazy Climber)
    setup_holymapperel_test!(
        test_holymapperel_m180_p128k_cr8k_h,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M180_P128K_CR8K_H.nes"
    );
    setup_holymapperel_test!(
        test_holymapperel_m180_p128k_h,
        "roms/nes/automated_tests/holy-mapperel-bin-0.02/testroms/M180_P128K_H.nes"
    );

    // Homebrew Mappers

    // Mapper 31 (NSF / homebrew)
    setup_rom_console_test!(
        test_homebrew_31_test_16,
        "roms/nes/automated_tests/31_test_roms/31_test_16.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_32,
        "roms/nes/automated_tests/31_test_roms/31_test_32.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_64,
        "roms/nes/automated_tests/31_test_roms/31_test_64.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_128,
        "roms/nes/automated_tests/31_test_roms/31_test_128.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_256,
        "roms/nes/automated_tests/31_test_roms/31_test_256.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_512,
        "roms/nes/automated_tests/31_test_roms/31_test_512.nes",
        "PASS"
    );
    setup_rom_console_test!(
        test_homebrew_31_test_1024,
        "roms/nes/automated_tests/31_test_roms/31_test_1024.nes",
        "PASS"
    );

    // Mapper 28 (Action 53 / test28)
    // Requires Start button press to begin automated tests, then a soft reset
    // to complete the final bank-persistence check. Uses A=1 tile encoding
    // (same as Holy Mapperel), so we reuse the same tile decoder.
    #[test]
    fn test_homebrew_test28() {
        let rom_path = "roms/nes/automated_tests/test28-0.04/test28.nes";
        let rom_data = fs::read(rom_path).expect("ROM should load");
        let cartridge =
            Cartridge::load_from_file(&rom_data, rom_path, None).expect("ROM should parse");

        let mut config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                ..Default::default()
            },
            ..Default::default()
        };
        config.nes.hardware_model =
            crate::nes::console::HardwareModel::from_timing_mode(cartridge.rom_timing_mode());
        let mut nes = Nes::new(crate::platform::app_context::AppContext::new_with_config(
            config,
        ));
        nes.insert_cartridge(cartridge);
        nes.reset(false);

        // Phase 1: Boot and wait for interactive mode to display
        run_nes_for_frames(&mut nes, 120);

        // Phase 2: Press Start to begin automated tests
        nes.set_button(1, crate::nes::input::Button::Start, true);
        run_nes_for_frames(&mut nes, 2);
        nes.set_button(1, crate::nes::input::Button::Start, false);

        // Phase 3: Run automated tests (~17s for 512K ROM = ~1020 frames)
        // Wait 1500 frames (~25s) for generous margin
        run_nes_for_frames(&mut nes, 1500);

        // Phase 4: Trigger soft reset (preserves RAM, like pressing Reset button)
        // test28 displays "One last thing: Please press the Reset Button"
        // After reset, wrongbanks.s checks warm boot signature and bank persistence
        nes.reset(true);

        // Phase 5: Wait for result to display
        run_nes_for_frames(&mut nes, 120);

        // Phase 6: Verify the nametable text contains PASS!
        let text = read_holymapperel_console(&nes);
        assert!(
            text.contains("PASS!"),
            "test28 should show PASS! after reset, but got:\n{}",
            text
        );
    }

    // MMC3
    setup_rom_test!(
        test_mmc3_test_2_1_clocking,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/1-clocking.nes"
    );
    setup_rom_test!(
        test_mmc3_test_2_2_details,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/2-details.nes"
    );
    setup_rom_test!(
        test_mmc3_test_2_3_a12_clocking,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/3-A12_clocking.nes"
    );
    setup_rom_test!(
        test_mmc3_test_2_4_scanline_timing,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/4-scanline_timing.nes"
    );
    setup_rom_test!(
        test_mmc3_test_2_5_mmc3,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/5-MMC3.nes"
    );
    setup_rom_test!(
        test_mmc3_test_2_6_mmc3_alt,
        "roms/nes/automated_tests/mmc3_test_2/rom_singles/6-MMC3_alt.nes"
    );

    // MMC3 big CHR-RAM test (mmc3bigchrram)
    // Uses 16px-tall characters so nametable text cannot be decoded by read_nametable_text.
    // Instead we verify the final screen via frame CRC after pressing START to begin tests.
    setup_rom_crc_test_with_input!(
        test_mmc3bigchrram,
        "roms/nes/automated_tests/mmc3bigchrram-0.01/mmc3bigchrram.nes",
        [(10, Button::Start, true), (12, Button::Start, false),],
        [(612, 0x18B2C3DA)]
    );

    // ================================================================
    // MMC5 community test suite (mmc5test_v2 + exram)
    // Verifies MMC5 CHR banking and ExRAM behaviour via frame CRC
    // checkpoints. mmc5test_v2 is interactive and uses scripted input;
    // exram (copper bars demo) runs unattended.
    // ================================================================

    setup_rom_crc_test!(
        test_mmc5_exram_crc_sequence,
        "roms/nes/automated_tests/exram/mmc5exram.nes",
        // NESER's own output, re-pinned for Mesen2's power-on alignment in nr-f6o: the
        // copper bars' positions depend on it. Each checkpoint is now within 25 pixels of
        // Mesen2's capture (9-11% of pixels differed with the old alignment).
        [
            (60, 0x77C968EFu32),
            (120, 0x8D17137Au32),
            (180, 0xBD9EC54Cu32),
            (240, 0x4B5A6EA4u32),
            (300, 0x0EB170D6u32),
            (360, 0x857F0B8Fu32),
            (420, 0x230879C6u32),
        ]
    );

    // mmc5test_v2: Interactive CHR bank test ROM.
    // Cycles through 4 bank orders (Right button), then toggles
    // OBJ pattern table (A), BG pattern table (B), and EXRAM mode (Select).
    setup_rom_crc_test_with_input!(
        test_mmc5test_v2_chr_banking,
        "roms/nes/automated_tests/mmc5test_v2/mmc5test.nes",
        [
            // Bank order 0 → 1
            (62, Button::Right, true),
            (64, Button::Right, false),
            // Bank order 1 → 2
            (122, Button::Right, true),
            (124, Button::Right, false),
            // Bank order 2 → 3
            (182, Button::Right, true),
            (184, Button::Right, false),
            // Toggle OBJ pattern table
            (242, Button::A, true),
            (244, Button::A, false),
            // Toggle BG pattern table
            (302, Button::B, true),
            (304, Button::B, false),
            // Toggle EXRAM mode
            (362, Button::Select, true),
            (364, Button::Select, false),
        ],
        [
            (60, 0xD5004B41u32),  // Bank order 0, initial state
            (120, 0x3474E3F9u32), // Bank order 1
            (180, 0x40114FC8u32), // Bank order 2
            (240, 0xDB5A3579u32), // Bank order 3
            (300, 0xEF42C8C6u32), // Bank order 3 + OBJ pattern toggled
            (360, 0x866A1D08u32), // Bank order 3 + OBJ + BG pattern toggled
            (420, 0x7AFF2B53u32), // Bank order 3 + OBJ + BG + EXRAM toggled
        ]
    );

    fn build_mapper95_test_rom() -> Vec<u8> {
        let prg_rom_banks_16k = 8u8;
        let chr_rom_banks_8k = 1u8;

        let mut rom = Vec::new();
        rom.extend_from_slice(b"NES\x1A");
        rom.push(prg_rom_banks_16k);
        rom.push(chr_rom_banks_8k);
        rom.push(0xF0);
        rom.push(0x50);
        rom.extend_from_slice(&[0u8; 8]);

        let prg_size = prg_rom_banks_16k as usize * 16 * 1024;
        let mut prg = vec![0xEA; prg_size];
        let program: [u8; 33] = [
            0xA9, 0x06, 0x8D, 0x00, 0x80, 0xA9, 0x01, 0x8D, 0x01, 0x80, 0xA9, 0x07, 0x8D, 0x00,
            0x80, 0xA9, 0x02, 0x8D, 0x01, 0x80, 0xA9, 0x00, 0x8D, 0x00, 0x80, 0xA9, 0x20, 0x8D,
            0x01, 0x80, 0x4C, 0x1E, 0x80,
        ];
        prg[0..program.len()].copy_from_slice(&program);

        let reset_vector = 0x8000u16;
        let vector_base = prg_size - 6;
        prg[vector_base..vector_base + 2].copy_from_slice(&reset_vector.to_le_bytes());
        prg[vector_base + 2..vector_base + 4].copy_from_slice(&reset_vector.to_le_bytes());
        prg[vector_base + 4..vector_base + 6].copy_from_slice(&reset_vector.to_le_bytes());

        rom.extend_from_slice(&prg);
        rom.extend(std::iter::repeat_n(
            0u8,
            chr_rom_banks_8k as usize * 8 * 1024,
        ));

        rom
    }

    #[test]
    fn test_mapper95_in_memory_rom_crc_sequence() {
        let rom_path = "in-memory/mapper95-test.nes";
        let rom_data = build_mapper95_test_rom();
        let cartridge = Cartridge::load_from_file(&rom_data, rom_path, None)
            .expect("in-memory mapper95 ROM should parse");

        let config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut nes = Nes::new(crate::platform::app_context::AppContext::new_with_config(
            config,
        ));
        nes.insert_cartridge(cartridge);
        nes.reset(false);

        // Rendering stays off and the palette is never written, so every frame is the
        // backdrop colour at $3F00: $09 from the power-up palette (nr-aph), solid #083A00.
        let expected_crcs = [0xB03F598B, 0xB03F598B, 0xB03F598B];
        for (index, expected_crc) in expected_crcs.iter().enumerate() {
            run_nes_for_frames(&mut nes, 60);
            let crc = nes.get_screen_buffer().crc32();
            assert_eq!(
                crc,
                *expected_crc,
                "unexpected frame CRC at checkpoint {} for in-memory mapper95 ROM",
                index + 1
            );
        }
    }

    #[test]
    fn test_complex_mapper_files_document_limitations() {
        let mapper_registry = fs::read_to_string("src/nes/cartridge/mapper.rs")
            .expect("mapper registry source should be readable");

        let mut mapper_files: Vec<String> = mapper_registry
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                if !trimmed.starts_with("use super::") || !trimmed.ends_with("Mapper;") {
                    return None;
                }

                let module_path = trimmed.strip_prefix("use super::")?;
                let (manufacturer, rest) = module_path.split_once("::")?;
                let (module, _) = rest.split_once("::")?;
                Some(format!("src/nes/cartridge/{}/{}.rs", manufacturer, module))
            })
            .collect();

        mapper_files.sort();
        mapper_files.dedup();

        assert!(
            !mapper_files.is_empty(),
            "expected mapper module list to be non-empty"
        );

        for mapper_file in mapper_files {
            let source = fs::read_to_string(&mapper_file)
                .unwrap_or_else(|error| panic!("failed to read {}: {}", mapper_file, error));

            let has_limitations_docs =
                source.contains("Known Limitations") || source.contains("Known Issues");

            assert!(
                has_limitations_docs,
                "{} is missing a searchable limitations section",
                mapper_file
            );
        }
    }

    // TODO Submappers

    // ================================================================
    // VRC6 community test suite (vrc6test)
    // Tests CHR banking and nametable mirroring for Mapper 24 (VRC6a) and Mapper 26 (VRC6b).
    // Reports pass/fail via console text: "All Tests Passed!"
    // ================================================================

    setup_rom_console_test!(
        test_vrc6test24,
        "roms/nes/automated_tests/vrc6test/vrc6test24.nes",
        "ALL TESTS PASSED!"
    );
    setup_rom_console_test!(
        test_vrc6test26,
        "roms/nes/automated_tests/vrc6test/vrc6test26.nes",
        "ALL TESTS PASSED!"
    );

    // ================================================================
    // Mapper Verification Suite — custom test ROMs
    // Tests PRG/CHR banking, nametable mirroring, IRQ, PRG-RAM,
    // and bus conflicts across mappers 0,1,2,3,4,7 with submapper variants.
    // ================================================================
    // Combined Mapper Verification ROMs (all tests per mapper/submapper)
    // ================================================================

    // ================================================================
    // Mapper 0 (NROM), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m000_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m000.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m000_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m000.0.nes"
    );

    // ================================================================
    // Mapper 1 (MMC1), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m001_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m001.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m001_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m001.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m001_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m001.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m001_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m001.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m001_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m001.0.nes"
    );

    // ================================================================
    // Mapper 1, Submapper 5 (Fixed PRG)
    // ================================================================

    setup_rom_test!(
        test_mv_m001_5_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m001.5_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m001_5_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m001.5.nes"
    );

    // ================================================================
    // Mapper 2 (UxROM), Submapper 0 (bus conflicts unspecified; not asserted)
    // ================================================================

    setup_rom_test!(
        test_mv_m002_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m002.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m002_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m002.0.nes"
    );

    // ================================================================
    // Mapper 2, Submapper 1 (No Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m002_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m002.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m002_1_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m002.1_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m002_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m002.1.nes"
    );

    // ================================================================
    // Mapper 2, Submapper 2 (AND-type Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m002_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m002.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m002_2_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m002.2_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m002_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m002.2.nes"
    );

    // ================================================================
    // Mapper 3 (CNROM), Submapper 0 (bus conflicts unspecified; not asserted)
    // ================================================================

    setup_rom_test!(
        test_mv_m003_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m003.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m003_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m003.0.nes"
    );

    // ================================================================
    // Mapper 3, Submapper 1 (No Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m003_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m003.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m003_1_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m003.1_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m003_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m003.1.nes"
    );

    // ================================================================
    // Mapper 3, Submapper 2 (AND-type Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m003_2_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m003.2_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m003_2_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m003.2_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m003_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m003.2.nes"
    );

    // ================================================================
    // Mapper 4 (MMC3), Submapper 0 (Sharp IRQ)
    // ================================================================

    setup_rom_test!(
        test_mv_m004_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m004_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m004.0.nes"
    );

    // ================================================================
    // Mapper 4, Submapper 1 (MMC6)
    // Console-verified: the MMC6 has no RAM at $6000 for the status byte.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m004_1_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.1_irq.nes"
    );
    setup_rom_console_test!(
        test_mv_m004_1_mmc6_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m004.1_mmc6_prg_ram.nes"
    );
    setup_rom_console_test!(
        test_mv_m004_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m004.1.nes"
    );

    // ================================================================
    // Mapper 5 (MMC5), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m005_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_multiplier,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_multiplier.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_exram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_exram.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_mmc5_chr,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_mmc5_chr.nes"
    );
    setup_rom_test!(
        test_mv_m005_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m005.0.nes"
    );

    // MMC5 rendering-dependent verification (CRC-based)
    setup_rom_crc_test!(
        test_mv_m005_0_mmc5_ext_attr,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_mmc5_ext_attr.nes",
        [(60, 38994255u32)]
    );
    setup_rom_crc_test!(
        test_mv_m005_0_mmc5_split,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_mmc5_split.nes",
        [(60, 3442676414u32)]
    );
    setup_rom_crc_test!(
        test_mv_m005_0_mmc5_sprite_chr,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m005.0_mmc5_sprite_chr.nes",
        [(60, 2467964881u32)]
    );

    // ================================================================
    // Mapper 6 (Front Fareast Magic Card), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m006_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m006.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m006.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m006.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m006.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m006.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m006.0.nes"
    );
    setup_rom_test!(
        test_mv_m006_0_modes,
        "roms/nes/automated_tests/mapper_verification/bin/m006.0_modes.nes"
    );

    // ================================================================
    // Mapper 7 (AxROM), Submapper 0 (No Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m007_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m007_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m007_0_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.0_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m007_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m007.0.nes"
    );

    // ================================================================
    // Mapper 7, Submapper 1 (No Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m007_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m007_1_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.1_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m007_1_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.1_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m007_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m007.1.nes"
    );

    // ================================================================
    // Mapper 7, Submapper 2 (AND-type Bus Conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m007_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m007_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m007_2_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m007.2_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m007_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m007.2.nes"
    );

    // ================================================================
    // Mapper 8 (SMC GNROM mode 4), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m008_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m008.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m008_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m008.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m008_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m008.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m008_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m008.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m008_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m008.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m008_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m008.0.nes"
    );

    // ================================================================
    // Mapper 9 (MMC2), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m009_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m009.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m009_0_chr_latch,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m009.0_chr_latch.nes"
    );
    setup_rom_test!(
        test_mv_m009_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m009.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m009_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m009.0.nes"
    );

    // ================================================================
    // Mapper 10 (MMC4), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m010_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m010.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m010_0_chr_latch,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m010.0_chr_latch.nes"
    );
    setup_rom_test!(
        test_mv_m010_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m010.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m010_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m010.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m010_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m010.0.nes"
    );

    // ================================================================
    // Mapper 11 (Color Dreams), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m011_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m011.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m011_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m011.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m011_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m011.0.nes"
    );

    // ================================================================
    // Mapper 11 (Color Dreams), Submapper 1 — No Bus Conflicts
    // ================================================================

    setup_rom_test!(
        test_mv_m011_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m011.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m011_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m011.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m011_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m011.1.nes"
    );

    // ================================================================
    // Mapper 12 (SL-5020B / MMC3 + outer CHR), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m012_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m012.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m012_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m012.0.nes"
    );

    // ================================================================
    // Mapper 13 (CPROM), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m013_0_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m013.0_chr_ram_banking.nes"
    );
    setup_rom_test!(
        test_mv_m013_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m013.0.nes"
    );

    // ================================================================
    // Mapper 14 (SL-1632 / MMC3+VRC2 hybrid), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m014_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_vrc2,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m014.0_vrc2.nes"
    );
    setup_rom_test!(
        test_mv_m014_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m014.0.nes"
    );

    // ================================================================
    // Mapper 15 (K-1029 multicart), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m015_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m015.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m015.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m015.0.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_mode0,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m015.0_mode0.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_mode2,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m015.0_mode2.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_mode3,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m015.0_mode3.nes"
    );
    setup_rom_test!(
        test_mv_m015_0_modes_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m015.0_modes.nes"
    );

    // ================================================================
    // Mapper 16 (Bandai FCG), Submapper 4 (FCG-1/2)
    // ================================================================

    setup_rom_test!(
        test_mv_m016_4_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.4_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_4_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.4_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_4_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.4_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m016_4_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.4_irq.nes"
    );
    setup_rom_test!(
        test_mv_m016_4_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m016.4.nes"
    );

    // ================================================================
    // Mapper 16 (Bandai FCG), Submapper 0 (unspecified — dual-address)
    // Tests the $6000-based register path (matching FCG-1/2 behavior).
    // ================================================================

    setup_rom_test!(
        test_mv_m016_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m016_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m016_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m016.0.nes"
    );

    // ================================================================
    // Mapper 16 (Bandai FCG), Submapper 5 (LZ93D50)
    // ================================================================

    setup_rom_test!(
        test_mv_m016_5_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.5_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_5_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.5_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m016_5_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.5_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m016_5_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m016.5_irq.nes"
    );
    setup_rom_test!(
        test_mv_m016_5_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m016.5.nes"
    );

    // ================================================================
    // Mapper 18 (Jaleco SS 88006), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m018_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m018.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m018_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m018.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m018_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m018.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m018_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m018.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m018_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m018.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m018_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m018.0.nes"
    );

    // ================================================================
    // Mapper 19 (Namco 129/163), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m019_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_nt_from_chr,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_nt_from_chr.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m019_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m019.0.nes"
    );

    // ================================================================
    // Mapper 19 (Namco 129/163), Submapper 2 (no expansion audio)
    // ================================================================

    setup_rom_test!(
        test_mv_m019_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m019_2_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.2_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m019_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m019_2_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m019.2_irq.nes"
    );
    setup_rom_test!(
        test_mv_m019_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m019.2.nes"
    );

    // ================================================================
    // Mapper 21 (VRC4a/VRC4c), Submapper 1 (VRC4a)
    // ================================================================

    setup_rom_test!(
        test_mv_m021_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m021_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m021_1_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.1_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m021_1_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.1_irq.nes"
    );
    setup_rom_test!(
        test_mv_m021_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m021.1.nes"
    );

    // ================================================================
    // Mapper 21 (VRC4a/VRC4c), Submapper 2 (VRC4c)
    // ================================================================

    setup_rom_test!(
        test_mv_m021_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m021_2_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.2_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m021_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m021_2_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m021.2_irq.nes"
    );
    setup_rom_test!(
        test_mv_m021_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m021.2.nes"
    );

    // ================================================================
    // Mapper 22 (VRC2a), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m022_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m022.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m022_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m022.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m022_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m022.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m022_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m022.0.nes"
    );

    // ================================================================
    // Mapper 23 (VRC4e/VRC4f/VRC2b), Submapper 1 (VRC4f)
    // ================================================================

    setup_rom_test!(
        test_mv_m023_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_1_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.1_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m023_1_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.1_irq.nes"
    );
    setup_rom_test!(
        test_mv_m023_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m023.1.nes"
    );

    // ================================================================
    // Mapper 23 (VRC4e/VRC4f/VRC2b), Submapper 2 (VRC4e)
    // ================================================================

    setup_rom_test!(
        test_mv_m023_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_2_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.2_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m023_2_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.2_irq.nes"
    );
    setup_rom_test!(
        test_mv_m023_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m023.2.nes"
    );

    // ================================================================
    // Mapper 23 (VRC4e/VRC4f/VRC2b), Submapper 3 (VRC2b)
    // ================================================================

    setup_rom_test!(
        test_mv_m023_3_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.3_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_3_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.3_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m023_3_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m023.3_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m023_3_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m023.3.nes"
    );

    // ================================================================
    // Mapper 24 (VRC6a), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m024_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m024.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m024_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m024.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m024_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m024.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m024_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m024.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m024_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m024.0.nes"
    );

    // ================================================================
    // Mapper 25 (VRC4b/VRC4d/VRC2c), Submapper 1 (VRC4b)
    // ================================================================

    setup_rom_test!(
        test_mv_m025_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_1_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.1_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m025_1_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.1_irq.nes"
    );
    setup_rom_test!(
        test_mv_m025_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m025.1.nes"
    );

    // ================================================================
    // Mapper 25 (VRC4b/VRC4d/VRC2c), Submapper 2 (VRC4d)
    // ================================================================

    setup_rom_test!(
        test_mv_m025_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_2_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.2_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m025_2_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.2_irq.nes"
    );
    setup_rom_test!(
        test_mv_m025_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m025.2.nes"
    );

    // ================================================================
    // Mapper 25 (VRC4b/VRC4d/VRC2c), Submapper 3 (VRC2c)
    // ================================================================

    setup_rom_test!(
        test_mv_m025_3_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.3_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_3_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.3_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m025_3_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m025.3_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m025_3_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m025.3.nes"
    );

    // ================================================================
    // Mapper 26 (VRC6b), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m026_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m026.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m026_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m026.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m026_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m026.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m026_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m026.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m026_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m026.0.nes"
    );

    // ================================================================
    // Mapper 28 (Action 53), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m028_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m028.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m028_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m028.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m028_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m028.0.nes"
    );

    // ================================================================
    // Mapper 29 (Sealie Computing), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m029_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m029.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m029_0_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m029.0_chr_ram_banking.nes"
    );
    setup_rom_test!(
        test_mv_m029_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m029.0.nes"
    );

    // ================================================================
    // Mapper 30 (UNROM 512), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m030_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_0_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.0_chr_ram_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_0_bus_conflicts,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.0_bus_conflicts.nes"
    );
    setup_rom_test!(
        test_mv_m030_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m030.0.nes"
    );

    // ================================================================
    // Mapper 30 (UNROM 512), Submapper 1 (flashable, no bus conflicts)
    // ================================================================

    setup_rom_test!(
        test_mv_m030_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_1_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.1_chr_ram_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m030.1.nes"
    );

    // ================================================================
    // Mapper 30 (UNROM 512), Submapper 2 (1-screen switchable)
    // ================================================================

    setup_rom_test!(
        test_mv_m030_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_2_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.2_chr_ram_banking.nes"
    );
    setup_rom_test!(
        test_mv_m030_2_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m030.2_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m030_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m030.2.nes"
    );

    // ================================================================
    // Mapper 31 (NSF subset), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m031_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m031.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m031_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m031.0.nes"
    );

    // ================================================================
    // Mapper 32 (Irem G-101), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m032_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m032_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m032_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m032_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m032_0_prg_mode,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.0_prg_mode.nes"
    );
    setup_rom_test!(
        test_mv_m032_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m032.0.nes"
    );

    // ================================================================
    // Mapper 32 (Irem G-101), Submapper 1 (Major League)
    // ================================================================

    setup_rom_test!(
        test_mv_m032_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m032_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m032_1_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.1_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m032_1_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m032.1_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m032_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m032.1.nes"
    );

    // ================================================================
    // Mapper 33 (Taito TC0190), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m033_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m033.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m033_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m033.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m033_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m033.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m033_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m033.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m033_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m033.0.nes"
    );

    // ================================================================
    // Mapper 34, Submapper 0 (BNROM/NINA-001 combined)
    // ================================================================

    setup_rom_test!(
        test_mv_m034_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m034_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m034_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m034_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m034.0.nes"
    );

    // ================================================================
    // Mapper 34, Submapper 1 (NINA-001)
    // ================================================================

    setup_rom_test!(
        test_mv_m034_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m034_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m034_1_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.1_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m034_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m034.1.nes"
    );

    // ================================================================
    // Mapper 34, Submapper 2 (BNROM)
    // ================================================================

    setup_rom_test!(
        test_mv_m034_2_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m034.2_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m034_2_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m034.2.nes"
    );

    // ================================================================
    // Mapper 35 (J.Y. Company ASIC), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m035_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m035.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m035_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m035.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m035_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m035.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m035_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m035.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m035_0_multiplier,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m035.0_multiplier.nes"
    );
    setup_rom_test!(
        test_mv_m035_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m035.0.nes"
    );

    // ================================================================
    // Mapper 36 (TXC 01-22000-400), Submapper 0
    // Uses console verification because $6000-$7FFF has no PRG-RAM.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m036_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m036.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m036_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m036.0_chr_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m036_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m036.0.nes"
    );

    // ================================================================
    // Mapper 37 (SMB + Tetris + Nintendo World Cup), Submapper 0
    // Uses console verification because $6000-$7FFF is mapper control.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m037_0_block_select,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m037.0_block_select.nes"
    );
    setup_rom_console_test!(
        test_mv_m037_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m037.0_nametable.nes"
    );
    setup_rom_console_test!(
        test_mv_m037_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m037.0_irq.nes"
    );
    setup_rom_console_test!(
        test_mv_m037_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m037.0.nes"
    );

    // ================================================================
    // Mapper 38 (Bit Corp. PCI556), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m038_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m038.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m038_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m038.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m038_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m038.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m038_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m038.0.nes"
    );

    // ================================================================
    // Mapper 39 (BNROM clone / Study & Game 32-in-1), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m039_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m039.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m039_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m039.0.nes"
    );

    // ================================================================
    // Mapper 40 (NTDEC 2722), Submapper 0
    // Uses console verification because $6000-$7FFF is PRG-ROM.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m040_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m040.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m040_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m040.0.nes"
    );

    // ================================================================
    // Mapper 41 (Caltron 6-in-1), Submapper 0
    // Uses console verification because $6000-$67FF is mapper control.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m041_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m041.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m041_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m041.0_nametable.nes"
    );
    setup_rom_console_test!(
        test_mv_m041_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m041.0.nes"
    );

    // ================================================================
    // Mapper 42 (Mario Baby / Ai Senshi Nicol), Submapper 0
    // Uses console verification because $6000-$7FFF is PRG-ROM.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m042_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m042.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m042_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m042.0_chr_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m042_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m042.0_nametable.nes"
    );
    setup_rom_console_test!(
        test_mv_m042_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m042.0_irq.nes"
    );
    setup_rom_console_test!(
        test_mv_m042_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m042.0.nes"
    );

    // ================================================================
    // Mapper 43 (TONY-I / YS-612), Submapper 0
    // Uses console verification because $6000-$7FFF is PRG-ROM and control is at $4022.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m043_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m043.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m043_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m043.0.nes"
    );

    // ================================================================
    // Mapper 44 (Super Big 7-in-1), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m044_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_block_select,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_block_select.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m044.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m044_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m044.0.nes"
    );

    // ================================================================
    // Mapper 45 (GA23C multicart), Submapper 0
    // Uses console verification because $6000-$6001 are mapper control.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m045_0_block_select,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m045.0_block_select.nes"
    );
    setup_rom_console_test!(
        test_mv_m045_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m045.0_nametable.nes"
    );
    setup_rom_console_test!(
        test_mv_m045_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m045.0_irq.nes"
    );
    setup_rom_console_test!(
        test_mv_m045_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m045.0.nes"
    );
    // The console tests above read tile indices, so they cannot see a font
    // that is mapped wrongly. This pins the rendered frame (readable results
    // and PASSED) so the CHR outer registers the ROM programs keep the whole
    // 2 KB font window intact (nr-7vag).
    setup_rom_crc_test!(
        test_mv_m045_0_combined_renders_readable_text,
        "roms/nes/automated_tests/mapper_verification/bin/m045.0.nes",
        [(900, 3864031118)]
    );

    // ================================================================
    // Mapper 46 (Rumble Station), Submapper 0
    // Uses console verification because $6000-$7FFF is mapper control.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m046_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m046.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m046_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m046.0_chr_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m046_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m046.0.nes"
    );

    // ================================================================
    // Mapper 47 (Super Spike V'Ball + Nintendo World Cup), Submapper 0
    // Uses console verification because $6000-$7FFF is mapper control.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m047_0_block_select,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m047.0_block_select.nes"
    );
    setup_rom_console_test!(
        test_mv_m047_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m047.0_nametable.nes"
    );
    setup_rom_console_test!(
        test_mv_m047_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m047.0_irq.nes"
    );
    setup_rom_console_test!(
        test_mv_m047_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m047.0.nes"
    );

    // ================================================================
    // Mapper 48 (Taito TC0690), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m048_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m048.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m048_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m048.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m048_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m048.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m048_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m048.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m048_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m048.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m048_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m048.0.nes"
    );

    // ================================================================
    // Mapper 64 (RAMBO-1), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m064_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m064.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m064_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m064.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m064_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m064.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m064_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m064.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m064_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m064.0.nes"
    );

    // ================================================================
    // Mapper 65 (Irem H3001), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m065_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m065.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m065_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m065.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m065_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m065.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m065_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m065.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m065_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m065.0.nes"
    );

    // ================================================================
    // Mapper 66 (GxROM), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m066_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m066.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m066_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m066.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m066_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m066.0.nes"
    );

    // ================================================================
    // Mapper 67 (Sunsoft 3), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m067_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m067.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m067_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m067.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m067_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m067.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m067_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m067.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m067_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m067.0.nes"
    );

    // ================================================================
    // Mapper 68 (Sunsoft 4), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m068_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m068.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m068_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m068.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m068_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m068.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m068_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m068.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m068_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m068.0.nes"
    );

    // ================================================================
    // Mapper 69 (Sunsoft FME-7), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m069_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m069.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m069_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m069.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m069_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m069.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m069_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m069.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m069_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m069.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m069_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m069.0.nes"
    );

    // ================================================================
    // Mapper 70 (Bandai), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m070_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m070.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m070_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m070.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m070_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m070.0.nes"
    );

    // ================================================================
    // Mapper 71 (Camerica), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m071_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m071.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m071_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m071.0.nes"
    );

    // ================================================================
    // Mapper 72 (Jaleco JF-17), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m072_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m072.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m072_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m072.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m072_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m072.0.nes"
    );

    // ================================================================
    // Mapper 73 (VRC3), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m073_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m073.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m073_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m073.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m073_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m073.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m073_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m073.0.nes"
    );

    // ================================================================
    // Mapper 74 (MMC3 variant with CHR-RAM), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m074_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_prg_ram,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_prg_ram.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_write_protect,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m074.0_write_protect.nes"
    );
    setup_rom_test!(
        test_mv_m074_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m074.0.nes"
    );

    // ================================================================
    // Mapper 75 (VRC1), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m075_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m075.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m075_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m075.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m075_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m075.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m075_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m075.0.nes"
    );

    // ================================================================
    // Mapper 99 (VS System), Submapper 0 — standard 32KB PRG
    // $4016 bit 2 controls CHR bank switching. Four-screen mirroring.
    // ================================================================

    setup_rom_test!(
        test_mv_m099_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m099.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m099_0_four_screen,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m099.0_four_screen.nes"
    );
    setup_rom_test!(
        test_mv_m099_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m099.0.nes"
    );

    // ================================================================
    // Mapper 99 (VS System), Submapper 1 — 40KB PRG variant
    // $4016 bit 2 controls both PRG slot 0 and CHR bank switching.
    // ================================================================

    setup_rom_test!(
        test_mv_m099_1_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m099.1_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m099_1_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m099.1_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m099_1_four_screen,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m099.1_four_screen.nes"
    );
    setup_rom_test!(
        test_mv_m099_1_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m099.1.nes"
    );

    // ================================================================
    // Mapper 119 (TQROM), Submapper 0
    // ================================================================

    setup_rom_test!(
        test_mv_m119_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m119.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m119_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m119.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m119_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m119.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m119_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m119.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m119_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m119.0.nes"
    );

    // ================================================================
    // Mapper 151 (VRC1 on VS System), Submapper 0
    // Same banking as VRC1 but four-screen mirroring (hardwired)
    // and full 8-bit CHR registers ($E000/$F000).
    // ================================================================

    setup_rom_test!(
        test_mv_m151_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m151.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m151_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m151.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m151_0_four_screen,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m151.0_four_screen.nes"
    );
    setup_rom_test!(
        test_mv_m151_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m151.0.nes"
    );

    // ================================================================
    // Mapper 158 (Tengen 800037 — RAMBO-1 with CHR-bit7 CIRAM A10), Submapper 0
    // Mirroring driven by CHR bank bit 7 instead of $A000 register.
    // ================================================================

    setup_rom_test!(
        test_mv_m158_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m158.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m158_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m158.0_chr_banking.nes"
    );
    setup_rom_test!(
        test_mv_m158_0_irq,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m158.0_irq.nes"
    );
    setup_rom_test!(
        test_mv_m158_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m158.0.nes"
    );

    // ================================================================
    // Mapper 207 (Taito X1-005 Alternate Mirroring), Submapper 0
    // Identical to Mapper 80 but with per-pair nametable select via
    // CHR register bit 7. Registers at $7EF0–$7EFF → console verification.
    // ================================================================

    setup_rom_console_test!(
        test_mv_m207_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m207.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m207_0_chr_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m207.0_chr_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m207_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m207.0.nes"
    );

    // ================================================================
    // Mapper 154 (NAMCOT-3453 — Devil Man), Submapper 0
    // Mapper 88 (Namcot 3443) + bit-6 one-screen mirroring on all
    // $8000–$FFFF writes. M=0 → Single Screen A, M=1 → Single Screen B.
    // ================================================================

    setup_rom_test!(
        test_mv_m154_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m154.0_prg_banking.nes"
    );
    setup_rom_test!(
        test_mv_m154_0_nametable,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m154.0_nametable.nes"
    );
    setup_rom_test!(
        test_mv_m154_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m154.0.nes"
    );

    // ================================================================
    // Mapper 111 (GTROM / Cheapocabra), Submapper 0
    // Uses console verification; $7000-$7FFF is register mirror,
    // $6000-$6FFF is unmapped (no PRG-RAM).
    // ================================================================

    setup_rom_console_test!(
        test_mv_m111_0_prg_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m111.0_prg_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m111_0_chr_ram_banking,
        "roms/nes/automated_tests/mapper_verification/bin/rom_singles/m111.0_chr_ram_banking.nes"
    );
    setup_rom_console_test!(
        test_mv_m111_0_combined,
        "roms/nes/automated_tests/mapper_verification/bin/m111.0.nes"
    );

    // ================================================================
    // GTROM_CC_Test1 — CHR RAM bank-switching functional test
    // Input: D(60f), R(60f), U(60f), L(60f), Select(1f),
    //        D(60f), R(60f), U(60f), L(60f)
    // CRC captured after each button hold completes.
    // ================================================================

    fn load_gtrom_cc_test1() -> Nes {
        let rom_path = "roms/nes/automated_tests/GTROM_CC_Test1/GTROM_CC_Test1.nes";
        let rom_data = fs::read(rom_path).expect("GTROM_CC_Test1 ROM should load");
        let cartridge = Cartridge::load_from_file(&rom_data, rom_path, None)
            .expect("GTROM_CC_Test1 ROM should parse");
        let config = Config {
            frontend: FrontendConfig {
                ram_init_mode: RamInitMode::Zero,
                ..Default::default()
            },
            ..Config::default()
        };
        let mut nes = Nes::new(crate::platform::app_context::AppContext::new_with_config(
            config,
        ));
        nes.insert_cartridge(cartridge);
        nes.reset(false);
        nes
    }

    fn hold_button(nes: &mut Nes, button: Button, frames: u32) {
        nes.set_button(1, button, true);
        run_nes_for_frames(nes, frames);
        nes.set_button(1, button, false);
        // 5-frame settle after release so the ROM processes the input before the next action
        run_nes_for_frames(nes, 5);
    }

    fn capture_gtrom_checkpoint(nes: &Nes, label: &str, checkpoints: &mut Vec<u32>) {
        let screen = nes.get_screen_buffer();
        let crc = screen.crc32();
        if std::env::var_os("NESER_CAPTURE_SCREEN").is_some() {
            let rgb = screen.snapshot();
            let path = std::path::Path::new("target/crc_checkpoints/gtrom_cc_test1")
                .join(format!("{}_crc_{:08X}.png", label, crc));
            std::fs::create_dir_all(path.parent().unwrap()).ok();
            crate::nes::integration_tests::rom_test_runner::tests::write_checkpoint_png(
                &path, &rgb, 256, 240,
            );
        }
        drop(screen);
        checkpoints.push(crc);
    }

    #[test]
    fn test_gtrom_cc_test1_scripted_input_crc_checkpoints() {
        let mut nes = load_gtrom_cc_test1();

        // Wait for title/splash to settle
        run_nes_for_frames(&mut nes, 180);

        let mut checkpoints: Vec<u32> = Vec::new();

        hold_button(&mut nes, Button::Down, 60);
        capture_gtrom_checkpoint(&nes, "01_down", &mut checkpoints);

        hold_button(&mut nes, Button::Right, 60);
        capture_gtrom_checkpoint(&nes, "02_right", &mut checkpoints);

        hold_button(&mut nes, Button::Up, 60);
        capture_gtrom_checkpoint(&nes, "03_up", &mut checkpoints);

        hold_button(&mut nes, Button::Left, 60);
        capture_gtrom_checkpoint(&nes, "04_left", &mut checkpoints);

        hold_button(&mut nes, Button::Select, 1);
        capture_gtrom_checkpoint(&nes, "05_select", &mut checkpoints);

        hold_button(&mut nes, Button::Down, 60);
        capture_gtrom_checkpoint(&nes, "06_down2", &mut checkpoints);

        hold_button(&mut nes, Button::Right, 60);
        capture_gtrom_checkpoint(&nes, "07_right2", &mut checkpoints);

        hold_button(&mut nes, Button::Up, 60);
        capture_gtrom_checkpoint(&nes, "08_up2", &mut checkpoints);

        hold_button(&mut nes, Button::Left, 60);
        capture_gtrom_checkpoint(&nes, "09_left2", &mut checkpoints);

        let expected: [u32; 9] = [
            0xCB81_CE3D, // 01: After Down(60f)   — first D/R/U/L cycle
            0xB06C_CC58, // 02: After Right(60f)
            0xBDB0_45CE, // 03: After Up(60f)
            0x06BB_C34C, // 04: After Left(60f)
            0x3BC8_DB3D, // 05: After Select(1f)  — bank transition
            0xB9C3_7341, // 06: After Down(60f)   — second D/R/U/L cycle
            0x1D72_9E29, // 07: After Right(60f)
            0xD9A2_B9BD, // 08: After Up(60f)
            0x3BC8_DB3D, // 09: After Left(60f)   — matches checkpoint 05
        ];

        assert_eq!(
            checkpoints.as_slice(),
            &expected,
            "GTROM_CC_Test1 CRC mismatch — run with NESER_CAPTURE_SCREEN=1 to inspect frames"
        );
    }
}
