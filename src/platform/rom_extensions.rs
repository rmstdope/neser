//! Which ROM file extension means which console: the one table every
//! frontend reads.
//!
//! The desktop loader, the ROM catalog and the web page (through the wasm
//! binding `rom_extension_table`) all ask this module, so adding a console's
//! extension is one row here.

use std::path::Path;

use crate::platform::emulator::SystemType;

/// The console platform a ROM targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Nes,
    Gb,
    Gbc,
    Gba,
    Snes,
    N64,
}

impl Platform {
    /// Short display label for the platform.
    pub fn label(self) -> &'static str {
        match self {
            Platform::Nes => "NES",
            Platform::Gb => "GB",
            Platform::Gbc => "GBC",
            Platform::Gba => "GBA",
            Platform::Snes => "SNES",
            Platform::N64 => "N64",
        }
    }

    /// Full console name, as the game browser spells it out.
    pub fn full_name(self) -> &'static str {
        match self {
            Platform::Nes => "Nintendo Entertainment System",
            Platform::Gb => "Game Boy",
            Platform::Gbc => "Game Boy Color",
            Platform::Gba => "Game Boy Advance",
            Platform::Snes => "Super Nintendo Entertainment System",
            Platform::N64 => "Nintendo 64",
        }
    }

    /// TheGamesDB platform ID for metadata matching.
    /// scripts/metadata_scraper/test_platform_registry.py parses this match and
    /// holds it to the scraper's `PLATFORMS`.
    pub fn thegamesdb_id(self) -> i64 {
        match self {
            Platform::Nes => 7,
            Platform::Gb => 4,
            Platform::Gbc => 41,
            Platform::Gba => 5,
            Platform::Snes => 6,
            Platform::N64 => 3,
        }
    }
}

/// Every supported ROM extension (lower case, no dot) and its platform, in
/// the order players read them.
pub const ROM_EXTENSIONS: &[(&str, Platform)] = &[
    ("nes", Platform::Nes),
    ("gb", Platform::Gb),
    ("gbc", Platform::Gbc),
    ("cgb", Platform::Gbc),
    ("gba", Platform::Gba),
    ("sfc", Platform::Snes),
    ("smc", Platform::Snes),
    ("z64", Platform::N64),
    ("n64", Platform::N64),
    ("v64", Platform::N64),
];

/// The platform whose ROMs carry `extension` (any case, no dot).
pub fn platform_for_extension(extension: &str) -> Option<Platform> {
    ROM_EXTENSIONS
        .iter()
        .find(|(known, _)| extension.eq_ignore_ascii_case(known))
        .map(|&(_, platform)| platform)
}

/// The platform of the ROM at `path`, from its extension.
pub fn platform_for_path(path: &Path) -> Option<Platform> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .and_then(platform_for_extension)
}

impl Platform {
    /// The emulated system that runs this platform's ROMs.
    pub fn system_type(self) -> SystemType {
        match self {
            Platform::Nes => SystemType::Nes,
            Platform::Gb | Platform::Gbc => SystemType::GameBoy,
            Platform::Gba => SystemType::Gba,
            Platform::Snes => SystemType::Snes,
            Platform::N64 => SystemType::N64,
        }
    }
}

/// The key the web frontend names `system` by (its `ConsoleKind`).
pub fn console_key(system: SystemType) -> &'static str {
    match system {
        SystemType::Nes => "nes",
        SystemType::GameBoy => "gb",
        SystemType::Gba => "gba",
        SystemType::Snes => "snes",
        SystemType::N64 => "n64",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_name_is_the_readme_name_for_every_platform() {
        assert_eq!(Platform::Nes.full_name(), "Nintendo Entertainment System");
        assert_eq!(Platform::Gb.full_name(), "Game Boy");
        assert_eq!(Platform::Gbc.full_name(), "Game Boy Color");
        assert_eq!(Platform::Gba.full_name(), "Game Boy Advance");
        assert_eq!(
            Platform::Snes.full_name(),
            "Super Nintendo Entertainment System"
        );
        assert_eq!(Platform::N64.full_name(), "Nintendo 64");
    }

    #[test]
    fn table_lists_every_extension_in_reading_order() {
        let extensions: Vec<&str> = ROM_EXTENSIONS.iter().map(|(ext, _)| *ext).collect();
        assert_eq!(
            extensions,
            [
                "nes", "gb", "gbc", "cgb", "gba", "sfc", "smc", "z64", "n64", "v64"
            ]
        );
    }

    #[test]
    fn each_extension_names_its_platform() {
        assert_eq!(platform_for_extension("nes"), Some(Platform::Nes));
        assert_eq!(platform_for_extension("gb"), Some(Platform::Gb));
        assert_eq!(platform_for_extension("gbc"), Some(Platform::Gbc));
        assert_eq!(platform_for_extension("gba"), Some(Platform::Gba));
        assert_eq!(platform_for_extension("sfc"), Some(Platform::Snes));
        assert_eq!(platform_for_extension("smc"), Some(Platform::Snes));
        for extension in ["z64", "n64", "v64"] {
            assert_eq!(platform_for_extension(extension), Some(Platform::N64));
        }
        assert_eq!(Platform::N64.label(), "N64");
    }

    #[test]
    fn cgb_is_a_game_boy_color_rom() {
        assert_eq!(platform_for_extension("cgb"), Some(Platform::Gbc));
    }

    #[test]
    fn extension_matching_ignores_case() {
        assert_eq!(platform_for_extension("SFC"), Some(Platform::Snes));
        assert_eq!(platform_for_extension("Gbc"), Some(Platform::Gbc));
    }

    #[test]
    fn unknown_extension_names_no_platform() {
        assert_eq!(platform_for_extension("txt"), None);
        assert_eq!(platform_for_extension(""), None);
    }

    #[test]
    fn path_platform_reads_the_extension() {
        assert_eq!(
            platform_for_path(Path::new("/roms/Zelda.SMC")),
            Some(Platform::Snes)
        );
        assert_eq!(platform_for_path(Path::new("/roms/noext")), None);
    }

    #[test]
    fn each_platform_runs_on_its_system() {
        assert_eq!(Platform::Nes.system_type(), SystemType::Nes);
        assert_eq!(Platform::Gb.system_type(), SystemType::GameBoy);
        assert_eq!(Platform::Gbc.system_type(), SystemType::GameBoy);
        assert_eq!(Platform::Gba.system_type(), SystemType::Gba);
        assert_eq!(Platform::Snes.system_type(), SystemType::Snes);
        assert_eq!(Platform::N64.system_type(), SystemType::N64);
    }

    #[test]
    fn console_keys_are_the_web_console_kinds() {
        assert_eq!(console_key(SystemType::Nes), "nes");
        assert_eq!(console_key(SystemType::GameBoy), "gb");
        assert_eq!(console_key(SystemType::Gba), "gba");
        assert_eq!(console_key(SystemType::Snes), "snes");
    }
}
