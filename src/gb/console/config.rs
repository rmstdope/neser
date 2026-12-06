//! Configuration for the Game Boy emulator.
//!
//! [`GbConfig`] holds Game Boy-specific configuration options such as the
//! emulated DMG hardware variant and hardware target selection.

use crate::gb::compat_palettes::GbcPalette;
use crate::gb::model::{CgbModel, DmgModel, GbHardware};
use crate::gb::ppu::GbPalette;
use crate::platform::config::CliFlag;

/// Names accepted by `--gb-filter` / `gb-filter` (see `platform::shaders::SHADER_PRESETS`).
pub(crate) const GB_FILTER_NAMES: &[&str] = crate::filter_names!(crate::platform::shaders::GB);

/// GB-specific CLI flags, defined here so that the GB module owns its flag
/// declarations and parsing logic. These are chained into the global flag list
/// by the platform config parser for validation and help-text generation.
pub(crate) const GB_CLI_FLAGS: &[CliFlag] = &[
    CliFlag {
        flag: "--gb-filter",
        help: Some(crate::filter_help!(
            "Game Boy shader filter: ",
            crate::platform::shaders::GB
        )),
        has_value: true,
    },
    CliFlag {
        flag: "--gb-palette",
        help: Some("Game Boy preset palette: grey, dmg-green, pocket, light (default: grey)"),
        has_value: true,
    },
    CliFlag {
        flag: "--gbc-palette",
        help: Some(
            "Colour palette for original Game Boy games on a Game Boy Color: auto, brown, red, \u{2026} (default: auto)",
        ),
        has_value: true,
    },
    CliFlag {
        flag: "--gb-dmg-variant",
        help: Some("DMG hardware variant: dmg-0, dmg-a, dmg-b, dmg-c (default: dmg-b)"),
        has_value: true,
    },
    CliFlag {
        flag: "--gb-cgb-variant",
        help: Some(
            "CGB hardware variant: cgb-0, cgb-a, cgb-b, cgb-c, cgb-d, cgb-e (default: cgb-e)",
        ),
        has_value: true,
    },
    CliFlag {
        flag: "--gb-hardware",
        help: Some("Game Boy hardware target: dmg, cgb, gba (default: auto-detect from ROM)"),
        has_value: true,
    },
    CliFlag {
        flag: "--cgb-color-correction",
        help: Some(
            "Enable CGB LCD color correction (simulates the Game Boy Color screen: softer, paler colors)",
        ),
        has_value: false,
    },
];

/// Game Boy boolean flags that accept an optional value (the flag alone means true).
pub(crate) const GB_OPTIONAL_BOOL_FLAGS: &[&str] = &["--cgb-color-correction"];

/// Valid values for the `gb-dmg-variant` option (used in error messages).
const VALID_DMG_VARIANTS: &str = "dmg-0, dmg-a, dmg-b, dmg-c";

/// Valid values for the `gb-cgb-variant` option (used in error messages).
const VALID_CGB_VARIANTS: &str = "cgb-0, cgb-a, cgb-b, cgb-c, cgb-d, cgb-e";

/// Valid values for the `gb-hardware` option (used in error messages).
const VALID_HARDWARE_TARGETS: &str = "dmg, cgb, gba";

/// Game Boy-specific hardware configuration.
#[derive(Debug, Clone)]
pub struct GbConfig {
    /// Emulated DMG hardware variant.
    pub dmg_variant: DmgModel,
    /// Emulated CGB hardware variant.
    pub cgb_variant: CgbModel,
    /// Game Boy hardware target selection (DMG/CGB/GBA).
    /// `None` means auto-detect from ROM flags.
    pub hardware: Option<GbHardware>,
    /// Whether to show the boot ROM animation (logo + chime).
    /// Default is `false` (skip boot animation for faster startup).
    pub boot_animation: bool,
    /// Shade palette for original Game Boy (DMG) games. `None` means the
    /// player chose none, so the frontend picks the starting palette.
    pub palette: Option<GbPalette>,
    /// Palette for original Game Boy (DMG) games running on Game Boy Color
    /// hardware. `Auto` is the boot ROM's own pick.
    pub gbc_palette: GbcPalette,
    /// When true, everything the CGB shows in colour is displayed with the
    /// CGB-LCD colour correction (see `gb::ppu::rendering::cgb_lcd_correct`).
    /// A display choice only: not part of save states. Default: `false`
    /// (raw linear colours).
    pub cgb_color_correction: bool,
}

