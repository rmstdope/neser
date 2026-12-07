//! Single source of truth for the screen looks (shader presets).
//!
//! Each entry names a look, the `.slangp` it loads and the consoles that offer
//! it. Every console's accepted `--<console>-filter` names, its F4 cycling
//! order and its help text are computed from this list, in list order.
//!
//! To add or remove a shader preset, edit [`SHADER_PRESETS`] only (plus
//! `neser.conf.example`).

/// Console bit for the NES/Famicom.
pub const NES: u8 = 1 << 0;
/// Console bit for the Game Boy and Game Boy Color.
pub const GB: u8 = 1 << 1;
/// Console bit for the Game Boy Advance.
pub const GBA: u8 = 1 << 2;
/// Console bit for the Super Nintendo.
pub const SNES: u8 = 1 << 3;
/// Console bit for the Nintendo 64.
pub const N64: u8 = 1 << 4;
/// Every console.
pub const ALL: u8 = NES | GB | GBA | SNES | N64;

/// Every available shader preset, as `(short_name, path, consoles)`.
///
/// - `short_name` is used in the CLI (`--nes-filter crt`, `--gb-filter dmg`,
///   `--gba-filter agb001`, `--snes-filter crt`) and the config file
///   (`nes-filter=crt`, ...).
/// - `path` is relative to the working directory when neser runs.
/// - `consoles` is the OR of the console bits that offer the preset.
pub const SHADER_PRESETS: &[(&str, &str, u8)] = &[
    ("none", "shaders/stock.slangp", ALL),
    (
        "crt",
        "vendor/slang-shaders/crt/crt-lottes.slangp",
        NES | SNES,
    ),
    (
        "smooth",
        "vendor/slang-shaders/edge-smoothing/xbrz/xbrz-freescale-multipass.slangp",
        NES | SNES,
    ),
    (
        "ntsc",
        "vendor/slang-shaders/ntsc/ntsc-256px-composite.slangp",
        NES | SNES,
    ),
    (
        "pal",
        "vendor/slang-shaders/pal/decoupled-guest-advanced-pal 3-RF.slangp",
        NES | SNES,
    ),
    ("dmg", "vendor/slang-shaders/handheld/gameboy.slangp", GB),
    ("agb001", "vendor/slang-shaders/handheld/agb001.slangp", GBA),
    (
        "nso-gba-color",
        "vendor/slang-shaders/handheld/color-mod/NSO-gba-color.slangp",
        GBA,
    ),
    (
        "sp101-color",
        "vendor/slang-shaders/handheld/color-mod/sp101-color.slangp",
        GBA,
    ),
    (
        "gba-lcd-grid",
        "vendor/slang-shaders/handheld/console-border/gba-lcd-grid-v2.slangp",
        GBA,
    ),
];

/// How many presets `console` offers.
pub const fn count_for(console: u8) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < SHADER_PRESETS.len() {
        if SHADER_PRESETS[i].2 & console != 0 {
            n += 1;
        }
        i += 1;
    }
    n
}

/// The names `console` offers, in list order. `N` must be `count_for(console)`.
pub const fn names_for<const N: usize>(console: u8) -> [&'static str; N] {
    let mut out = [""; N];
    let mut n = 0;
    let mut i = 0;
    while i < SHADER_PRESETS.len() {
        if SHADER_PRESETS[i].2 & console != 0 {
            out[n] = SHADER_PRESETS[i].0;
            n += 1;
        }
        i += 1;
    }
    out
}

/// Byte length of `prefix` followed by `console`'s names joined by `", "`.
pub const fn help_len(prefix: &str, console: u8) -> usize {
    let mut len = prefix.len();
    let mut first = true;
    let mut i = 0;
    while i < SHADER_PRESETS.len() {
        if SHADER_PRESETS[i].2 & console != 0 {
            if !first {
                len += 2;
            }
            first = false;
            len += SHADER_PRESETS[i].0.len();
        }
        i += 1;
    }
    len
}

