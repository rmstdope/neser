use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::{error, fmt};

use crate::nes::cartridge::HardwareType;
#[cfg(test)]
use crate::nes::cartridge::NametableLayout;
use crate::nes::cartridge::ines::{HEADER_SIZE, TRAINER_SIZE};
use crate::nes::cartridge::mapper::MapperContext;
use crate::nes::cartridge::rom_db::{RomDb, VsHardwareType, VsPpuType};
use crate::nes::cartridge::{Mapper, TimingMode};
use crate::platform::file_size;

#[derive(Debug)]
pub enum CartridgeError {
    InvalidHeader,
    FileTooSmall { expected: usize, actual: usize },
    UnsupportedMapper(u16),
    Io(io::Error),
}

/// The sentence a player reads when an NES or Nintendo 64 file cannot be read at all.
pub const UNREADABLE: &str = "The file couldn't be read.";

impl CartridgeError {
    /// The sentence a player reads when the file `data` can't start.
    pub fn player_message(&self, data: &[u8]) -> String {
        match *self {
            // A file shorter than a header has none to be cut short of.
            Self::FileTooSmall { expected, actual } if actual >= HEADER_SIZE => {
                // "The game" is what follows the header and any trainer, unless the file
                // already holds that much: then the two sizes would read the same.
                let trainer = if data.get(6).is_some_and(|flags| flags & 0x04 != 0) {
                    TRAINER_SIZE
                } else {
                    0
                };
                let game = expected.saturating_sub(HEADER_SIZE + trainer);
                let needed = if actual < game { game } else { expected };
                format!(
                    "The file is {}, but its header says the game is {}; \
                     the file may be cut short.",
                    file_size::rounded_down(actual),
                    file_size::rounded_up(needed)
                )
            }
            Self::InvalidHeader | Self::FileTooSmall { .. } => {
                "No NES game header was found; the file may be damaged or not an NES game."
                    .to_string()
            }
            Self::UnsupportedMapper(mapper) => {
                format!("It uses mapper {mapper}, which NESER doesn't support yet.")
            }
            Self::Io(_) => UNREADABLE.to_string(),
        }
    }
}

const SAVE_FILE_EXTENSION: &str = "sav";
const STATE_FILE_EXTENSION: &str = "state";

impl fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => {
                write!(f, "Invalid iNES header: expected 'NES\\x1A' magic bytes")
            }
            Self::FileTooSmall { expected, actual } => {
                write!(
                    f,
                    "File too small: expected at least {expected} bytes, got {actual}"
                )
            }
            Self::UnsupportedMapper(mapper) => write!(f, "Unsupported mapper: {mapper}"),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl error::Error for CartridgeError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for CartridgeError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}
/// Represents an NES cartridge containing PRG ROM and CHR ROM
pub struct Cartridge {
    /// Mapper instance that handles banking and memory access
    mapper: Box<dyn Mapper>,

    crc32: u32,

    rom_timing_mode: TimingMode,

    rom_path: Option<PathBuf>,
    save_path: Option<PathBuf>,
    battery_backed_prg_ram: bool,

    /// Optional 512-byte trainer data loaded from iNES header.
    /// If present, should be loaded into CPU memory at $7000-$71FF.
    trainer: Option<Vec<u8>>,

    /// VS System PPU type from iNES 2.0 header or ROM database.
    vs_ppu_type: Option<VsPpuType>,
    /// VS System hardware type from iNES 2.0 header or ROM database.
    vs_hardware_type: Option<VsHardwareType>,

    /// Hardware type derived from console/timing metadata.
    hardware_type: HardwareType,
}

impl Cartridge {
    fn map_parse_error(err: crate::nes::cartridge::ines::RomParseError) -> CartridgeError {
        match err {
            crate::nes::cartridge::ines::RomParseError::InvalidHeader => {
                CartridgeError::InvalidHeader
            }
            crate::nes::cartridge::ines::RomParseError::FileTooSmall { expected, actual } => {
                CartridgeError::FileTooSmall { expected, actual }
            }
        }
    }

    fn create_mapper(
        parsed: &crate::nes::cartridge::ines::ParsedRom,
    ) -> Result<Box<dyn Mapper>, CartridgeError> {
        let context = MapperContext::from_parsed_rom(parsed);
        let mapper_number = context.mapper;
        crate::nes::cartridge::mapper::create_mapper(context).map_err(|err| {
            if err.kind() == io::ErrorKind::Unsupported {
                CartridgeError::UnsupportedMapper(mapper_number)
            } else {
                CartridgeError::Io(err)
            }
        })
    }

    fn can_persist_save_ram(&self) -> bool {
        self.battery_backed_prg_ram && self.save_path.is_some()
    }

    fn save_temp_path(save_path: &Path) -> PathBuf {
        let mut temp_path = save_path.to_path_buf();
        temp_path.set_extension(format!("sav.tmp.{}", std::process::id()));
        temp_path
    }

    fn write_save_data(save_path: &Path, data: &[u8]) -> io::Result<()> {
        if let Some(parent) = save_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let temp_path = Self::save_temp_path(save_path);
        fs::write(&temp_path, data)?;

        if save_path.exists() {
            let _ = fs::remove_file(save_path);
        }

        fs::rename(temp_path, save_path)
    }

    fn load_save_data(&mut self, save_path: &Path) -> io::Result<()> {
        if !save_path.exists() {
            return Ok(());
        }

        let save_data = fs::read(save_path)?;
        self.mapper_mut().load_wram_snapshot(&save_data);
        Ok(())
    }