impl Default for GbConfig {
    fn default() -> Self {
        Self {
            dmg_variant: DmgModel::DmgB,
            cgb_variant: CgbModel::CgbE,
            hardware: None,
            boot_animation: false,
            palette: None,
            gbc_palette: GbcPalette::Auto,
            cgb_color_correction: false,
        }
    }
}

impl GbConfig {
    /// Parse GB-specific CLI arguments and apply them to this config.
    pub(crate) fn apply_args(&mut self, args: &[String]) -> Result<(), String> {
        if let Some(variant) =
            crate::platform::config::parse_cli_string_arg(args, "--gb-dmg-variant")
        {
            self.dmg_variant = DmgModel::parse(&variant).ok_or_else(|| {
                format!(
                    "Invalid --gb-dmg-variant value: '{variant}'. Valid options are: {VALID_DMG_VARIANTS}",
                )
            })?;
        }

        if let Some(variant) =
            crate::platform::config::parse_cli_string_arg(args, "--gb-cgb-variant")
        {
            self.cgb_variant = CgbModel::parse(&variant).ok_or_else(|| {
                format!(
                    "Invalid --gb-cgb-variant value: '{variant}'. Valid options are: {VALID_CGB_VARIANTS}",
                )
            })?;
        }

        if let Some(hardware) = crate::platform::config::parse_cli_string_arg(args, "--gb-hardware")
        {
            self.hardware = Some(GbHardware::parse(&hardware).ok_or_else(|| {
                format!(
                    "Invalid --gb-hardware value: '{hardware}'. Valid options are: {VALID_HARDWARE_TARGETS}",
                )
            })?);
        }

        if let Some(palette) = crate::platform::config::parse_cli_string_arg(args, "--gb-palette") {
            self.palette = Some(GbPalette::from_config_id(&palette).ok_or_else(|| {
                format!(
                    "Invalid --gb-palette value: '{palette}'. Valid options are: {}",
                    GbPalette::config_id_list()
                )
            })?);
        }

        if let Some(palette) = crate::platform::config::parse_cli_string_arg(args, "--gbc-palette")
        {
            self.gbc_palette = GbcPalette::from_config_id(&palette).ok_or_else(|| {
                format!(
                    "Invalid --gbc-palette value: '{palette}'. Valid options are: {}",
                    GbcPalette::config_id_list()
                )
            })?;
        }

        if let Some(val) = crate::platform::config::parse_bool_arg(args, "--gb-boot-animation")? {
            self.boot_animation = val;
        }

        const CGB_COLOR_CORRECTION_FLAG: &str = "--cgb-color-correction";
        let cgb_color_correction =
            crate::platform::config::parse_bool_arg(args, CGB_COLOR_CORRECTION_FLAG).map_err(
                |_| {
                    // Only the `--flag=value` form can be invalid: a non-boolean
                    // word after the bare flag is a positional argument.
                    let value = args
                        .iter()
                        .find_map(|arg| {
                            arg.strip_prefix(CGB_COLOR_CORRECTION_FLAG)?
                                .strip_prefix('=')
                        })
                        .unwrap_or_default();
                    format!("Invalid cgb_color_correction value: '{value}'")
                },
            )?;
        if let Some(val) = cgb_color_correction {
            self.cgb_color_correction = val;
        }

        Ok(())
    }

