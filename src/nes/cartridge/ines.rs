// iNES / NES 2.0 header parsing helpers
// Purpose: centralize header parsing so multiple callers can reuse the logic.

use crate::nes::cartridge::HardwareType;
use crate::nes::cartridge::rom_db::RomDb;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleType {
    NesFamicom,
    VsSystem,
    Playchoice10,
    Extended(u8),
}

impl ConsoleType {
    pub fn from_header(flags7: u8, nes2: bool, extended_value: u8) -> Self {
        if nes2 {
            return match flags7 & 0x03 {
                0x00 => Self::NesFamicom,
                0x01 => Self::VsSystem,
                0x02 => Self::Playchoice10,
                _ => Self::Extended(extended_value),
            };
        }

        if (flags7 & 0x01) != 0 {
            Self::VsSystem
        } else if (flags7 & 0x02) != 0 {
            Self::Playchoice10
        } else {
            Self::NesFamicom
        }
    }

    #[allow(dead_code)]
    pub fn header_value(self) -> u8 {
        match self {
            Self::NesFamicom => 0x00,
            Self::VsSystem => 0x01,
            Self::Playchoice10 => 0x02,
            Self::Extended(value) => value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NametableLayout {
    Horizontal,
    Vertical,
    FourScreen,
    SingleScreen,
    SingleScreenLower,
    SingleScreenUpper,
}

impl NametableLayout {
    pub fn from_flags6(flags6: u8) -> Self {
        if (flags6 & 0x08) != 0 {
            Self::FourScreen
        } else if (flags6 & 0x01) != 0 {
            Self::Vertical
        } else {
            Self::Horizontal
        }
    }

    #[allow(dead_code)]
    pub fn header_value(self) -> Option<u8> {
        match self {
            Self::Horizontal => Some(0x00),
            Self::Vertical => Some(0x01),
            Self::FourScreen => Some(0x08),
            Self::SingleScreen | Self::SingleScreenLower | Self::SingleScreenUpper => None,
        }
    }

    /// Encode this layout as a single byte for snapshot/save-state purposes.
    ///
    /// Standard encoding: Horizontal=0, Vertical=1, SingleScreenLower=2,
    /// SingleScreenUpper=3, FourScreen=4.
    /// `SingleScreen` is treated as equivalent to `SingleScreenLower` (both → 2).
    pub fn to_snapshot_byte(self) -> u8 {
        match self {
            Self::Horizontal => 0,
            Self::Vertical => 1,
            Self::SingleScreen | Self::SingleScreenLower => 2,
            Self::SingleScreenUpper => 3,
            Self::FourScreen => 4,
        }
    }

    /// Decode a snapshot byte back into a `NametableLayout`.
    ///
    /// Standard encoding: 0=Horizontal, 1=Vertical, 2=SingleScreenLower,
    /// 3=SingleScreenUpper, 4=FourScreen.
    /// Unknown values default to `Horizontal`.
    pub fn from_snapshot_byte(byte: u8) -> Self {
        match byte {
            0 => Self::Horizontal,
            1 => Self::Vertical,
            2 => Self::SingleScreenLower,
            3 => Self::SingleScreenUpper,
            4 => Self::FourScreen,
            _ => Self::Horizontal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingMode {
    Ntsc,
    Pal,
    MultiRegion,
    Dendy,
    Unknown(u8),
}

impl TimingMode {
    const DOTS_PER_SCANLINE: u16 = 341;

    pub fn from_header(header: &[u8; 16], nes2: bool) -> Self {
        if nes2 {
            return match header[12] & 0x03 {
                0x00 => Self::Ntsc,
                0x01 => Self::Pal,
                0x02 => Self::MultiRegion,
                0x03 => Self::Dendy,
                value => Self::Unknown(value),
            };
        }

        if (header[9] & 0x01) != 0 {
            Self::Pal
        } else {
            Self::Ntsc
        }
    }

    #[allow(dead_code)]
    pub fn header_value(self) -> u8 {
        match self {
            Self::Ntsc => 0x00,
            Self::Pal => 0x01,
            Self::MultiRegion => 0x02,
            Self::Dendy => 0x03,
            Self::Unknown(value) => value,
        }
    }

    pub fn normalize_rom_timing_mode(self) -> Self {
        match self {
            Self::Ntsc => Self::Ntsc,
            Self::Pal => Self::Pal,
            Self::Dendy => Self::Dendy,
            Self::MultiRegion | Self::Unknown(_) => Self::Unknown(0),
        }
    }

    pub fn is_ntsc_or_pal(self) -> bool {
        matches!(self, Self::Ntsc | Self::Pal)
    }

    pub fn cpu_clock_hz(self) -> f32 {
        self.region().cpu_clock_hz
    }

    pub fn frame_rate_hz(self) -> f64 {
        let region = self.region();
        let even_ppu_cycles =
            f64::from(region.scanlines_per_frame) * f64::from(Self::DOTS_PER_SCANLINE);
        // With the odd-frame dot skip, every other frame is one PPU cycle short.
        let ppu_cycles_per_frame = if region.odd_frame_skip {
            even_ppu_cycles - 0.5
        } else {
            even_ppu_cycles
        };
        let cpu_cycles_per_frame = ppu_cycles_per_frame / region.ppu_cycles_per_cpu_cycle();
        f64::from(region.cpu_clock_hz) / cpu_cycles_per_frame
    }

    pub fn ppu_cycles_per_cpu_cycle(self) -> f64 {
        self.region().ppu_cycles_per_cpu_cycle()
    }

    pub fn scanlines_per_frame(self) -> u16 {
        self.region().scanlines_per_frame
    }
}

/// Parsed iNES / NES 2.0 header information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InesHeader {
    pub mapper: u16,
    pub submapper: u8,
    pub console_type: ConsoleType,
    pub mirroring: NametableLayout,
    pub has_trainer: bool,
    pub header_version: &'static str,
    pub battery_backed_prg_ram: bool,
    pub prg_rom_size_bytes: usize,
    pub chr_rom_size_bytes: usize,
    pub prg_ram_size_bytes: Option<usize>,
    pub prg_nvram_size_bytes: Option<usize>,
    pub chr_ram_size_bytes: Option<usize>,
    pub chr_nvram_size_bytes: Option<usize>,
    pub timing_mode: TimingMode,
    pub vs_ppu_type: Option<u8>,
    pub vs_hardware_type: Option<u8>,
    pub misc_roms: u8,
    pub default_expansion_device: u8,
}

impl InesHeader {
    /// Parse a 16-byte iNES header. Returns `None` if the header magic is invalid.
    pub fn parse(header: &[u8; 16]) -> Option<Self> {
        if &header[0..4] != b"NES\x1A" {
            return None;
        }

        // Archaic iNES (nesdev, iNES "Recommended detection procedure"): byte 7
        // AND $0C = $04 (or the undefined $0C) means bytes 7-15 hold a dump
        // tool's signature such as "DiskDude!", not flags. Read them as zero,
        // as Mesen2 does, so the junk adds nothing to the mapper or region.
        let mut normalized = *header;
        if matches!(normalized[7] & 0x0C, 0x04 | 0x0C) {
            normalized[7..].fill(0);
        }
        let header = &normalized;

        let flags6 = header[6];
        let flags7 = header[7];
        let nes2 = (flags7 & 0x0C) == 0x08;

        let header_version = if nes2 { "2.0" } else { "1.0" };
        let has_trainer = (flags6 & 0x04) != 0;
        let battery_backed_prg_ram = (flags6 & 0x02) != 0;
        let mirroring = NametableLayout::from_flags6(flags6);

        let (mapper, submapper) = if nes2 {
            let mapper = (flags6 as u16 >> 4)
                | ((flags7 as u16) & 0xF0)
                | (((header[8] & 0x0F) as u16) << 8);
            let submapper = header[8] >> 4;
            (mapper, submapper)
        } else {
            let mapper = (flags6 >> 4) | (flags7 & 0xF0);
            (mapper as u16, 0)
        };

        let console_type = ConsoleType::from_header(flags7, nes2, header[13]);

        let (prg_rom_size_bytes, chr_rom_size_bytes) = if nes2 {
            let prg_msb = header[9] & 0x0F;
            let chr_msb = header[9] >> 4;
            (
                Self::parse_nes2_rom_size_bytes(header[4], prg_msb, 16 * 1024),
                Self::parse_nes2_rom_size_bytes(header[5], chr_msb, 8 * 1024),
            )
        } else {
            (
                header[4] as usize * 16 * 1024,
                header[5] as usize * 8 * 1024,
            )
        };

        let (prg_ram_size_bytes, prg_nvram_size_bytes, chr_ram_size_bytes, chr_nvram_size_bytes) =
            if nes2 {
                let prg_ram = Self::parse_nes2_ram_size(header[10] & 0x0F);
                let prg_nvram = Self::parse_nes2_ram_size(header[10] >> 4);
                let chr_ram = Self::parse_nes2_ram_size(header[11] & 0x0F);
                let chr_nvram = Self::parse_nes2_ram_size(header[11] >> 4);
                (prg_ram, prg_nvram, chr_ram, chr_nvram)
            } else {
                let prg_ram = if header[8] == 0 {
                    Some(8 * 1024)
                } else {
                    Some(header[8] as usize * 8 * 1024)
                };
                let chr_ram = if chr_rom_size_bytes == 0 {
                    Some(8 * 1024)
                } else {
                    None
                };
                (prg_ram, None, chr_ram, None)
            };

        let timing_mode = TimingMode::from_header(header, nes2);

        // An iNES 1.0 header can only say "Vs. System"; like Mesen2, assume the commonest
        // board, a Vs. UniSystem (0) with an RP2C03B (NES 2.0 nibble 0). The ROM database,
        // applied afterwards, names the real board for the games it knows.
        let (vs_ppu_type, vs_hardware_type) = match (console_type, nes2) {
            (ConsoleType::VsSystem, true) => (Some(header[13] & 0x0F), Some(header[13] >> 4)),
            (ConsoleType::VsSystem, false) => (Some(0), Some(0)),
            _ => (None, None),
        };

        let misc_roms = if nes2 { header[14] } else { 0 };
        let default_expansion_device = if nes2 { header[15] } else { 0 };

        Some(Self {
            mapper,
            submapper,
            console_type,
            mirroring,
            has_trainer,
            header_version,
            battery_backed_prg_ram,
            prg_rom_size_bytes,
            chr_rom_size_bytes,
            prg_ram_size_bytes,
            prg_nvram_size_bytes,
            chr_ram_size_bytes,
            chr_nvram_size_bytes,
            timing_mode,
            vs_ppu_type,
            vs_hardware_type,
            misc_roms,
            default_expansion_device,
        })
    }

    // Helper: parse NES2 RAM size nibble into bytes
    fn parse_nes2_ram_size(nibble: u8) -> Option<usize> {
        if nibble == 0 {
            None
        } else {
            Some(64usize << nibble)
        }
    }

    // Helper: parse NES2 ROM size (LSB + MSB nibble) into bytes
    fn parse_nes2_rom_size_bytes(lsb: u8, msb_nibble: u8, unit_bytes: usize) -> usize {
        if msb_nibble == 0x0F {
            // Extended format
            let exponent = (lsb >> 4) as usize;
            let multiplier = (lsb & 0x0F) as usize;
            let base = 1usize << (exponent + 10);
            base * (multiplier * 2 + 1)
        } else {
            let size_units = ((msb_nibble as usize) << 8) | lsb as usize;
            size_units * unit_bytes
        }
    }
}

/// Errors that can occur while parsing a full ROM blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomParseError {
    InvalidHeader,
    FileTooSmall { expected: usize, actual: usize },
}

// iNES format layout constants
pub(super) const HEADER_SIZE: usize = 16;
pub(super) const TRAINER_SIZE: usize = 512;

/// Result of parsing a full iNES/NES2 ROM blob.
#[derive(Debug)]
pub struct ParsedRom {
    pub header: InesHeader,
    pub prg_rom: Vec<u8>,
    pub chr_rom: Vec<u8>,
    pub trainer: Option<Vec<u8>>,
    /// CRC32 of the concatenated PRG + CHR ROM data.
    pub crc32: u32,
    /// CRC32 of the raw payload (everything after header + trainer).
    /// Useful as a fallback for ROM database lookup.
    pub payload_crc32: u32,
}

impl ParsedRom {
    /// Parse a full iNES/NES2 ROM blob, optionally applying ROM database overrides.
    ///
    /// When a `RomDb` is provided, the parsed CRC32 (and a fallback payload CRC32)
    /// are used to look up the ROM in the database. Any database overrides for
    /// mapper, submapper, mirroring, PRG/CHR sizes, and timing mode are applied
    /// to the returned `ParsedRom`.
    ///
    /// # Errors
    ///
    /// Returns `RomParseError::InvalidHeader` if the magic bytes are invalid.
    /// Returns `RomParseError::FileTooSmall` if the file is smaller than expected.
    pub fn parse(data: &[u8], rom_db: Option<&RomDb>) -> Result<Self, RomParseError> {
        if data.len() < HEADER_SIZE {
            return Err(RomParseError::FileTooSmall {
                expected: HEADER_SIZE,
                actual: data.len(),
            });
        }

        let header: [u8; HEADER_SIZE] = data[0..HEADER_SIZE]
            .try_into()
            .map_err(|_| RomParseError::InvalidHeader)?;
        let info = InesHeader::parse(&header).ok_or(RomParseError::InvalidHeader)?;

        let trainer_offset = if info.has_trainer { TRAINER_SIZE } else { 0 };
        let mut prg_rom_start = HEADER_SIZE + trainer_offset;

        // Extract trainer data if present
        let mut trainer = if info.has_trainer {
            if data.len() < HEADER_SIZE + TRAINER_SIZE {
                return Err(RomParseError::FileTooSmall {
                    expected: HEADER_SIZE
                        + TRAINER_SIZE
                        + info.prg_rom_size_bytes
                        + info.chr_rom_size_bytes,
                    actual: data.len(),
                });
            }
            Some(data[HEADER_SIZE..HEADER_SIZE + TRAINER_SIZE].to_vec())
        } else {
            None
        };

        // Primary sizes come from parsed header (NES2-aware). If these sizes
        // don't fit in the provided data and the header is marked as NES2,
        // attempt a graceful fallback to iNES v1 sizing to be permissive with
        // headers that set NES2 bits but leave v1-compatible size fields.
        let mut prg_bytes = info.prg_rom_size_bytes;
        let mut chr_bytes = info.chr_rom_size_bytes;

        let prg_rom_end = prg_rom_start + prg_bytes;
        let chr_rom_start = prg_rom_end;
        let chr_rom_end = chr_rom_start + chr_bytes;

        let mut header_for_return = info.clone();

        if data.len() < chr_rom_end {
            // Try fallback to iNES v1 sizing when header indicated NES2 but data is small.
            if header_for_return.header_version == "2.0" {
                let prg_v1 = (header[4] as usize) * 16 * 1024;
                let chr_v1 = (header[5] as usize) * 8 * 1024;
                let prg_end_v1 = prg_rom_start + prg_v1;
                let chr_end_v1 = prg_end_v1 + chr_v1;
                if data.len() >= chr_end_v1 {
                    prg_bytes = prg_v1;
                    chr_bytes = chr_v1;
                    header_for_return.prg_rom_size_bytes = prg_bytes;
                    header_for_return.chr_rom_size_bytes = chr_bytes;
                } else {
                    return Err(RomParseError::FileTooSmall {
                        expected: chr_end_v1,
                        actual: data.len(),
                    });
                }
            } else if info.has_trainer {
                // Trainer bit mislabeled: check if the data fits without the trainer offset.
                let no_trainer_chr_end = HEADER_SIZE + prg_bytes + chr_bytes;
                if data.len() >= no_trainer_chr_end {
                    prg_rom_start = HEADER_SIZE;
                    trainer = None;
                    header_for_return.has_trainer = false;
                } else {
                    return Err(RomParseError::FileTooSmall {
                        expected: chr_rom_end,
                        actual: data.len(),
                    });
                }
            } else {
                return Err(RomParseError::FileTooSmall {
                    expected: chr_rom_end,
                    actual: data.len(),
                });
            }
        }

        let prg_rom = data[prg_rom_start..(prg_rom_start + prg_bytes)].to_vec();
        let chr_rom =
            data[(prg_rom_start + prg_bytes)..(prg_rom_start + prg_bytes + chr_bytes)].to_vec();

        let crc = crate::nes::cartridge::calculate_rom_crc32(&prg_rom, &chr_rom);

        let payload = if prg_rom_start <= data.len() {
            &data[prg_rom_start..]
        } else {
            &[]
        };
        let payload_crc32 = crate::nes::cartridge::calculate_rom_crc32(payload, &[]);

        let mut parsed = Self {
            header: header_for_return,
            prg_rom,
            chr_rom,
            trainer,
            crc32: crc,
            payload_crc32,
        };

        if let Some(db) = rom_db {
            parsed.apply_db_overrides(data, db)?;
        }

        Ok(parsed)
    }

    /// Look up the ROM in the database and apply any overrides.
    fn apply_db_overrides(&mut self, data: &[u8], db: &RomDb) -> Result<(), RomParseError> {
        let db_entry = db
            .get_by_crc(self.crc32)
            .or_else(|| db.get_by_crc(self.payload_crc32));

        let Some(entry) = db_entry else {
            return Ok(());
        };

        // Apply PRG/CHR size overrides — may require re-slicing the raw data.
        let resolved_prg =
            Self::resolve_with_db(self.header.prg_rom_size_bytes, entry.prg_rom_size);
        let resolved_chr =
            Self::resolve_with_db(self.header.chr_rom_size_bytes, entry.chr_rom_size);

        if resolved_prg != self.header.prg_rom_size_bytes
            || resolved_chr != self.header.chr_rom_size_bytes
        {
            let (new_prg, new_chr, new_crc) = Self::reparse_rom_with_sizes(
                data,
                self.header.has_trainer,
                resolved_prg,
                resolved_chr,
            )?;
            self.prg_rom = new_prg;
            self.chr_rom = new_chr;
            self.header.prg_rom_size_bytes = resolved_prg;
            self.header.chr_rom_size_bytes = resolved_chr;
            self.crc32 = new_crc;
        }

        // Apply scalar overrides.
        if let Some(mapper) = entry.mapper {
            self.header.mapper = mapper;
        }
        if let Some(submapper) = entry.submapper {
            self.header.submapper = submapper;
        }
        if let Some(mirroring) = entry.nametable_layout {
            self.header.mirroring = mirroring;
        }
        // An iNES 1.0 header cannot say a board has no PRG-RAM (byte 8 = 0 means 8 KiB), so
        // a row that states none (both sizes 0) replaces it; without this such boards
        // answered $6000-$7FFF from RAM instead of open bus (nr-i2x). Nor can it say an MMC5
        // board has two chips (ETROM, 8 KiB + 8 KiB), so such a row replaces it too (nr-gskp).
        // Only those cases: any other row, or one leaving a size blank, keeps the header's
        // size, and a NES 2.0 header states its own (Mesen2 applies no database to NES 2.0
        // either).
        if self.header.header_version != "2.0"
            && let (Some(ram), Some(nvram)) = (entry.prg_ram_size, entry.prg_nvram_size)
        {
            let states_none = ram == 0 && nvram == 0;
            let states_two_mmc5_chips = self.header.mapper == 5 && ram > 0 && nvram > 0;
            if states_none || states_two_mmc5_chips {
                self.header.prg_ram_size_bytes = Some(ram as usize);
                self.header.prg_nvram_size_bytes = Some(nvram as usize);
            }
        }
        if let Some(timing) = entry.hardware.map(|h| h.timing_mode()) {
            self.header.timing_mode = timing;
        }
        if let Some(vs_hw) = entry.vs_hardware_type {
            self.header.vs_hardware_type = Some(vs_hw.to_raw());
        }
        if let Some(vs_ppu) = entry.vs_ppu_type {
            self.header.vs_ppu_type = Some(vs_ppu.to_raw());
        }
        // A database row for a non-Vs. game overrides a header's Vs. bit for the Vs. PPU and
        // board (the header's console type itself is left as it was).
        if entry.hardware.is_some_and(|h| h != HardwareType::VsSystem) {
            self.header.vs_ppu_type = None;
            self.header.vs_hardware_type = None;
        }

        Ok(())
    }

    /// Resolve a header value with an optional database override.
    fn resolve_with_db(header_value: usize, db_value: Option<u32>) -> usize {
        db_value.map(|v| v as usize).unwrap_or(header_value)
    }

    /// Re-parse the raw ROM data with overridden PRG and CHR sizes.
    ///
    /// This is used when a ROM database provides corrected sizes that differ
    /// from what the header declares. All knowledge of the iNES layout
    /// (header size, trainer offset) is encapsulated here.
    ///
    /// # Errors
    ///
    /// Returns `RomParseError::FileTooSmall` if the data is too small for the
    /// requested sizes.
    fn reparse_rom_with_sizes(
        data: &[u8],
        has_trainer: bool,
        prg_size: usize,
        chr_size: usize,
    ) -> Result<(Vec<u8>, Vec<u8>, u32), RomParseError> {
        let trainer_offset = if has_trainer { TRAINER_SIZE } else { 0 };
        let prg_start = HEADER_SIZE + trainer_offset;
        let prg_end = prg_start + prg_size;
        let chr_start = prg_end;
        let chr_end = chr_start + chr_size;

        if data.len() < chr_end {
            return Err(RomParseError::FileTooSmall {
                expected: chr_end,
                actual: data.len(),
            });
        }

        let prg_rom = data[prg_start..prg_end].to_vec();
        let chr_rom = data[chr_start..chr_end].to_vec();
        let crc32 = crate::nes::cartridge::calculate_rom_crc32(&prg_rom, &chr_rom);

        Ok((prg_rom, chr_rom, crc32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_ines_header_v1() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[4] = 1; // 1 * 16KB PRG
        header[5] = 1; // 1 * 8KB CHR
        header[6] = 0; // flags6
        header[7] = 0; // flags7
        header[8] = 0; // prg ram size

        let info = InesHeader::parse(&header).expect("header parse");
        assert_eq!(info.prg_rom_size_bytes, 16 * 1024);
        assert_eq!(info.chr_rom_size_bytes, 8 * 1024);
        assert_eq!(info.header_version, "1.0");
        assert_eq!(info.mapper, 0);
    }

    #[test]
    fn parse_nes2_sizes() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[6] = 0;
        header[7] = 0x08; // NES2 identifier bits
        header[4] = 0x10; // lsb
        header[9] = 0x01; // prg msb nibble = 1

        let info = InesHeader::parse(&header).expect("nes2");
        // with prg lsb 0x10 (16) and msb 1, compute size > 0
        assert!(info.prg_rom_size_bytes > 0);
        assert_eq!(info.header_version, "2.0");
    }

    #[test]
    fn parse_trainer_and_flags() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[6] = 0x07; // trainer + battery + mirroring bit set
        header[7] = 0x10; // mapper high nibble
        header[4] = 2; // 2 * 16KB PRG
        header[5] = 1; // 1 * 8KB CHR

        let info = InesHeader::parse(&header).expect("header parse");
        assert!(info.has_trainer);
        assert!(info.battery_backed_prg_ram);
        assert_eq!(info.prg_rom_size_bytes, 2 * 16 * 1024);
        assert_eq!(info.chr_rom_size_bytes, 8 * 1024);
    }

    #[test]
    fn parse_prg_ram_default_and_chr_ram_default() {
        // v1 header with zero prg ram and zero chr -> defaults
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[4] = 1; // prg
        header[5] = 0; // chr (implies CHR-RAM default)
        header[6] = 0; // flags
        header[8] = 0; // prg ram size byte

        let info = InesHeader::parse(&header).expect("v1 defaults");
        assert_eq!(info.prg_ram_size_bytes, Some(8 * 1024));
        assert_eq!(info.chr_ram_size_bytes, Some(8 * 1024));
    }

    /// nesdev iNES, "Recommended detection procedure": byte 7 AND $0C = $04
    /// marks an archaic iNES header, whose bytes 7-15 hold a tool's
    /// signature ("DiskDude!") rather than flags, and must be ignored.
    fn diskdude_header(flags6: u8) -> [u8; 16] {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[4] = 2;
        header[5] = 1;
        header[6] = flags6;
        header[7..16].copy_from_slice(b"DiskDude!");
        header
    }

    #[test]
    fn archaic_diskdude_header_ignores_bytes_7_to_15() {
        let info = InesHeader::parse(&diskdude_header(0x01)).expect("header parse");
        assert_eq!(
            info.mapper, 0,
            "'D' in byte 7 must not add 64 to the mapper"
        );
        assert_eq!(info.header_version, "1.0");
        assert!(
            matches!(info.timing_mode, TimingMode::Ntsc),
            "'k' in byte 9 must not mean PAL"
        );
        assert!(matches!(info.console_type, ConsoleType::NesFamicom));
        assert_eq!(info.prg_ram_size_bytes, Some(8 * 1024));
        assert!(matches!(info.mirroring, NametableLayout::Vertical));
    }

    #[test]
    fn archaic_diskdude_header_keeps_the_mapper_low_nibble_from_byte_6() {
        // jackal-t-port.nes: byte 6 = $21, i.e. mapper 2 with horizontal mirroring.
        let info = InesHeader::parse(&diskdude_header(0x21)).expect("header parse");
        assert_eq!(info.mapper, 2);
    }

    #[test]
    fn byte_7_with_both_identifier_bits_set_is_also_archaic() {
        // Byte 7 AND $0C = $0C is neither iNES nor NES 2.0; like Mesen2, ignore bytes 7-15.
        let mut header = diskdude_header(0x30);
        header[7] = 0x4C;
        let info = InesHeader::parse(&header).expect("header parse");
        assert_eq!(info.mapper, 3);
        assert!(matches!(info.timing_mode, TimingMode::Ntsc));
    }

    #[test]
    fn parse_console_and_timing_modes() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[6] = 0;
        header[7] = 0x01; // vs system flag in v1
        header[9] = 0x01; // pal for v1

        let info = InesHeader::parse(&header).expect("console timing");
        match info.console_type {
            ConsoleType::VsSystem => {}
            _ => panic!("expected VsSystem"),
        }
        match info.timing_mode {
            TimingMode::Pal => {}
            _ => panic!("expected PAL"),
        }
    }

    #[test]
    fn parse_rom_v1_success() {
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 2; // 2 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[6] = 0; // flags6
        rom[7] = 0; // flags7

        // Append PRG (32KB) and CHR (8KB)
        rom.extend(vec![0xAAu8; 2 * 16 * 1024]);
        rom.extend(vec![0xBBu8; 8 * 1024]);

        let parsed = ParsedRom::parse(&rom, None).expect("parse_rom v1");
        assert_eq!(parsed.header.header_version, "1.0");
        assert_eq!(parsed.prg_rom.len(), 2 * 16 * 1024);
        assert_eq!(parsed.chr_rom.len(), 8 * 1024);
        assert!(parsed.trainer.is_none());
        assert_eq!(
            parsed.crc32,
            crate::nes::cartridge::calculate_rom_crc32(&parsed.prg_rom, &parsed.chr_rom)
        );
    }

    #[test]
    fn parse_rom_nes2_fallback_to_v1() {
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // v1 PRG LSB 1
        rom[5] = 1; // v1 CHR LSB 1
        rom[6] = 0;
        rom[7] = 0x08; // mark NES2
        // Set NES2 prg MSB nibble to 0x01 to produce a large NES2 size that
        // does not fit the provided data, forcing the v1 fallback path.
        rom[9] = 0x01;

        // Only provide small v1-sized data (16KB + 8KB)
        rom.extend(vec![0xAAu8; 16 * 1024]);
        rom.extend(vec![0xBBu8; 8 * 1024]);

        let parsed = ParsedRom::parse(&rom, None).expect("parse_rom fallback");
        // Fallback should update reported sizes to v1 values
        assert_eq!(parsed.header.header_version, "2.0");
        assert_eq!(parsed.header.prg_rom_size_bytes, 16 * 1024);
        assert_eq!(parsed.header.chr_rom_size_bytes, 8 * 1024);
        assert_eq!(parsed.prg_rom.len(), 16 * 1024);
        assert_eq!(parsed.chr_rom.len(), 8 * 1024);
        assert!(parsed.trainer.is_none());
    }

    #[test]
    fn parse_rom_file_too_small() {
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 2; // 32KB PRG expected
        rom[5] = 0;
        rom[6] = 0;
        rom[7] = 0;

        // Only provide 100 bytes after header
        rom.extend(vec![0x00u8; 100]);

        let err = ParsedRom::parse(&rom, None).expect_err("should be too small");
        match err {
            RomParseError::FileTooSmall {
                expected: _,
                actual,
            } => assert!(actual < 2000),
            _ => panic!("unexpected error"),
        }
    }

    #[test]
    fn parse_rom_invalid_header() {
        // Provide a 16-byte buffer with an invalid magic to trigger InvalidHeader
        let mut data = vec![0u8; 16];
        data[0..4].copy_from_slice(b"BAD!");
        let err = ParsedRom::parse(&data, None).expect_err("invalid header");
        match err {
            RomParseError::InvalidHeader => {}
            _ => panic!("expected InvalidHeader"),
        }
    }

    #[test]
    fn parse_rom_with_trainer_extracts_trainer_data() {
        // Test that when trainer flag is set, the 512-byte trainer is extracted
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[6] = 0x04; // flags6 with trainer bit set (bit 2)
        rom[7] = 0; // flags7

        // Add 512 bytes of trainer data with a pattern
        let trainer_data: Vec<u8> = (0..512).map(|i| i as u8).collect();
        rom.extend(&trainer_data);

        // Add PRG (16KB) and CHR (8KB)
        rom.extend(vec![0xAAu8; 16 * 1024]);
        rom.extend(vec![0xBBu8; 8 * 1024]);

        let parsed = ParsedRom::parse(&rom, None).expect("parse_rom with trainer");

        // Verify header recognizes trainer
        assert!(parsed.header.has_trainer);

        // Verify trainer data is extracted
        assert!(parsed.trainer.is_some());
        let extracted_trainer = parsed.trainer.unwrap();
        assert_eq!(extracted_trainer.len(), 512);

        // Verify trainer data matches what we put in
        for (i, &byte) in extracted_trainer.iter().enumerate() {
            assert_eq!(byte, i as u8);
        }

        // Verify PRG and CHR are still correct
        assert_eq!(parsed.prg_rom.len(), 16 * 1024);
        assert_eq!(parsed.chr_rom.len(), 8 * 1024);
        assert_eq!(parsed.prg_rom[0], 0xAA);
        assert_eq!(parsed.chr_rom[0], 0xBB);
    }

    #[test]
    fn parse_rom_without_trainer_returns_none() {
        // Test that when trainer flag is not set, no trainer data is returned
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[6] = 0x00; // flags6 without trainer bit
        rom[7] = 0; // flags7

        // Add PRG (16KB) and CHR (8KB)
        rom.extend(vec![0xAAu8; 16 * 1024]);
        rom.extend(vec![0xBBu8; 8 * 1024]);

        let parsed = ParsedRom::parse(&rom, None).expect("parse_rom without trainer");

        // Verify header doesn't have trainer
        assert!(!parsed.header.has_trainer);

        // Verify no trainer data is returned
        assert!(parsed.trainer.is_none());

        // Verify PRG and CHR are correct
        assert_eq!(parsed.prg_rom.len(), 16 * 1024);
        assert_eq!(parsed.chr_rom.len(), 8 * 1024);
    }

    #[test]
    fn parse_rom_with_trainer_file_too_small() {
        // Test that if trainer flag is set but file is too small, error is returned
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 1 * 16KB PRG
        rom[5] = 1; // 1 * 8KB CHR
        rom[6] = 0x04; // flags6 with trainer bit set
        rom[7] = 0; // flags7

        // Only add 100 bytes (not enough for trainer)
        rom.extend(vec![0x00u8; 100]);

        let err = ParsedRom::parse(&rom, None).expect_err("should be too small");
        match err {
            RomParseError::FileTooSmall { expected, actual } => {
                // The whole file the header declares: header, trainer, PRG and CHR.
                assert_eq!(expected, 16 + 512 + 16 * 1024 + 8 * 1024);
                assert_eq!(actual, 116);
            }
            _ => panic!("expected FileTooSmall error"),
        }
    }

    #[test]
    fn mirroring_mode_header_values_match_ines_flags6() {
        assert_eq!(NametableLayout::Horizontal.header_value(), Some(0x00));
        assert_eq!(NametableLayout::Vertical.header_value(), Some(0x01));
        assert_eq!(NametableLayout::FourScreen.header_value(), Some(0x08));
        assert_eq!(NametableLayout::SingleScreen.header_value(), None);
    }

    #[test]
    fn timing_mode_header_values_match_nes2() {
        assert_eq!(TimingMode::Ntsc.header_value(), 0x00);
        assert_eq!(TimingMode::Pal.header_value(), 0x01);
        assert_eq!(TimingMode::MultiRegion.header_value(), 0x02);
        assert_eq!(TimingMode::Dendy.header_value(), 0x03);
        assert_eq!(TimingMode::Unknown(0x0A).header_value(), 0x0A);
    }

    #[test]
    fn timing_mode_dendy_cpu_clock_hz_matches_nesdev_spec() {
        // Dendy master clock: 26.601712 MHz / 15 = 1,773,447.5 Hz
        // NESdev rounds to 1,773,448 Hz
        assert_eq!(TimingMode::Dendy.cpu_clock_hz(), 1_773_448.0);
    }

    #[test]
    fn timing_mode_dendy_scanlines_per_frame_is_312_like_pal() {
        assert_eq!(TimingMode::Dendy.scanlines_per_frame(), 312);
    }

    #[test]
    fn timing_mode_dendy_ppu_cycles_per_cpu_cycle_is_3_like_ntsc() {
        // Dendy PPU runs at master/5, CPU at master/15: ratio = 15/5 = 3.0
        assert_eq!(TimingMode::Dendy.ppu_cycles_per_cpu_cycle(), 3.0);
    }

    #[test]
    fn timing_mode_dendy_normalize_returns_dendy_not_unknown() {
        assert_eq!(
            TimingMode::Dendy.normalize_rom_timing_mode(),
            TimingMode::Dendy
        );
    }

    #[test]
    fn timing_mode_dendy_differs_from_ntsc_cpu_clock() {
        assert_ne!(
            TimingMode::Dendy.cpu_clock_hz(),
            TimingMode::Ntsc.cpu_clock_hz()
        );
    }

    #[test]
    fn console_type_header_values_match_spec() {
        assert_eq!(ConsoleType::NesFamicom.header_value(), 0x00);
        assert_eq!(ConsoleType::VsSystem.header_value(), 0x01);
        assert_eq!(ConsoleType::Playchoice10.header_value(), 0x02);
        assert_eq!(ConsoleType::Extended(0x09).header_value(), 0x09);
    }

    /// Build a minimal valid iNES v1 ROM with the given PRG/CHR bank counts.
    fn build_test_rom(prg_banks: u8, chr_banks: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = prg_banks;
        rom[5] = chr_banks;
        rom.extend(vec![0xAAu8; prg_banks as usize * 16 * 1024]);
        rom.extend(vec![0xBBu8; chr_banks as usize * 8 * 1024]);
        rom
    }

    /// Create a `RomDb` with a single entry whose CRC matches the given ROM
    /// and whose CSV columns encode the specified overrides.
    fn db_with_override_for_rom(rom: &[u8], csv_fields: &str) -> RomDb {
        let parsed = ParsedRom::parse(rom, None).expect("test ROM should parse");
        let crc_hex = format!("{:08X}", parsed.crc32);
        // CSV: rom_id,name,country,crc,hardware,rom_class,
        //      mapper,submapper,nametable_layout,prg_rom_size,prg_rom_crc,
        //      prg_nvram_size,prg_ram_size,chr_rom_size,chr_rom_crc,
        //      chr_nvram_size,chr_ram_size,battery,vs_hardware,vs_ppu,expansion
        let csv = format!("1,Test,US,{crc_hex},{csv_fields}\n");
        RomDb::from_csv_content(&csv)
    }

    #[test]
    fn db_overrides_mapper() {
        let rom = build_test_rom(1, 1);
        // Override mapper to 4 (col 6 = csv_fields position 2)
        let db = db_with_override_for_rom(&rom, ",,4,,,,,,,,,,,,,,");
        let parsed = ParsedRom::parse(&rom, Some(&db)).expect("parse with db");
        assert_eq!(parsed.header.mapper, 4);
    }

    #[test]
    fn db_overrides_submapper() {
        let rom = build_test_rom(1, 1);
        // Override submapper to 2 (col 7 = csv_fields position 3)
        let db = db_with_override_for_rom(&rom, ",,,2,,,,,,,,,,,,,");
        let parsed = ParsedRom::parse(&rom, Some(&db)).expect("parse with db");
        assert_eq!(parsed.header.submapper, 2);
    }

    #[test]
    fn db_overrides_mirroring() {
        let rom = build_test_rom(1, 1);
        // Override nametable_layout to V (col 8 = csv_fields position 4)
        let db = db_with_override_for_rom(&rom, ",,,,V,,,,,,,,,,,,");
        let parsed = ParsedRom::parse(&rom, Some(&db)).expect("parse with db");
        assert_eq!(parsed.header.mirroring, NametableLayout::Vertical);
    }

    #[test]
    fn db_overrides_timing_mode() {
        let rom = build_test_rom(1, 1);
        // Override hardware to 1 (col 4) = NesPal -> timing_mode = PAL
        let db = db_with_override_for_rom(&rom, "1,,,,,,,,,,,,,,,,");
        let parsed = ParsedRom::parse(&rom, Some(&db)).expect("parse with db");
        assert_eq!(parsed.header.timing_mode, TimingMode::Pal);
    }

    #[test]
    fn db_no_match_leaves_header_unchanged() {
        let rom = build_test_rom(1, 1);
        // DB with a CRC that doesn't match
        let db = RomDb::from_csv_content("1,Other,,DEADBEEF,,,4,,,,,,,,,,,,,,\n");
        let without_db = ParsedRom::parse(&rom, None).expect("parse without db");
        let with_db = ParsedRom::parse(&rom, Some(&db)).expect("parse with db");
        assert_eq!(without_db.header.mapper, with_db.header.mapper);
        assert_eq!(without_db.header.mirroring, with_db.header.mirroring);
    }

    #[test]
    fn to_snapshot_byte_horizontal() {
        assert_eq!(NametableLayout::Horizontal.to_snapshot_byte(), 0);
    }

    #[test]
    fn to_snapshot_byte_vertical() {
        assert_eq!(NametableLayout::Vertical.to_snapshot_byte(), 1);
    }

    #[test]
    fn to_snapshot_byte_single_screen_lower() {
        assert_eq!(NametableLayout::SingleScreenLower.to_snapshot_byte(), 2);
    }

    #[test]
    fn to_snapshot_byte_single_screen_aliases_lower() {
        assert_eq!(NametableLayout::SingleScreen.to_snapshot_byte(), 2);
    }

    #[test]
    fn to_snapshot_byte_single_screen_upper() {
        assert_eq!(NametableLayout::SingleScreenUpper.to_snapshot_byte(), 3);
    }

    #[test]
    fn to_snapshot_byte_four_screen() {
        assert_eq!(NametableLayout::FourScreen.to_snapshot_byte(), 4);
    }

    #[test]
    fn from_snapshot_byte_horizontal() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(0),
            NametableLayout::Horizontal
        );
    }

    #[test]
    fn from_snapshot_byte_vertical() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(1),
            NametableLayout::Vertical
        );
    }

    #[test]
    fn from_snapshot_byte_single_screen_lower() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(2),
            NametableLayout::SingleScreenLower
        );
    }

    #[test]
    fn from_snapshot_byte_single_screen_upper() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(3),
            NametableLayout::SingleScreenUpper
        );
    }

    #[test]
    fn from_snapshot_byte_four_screen() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(4),
            NametableLayout::FourScreen
        );
    }

    #[test]
    fn from_snapshot_byte_unknown_defaults_to_horizontal() {
        assert_eq!(
            NametableLayout::from_snapshot_byte(255),
            NametableLayout::Horizontal
        );
    }

    #[test]
    fn snapshot_byte_roundtrip_all_variants() {
        let variants = [
            NametableLayout::Horizontal,
            NametableLayout::Vertical,
            NametableLayout::SingleScreenLower,
            NametableLayout::SingleScreenUpper,
            NametableLayout::FourScreen,
        ];
        for &layout in &variants {
            let byte = layout.to_snapshot_byte();
            let restored = NametableLayout::from_snapshot_byte(byte);
            assert_eq!(restored, layout, "roundtrip failed for {layout:?}");
        }
    }

    /// Reproduces the 110-in-1 [p1] ROM header bug: trainer bit set but the file
    /// only contains header + PRG + CHR data (no actual 512-byte trainer block).
    /// The parser should fall back gracefully and load PRG/CHR from offset 16.
    #[test]
    fn parse_rom_with_false_trainer_flag_falls_back_gracefully() {
        let prg_size = 2 * 16 * 1024; // 2 PRG banks
        let chr_size = 8 * 1024; // 1 CHR bank

        let mut rom = vec![0u8; 16];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 2; // 2 × 16KB PRG
        rom[5] = 1; // 1 × 8KB CHR
        rom[6] = 0x04; // trainer bit set (incorrectly)
        rom[7] = 0xF0; // mapper 15 in high nibble

        // Append PRG and CHR without any trainer block — file size = 16 + PRG + CHR.
        rom.extend(vec![0xAAu8; prg_size]);
        rom.extend(vec![0xBBu8; chr_size]);

        // Must succeed, not error with FileTooSmall.
        let parsed = ParsedRom::parse(&rom, None).expect("should load ROM with false trainer flag");

        // Trainer mislabeled — should be corrected by loader.
        assert!(parsed.trainer.is_none());
        assert!(!parsed.header.has_trainer);

        // PRG and CHR must be read from the start of the data area (offset 16).
        assert_eq!(parsed.prg_rom.len(), prg_size);
        assert_eq!(parsed.chr_rom.len(), chr_size);
        assert_eq!(parsed.prg_rom[0], 0xAA);
        assert_eq!(parsed.chr_rom[0], 0xBB);
    }

    /// An iNES 1.0 header can only say "Vs. System"; like Mesen2, NESER then assumes the
    /// commonest board: a Vs. UniSystem with an RP2C03B (RGB) PPU. Battle City (bootleg,
    /// B2816BF9) is in no database and relies on this.
    #[test]
    fn ines1_vs_system_header_defaults_to_unisystem_with_rp2c03b() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[4] = 2;
        header[5] = 2;
        header[6] = 0x39;
        header[7] = 0x61; // mapper 99, Vs. System bit, iNES 1.0
        let info = InesHeader::parse(&header).expect("header parse");
        assert!(matches!(info.console_type, ConsoleType::VsSystem));
        assert_eq!(info.vs_ppu_type, Some(0), "RP2C03B, the NES 2.0 nibble 0");
        assert_eq!(info.vs_hardware_type, Some(0), "Vs. UniSystem");
    }

    #[test]
    fn ines1_header_without_vs_bit_has_no_vs_types() {
        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(b"NES\x1A");
        header[4] = 2;
        header[5] = 1;
        let info = InesHeader::parse(&header).expect("header parse");
        assert_eq!(info.vs_ppu_type, None);
        assert_eq!(info.vs_hardware_type, None);
    }

    /// A header that sets the Vs. bit on a game the database knows as a plain NES game is
    /// wrong, and the database wins, as in Mesen2: no Vs. PPU, no Vs. hardware.
    #[test]
    fn apply_db_overrides_non_vs_entry_clears_vs_types_implied_by_ines1_header() {
        use crate::nes::cartridge::rom_db::RomDb;

        let csv = "1,NES Game,,DEADBEEF,0,Licensed,0,0,,32768,,,,8192,,,,0,,,\n";
        let db = RomDb::from_csv_content(csv);

        let mut data = vec![0u8; 16 + 32768 + 8192];
        data[0..4].copy_from_slice(b"NES\x1A");
        data[4] = 2;
        data[5] = 1;
        data[7] = 0x01; // Vs. System bit, iNES 1.0

        let mut parsed = ParsedRom::parse(&data, Some(&db)).unwrap();
        parsed.crc32 = 0xDEADBEEF;
        parsed.apply_db_overrides(&data, &db).unwrap();

        assert_eq!(parsed.header.vs_ppu_type, None);
        assert_eq!(parsed.header.vs_hardware_type, None);
    }

    /// Vs. Duck Hunt (ABE1A0C2): the database's 0 is the NES 2.0 nibble "any RP2C03", the
    /// PPU the Vs. System page on nesdev gives the game, so it keeps the RGB palette.
    #[test]
    fn apply_db_overrides_keeps_rp2c03_for_vs_duck_hunt_entry() {
        use crate::nes::cartridge::rom_db::RomDb;

        let csv = "2286,,,DEADBEEF,3,Vs. System,99,0,4,32768,,0,2048,16384,,0,0,0,0,0,7\n";
        let db = RomDb::from_csv_content(csv);

        let mut data = vec![0u8; 16 + 32768 + 16384];
        data[0..4].copy_from_slice(b"NES\x1A");
        data[4] = 2;
        data[5] = 2;
        data[6] = 0x31;
        data[7] = 0x61; // mapper 99, Vs. System bit, iNES 1.0

        let mut parsed = ParsedRom::parse(&data, Some(&db)).unwrap();
        parsed.crc32 = 0xDEADBEEF;
        parsed.apply_db_overrides(&data, &db).unwrap();

        assert_eq!(parsed.header.vs_ppu_type, Some(0), "RP2C03");
        assert_eq!(parsed.header.vs_hardware_type, Some(0), "Vs. UniSystem");
    }

    /// Apply a database row with the given PRG-NVRAM and PRG-RAM columns to a 32 KiB/8 KiB
    /// mapper-1 ROM whose header byte 8 is `byte8`, as NES 2.0 when `nes2`.
    fn prg_ram_after_db(
        nvram: &str,
        ram: &str,
        byte8: u8,
        nes2: bool,
    ) -> (Option<usize>, Option<usize>) {
        use crate::nes::cartridge::rom_db::RomDb;

        let csv =
            format!("1,Game,,DEADBEEF,0,Licensed,1,0,H,32768,,{nvram},{ram},8192,,0,0,1,,,1\n");
        let db = RomDb::from_csv_content(&csv);
        let mut data = vec![0u8; 16 + 32768 + 8192];
        data[0..4].copy_from_slice(b"NES\x1A");
        data[4] = 2;
        data[5] = 1;
        data[6] = 0x12; // mapper 1, battery
        if nes2 {
            data[7] = 0x08;
            data[10] = 0x70; // 8 KiB PRG-NVRAM
        } else {
            data[8] = byte8;
        }
        let mut parsed = ParsedRom::parse(&data, None).unwrap();
        parsed.crc32 = 0xDEADBEEF;
        parsed.apply_db_overrides(&data, &db).unwrap();
        (
            parsed.header.prg_ram_size_bytes,
            parsed.header.prg_nvram_size_bytes,
        )
    }

    /// nr-i2x: an iNES 1.0 header cannot say "no PRG-RAM" (byte 8 = 0 means 8 KiB); a
    /// database row that says none (both sizes 0) is what tells NESER the board has none.
    #[test]
    fn apply_db_overrides_takes_no_prg_ram_from_the_rom_db_for_an_ines1_header() {
        assert_eq!(prg_ram_after_db("0", "0", 0, false), (Some(0), Some(0)));
    }

    /// Outside MMC5's two chips, a row that gives PRG-RAM leaves the header's size alone:
    /// 8 KiB work RAM plus 8 KiB save RAM on mapper 1 is a 16 KiB SOROM board, which a header
    /// with byte 8 = 2 states correctly.
    #[test]
    fn apply_db_overrides_keeps_the_header_prg_ram_when_the_row_gives_some() {
        assert_eq!(
            prg_ram_after_db("8192", "8192", 2, false),
            (Some(16384), None)
        );
    }

    /// A blank column is unknown, not "none" (Sweet Home's translation row leaves PRG-NVRAM
    /// blank, and the game needs its battery RAM).
    #[test]
    fn apply_db_overrides_keeps_the_header_prg_ram_when_a_column_is_blank() {
        assert_eq!(prg_ram_after_db("", "0", 0, false), (Some(8192), None));
    }

    /// A NES 2.0 header states its PRG-RAM itself, and Mesen2 never applies its database to
    /// one; the row does not replace it.
    #[test]
    fn apply_db_overrides_keeps_a_nes2_headers_prg_ram() {
        assert_eq!(prg_ram_after_db("0", "0", 0, true), (None, Some(8192)));
    }

    #[test]
    fn apply_db_overrides_merges_vs_types_from_rom_db() {
        use crate::nes::cartridge::rom_db::RomDb;

        // Given: a VS System ROM with no VS types in the header,
        // and a ROM DB entry that specifies VS types
        let csv = "1,VS Game,,DEADBEEF,3,Licensed,99,0,,32768,,,,8192,,,,0,1,2,\n";
        let db = RomDb::from_csv_content(csv);

        // Build a minimal valid iNES header (16 bytes) with PRG=32KB, CHR=8KB
        let mut data = vec![0u8; 16 + 32768 + 8192];
        data[0..4].copy_from_slice(b"NES\x1A"); // magic
        data[4] = 2; // 2 × 16KB PRG = 32KB
        data[5] = 1; // 1 × 8KB CHR = 8KB

        let mut parsed = ParsedRom::parse(&data, Some(&db)).unwrap();
        // Override CRC to match the DB entry
        parsed.crc32 = 0xDEADBEEF;
        parsed.apply_db_overrides(&data, &db).unwrap();

        // Then: header should have VS types from the ROM DB
        assert_eq!(
            parsed.header.vs_hardware_type,
            Some(1),
            "DB vs_hardware_type=1 (RbiBaseball) should override header"
        );
        assert_eq!(
            parsed.header.vs_ppu_type,
            Some(2),
            "DB vs_ppu_type=2 (Rp2c04_0001) should override header"
        );
    }
}