/// `prefix` followed by `console`'s names joined by `", "`, as bytes.
/// `N` must be `help_len(prefix, console)`.
pub const fn help_bytes<const N: usize>(prefix: &str, console: u8) -> [u8; N] {
    let mut out = [0u8; N];
    let mut pos = 0;
    let p = prefix.as_bytes();
    let mut k = 0;
    while k < p.len() {
        out[pos] = p[k];
        pos += 1;
        k += 1;
    }
    let mut first = true;
    let mut i = 0;
    while i < SHADER_PRESETS.len() {
        if SHADER_PRESETS[i].2 & console != 0 {
            if !first {
                out[pos] = b',';
                out[pos + 1] = b' ';
                pos += 2;
            }
            first = false;
            let name = SHADER_PRESETS[i].0.as_bytes();
            let mut j = 0;
            while j < name.len() {
                out[pos] = name[j];
                pos += 1;
                j += 1;
            }
        }
        i += 1;
    }
    out
}

/// A `&'static [&'static str]` of the names `$console` offers, in list order.
#[macro_export]
macro_rules! filter_names {
    ($console:expr) => {{
        const NAMES: &[&str] = &$crate::platform::shaders::names_for::<
            { $crate::platform::shaders::count_for($console) },
        >($console);
        NAMES
    }};
}

/// A `&'static str`: `$prefix` followed by the names `$console` offers.
#[macro_export]
macro_rules! filter_help {
    ($prefix:expr, $console:expr) => {{
        const BYTES: &[u8] = &$crate::platform::shaders::help_bytes::<
            { $crate::platform::shaders::help_len($prefix, $console) },
        >($prefix, $console);
        match ::core::str::from_utf8(BYTES) {
            Ok(text) => text,
            Err(_) => panic!("filter help is not UTF-8"),
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::{ALL, GB, GBA, NES, SHADER_PRESETS, SNES};

    fn assert_preset_path(name: &str, expected_path: &str) {
        let found = SHADER_PRESETS
            .iter()
            .find(|(preset_name, _, _)| *preset_name == name)
            .map(|(_, path, _)| *path);

        assert_eq!(
            found,
            Some(expected_path),
            "Preset '{name}' should resolve to '{expected_path}'"
        );
    }

    #[test]
    fn test_gba_preset_agb001_maps_to_expected_path() {
        assert_preset_path("agb001", "vendor/slang-shaders/handheld/agb001.slangp");
    }

    #[test]
    fn test_gba_preset_nso_gba_color_maps_to_expected_path() {
        assert_preset_path(
            "nso-gba-color",
            "vendor/slang-shaders/handheld/color-mod/NSO-gba-color.slangp",
        );
    }

    #[test]
    fn test_gba_preset_sp101_color_maps_to_expected_path() {
        assert_preset_path(
            "sp101-color",
            "vendor/slang-shaders/handheld/color-mod/sp101-color.slangp",
        );
    }

    #[test]
    fn test_gba_preset_gba_lcd_grid_maps_to_expected_path() {
        assert_preset_path(
            "gba-lcd-grid",
            "vendor/slang-shaders/handheld/console-border/gba-lcd-grid-v2.slangp",
        );
    }

    #[test]
    fn each_console_offers_its_looks_in_list_order() {
        assert_eq!(
            crate::filter_names!(NES),
            &["none", "crt", "smooth", "ntsc", "pal"]
        );
        assert_eq!(crate::filter_names!(SNES), crate::filter_names!(NES));
        assert_eq!(crate::filter_names!(GB), &["none", "dmg"]);
        assert_eq!(
            crate::filter_names!(GBA),
            &[
                "none",
                "agb001",
                "nso-gba-color",
                "sp101-color",
                "gba-lcd-grid"
            ]
        );
    }

    #[test]
    fn help_lists_the_names_the_console_offers() {
        assert_eq!(
            crate::filter_help!("GB shader filter: ", GB),
            "GB shader filter: none, dmg"
        );
    }

    #[test]
    fn every_preset_is_offered_by_some_console() {
        for (name, _, consoles) in SHADER_PRESETS {
            assert!(consoles & ALL != 0, "{name} is offered by no console");
        }
    }
}