    /// Apply a config file key-value pair to this config.
    ///
    /// Accepts `gb-dmg-variant`, `gb-cgb-variant`, `gb-hardware`,
    /// `gb-boot-animation`, `gb-palette`, `gbc-palette` and
    /// `cgb-color-correction` keys. Every config-file key is offered here, so
    /// keys this config does not own are ignored.
    pub(crate) fn apply_config_value(&mut self, key: &str, value: &str) -> Result<(), String> {
        let key = key.replace('-', "_");
        match key.as_str() {
            "gb_dmg_variant" => {
                self.dmg_variant = DmgModel::parse(value).ok_or_else(|| {
                    format!(
                        "Invalid gb_dmg_variant value: '{value}'. Valid options are: {VALID_DMG_VARIANTS}",
                    )
                })?;
            }
            "gb_cgb_variant" => {
                self.cgb_variant = CgbModel::parse(value).ok_or_else(|| {
                    format!(
                        "Invalid gb_cgb_variant value: '{value}'. Valid options are: {VALID_CGB_VARIANTS}",
                    )
                })?;
            }
            "gb_hardware" => {
                self.hardware = Some(GbHardware::parse(value).ok_or_else(|| {
                    format!(
                        "Invalid gb_hardware value: '{value}'. Valid options are: {VALID_HARDWARE_TARGETS}",
                    )
                })?);
            }
            "gb_palette" => match GbPalette::from_config_id(value) {
                Some(palette) => self.palette = Some(palette),
                None => eprintln!("{}", invalid_gb_palette_warning(value, self.palette)),
            },
            "gbc_palette" => match GbcPalette::from_config_id(value) {
                Some(palette) => self.gbc_palette = palette,
                None => eprintln!("{}", invalid_gbc_palette_warning(value)),
            },
            "gb_boot_animation" => {
                self.boot_animation = crate::platform::config::parse_bool(value)
                    .map_err(|_| {
                        format!(
                            "Invalid gb_boot_animation value: '{value}'. Valid options are: true, false",
                        )
                    })?;
            }
            "cgb_color_correction" => {
                self.cgb_color_correction = crate::platform::config::parse_bool(value)
                    .map_err(|_| format!("Invalid cgb_color_correction value: '{value}'"))?;
            }
            // Not a Game Boy key: another section of the config owns it.
            _ => {}
        }
        Ok(())
    }
}

/// The warning printed for an unknown `gb-palette` config-file value; `kept`
/// is the palette already configured, if any.
fn invalid_gb_palette_warning(value: &str, kept: Option<GbPalette>) -> String {
    format!(
        "Warning: invalid value '{value}' for 'gb-palette'; keeping default ('{}'). \
         Valid values: {}",
        kept.unwrap_or_default().config_id(),
        GbPalette::config_id_list()
    )
}