    /// Create a new cartridge from an iNES ROM byte stream and its source path.
    pub fn load_from_file<P: AsRef<Path>>(
        data: &[u8],
        path: P,
        rom_db: Option<&RomDb>,
    ) -> Result<Self, CartridgeError> {
        let rom_path = path.as_ref().to_path_buf();
        let parsed =
            crate::nes::cartridge::ParsedRom::parse(data, rom_db).map_err(Self::map_parse_error)?;

        let mut cart = Self {
            mapper: Self::create_mapper(&parsed)?,
            crc32: parsed.crc32,
            rom_timing_mode: parsed.header.timing_mode.normalize_rom_timing_mode(),
            save_path: Some(rom_path.with_extension(SAVE_FILE_EXTENSION)),
            rom_path: Some(rom_path),
            battery_backed_prg_ram: parsed.header.battery_backed_prg_ram,
            trainer: parsed.trainer,
            vs_ppu_type: parsed.header.vs_ppu_type.map(VsPpuType::from_raw),
            vs_hardware_type: parsed.header.vs_hardware_type.map(VsHardwareType::from_raw),
            hardware_type: HardwareType::from_console_type_and_timing(
                parsed.header.console_type,
                parsed.header.timing_mode,
            ),
        };

        cart.load_save_ram_from_disk()?;

        // Last, so a file that is refused prints no ROM details.
        crate::platform::debugging::log_info(format!(
            "Loaded rom with CRC32: {:08X}, mapper={}, submapper={}, PRG-ROM={}KB, CHR-ROM={}KB",
            parsed.crc32,
            parsed.header.mapper,
            parsed.header.submapper,
            parsed.header.prg_rom_size_bytes / 1024,
            parsed.header.chr_rom_size_bytes / 1024
        ));

        Ok(cart)
    }