/// The warning printed for an unknown `gbc-palette` config-file value.
fn invalid_gbc_palette_warning(value: &str) -> String {
    format!(
        "Warning: invalid value '{value}' for 'gbc-palette'; keeping default ('{}'). \
         Valid values: {}",
        GbcPalette::default().config_id(),
        GbcPalette::config_id_list()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb_config_ignores_keys_it_does_not_own() {
        let mut config = GbConfig::default();
        let before = format!("{config:?}");
        assert!(config.apply_config_value("audio", "true").is_ok());
        assert!(config.apply_config_value("gba-hardware", "sp").is_ok());
        assert_eq!(format!("{config:?}"), before);
    }

    #[test]
    fn test_gb_config_default_values() {
        let config = GbConfig::default();
        assert_eq!(config.dmg_variant, DmgModel::DmgB);
        assert_eq!(config.cgb_variant, CgbModel::CgbE);
        assert_eq!(config.hardware, None);
        assert!(!config.boot_animation);
    }

    #[test]
    fn test_cli_parse_gb_hardware_dmg() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-hardware".to_string(),
            "dmg".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Dmg));
    }

    #[test]
    fn test_cli_parse_gb_hardware_cgb() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-hardware".to_string(),
            "cgb".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Cgb));
    }

    #[test]
    fn test_cli_parse_gb_hardware_gba() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-hardware".to_string(),
            "gba".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Gba));
    }

    #[test]
    fn test_cli_parse_gb_hardware_invalid() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-hardware".to_string(),
            "invalid".to_string(),
        ];
        let result = config.apply_args(&args);
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Invalid --gb-hardware value"));
        assert!(err_msg.contains("dmg, cgb, gba"));
    }

    #[test]
    fn test_config_file_parse_gb_hardware_dmg() {
        let mut config = GbConfig::default();
        config.apply_config_value("gb-hardware", "dmg").unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Dmg));
    }

    #[test]
    fn test_config_file_parse_gb_hardware_cgb() {
        let mut config = GbConfig::default();
        config.apply_config_value("gb-hardware", "cgb").unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Cgb));
    }

    #[test]
    fn test_config_file_parse_gb_hardware_gba() {
        let mut config = GbConfig::default();
        config.apply_config_value("gb-hardware", "gba").unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Gba));
    }

    #[test]
    fn test_config_file_parse_gb_hardware_invalid() {
        let mut config = GbConfig::default();
        let result = config.apply_config_value("gb-hardware", "invalid");
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Invalid gb_hardware value"));
        assert!(err_msg.contains("dmg, cgb, gba"));
    }

    #[test]
    fn test_gb_hardware_independent_of_dmg_variant() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-hardware".to_string(),
            "dmg".to_string(),
            "--gb-dmg-variant".to_string(),
            "dmg-0".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.hardware, Some(GbHardware::Dmg));
        assert_eq!(config.dmg_variant, DmgModel::Dmg0);
    }

    #[test]
    fn test_cli_parse_cgb_variant_cgb0() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-cgb-variant".to_string(),
            "cgb-0".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.cgb_variant, CgbModel::Cgb0);
    }

    #[test]
    fn test_cli_parse_cgb_variant_cgbe() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-cgb-variant".to_string(),
            "cgb-e".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.cgb_variant, CgbModel::CgbE);
    }

    #[test]
    fn test_cli_parse_cgb_variant_cgba() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-cgb-variant".to_string(),
            "cgb-a".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.cgb_variant, CgbModel::CgbA);
    }

    #[test]
    fn test_cli_parse_cgb_variant_case_insensitive() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-cgb-variant".to_string(),
            "CGB-B".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert_eq!(config.cgb_variant, CgbModel::CgbB);
    }

    #[test]
    fn test_cli_parse_cgb_variant_invalid() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-cgb-variant".to_string(),
            "invalid".to_string(),
        ];
        let result = config.apply_args(&args);
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Invalid --gb-cgb-variant value"));
        assert!(err_msg.contains("cgb-0"));
    }

    #[test]
    fn test_config_file_parse_cgb_variant_cgb0() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("gb-cgb-variant", "cgb-0")
            .unwrap();
        assert_eq!(config.cgb_variant, CgbModel::Cgb0);
    }

    #[test]
    fn test_config_file_parse_cgb_variant_cgbe() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("gb-cgb-variant", "cgb-e")
            .unwrap();
        assert_eq!(config.cgb_variant, CgbModel::CgbE);
    }

    #[test]
    fn test_config_file_parse_cgb_variant_case_insensitive() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("gb-cgb-variant", "CGB-C")
            .unwrap();
        assert_eq!(config.cgb_variant, CgbModel::CgbC);
    }

    #[test]
    fn test_config_file_parse_cgb_variant_invalid() {
        let mut config = GbConfig::default();
        let result = config.apply_config_value("gb-cgb-variant", "cgb-z");
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Invalid gb_cgb_variant value"));
        assert!(err_msg.contains("cgb-0"));
    }

    #[test]
    fn test_cli_parse_boot_animation_true() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-boot-animation".to_string(),
            "true".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert!(config.boot_animation);
    }

    #[test]
    fn test_cli_parse_boot_animation_false() {
        // Start with true to verify it changes
        let mut config = GbConfig {
            boot_animation: true,
            ..Default::default()
        };
        let args = vec![
            "neser".to_string(),
            "--gb-boot-animation".to_string(),
            "false".to_string(),
        ];
        config.apply_args(&args).unwrap();
        assert!(!config.boot_animation);
    }

    #[test]
    fn test_cli_parse_boot_animation_flag_only() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--gb-boot-animation".to_string(),
            "game.gbc".to_string(), // This should be treated as a positional arg
        ];
        config.apply_args(&args).unwrap();
        assert!(config.boot_animation); // Flag without value defaults to true
    }

    #[test]
    fn test_config_file_parse_boot_animation_true() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("gb-boot-animation", "true")
            .unwrap();
        assert!(config.boot_animation);
    }

    #[test]
    fn test_config_file_parse_boot_animation_false() {
        let mut config = GbConfig {
            boot_animation: true,
            ..Default::default()
        };
        config
            .apply_config_value("gb-boot-animation", "false")
            .unwrap();
        assert!(!config.boot_animation);
    }

    #[test]
    fn test_config_file_parse_boot_animation_invalid() {
        let mut config = GbConfig::default();
        let result = config.apply_config_value("gb-boot-animation", "maybe");
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Invalid gb_boot_animation value"));
    }

    // ── gb-palette ─────────────────────────────────────────────────────

    fn args(extra: &[&str]) -> Vec<String> {
        std::iter::once("neser")
            .chain(extra.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn test_gb_palette_is_unset_by_default() {
        assert_eq!(GbConfig::default().palette, None);
    }

    #[test]
    fn test_cli_gb_palette_valid_any_case() {
        for (value, expected) in [
            ("pocket", GbPalette::Pocket),
            ("DMG-Green", GbPalette::DmgGreen),
            ("gray", GbPalette::Grey),
            ("LIGHT", GbPalette::Light),
        ] {
            let mut config = GbConfig::default();
            config.apply_args(&args(&["--gb-palette", value])).unwrap();
            assert_eq!(config.palette, Some(expected), "{value}");
        }
    }

    #[test]
    fn test_cli_gb_palette_invalid_is_the_agreed_error() {
        let mut config = GbConfig::default();
        assert_eq!(
            config.apply_args(&args(&["--gb-palette", "bogus"])),
            Err("Invalid --gb-palette value: 'bogus'. Valid options are: grey, dmg-green, pocket, light".to_string())
        );
    }

    #[test]
    fn test_config_file_gb_palette_valid() {
        let mut config = GbConfig::default();
        config.apply_config_value("gb-palette", "Pocket").unwrap();
        assert_eq!(config.palette, Some(GbPalette::Pocket));
    }

    #[test]
    fn test_config_file_gb_palette_invalid_keeps_previous_value() {
        let mut config = GbConfig::default();
        config.apply_config_value("gb-palette", "light").unwrap();
        config.apply_config_value("gb-palette", "bogus").unwrap();
        assert_eq!(config.palette, Some(GbPalette::Light));

        let mut unset = GbConfig::default();
        unset.apply_config_value("gb-palette", "bogus").unwrap();
        assert_eq!(unset.palette, None);
    }

    #[test]
    fn test_config_file_gb_palette_warning_is_the_agreed_text() {
        assert_eq!(
            invalid_gb_palette_warning("bogus", None),
            "Warning: invalid value 'bogus' for 'gb-palette'; keeping default ('grey'). \
             Valid values: grey, dmg-green, pocket, light"
        );
        assert!(
            invalid_gb_palette_warning("bogus", Some(GbPalette::Pocket))
                .contains("keeping default ('pocket')")
        );
    }

    #[test]
    fn test_gb_palette_flag_help_is_the_agreed_line() {
        let flag = GB_CLI_FLAGS
            .iter()
            .find(|f| f.flag == "--gb-palette")
            .expect("--gb-palette flag");
        assert!(flag.has_value);
        assert_eq!(
            flag.help,
            Some("Game Boy preset palette: grey, dmg-green, pocket, light (default: grey)")
        );
    }

    // ── gbc-palette ────────────────────────────────────────────────────

    #[test]
    fn test_gbc_palette_is_auto_by_default() {
        assert_eq!(GbConfig::default().gbc_palette, GbcPalette::Auto);
    }

    #[test]
    fn test_cli_gbc_palette_valid_any_case() {
        for (value, expected) in [
            ("red", GbcPalette::Red),
            ("Dark-Green", GbcPalette::DarkGreen),
            ("GREYSCALE", GbcPalette::Grayscale),
            ("auto", GbcPalette::Auto),
        ] {
            let mut config = GbConfig::default();
            config.apply_args(&args(&["--gbc-palette", value])).unwrap();
            assert_eq!(config.gbc_palette, expected, "{value}");
        }
    }

    #[test]
    fn test_cli_gbc_palette_invalid_is_the_agreed_error() {
        let mut config = GbConfig::default();
        assert_eq!(
            config.apply_args(&args(&["--gbc-palette", "bogus"])),
            Err(
                "Invalid --gbc-palette value: 'bogus'. Valid options are: auto, brown, red, \
                 dark-brown, blue, dark-blue, grayscale, pastel-mix, orange, yellow, green, \
                 dark-green, reverse"
                    .to_string()
            )
        );
    }

    #[test]
    fn test_config_file_gbc_palette_valid() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("gbc-palette", "Pastel-Mix")
            .unwrap();
        assert_eq!(config.gbc_palette, GbcPalette::PastelMix);
    }

    #[test]
    fn test_config_file_gbc_palette_invalid_keeps_auto() {
        let mut config = GbConfig::default();
        config.apply_config_value("gbc-palette", "bogus").unwrap();
        assert_eq!(config.gbc_palette, GbcPalette::Auto);
    }

    #[test]
    fn test_config_file_gbc_palette_warning_is_the_agreed_text() {
        assert_eq!(
            invalid_gbc_palette_warning("bogus"),
            "Warning: invalid value 'bogus' for 'gbc-palette'; keeping default ('auto'). \
             Valid values: auto, brown, red, dark-brown, blue, dark-blue, grayscale, \
             pastel-mix, orange, yellow, green, dark-green, reverse"
        );
    }

    #[test]
    fn test_gbc_palette_flag_help_is_the_agreed_line() {
        let flag = GB_CLI_FLAGS
            .iter()
            .find(|f| f.flag == "--gbc-palette")
            .expect("--gbc-palette flag");
        assert!(flag.has_value);
        assert_eq!(
            flag.help,
            Some(
                "Colour palette for original Game Boy games on a Game Boy Color: \
                 auto, brown, red, \u{2026} (default: auto)"
            )
        );
    }

    #[test]
    fn test_cgb_color_correction_defaults_to_false() {
        assert!(!GbConfig::default().cgb_color_correction);
    }

    #[test]
    fn test_cli_parse_cgb_color_correction_flag() {
        let mut config = GbConfig::default();
        let args = vec!["neser".to_string(), "--cgb-color-correction".to_string()];
        config.apply_args(&args).unwrap();
        assert!(config.cgb_color_correction);
    }

    #[test]
    fn test_cli_parse_cgb_color_correction_explicit_values() {
        for (value, expected) in [("true", true), ("false", false)] {
            let mut config = GbConfig {
                cgb_color_correction: !expected,
                ..GbConfig::default()
            };
            let args = vec![
                "neser".to_string(),
                "--cgb-color-correction".to_string(),
                value.to_string(),
            ];
            config.apply_args(&args).unwrap();
            assert_eq!(config.cgb_color_correction, expected, "value={value}");
        }
    }

    #[test]
    fn test_cli_parse_cgb_color_correction_invalid_uses_agreed_message() {
        let mut config = GbConfig::default();
        let args = vec![
            "neser".to_string(),
            "--cgb-color-correction=maybe".to_string(),
        ];
        assert_eq!(
            config.apply_args(&args).unwrap_err(),
            "Invalid cgb_color_correction value: 'maybe'"
        );
    }

    #[test]
    fn test_config_file_parse_cgb_color_correction() {
        let mut config = GbConfig::default();
        config
            .apply_config_value("cgb-color-correction", "true")
            .unwrap();
        assert!(config.cgb_color_correction);
        config
            .apply_config_value("cgb-color-correction", "false")
            .unwrap();
        assert!(!config.cgb_color_correction);
    }

    #[test]
    fn test_config_file_parse_cgb_color_correction_invalid() {
        let mut config = GbConfig::default();
        let result = config.apply_config_value("cgb-color-correction", "maybe");
        assert_eq!(
            result.unwrap_err(),
            "Invalid cgb_color_correction value: 'maybe'"
        );
    }

    #[test]
    fn test_gb_cli_flags_include_cgb_color_correction_with_agreed_help() {
        let flag = GB_CLI_FLAGS
            .iter()
            .find(|f| f.flag == "--cgb-color-correction")
            .expect("--cgb-color-correction should be a GB CLI flag");
        assert_eq!(
            flag.help,
            Some(
                "Enable CGB LCD color correction (simulates the Game Boy Color screen: softer, paler colors)"
            )
        );
        assert!(!flag.has_value);
    }

    /// The Game Boy keys and flags, parsed through the full `Config`.
    mod config_parsing {
        use crate::platform::config::test_support::{config_new, parse_config};
        use crate::platform::config::{Config, ParseResult};

        #[test]
        fn test_gb_dmg_variant_arg_sets_gb_config() {
            let args = vec![
                "neser".to_string(),
                "--gb-dmg-variant".to_string(),
                "dmg-0".to_string(),
            ];
            let config = parse_config(args);
            assert_eq!(config.gb.dmg_variant, crate::gb::model::DmgModel::Dmg0);
        }

        #[test]
        fn test_gb_dmg_variant_default_is_dmg_b() {
            let config = Config::with_defaults();
            assert_eq!(config.gb.dmg_variant, crate::gb::model::DmgModel::DmgB);
        }

        #[test]
        fn test_gb_dmg_variant_invalid_value_returns_error() {
            let args = vec![
                "neser".to_string(),
                "--gb-dmg-variant".to_string(),
                "invalid".to_string(),
            ];
            let result = Config::new(&args);
            assert!(result.is_err(), "Invalid variant should produce an error");
        }

        #[test]
        fn test_gb_dmg_variant_all_values() {
            for (input, expected) in [
                ("dmg-0", crate::gb::model::DmgModel::Dmg0),
                ("dmg-a", crate::gb::model::DmgModel::DmgA),
                ("dmg-b", crate::gb::model::DmgModel::DmgB),
                ("dmg-c", crate::gb::model::DmgModel::DmgC),
            ] {
                let args = vec![
                    "neser".to_string(),
                    "--gb-dmg-variant".to_string(),
                    input.to_string(),
                ];
                let config = parse_config(args);
                assert_eq!(config.gb.dmg_variant, expected, "variant={input}");
            }
        }

        #[test]
        fn test_gb_hardware_arg_is_valid() {
            let args = vec![
                "neser".to_string(),
                "--gb-hardware".to_string(),
                "dmg".to_string(),
            ];
            let result = config_new(args);
            assert!(result.is_ok());
            match result.unwrap() {
                ParseResult::Config(config) => {
                    assert_eq!(config.gb.hardware, Some(crate::gb::model::GbHardware::Dmg));
                }
                ParseResult::Help => panic!("Expected Config, got Help"),
                ParseResult::Version => panic!("Expected Config, got Version"),
            }
        }

        #[test]
        fn test_cgb_color_correction_arg_with_value_keeps_rom_path() {
            let config = parse_config(vec![
                "neser".to_string(),
                "--cgb-color-correction".to_string(),
                "true".to_string(),
                "game.gbc".to_string(),
            ]);
            assert!(config.gb.cgb_color_correction);
            assert_eq!(config.frontend.rom_path.as_deref(), Some("game.gbc"));
        }

        #[test]
        fn test_cgb_color_correction_bare_flag_keeps_rom_path() {
            let config = parse_config(vec![
                "neser".to_string(),
                "--cgb-color-correction".to_string(),
                "game.gbc".to_string(),
            ]);
            assert!(config.gb.cgb_color_correction);
            assert_eq!(config.frontend.rom_path.as_deref(), Some("game.gbc"));
        }

        #[test]
        fn test_help_lists_the_gb_palette_flag() {
            let help = crate::platform::config::cli::help_text();
            assert!(
                help.contains(
                    "Game Boy preset palette: grey, dmg-green, pocket, light (default: grey)"
                ),
                "help text:\n{help}"
            );
        }

        #[test]
        fn test_cli_gb_palette_invalid_refuses_start() {
            let result = config_new(vec!["--gb-palette".to_string(), "bogus".to_string()]);
            assert_eq!(
                result.unwrap_err(),
                "Invalid --gb-palette value: 'bogus'. Valid options are: grey, dmg-green, pocket, light"
            );
        }

        #[test]
        fn test_headless_takes_the_cli_gb_palette() {
            let config = parse_config(vec![
                "neser".to_string(),
                "--headless".to_string(),
                "--output".to_string(),
                "shot.png".to_string(),
                "--gb-palette".to_string(),
                "pocket".to_string(),
                "game.gb".to_string(),
            ]);
            assert!(config.frontend.headless_capture.is_some());
            assert_eq!(config.gb.palette, Some(crate::gb::ppu::GbPalette::Pocket));
        }

        #[test]
        fn test_help_lists_the_gbc_palette_flag() {
            let help = crate::platform::config::cli::help_text();
            assert!(
                help.contains(
                    "Colour palette for original Game Boy games on a Game Boy Color: auto, brown, red, \u{2026} (default: auto)"
                ),
                "help text:\n{help}"
            );
        }

        #[test]
        fn test_cli_gbc_palette_invalid_refuses_start() {
            let result = config_new(vec!["--gbc-palette".to_string(), "bogus".to_string()]);
            assert_eq!(
                result.unwrap_err(),
                "Invalid --gbc-palette value: 'bogus'. Valid options are: auto, brown, red, dark-brown, blue, dark-blue, grayscale, pastel-mix, orange, yellow, green, dark-green, reverse"
            );
        }

        #[test]
        fn test_headless_takes_the_cli_gbc_palette() {
            let config = parse_config(vec![
                "neser".to_string(),
                "--headless".to_string(),
                "--output".to_string(),
                "shot.png".to_string(),
                "--gbc-palette".to_string(),
                "red".to_string(),
                "game.gb".to_string(),
            ]);
            assert!(config.frontend.headless_capture.is_some());
            assert_eq!(
                config.gb.gbc_palette,
                crate::gb::compat_palettes::GbcPalette::Red
            );
        }

        #[test]
        fn test_config_file_gb_dmg_variant_key() {
            let mut config = Config::with_defaults();
            config
                .apply_config_value("gb-dmg-variant", "dmg-c")
                .unwrap();
            assert_eq!(config.gb.dmg_variant, crate::gb::model::DmgModel::DmgC);
        }

        #[test]
        fn test_config_file_gb_hardware_dmg_sets_hardware() {
            let mut config = Config::with_defaults();
            config.apply_config_value("gb-hardware", "dmg").unwrap();
            assert_eq!(config.gb.hardware, Some(crate::gb::model::GbHardware::Dmg));
        }

        #[test]
        fn test_config_file_gb_hardware_cgb_sets_hardware() {
            let mut config = Config::with_defaults();
            config.apply_config_value("gb-hardware", "cgb").unwrap();
            assert_eq!(config.gb.hardware, Some(crate::gb::model::GbHardware::Cgb));
        }

        #[test]
        fn test_config_file_gb_hardware_invalid_value_returns_error() {
            let mut config = Config::with_defaults();
            let result = config.apply_config_value("gb-hardware", "dmg-a");
            assert!(result.is_err());
            assert!(result.unwrap_err().contains("Invalid gb_hardware value"));
        }

        #[test]
        fn test_config_file_cgb_color_correction_sets_gb_config() {
            let mut config = Config::with_defaults();
            config
                .apply_config_value("cgb-color-correction", "true")
                .unwrap();
            assert!(config.gb.cgb_color_correction);
        }

        #[test]
        fn test_config_file_cgb_color_correction_invalid_value_returns_error() {
            let mut config = Config::with_defaults();
            let result = config.apply_config_value("cgb-color-correction", "maybe");
            assert_eq!(
                result.unwrap_err(),
                "Invalid cgb_color_correction value: 'maybe'"
            );
        }

        #[test]
        fn test_config_file_gb_palette_reaches_the_gb_config() {
            let mut config = Config::default();
            config
                .apply_config_value("gb-palette", "dmg-green")
                .unwrap();
            assert_eq!(config.gb.palette, Some(crate::gb::ppu::GbPalette::DmgGreen));
            // An unknown value warns but does not stop the config file loading.
            config.apply_config_value("gb-palette", "bogus").unwrap();
            assert_eq!(config.gb.palette, Some(crate::gb::ppu::GbPalette::DmgGreen));
        }

        #[test]
        fn test_config_file_gbc_palette_reaches_the_gb_config() {
            let mut config = Config::default();
            config.apply_config_value("gbc-palette", "red").unwrap();
            assert_eq!(
                config.gb.gbc_palette,
                crate::gb::compat_palettes::GbcPalette::Red
            );
            // An unknown value warns but does not stop the config file loading.
            config.apply_config_value("gbc-palette", "bogus").unwrap();
            assert_eq!(
                config.gb.gbc_palette,
                crate::gb::compat_palettes::GbcPalette::Red
            );
        }
    }
}