    pub fn state_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension(STATE_FILE_EXTENSION))
    }

    pub fn debug_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension("debug"))
    }

    pub fn save_ram(&self) -> io::Result<()> {
        if !self.can_persist_save_ram() {
            return Ok(());
        }

        let Some(save_path) = self.save_path.as_ref() else {
            return Ok(());
        };

        // Use mapper's wram_snapshot to capture all WRAM, bypassing enable/protect and banking.
        let prg_ram = self.mapper().wram_snapshot();
        if prg_ram.is_empty() {
            // No PRG-RAM, nothing to save: keep whatever .sav is there.
            return Ok(());
        }
        Self::write_save_data(save_path, &prg_ram)
    }

    fn load_save_ram_from_disk(&mut self) -> io::Result<()> {
        if !self.can_persist_save_ram() {
            return Ok(());
        }

        let Some(save_path) = self.save_path.as_ref() else {
            return Ok(());
        };

        let save_path = save_path.clone();
        self.load_save_data(&save_path)
    }

    /// Get a reference to the mapper
    pub fn mapper(&self) -> &dyn Mapper {
        &*self.mapper
    }

    /// Get a mutable reference to the mapper
    pub fn mapper_mut(&mut self) -> &mut dyn Mapper {
        &mut *self.mapper
    }

    /// Reset the cartridge to its power-on state.
    ///
    /// This delegates to the mapper's reset method to reset bank registers,
    /// IRQ counters, and other mapper-specific state. PRG-RAM is typically preserved.
    pub fn reset(&mut self) {
        self.mapper.base_mut().vs_protection_counter.set(0);
        self.mapper.reset();
    }

    /// Initialize cartridge RAM (PRG-RAM and CHR-RAM) based on the given mode.
    ///
    /// This should be called when the cartridge is inserted or on hard reset.
    /// Soft resets should NOT call this (RAM contents persist).
    pub fn initialize_ram(&mut self, mode: crate::nes::console::RamInitMode) {
        if self.battery_backed_prg_ram {
            // PRG-RAM was already loaded from the .sav file in load_from_file().
            // Only initialize volatile CHR-RAM; leave PRG-RAM (save data) intact.
            self.mapper.initialize_chr_ram(mode);
        } else {
            self.mapper.initialize_ram(mode);
        }
    }

    pub fn crc32(&self) -> u32 {
        self.crc32
    }

    pub fn rom_timing_mode(&self) -> TimingMode {
        self.rom_timing_mode
    }

    /// Returns a reference to the trainer data if present.
    /// The trainer is a 512-byte block that should be loaded into CPU memory at $7000-$71FF.
    pub fn trainer(&self) -> Option<&[u8]> {
        self.trainer.as_deref()
    }

    /// Returns `true` if this cartridge has a 512-byte trainer block.
    pub fn has_trainer(&self) -> bool {
        self.trainer.is_some()
    }

    /// VS System PPU type, if this is a VS System cartridge.
    pub fn vs_ppu_type(&self) -> Option<VsPpuType> {
        self.vs_ppu_type
    }

    /// VS System hardware type, if this is a VS System cartridge.
    pub fn vs_hardware_type(&self) -> Option<VsHardwareType> {
        self.vs_hardware_type
    }

    pub fn hardware_type(&self) -> HardwareType {
        self.hardware_type
    }

    /// Create a cartridge directly from components (for testing)
    #[cfg(test)]
    pub fn from_parts(prg_rom: Vec<u8>, chr_rom: Vec<u8>, mirroring: NametableLayout) -> Self {
        use crate::nes::cartridge::nrom::NROMMapper;
        let crc32 = crate::nes::cartridge::calculate_rom_crc32(&prg_rom, &chr_rom);
        let mapper = Box::new(NROMMapper::new(MapperContext::new_for_test(
            0, prg_rom, chr_rom, mirroring,
        )));
        Self {
            mapper,
            crc32,
            rom_timing_mode: TimingMode::Ntsc,
            rom_path: None,
            save_path: None,
            battery_backed_prg_ram: false,
            trainer: None,
            vs_ppu_type: None,
            vs_hardware_type: None,
            hardware_type: HardwareType::NesNtsc,
        }
    }

    #[cfg(test)]
    pub fn from_mapper_for_test(mapper: Box<dyn Mapper>) -> Self {
        Self {
            mapper,
            crc32: 0,
            rom_timing_mode: TimingMode::Ntsc,
            rom_path: None,
            save_path: None,
            battery_backed_prg_ram: false,
            trainer: None,
            vs_ppu_type: None,
            vs_hardware_type: None,
            hardware_type: HardwareType::NesNtsc,
        }
    }

    #[cfg(test)]
    pub fn set_crc32_for_test(&mut self, crc32: u32) {
        self.crc32 = crc32;
    }

    #[cfg(test)]
    pub fn set_vs_ppu_type_for_test(&mut self, vs_ppu_type: Option<VsPpuType>) {
        self.vs_ppu_type = vs_ppu_type;
    }

    #[cfg(test)]
    pub fn set_vs_hardware_type_for_test(&mut self, vs_hardware_type: Option<VsHardwareType>) {
        self.vs_hardware_type = vs_hardware_type;
    }

    #[cfg(test)]
    pub fn set_rom_path_for_test(&mut self, path: std::path::PathBuf) {
        self.rom_path = Some(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const INES_HEADER_SIZE: usize = 16;
    const TRAINER_SIZE: usize = 512;
    const PRG_ROM_BANK_SIZE: usize = 16 * 1024;
    const CHR_ROM_BANK_SIZE: usize = 8 * 1024;
    const PRG_FILL_BYTE: u8 = 0xAA;
    const CHR_FILL_BYTE: u8 = 0xBB;

    fn build_ines_header(
        prg_rom_banks: u8,
        chr_rom_banks: u8,
        flags6: u8,
        flags7: u8,
        flags8: u8,
        flags9: u8,
        flags10: u8,
    ) -> Vec<u8> {
        let mut header = vec![
            b'N',
            b'E',
            b'S',
            0x1A,
            prg_rom_banks,
            chr_rom_banks,
            flags6,
            flags7,
            flags8,
            flags9,
            flags10,
        ];
        header.resize(INES_HEADER_SIZE, 0);
        header
    }

    fn append_prg_and_chr_pattern(rom: &mut Vec<u8>, prg_rom_banks: u8, chr_rom_banks: u8) {
        let prg_size = prg_rom_banks as usize * PRG_ROM_BANK_SIZE;
        rom.extend(vec![PRG_FILL_BYTE; prg_size]);

        let chr_size = chr_rom_banks as usize * CHR_ROM_BANK_SIZE;
        rom.extend(vec![CHR_FILL_BYTE; chr_size]);
    }

    fn remove_file_if_exists(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    fn remove_files_if_exist(paths: &[&Path]) {
        for path in paths {
            remove_file_if_exists(path);
        }
    }

    fn create_test_rom(
        prg_rom_banks: u8,
        chr_rom_banks: u8,
        flags6: u8,
        include_trainer: bool,
    ) -> Vec<u8> {
        let mut rom = build_ines_header(prg_rom_banks, chr_rom_banks, flags6, 0, 0, 0, 0);

        // Add trainer if requested
        if include_trainer {
            rom.extend(vec![0x00; TRAINER_SIZE]);
        }

        append_prg_and_chr_pattern(&mut rom, prg_rom_banks, chr_rom_banks);
        rom
    }

    fn create_test_rom_with_flags9(
        prg_rom_banks: u8,
        chr_rom_banks: u8,
        flags6: u8,
        flags7: u8,
        flags9: u8,
        include_trainer: bool,
    ) -> Vec<u8> {
        let mut rom = build_ines_header(prg_rom_banks, chr_rom_banks, flags6, flags7, 0, flags9, 0);

        if include_trainer {
            rom.extend(vec![0x00; TRAINER_SIZE]);
        }

        append_prg_and_chr_pattern(&mut rom, prg_rom_banks, chr_rom_banks);

        rom
    }

    fn create_test_rom_with_mapper(
        prg_rom_banks: u8,
        chr_rom_banks: u8,
        mapper_number: u8,
        battery_backed: bool,
        prg_ram_banks_8k: u8,
    ) -> Vec<u8> {
        // Mapper number is split: lower nibble in flags6 bits 4-7, upper nibble in flags7 bits 4-7
        let mut flags6 = (mapper_number & 0x0F) << 4;
        if battery_backed {
            flags6 |= 0x02; // Bit 1 = battery-backed PRG-RAM
        }
        let flags7 = mapper_number & 0xF0;

        let mut rom = build_ines_header(
            prg_rom_banks,
            chr_rom_banks,
            flags6,
            flags7,
            prg_ram_banks_8k,
            0,
            0,
        );

        append_prg_and_chr_pattern(&mut rom, prg_rom_banks, chr_rom_banks);

        rom
    }

    fn unique_temp_path(filename: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        path.push(format!("neser-{nonce}-{filename}"));
        path
    }

    fn load_cartridge_from_disk(path: &Path) -> Cartridge {
        let data = std::fs::read(path).expect("reading ROM from disk should succeed");
        Cartridge::load_from_file(&data, path, None).expect("load_from_file should succeed")
    }

    fn load_cartridge_from_bytes(data: &[u8]) -> Result<Cartridge, CartridgeError> {
        Cartridge::load_from_file(data, unique_temp_path("in_memory_test.nes"), None)
    }

    /// An iNES 1.0 header cannot say "no PRG-RAM" (byte 8 = 0 means 8 KiB), so the ROM
    /// database is what knows a board has none. Super Spy Hunter is NES-TLROM (MMC3, no
    /// PRG-RAM, database row AB41445E); its random-number routine reads $6000-$7FFF, which
    /// on that board is open bus, and with 8 KiB of RAM there NESER picked other stars than
    /// Mesen2 from frame 18 (nr-i2x).
    #[test]
    fn test_rom_db_without_prg_ram_leaves_6000_open_bus_on_an_ines1_mmc3() {
        let rom = create_test_rom_with_mapper(2, 1, 4, false, 0);
        let crc =
            crate::nes::cartridge::calculate_rom_crc32(&rom[16..16 + 32768], &rom[16 + 32768..]);
        let db = RomDb::from_csv_content(&format!(
            "1,No PRG-RAM board,,{crc:08X},0,Licensed,4,0,H,32768,,0,0,8192,,0,0,0,,,1\n"
        ));
        let mut cart =
            Cartridge::load_from_file(&rom, unique_temp_path("no_prg_ram.nes"), Some(&db))
                .expect("load_from_file should succeed");

        cart.mapper_mut().write_prg(0xA001, 0x80); // MMC3: PRG-RAM chip enable
        cart.mapper_mut().write_prg(0x6000, 0x42);

        assert_eq!(
            cart.mapper().read_prg_open_bus(0x6000, 0x7E),
            0x7E,
            "the database says the board has no PRG-RAM, so $6000 is open bus"
        );
    }

    /// An iNES 1.0 header with byte 8 = 0 cannot say a board has two 8 KiB chips, so the
    /// database row is what knows an MMC5 ETROM game has both (nr-gskp). NESdev MMC5,
    /// "PRG-RAM configurations": $5113 bit 2 selects the chip.
    #[test]
    fn test_rom_db_gives_an_ines1_mmc5_etrom_both_prg_ram_chips() {
        let mut rom = create_test_rom_with_mapper(2, 1, 5, false, 0);
        rom[6] |= 0x02; // battery
        rom[8] = 0;
        let crc =
            crate::nes::cartridge::calculate_rom_crc32(&rom[16..16 + 32768], &rom[16 + 32768..]);
        let db = RomDb::from_csv_content(&format!(
            "1,ETROM game,,{crc:08X},0,Licensed,5,0,,32768,,8192,8192,8192,,0,0,1,,,1\n"
        ));
        let mut cart = Cartridge::load_from_file(&rom, unique_temp_path("etrom.nes"), Some(&db))
            .expect("load_from_file should succeed");
        let mapper = cart.mapper_mut();
        mapper.write_prg(0x5102, 0x02);
        mapper.write_prg(0x5103, 0x01);

        mapper.write_prg(0x5113, 0);
        mapper.write_prg(0x6000, 0x11);
        mapper.write_prg(0x5113, 4);
        mapper.write_prg(0x6000, 0x22);
        mapper.write_prg(0x5113, 0);

        assert_eq!(mapper.read_prg(0x6000), 0x11);
        assert_eq!(mapper.wram_size(), 16 * 1024);
    }

    /// The mappers that own their PRG-RAM store size it through the same rule as
    /// `BaseMapper` (nr-cniu), so a database row stating no PRG-RAM reaches them too. Each
    /// row names the mapper (the iNES 1 header says 0), and the writes switch the chip's
    /// RAM on first, so open bus can only come from there being no RAM. A VRC2 without RAM
    /// keeps its 1-bit latch at $6000-$6FFF (NESdev), so its bit 0 reads back there.
    #[test]
    fn test_rom_db_without_prg_ram_leaves_6000_open_bus_on_every_self_sizing_mapper() {
        /// (mapper, submapper, RAM-enable writes, VRC2 latch at $6000)
        type Case = (u16, u8, &'static [(u16, u8)], bool);
        let enable_ram: &[Case] = &[
            (21, 0, &[(0x9002, 0x01), (0x9080, 0x01)], false), // VRC4a/c: $9002 bit 0
            (22, 0, &[], true),                                // VRC2a: no enable
            (23, 0, &[(0x9002, 0x01), (0x9008, 0x01)], false), // VRC4e/f
            (23, 3, &[], true),                                // VRC2b: Contra (J)'s board
            (25, 0, &[(0x9001, 0x01), (0x9004, 0x01)], false), // VRC4b/d
            (24, 0, &[(0xB003, 0x80)], false),                 // VRC6a: $B003 bit 7
            (26, 0, &[(0xB003, 0x80)], false),                 // VRC6b
            (85, 0, &[(0xE000, 0x80)], false),                 // VRC7: $E000 bit 7
            (19, 0, &[(0xF800, 0x40)], false),                 // Namco 163: $F800 = $40
            (254, 0, &[], false),                              // MMC3 clone, WRAM always on
            (347, 0, &[], false),                              // KS-7030, RAM always on
            (68, 0, &[(0xF000, 0x10)], false),                 // Sunsoft-4: $F000 bit 4
            (5, 0, &[(0x5102, 0x02), (0x5103, 0x01)], false),  // MMC5: $5102/$5103 unlock
        ];
        for &(mapper, submapper, writes, latch) in enable_ram {
            let rom = create_test_rom_with_mapper(2, 1, 0, false, 0);
            let crc = crate::nes::cartridge::calculate_rom_crc32(
                &rom[16..16 + 32768],
                &rom[16 + 32768..],
            );
            let db = RomDb::from_csv_content(&format!(
                "1,No PRG-RAM board,,{crc:08X},0,Licensed,{mapper},{submapper},H,32768,,0,0,8192,,0,0,0,,,1\n"
            ));
            let mut cart = Cartridge::load_from_file(
                &rom,
                unique_temp_path(&format!("no_prg_ram_{mapper}.nes")),
                Some(&db),
            )
            .expect("load_from_file should succeed");

            for &(addr, value) in writes {
                cart.mapper_mut().write_prg(addr, value);
            }
            cart.mapper_mut().write_prg(0x6000, 0x43);

            assert_eq!(
                cart.mapper().read_prg_open_bus(0x6000, 0x7E),
                if latch { 0x7F } else { 0x7E },
                "mapper {mapper}.{submapper}: the database says the board has no PRG-RAM, so \
                 $6000 is open bus (bar a VRC2's latch bit)"
            );
            assert_eq!(
                cart.mapper().read_prg_open_bus(0x7000, 0x7E),
                if mapper == 347 {
                    cart.mapper().read_prg(0x7000)
                } else {
                    0x7E
                },
                "mapper {mapper}.{submapper}: $7000 is open bus (ROM on mapper 347)"
            );
            assert_eq!(
                cart.mapper().wram_size(),
                0,
                "mapper {mapper}.{submapper}: no PRG-RAM store"
            );
        }
    }

    #[test]
    fn test_load_from_file_parses_ines_rom() {
        // iNES Flags 6 bit 0 set => vertical mirroring.
        let rom_data = create_test_rom(1, 1, 0x01, false);
        let path = unique_temp_path("test_load_from_file.nes");
        std::fs::write(&path, &rom_data).expect("writing temp ROM should succeed");

        let cart = load_cartridge_from_disk(&path);
        assert_eq!(cart.mapper().get_mirroring(), NametableLayout::Vertical);

        remove_file_if_exists(&path);
    }

    #[test]
    fn test_load_from_file_loads_save_ram_from_sav_with_same_basename() {
        // Arrange a ROM on disk plus a matching .sav file.
        // The cartridge should load PRG-RAM from <rom>.sav automatically.
        let rom_data = create_test_rom(1, 1, 0x02, false); // flags6 bit 1 = battery-backed PRG-RAM
        let rom_path = unique_temp_path("save_ram_load_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        let sav_path = rom_path.with_extension("sav");
        let mut sav = vec![0u8; 0x2000]; // 8KB PRG-RAM
        sav[0] = 0x42;
        sav[0x1FFF] = 0x99;
        std::fs::write(&sav_path, &sav).expect("writing temp SAV should succeed");

        // Act
        let cart = load_cartridge_from_disk(&rom_path);

        // Assert: PRG-RAM reads reflect loaded save.
        assert_eq!(cart.mapper().read_prg(0x6000), 0x42);
        assert_eq!(cart.mapper().read_prg(0x7FFF), 0x99);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    /// A battery header on a board the database says has no PRG-RAM has nothing to save; an
    /// 8 KiB .sav written by an earlier NESER (which gave the board RAM) is left as it was,
    /// not replaced by an empty file (nr-i2x review).
    #[test]
    fn test_save_ram_without_prg_ram_keeps_an_existing_sav() {
        let rom = create_test_rom_with_mapper(2, 1, 4, true, 0);
        let crc =
            crate::nes::cartridge::calculate_rom_crc32(&rom[16..16 + 32768], &rom[16 + 32768..]);
        let db = RomDb::from_csv_content(&format!(
            "1,No PRG-RAM board,,{crc:08X},0,Licensed,4,0,H,32768,,0,0,8192,,0,0,1,,,1\n"
        ));
        let rom_path = unique_temp_path("no_prg_ram_battery.nes");
        let sav_path = rom_path.with_extension("sav");
        std::fs::write(&sav_path, vec![0x5A; 0x2000]).expect("writing temp SAV should succeed");

        let cart = Cartridge::load_from_file(&rom, &rom_path, Some(&db))
            .expect("load_from_file should succeed");
        cart.save_ram().expect("save_ram should succeed");

        assert_eq!(std::fs::read(&sav_path).unwrap(), vec![0x5A; 0x2000]);
        remove_files_if_exist(&[&sav_path]);
    }

    #[test]
    fn test_save_ram_writes_to_sav_with_same_basename() {
        // Arrange a ROM loaded from disk; the cartridge should know where to save.
        let rom_data = create_test_rom(1, 1, 0x02, false);
        let rom_path = unique_temp_path("save_ram_save_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        let mut cart = load_cartridge_from_disk(&rom_path);
        cart.mapper_mut().write_prg(0x6000, 0xAB);
        cart.mapper_mut().write_prg(0x7FFF, 0xCD);

        // Act
        cart.save_ram().expect("save_ram should succeed");

        // Assert
        let sav_path = rom_path.with_extension("sav");
        let sav = std::fs::read(&sav_path).expect("SAV should be written");
        assert_eq!(sav.len(), 0x2000);
        assert_eq!(sav[0], 0xAB);
        assert_eq!(sav[0x1FFF], 0xCD);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_initialize_ram_preserves_battery_backed_save_ram() {
        // When a battery-backed cartridge is loaded, its PRG-RAM is populated from
        // the .sav file.  insert_cartridge() then calls initialize_ram() to
        // randomise/zero volatile RAM — but this must NOT overwrite battery-backed
        // PRG-RAM, which represents persistent save data.
        //
        // This is the core bug behind #1826 D8: LoZ save names were erased on reload.
        let rom_data = create_test_rom(1, 1, 0x02, false); // flags6 bit 1 = battery-backed
        let rom_path = unique_temp_path("init_ram_preserves_save.nes");
        std::fs::write(&rom_path, &rom_data).unwrap();

        // Write a known save file
        let mut sav = vec![0u8; 0x2000];
        sav[0x0000] = 0x42;
        sav[0x1000] = 0xDE;
        sav[0x1FFF] = 0x99;
        let sav_path = rom_path.with_extension("sav");
        std::fs::write(&sav_path, &sav).unwrap();

        let mut cart = load_cartridge_from_disk(&rom_path);

        // Simulate what insert_cartridge does: initialize_ram with Zero mode
        cart.initialize_ram(crate::nes::console::RamInitMode::Zero);

        // Battery-backed PRG-RAM must NOT be zeroed out
        assert_eq!(
            cart.mapper().read_prg(0x6000),
            0x42,
            "initialize_ram must not overwrite battery-backed PRG-RAM at $6000"
        );
        assert_eq!(
            cart.mapper().read_prg(0x7000),
            0xDE,
            "initialize_ram must not overwrite battery-backed PRG-RAM at $7000"
        );
        assert_eq!(
            cart.mapper().read_prg(0x7FFF),
            0x99,
            "initialize_ram must not overwrite battery-backed PRG-RAM at $7FFF"
        );

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_load_simple_rom() {
        let rom_data = create_test_rom(1, 1, 0, false);

        let mut cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        // Verify mapper can read PRG ROM (16KB at $8000-$BFFF)
        assert_eq!(cartridge.mapper().read_prg(0x8000), 0xAA);
        // Verify mapper can read CHR ROM (8KB at $0000-$1FFF)
        assert_eq!(cartridge.mapper_mut().read_chr(0x0000), 0xBB);
        // Verify no trainer data
        assert!(cartridge.trainer().is_none());
    }

    #[test]
    fn test_load_rom_with_trainer_stores_trainer_data() {
        // Create a ROM with trainer bit set and custom trainer data
        let mut rom = vec![
            b'N', b'E', b'S', 0x1A, // iNES header
            1,    // PRG ROM size (16KB units)
            1,    // CHR ROM size (8KB units)
            0x04, // Flags 6 with trainer bit set (bit 2)
            0,    // Flags 7
            0,    // Flags 8 (PRG RAM size)
            0,    // Flags 9
            0,    // Flags 10
            0, 0, 0, 0, 0, // Reserved (unused)
        ];

        // Add 512 bytes of trainer data with a pattern
        let trainer_pattern: Vec<u8> = (0..512).map(|i| (i + 100) as u8).collect();
        rom.extend(&trainer_pattern);

        // Add PRG ROM data
        rom.extend(vec![0xAA; 16 * 1024]);

        // Add CHR ROM data
        rom.extend(vec![0xBB; 8 * 1024]);

        let mut cartridge = load_cartridge_from_bytes(&rom).unwrap();

        // Verify trainer data is accessible
        let trainer = cartridge.trainer().expect("Trainer should be present");
        assert_eq!(trainer.len(), 512);

        // Verify trainer data matches what we put in
        for (i, &byte) in trainer.iter().enumerate() {
            assert_eq!(byte, (i + 100) as u8);
        }

        // Verify mapper can still read PRG and CHR correctly
        assert_eq!(cartridge.mapper().read_prg(0x8000), 0xAA);
        assert_eq!(cartridge.mapper_mut().read_chr(0x0000), 0xBB);
    }

    #[test]
    fn test_load_rom_without_trainer_has_none() {
        let rom_data = create_test_rom(1, 1, 0, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(cartridge.trainer().is_none());
    }

    #[test]
    fn test_load_rom_with_trainer() {
        let rom_data = create_test_rom(1, 1, 0x04, true);

        let mut cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        // Verify mapper can read PRG ROM after skipping trainer
        assert_eq!(cartridge.mapper().read_prg(0x8000), 0xAA);
        // Verify mapper can read CHR ROM
        assert_eq!(cartridge.mapper_mut().read_chr(0x0000), 0xBB);
    }

    #[test]
    fn test_load_rom_multiple_banks() {
        let rom_data = create_test_rom(2, 4, 0, false);

        let mut cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        // Verify 32KB PRG ROM can be read
        assert_eq!(cartridge.mapper().read_prg(0x8000), 0xAA);
        assert_eq!(cartridge.mapper().read_prg(0xFFFF), 0xAA);
        // Verify CHR ROM can be read (only first 8KB used by NROM)
        assert_eq!(cartridge.mapper_mut().read_chr(0x0000), 0xBB);
        assert_eq!(cartridge.mapper_mut().read_chr(0x1FFF), 0xBB);
    }

    #[test]
    fn test_rom_timing_mode_defaults_to_ntsc() {
        let rom_data = create_test_rom_with_flags9(1, 1, 0, 0, 0, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert_eq!(cartridge.rom_timing_mode(), TimingMode::Ntsc);
    }

    #[test]
    fn test_rom_timing_mode_parses_pal_flag() {
        let rom_data = create_test_rom_with_flags9(1, 1, 0, 0, 0x01, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert_eq!(cartridge.rom_timing_mode(), TimingMode::Pal);
    }

    #[test]
    fn test_rom_timing_mode_nes2_timing_mode_zero_is_ntsc() {
        let rom_data = create_test_rom_with_flags9(1, 1, 0, 0x08, 0x01, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert_eq!(cartridge.rom_timing_mode(), TimingMode::Ntsc);
    }

    #[test]
    fn test_rom_timing_mode_nes2_uses_header_timing_mode() {
        let mut rom_data = create_test_rom_with_flags9(1, 1, 0, 0x08, 0x00, false);
        rom_data[12] = 0x01; // NES2 timing mode PAL
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert_eq!(cartridge.rom_timing_mode(), TimingMode::Pal);
    }

    #[test]
    fn test_timing_mode_to_rom_timing_mode_maps_non_ntsc_pal_to_unknown() {
        let tv = crate::nes::cartridge::TimingMode::MultiRegion.normalize_rom_timing_mode();
        assert!(matches!(tv, TimingMode::Unknown(_)));
    }

    #[test]
    fn test_invalid_header() {
        let mut rom_data = vec![b'X', b'Y', b'Z', 0x1A];
        rom_data.extend(vec![0; 12]); // Rest of header

        let result = load_cartridge_from_bytes(&rom_data);
        assert!(matches!(result, Err(CartridgeError::InvalidHeader)));
    }

    #[test]
    fn test_file_too_small() {
        let rom_data = create_test_rom(2, 1, 0, false);
        let truncated = &rom_data[0..100]; // Truncate to only 100 bytes

        let result = load_cartridge_from_bytes(truncated);
        if let Err(CartridgeError::FileTooSmall { expected, actual }) = result {
            assert_eq!(expected, 40_976);
            assert_eq!(actual, 100);
        } else {
            panic!("Expected FileTooSmall error");
        }
    }

    #[test]
    fn test_empty_data() {
        let result = load_cartridge_from_bytes(&[]);
        if let Err(CartridgeError::FileTooSmall { expected, actual }) = result {
            assert_eq!(expected, 16);
            assert_eq!(actual, 0);
        } else {
            panic!("Expected FileTooSmall error");
        }
    }

    #[test]
    fn test_unsupported_mapper() {
        // Use mapper 186 (Fukutake Study Box BIOS — not implementable, intentionally absent)
        // to test the unsupported-mapper error path.
        let rom_data = create_test_rom_with_mapper(1, 1, 0xBA, false, 1);

        let result = load_cartridge_from_bytes(&rom_data);
        assert!(matches!(
            result,
            Err(CartridgeError::UnsupportedMapper(0xBA))
        ));
    }

    #[test]
    fn test_unsupported_nes2_mapper_does_not_truncate() {
        let mut rom_data = vec![
            b'N', b'E', b'S', 0x1A, // iNES header
            1,    // PRG ROM size (16KB units)
            1,    // CHR ROM size (8KB units)
            0x00, // Flags 6 (mapper low nibble = 0)
            0x08, // Flags 7 (NES2.0 identifier)
            0x02, // Flags 8 (mapper MSB nibble = 2 => mapper 0x200 = 512, unsupported)
            0x00, // Flags 9
            0x00, // Flags 10
            0, 0, 0, 0, 0, // Reserved
        ];

        rom_data.extend(vec![0xAA; 16 * 1024]);
        rom_data.extend(vec![0xBB; 8 * 1024]);

        let result = load_cartridge_from_bytes(&rom_data);
        assert!(matches!(
            result,
            Err(CartridgeError::UnsupportedMapper(0x200))
        ));
    }

    #[test]
    fn test_horizontal_mirroring() {
        let rom_data = create_test_rom(1, 1, 0x00, false); // Bit 0 = 0 = Horizontal
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Horizontal
        ));
    }

    #[test]
    fn test_vertical_mirroring() {
        let rom_data = create_test_rom(1, 1, 0x01, false); // Bit 0 = 1 = Vertical
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Vertical
        ));
    }

    #[test]
    fn test_four_screen_mirroring() {
        let rom_data = create_test_rom(1, 1, 0x08, false); // Bit 3 = 1 = Four-screen
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::FourScreen
        ));
    }

    #[test]
    fn test_four_screen_overrides_vertical() {
        let rom_data = create_test_rom(1, 1, 0x09, false); // Bit 3 and Bit 0 set
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        // Four-screen should take precedence
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::FourScreen
        ));
    }

    #[test]
    fn test_mirroring_bit_0_horizontal() {
        // Flags6 = 0b0000_0000: Bit 0 clear = Horizontal
        let rom_data = create_test_rom(1, 1, 0b0000_0000, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Horizontal
        ));
    }

    #[test]
    fn test_mirroring_bit_0_vertical() {
        // Flags6 = 0b0000_0001: Bit 0 set = Vertical
        let rom_data = create_test_rom(1, 1, 0b0000_0001, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Vertical
        ));
    }

    #[test]
    fn test_mirroring_bit_3_four_screen() {
        // Flags6 = 0b0000_1000: Bit 3 set = Four-screen
        let rom_data = create_test_rom(1, 1, 0b0000_1000, false);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::FourScreen
        ));
    }

    #[test]
    fn test_mirroring_with_other_flags_set() {
        // Flags6 = 0b0000_0110: Bit 2 (trainer) and bit 1 set, but bit 0 clear = Horizontal
        // Lower nibble (bits 4-7) is 0, so mapper number is 0
        let rom_data = create_test_rom(1, 1, 0b0000_0110, true);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Horizontal
        ));
    }

    #[test]
    fn test_mirroring_with_trainer_and_vertical() {
        // Flags6 = 0b0000_0101: Bit 2 (trainer) and Bit 0 (vertical) set
        let rom_data = create_test_rom(1, 1, 0b0000_0101, true);
        let cartridge = load_cartridge_from_bytes(&rom_data).unwrap();
        assert!(matches!(
            cartridge.mapper().get_mirroring(),
            NametableLayout::Vertical
        ));
    }

    #[test]
    fn test_mmc3_load_save_ram_with_prg_ram_disabled() {
        // Test that loading save RAM works even when MMC3 has PRG-RAM disabled.
        // This validates the snapshot API bypasses mapper enable/protect state.

        // Create an MMC3 ROM (mapper 4) with battery-backed PRG-RAM
        let rom_data = create_test_rom_with_mapper(2, 2, 4, true, 1);

        let rom_path = unique_temp_path("mmc3_disabled_ram_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        // Create a save file with known data
        let sav_path = rom_path.with_extension("sav");
        let mut sav = vec![0u8; 0x2000]; // 8KB PRG-RAM
        sav[0] = 0x42;
        sav[0x1FFF] = 0x99;
        std::fs::write(&sav_path, &sav).expect("writing temp SAV should succeed");

        // Load the cartridge
        let mut cart = load_cartridge_from_disk(&rom_path);

        // Disable PRG-RAM via MMC3 control register
        cart.mapper_mut().write_prg(0xA001, 0b0000_0000); // bit 7 = 0 disables PRG-RAM

        // Verify that reads through normal path return 0 (disabled)
        assert_eq!(cart.mapper().read_prg(0x6000), 0x00);
        assert_eq!(cart.mapper().read_prg(0x7FFF), 0x00);

        // But snapshot API should still capture the loaded data
        let snapshot = cart.mapper().wram_snapshot();
        assert_eq!(snapshot[0], 0x42);
        assert_eq!(snapshot[0x1FFF], 0x99);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_mmc3_save_ram_with_prg_ram_disabled() {
        // Test that saving RAM works even when MMC3 has PRG-RAM disabled.
        // This validates the snapshot API bypasses mapper enable/protect state.

        // Create an MMC3 ROM (mapper 4) with battery-backed PRG-RAM
        let rom_data = create_test_rom_with_mapper(2, 2, 4, true, 1);

        let rom_path = unique_temp_path("mmc3_disabled_save_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        let mut cart = load_cartridge_from_disk(&rom_path);

        // Write some data while PRG-RAM is enabled
        cart.mapper_mut().write_prg(0x6000, 0xAB);
        cart.mapper_mut().write_prg(0x7FFF, 0xCD);

        // Disable PRG-RAM
        cart.mapper_mut().write_prg(0xA001, 0b0000_0000);

        // Verify reads return 0 (disabled)
        assert_eq!(cart.mapper().read_prg(0x6000), 0x00);

        // Save should still capture the underlying data
        cart.save_ram().expect("save_ram should succeed");

        let sav_path = rom_path.with_extension("sav");
        let sav = std::fs::read(&sav_path).expect("SAV should be written");
        assert_eq!(sav.len(), 0x2000);
        assert_eq!(sav[0], 0xAB);
        assert_eq!(sav[0x1FFF], 0xCD);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_mmc3_save_ram_with_write_protect() {
        // Test that saving RAM works even when MMC3 has PRG-RAM write-protected.

        let rom_data = create_test_rom_with_mapper(2, 2, 4, true, 1);

        let rom_path = unique_temp_path("mmc3_write_protect_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        let mut cart = load_cartridge_from_disk(&rom_path);

        // Write some data while PRG-RAM is writable
        cart.mapper_mut().write_prg(0x6000, 0xAB);

        // Enable write-protect (bit 7 = enable, bit 6 = write-protect)
        cart.mapper_mut().write_prg(0xA001, 0b1100_0000);

        // Verify writes are ignored (still reads old value)
        cart.mapper_mut().write_prg(0x6000, 0xDD);
        assert_eq!(cart.mapper().read_prg(0x6000), 0xAB);

        // Save should still work and capture the data
        cart.save_ram().expect("save_ram should succeed");

        let sav_path = rom_path.with_extension("sav");
        let sav = std::fs::read(&sav_path).expect("SAV should be written");
        assert_eq!(sav[0], 0xAB);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_mmc5_save_ram_with_banked_wram() {
        // Test that MMC5 with >8KB of WRAM saves all banks correctly.
        // MMC5 can have up to 64KB of banked WRAM.

        // Create an MMC5 ROM (mapper 5) with battery-backed PRG-RAM and 16KB WRAM (2 banks)
        let rom_data = create_test_rom_with_mapper(2, 2, 5, true, 2);

        let rom_path = unique_temp_path("mmc5_banked_wram_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        let mut cart = load_cartridge_from_disk(&rom_path);

        // Write to bank 0 at $6000-$7FFF
        cart.mapper_mut().write_prg(0x5113, 0); // Select bank 0
        cart.mapper_mut().write_prg(0x6000, 0xAA);
        cart.mapper_mut().write_prg(0x7FFF, 0xBB);

        // Write to the second chip at $6000-$7FFF
        cart.mapper_mut().write_prg(0x5113, 4); // Select the second chip (bank bit 2)
        cart.mapper_mut().write_prg(0x6000, 0xCC);
        cart.mapper_mut().write_prg(0x7FFF, 0xDD);

        // Save should capture both banks
        cart.save_ram().expect("save_ram should succeed");

        let sav_path = rom_path.with_extension("sav");
        let sav = std::fs::read(&sav_path).expect("SAV should be written");

        // Verify we saved 16KB (2 banks)
        assert_eq!(sav.len(), 0x4000);

        // Verify bank 0 data
        assert_eq!(sav[0x0000], 0xAA);
        assert_eq!(sav[0x1FFF], 0xBB);

        // Verify bank 1 data
        assert_eq!(sav[0x2000], 0xCC);
        assert_eq!(sav[0x3FFF], 0xDD);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    #[test]
    fn test_mmc5_load_save_ram_with_banked_wram() {
        // Test that MMC5 with >8KB of WRAM loads all banks correctly.

        let rom_data = create_test_rom_with_mapper(2, 2, 5, true, 2);

        let rom_path = unique_temp_path("mmc5_load_banked_wram_test.nes");
        std::fs::write(&rom_path, &rom_data).expect("writing temp ROM should succeed");

        // Create a 16KB save file with known data in both banks
        let sav_path = rom_path.with_extension("sav");
        let mut sav = vec![0u8; 0x4000]; // 16KB
        sav[0x0000] = 0xAA; // Bank 0 start
        sav[0x1FFF] = 0xBB; // Bank 0 end
        sav[0x2000] = 0xCC; // Bank 1 start
        sav[0x3FFF] = 0xDD; // Bank 1 end
        std::fs::write(&sav_path, &sav).expect("writing temp SAV should succeed");

        let mut cart = load_cartridge_from_disk(&rom_path);

        // Verify bank 0 data
        cart.mapper_mut().write_prg(0x5113, 0); // Select bank 0
        assert_eq!(cart.mapper().read_prg(0x6000), 0xAA);
        assert_eq!(cart.mapper().read_prg(0x7FFF), 0xBB);

        // Verify the second chip's data
        cart.mapper_mut().write_prg(0x5113, 4); // Select the second chip (bank bit 2)
        assert_eq!(cart.mapper().read_prg(0x6000), 0xCC);
        assert_eq!(cart.mapper().read_prg(0x7FFF), 0xDD);

        remove_files_if_exist(&[&rom_path, &sav_path]);
    }

    /// A header declaring `prg` 16 KB banks and `flags6`, followed by zeroes up to `len`.
    fn short_ines(prg: u8, flags6: u8, len: usize) -> Vec<u8> {
        let mut data = vec![0u8; len];
        data[..7].copy_from_slice(&[b'N', b'E', b'S', 0x1A, prg, 0, flags6]);
        data
    }

    fn player_reason(data: &[u8]) -> String {
        load_cartridge_from_bytes(data)
            .err()
            .expect("the image cannot load")
            .player_message(data)
    }

    #[test]
    fn a_file_without_an_nes_header_says_so_in_words() {
        let reason = "No NES game header was found; the file may be damaged or not an NES game.";
        assert_eq!(player_reason(&[0u8; 1024]), reason);
        assert_eq!(player_reason(b"broken"), reason);
        assert_eq!(player_reason(b"NES\x1A"), reason);
    }

    #[test]
    fn a_file_cut_short_says_its_size_and_the_games() {
        for (prg, flags6, len, file, game) in [
            (8, 0, 98_320, "96 KB", "128 KB"),
            (8, 4, 98_832, "96 KB", "128 KB"),
            (1, 0, 1016, "1016 bytes", "16 KB"),
            // Cut off inside the trainer: the game's size still comes from the header.
            (8, 4, 100, "100 bytes", "128 KB"),
            // Short by less than the header: the two sizes must not read the same.
            (8, 0, 131_080, "128 KB", "129 KB"),
        ] {
            assert_eq!(
                player_reason(&short_ines(prg, flags6, len)),
                format!(
                    "The file is {file}, but its header says the game is {game}; \
                     the file may be cut short."
                ),
                "{len} bytes"
            );
        }
    }

    #[test]
    fn a_cut_short_nes_2_0_file_states_the_smallest_size_its_header_allows() {
        // The NES 2.0 size byte asks for 256 banks more; the loader accepts the iNES v1
        // fields as a fallback, so those are the least the file must hold.
        let mut data = short_ines(8, 0x00, 98_320);
        data[7] = 0x08;
        data[9] = 0x01;
        assert_eq!(
            player_reason(&data),
            "The file is 96 KB, but its header says the game is 128 KB; \
             the file may be cut short."
        );
    }

    #[test]
    fn an_unsupported_mapper_and_an_unreadable_file_say_so_in_words() {
        assert_eq!(
            CartridgeError::UnsupportedMapper(555).player_message(&[]),
            "It uses mapper 555, which NESER doesn't support yet."
        );
        assert_eq!(
            CartridgeError::Io(io::Error::from(io::ErrorKind::PermissionDenied))
                .player_message(&[]),
            "The file couldn't be read."
        );
    }
}
