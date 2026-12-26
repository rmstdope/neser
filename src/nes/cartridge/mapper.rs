use crate::nes::cartridge::NametableLayout;
use crate::nes::cartridge::common::{DEFAULT_PRG_RAM_SIZE, PrgRam};
use crate::nes::cartridge::hardware_type::HardwareType;
use crate::nes::cartridge::ines::ParsedRom;
use crate::nes::cartridge::rom_db::VsHardwareType;
use std::io;

// Nintendo mappers
use super::nintendo::axrom::AxROMMapper;
use super::nintendo::bnrom_nina::BnromNinaMapper;
use super::nintendo::cnrom::CNROMMapper;
use super::nintendo::cnrom_security::CnromSecurityMapper;
use super::nintendo::cprom::CpromMapper;
use super::nintendo::fds::FdsMapper;
use super::nintendo::gxrom::GxROMMapper;
use super::nintendo::mapper99::Mapper99;
use super::nintendo::mapper100::Mapper100;
use super::nintendo::mmc1::MMC1Mapper;
use super::nintendo::mmc2::MMC2Mapper;
use super::nintendo::mmc3::MMC3Mapper;
use super::nintendo::mmc4::MMC4Mapper;
use super::nintendo::mmc5::MMC5Mapper;
use super::nintendo::nes_event::NesEventMapper;
use super::nintendo::nrom::NROMMapper;
use super::nintendo::tqrom::TqromMapper;
use super::nintendo::txsrom::TxsromMapper;
use super::nintendo::un1rom::Un1romMapper;
use super::nintendo::uxrom::UxROMMapper;
use super::nintendo::uxrom_inverted::UxromInvertedMapper;

// Konami mappers
use super::konami::mapper151::Mapper151;
use super::konami::vrc1::Vrc1Mapper;
use super::konami::vrc2_vrc4::Vrc2Vrc4Mapper;
use super::konami::vrc3::Vrc3Mapper;
use super::konami::vrc6::VRC6Mapper;
use super::konami::vrc7::VRC7Mapper;

// Namco mappers
use super::namco::namco118::Namco118Mapper;
use super::namco::namco163::Namco163Mapper;
use super::namco::namcot_3425::Namcot3425Mapper;
use super::namco::namcot_3443::Namcot3443Mapper;
use super::namco::namcot_3446::Namcot3446Mapper;
use super::namco::namcot_3453::Namcot3453Mapper;

// Bandai mappers
use super::bandai::bandai_fcg::BandaiFcgMapper;
use super::bandai::mapper70::Mapper70;
use super::bandai::mapper96::Mapper96;
use super::bandai::mapper152::Mapper152;
use super::bandai::mapper153::Mapper153;
use super::bandai::mapper157::Mapper157;
use super::bandai::mapper159::Mapper159;

// Sunsoft mappers
use super::sunsoft::sunsoft_1::Sunsoft1Mapper;
use super::sunsoft::sunsoft_2::Sunsoft2Mapper;
use super::sunsoft::sunsoft_3::Sunsoft3Mapper;
use super::sunsoft::sunsoft_4::Sunsoft4Mapper;
use super::sunsoft::sunsoft_early::SunsoftEarlyMapper;
use super::sunsoft::sunsoft_fme7::SunsoftFme7Mapper;

// Taito mappers
use super::taito::taito_tc0190::TaitoTc0190Mapper;
use super::taito::taito_tc0350::TaitoTc0350Mapper;
use super::taito::taito_x1005::TaitoX1005Mapper;
use super::taito::taito_x1005_207::TaitoX1005_207Mapper;
use super::taito::taito_x1017::TaitoX1017Mapper;

// Jaleco mappers
use super::jaleco::jaleco_jf10::JalecoJf10Mapper;
use super::jaleco::jaleco_jf11::JalecoJf11Mapper;
use super::jaleco::jaleco_jf13::JalecoJf13Mapper;
use super::jaleco::jaleco_jf17::JalecoJf17Mapper;
use super::jaleco::jaleco_jf19::JalecoJf19Mapper;
use super::jaleco::jaleco_ss88006::JalecoSs88006Mapper;
use super::jaleco::mapper87::Mapper87;

// Irem mappers
use super::irem::irem_g101::IremG101Mapper;
use super::irem::irem_h3001::IremH3001Mapper;
use super::irem::irem_lrog017::IremLrog017Mapper;
use super::irem::irem_tam_s1::IremTamS1Mapper;
use super::irem::nina_tengen::NinaTengenMapper;

// Camerica mappers
use super::camerica::camerica::CamericaMapper;

// Tengen mappers
use super::tengen::mapper158::Mapper158;
use super::tengen::tengen_rambo1::TengenRambo1Mapper;

// Sachen mappers
use super::sachen::mapper36::Mapper36;
use super::sachen::mapper132::Mapper132;
use super::sachen::mapper133::Mapper133;
use super::sachen::mapper136::Mapper136;
use super::sachen::mapper143::Mapper143;
use super::sachen::mapper145::Mapper145;
use super::sachen::mapper147::Mapper147;
use super::sachen::mapper148::Mapper148;
use super::sachen::mapper149::Mapper149;
use super::sachen::mapper150::Mapper150;
use super::sachen::mapper173::Mapper173;
use super::sachen::mapper243::Mapper243;
use super::sachen::sachen8259::Sachen8259;

// Unlicensed/other mappers
#[cfg(test)]
use super::rom_db;
use super::unlicensed::action53::Action53Mapper;
use super::unlicensed::colordreams::ColorDreamsMapper;
use super::unlicensed::jy_company::JyCompanyMapper;
use super::unlicensed::mapper12::Mapper12;
use super::unlicensed::mapper14::Mapper14;
use super::unlicensed::mapper29::Mapper29;
use super::unlicensed::mapper31::Mapper31;
use super::unlicensed::mapper35::Mapper35;
use super::unlicensed::mapper37::Mapper37;
use super::unlicensed::mapper38::Mapper38;
use super::unlicensed::mapper39::Mapper39;
use super::unlicensed::mapper41::Mapper41;
use super::unlicensed::mapper42::Mapper42;
use super::unlicensed::mapper43::Mapper43;
use super::unlicensed::mapper44::Mapper44;
use super::unlicensed::mapper45::Mapper45;
use super::unlicensed::mapper46::Mapper46;
use super::unlicensed::mapper47::Mapper47;
use super::unlicensed::mapper49::Mapper49;
use super::unlicensed::mapper50::Mapper50;
use super::unlicensed::mapper51::Mapper51;
use super::unlicensed::mapper52::Mapper52;
use super::unlicensed::mapper53::Mapper53;
use super::unlicensed::mapper54::Mapper54;
use super::unlicensed::mapper55::Mapper55;
use super::unlicensed::mapper56::Mapper56;
use super::unlicensed::mapper57::Mapper57;
use super::unlicensed::mapper58::Mapper58;
use super::unlicensed::mapper59::Mapper59;
use super::unlicensed::mapper60::Mapper60;
use super::unlicensed::mapper61::Mapper61;
use super::unlicensed::mapper62::Mapper62;
use super::unlicensed::mapper63::Mapper63;
use super::unlicensed::mapper74::Mapper74;
use super::unlicensed::mapper79::Mapper79;
use super::unlicensed::mapper81::Mapper81;
use super::unlicensed::mapper83::Mapper83;
use super::unlicensed::mapper91::Mapper91;
use super::unlicensed::mapper103::Mapper103;
use super::unlicensed::mapper104::Mapper104;
use super::unlicensed::mapper106::Mapper106;
use super::unlicensed::mapper107::Mapper107;
use super::unlicensed::mapper108::Mapper108;
use super::unlicensed::mapper110::Mapper110;
use super::unlicensed::mapper111::GtromMapper;
use super::unlicensed::mapper112::Mapper112;
use super::unlicensed::mapper113::Mapper113;
use super::unlicensed::mapper114::Mapper114;
use super::unlicensed::mapper115::Mapper115;
use super::unlicensed::mapper116::Mapper116;
use super::unlicensed::mapper117::Mapper117;
use super::unlicensed::mapper120::Mapper120;
use super::unlicensed::mapper121::Mapper121;
use super::unlicensed::mapper122::Mapper122;
use super::unlicensed::mapper123::Mapper123;
use super::unlicensed::mapper124::Mapper124;
use super::unlicensed::mapper125::Mapper125;
use super::unlicensed::mapper126::Mapper126;
use super::unlicensed::mapper128::Mapper128;
use super::unlicensed::mapper134::Mapper134;
use super::unlicensed::mapper142::Mapper142;
use super::unlicensed::mapper156::Mapper156;
use super::unlicensed::mapper162::Mapper162;
use super::unlicensed::mapper163::Mapper163;
use super::unlicensed::mapper164::Mapper164;
use super::unlicensed::mapper165::Mapper165;
use super::unlicensed::mapper166::Mapper166;
use super::unlicensed::mapper167::Mapper167;
use super::unlicensed::mapper168::Mapper168;
use super::unlicensed::mapper170::Mapper170;
use super::unlicensed::mapper171::Mapper171;
use super::unlicensed::mapper172::Mapper172;
use super::unlicensed::mapper174::Mapper174;
use super::unlicensed::mapper175::Mapper175;
use super::unlicensed::mapper176::Mapper176;
use super::unlicensed::mapper177::Mapper177;
use super::unlicensed::mapper178::Mapper178;
use super::unlicensed::mapper183::Mapper183;
use super::unlicensed::mapper187::Mapper187;
use super::unlicensed::mapper188::Mapper188;
use super::unlicensed::mapper189::Mapper189;
use super::unlicensed::mapper190::Mapper190;
use super::unlicensed::mapper191::Mapper191;
use super::unlicensed::mapper192::Mapper192;
use super::unlicensed::mapper193::Mapper193;
use super::unlicensed::mapper194::Mapper194;
use super::unlicensed::mapper195::Mapper195;
use super::unlicensed::mapper196::Mapper196;
use super::unlicensed::mapper197::Mapper197;
use super::unlicensed::mapper198::Mapper198;
use super::unlicensed::mapper199::Mapper199;
use super::unlicensed::mapper200::Mapper200;
use super::unlicensed::mapper201::Mapper201;
use super::unlicensed::mapper202::Mapper202;
use super::unlicensed::mapper203::Mapper203;
use super::unlicensed::mapper204::Mapper204;
use super::unlicensed::mapper205::Mapper205;
use super::unlicensed::mapper208::Mapper208;
use super::unlicensed::mapper210::Mapper210;
use super::unlicensed::mapper211::Mapper211;
use super::unlicensed::mapper212::Mapper212;
use super::unlicensed::mapper213::Mapper213;
use super::unlicensed::mapper214::Mapper214;
use super::unlicensed::mapper215::Mapper215;
use super::unlicensed::mapper216::Mapper216;
use super::unlicensed::mapper217::Mapper217;
use super::unlicensed::mapper218::Mapper218;
use super::unlicensed::mapper219::Mapper219;
use super::unlicensed::mapper221::Mapper221;
use super::unlicensed::mapper222::Mapper222;
use super::unlicensed::mapper223::Mapper223;
use super::unlicensed::mapper224::Mapper224;
use super::unlicensed::mapper225::Mapper225;
use super::unlicensed::mapper226::Mapper226;
use super::unlicensed::mapper227::Mapper227;
use super::unlicensed::mapper228::Mapper228;
use super::unlicensed::mapper229::Mapper229;
use super::unlicensed::mapper230::Mapper230;
use super::unlicensed::mapper231::Mapper231;
use super::unlicensed::mapper232::Mapper232;
use super::unlicensed::mapper233::Mapper233;
use super::unlicensed::mapper234::Mapper234;
use super::unlicensed::mapper235::Mapper235;
use super::unlicensed::mapper236::Mapper236;
use super::unlicensed::mapper237::Mapper237;
use super::unlicensed::mapper238::Mapper238;
use super::unlicensed::mapper240::Mapper240;
use super::unlicensed::mapper241::Mapper241;
use super::unlicensed::mapper242::Mapper242;
use super::unlicensed::mapper244::Mapper244;
use super::unlicensed::mapper245::Mapper245;
use super::unlicensed::mapper246::Mapper246;
use super::unlicensed::mapper249::Mapper249;
use super::unlicensed::mapper250::Mapper250;
use super::unlicensed::mapper251::Mapper251;
use super::unlicensed::mapper252::Mapper252;
use super::unlicensed::mapper253::Mapper253;
use super::unlicensed::mapper254::Mapper254;
use super::unlicensed::mapper255::Mapper255;
use super::unlicensed::mapper256::Mapper256;
use super::unlicensed::mapper257::Mapper257;
use super::unlicensed::mapper259::Mapper259;
use super::unlicensed::mapper260::Mapper260;
use super::unlicensed::mapper261::Mapper261;
use super::unlicensed::mapper262::Mapper262;
use super::unlicensed::mapper263::Mapper263;
use super::unlicensed::mapper264::Mapper264;
use super::unlicensed::mapper265::Mapper265;
use super::unlicensed::mapper266::Mapper266;
use super::unlicensed::mapper267::Mapper267;
use super::unlicensed::mapper268::Mapper268;
use super::unlicensed::mapper269::Mapper269;
use super::unlicensed::mapper270::Mapper270;
use super::unlicensed::mapper271::Mapper271;
use super::unlicensed::mapper274::Mapper274;
use super::unlicensed::mapper281::Mapper281;
use super::unlicensed::mapper282::Mapper282;
use super::unlicensed::mapper283::Mapper283;
use super::unlicensed::mapper284::Mapper284;
use super::unlicensed::mapper285::Mapper285;
use super::unlicensed::mapper286::Mapper286;
use super::unlicensed::mapper287::Mapper287;
use super::unlicensed::mapper288::Mapper288;
use super::unlicensed::mapper289::Mapper289;
use super::unlicensed::mapper290::Mapper290;
use super::unlicensed::mapper291::Mapper291;
use super::unlicensed::mapper292::Mapper292;
use super::unlicensed::mapper293::Mapper293;
use super::unlicensed::mapper294::Mapper294;
use super::unlicensed::mapper295::Mapper295;
use super::unlicensed::mapper296::Mapper296;
use super::unlicensed::mapper297::Mapper297;
use super::unlicensed::mapper298::Mapper298;
use super::unlicensed::mapper299::Mapper299;
use super::unlicensed::mapper300::Mapper300;
use super::unlicensed::mapper301::Mapper301;
use super::unlicensed::mapper302::Mapper302;
use super::unlicensed::mapper303::Mapper303;
use super::unlicensed::mapper304::Mapper304;
use super::unlicensed::mapper305::Mapper305;
use super::unlicensed::mapper306::Mapper306;
use super::unlicensed::mapper307::Mapper307;
use super::unlicensed::mapper308::Mapper308;
use super::unlicensed::mapper309::Mapper309;
use super::unlicensed::mapper310::Mapper310;
use super::unlicensed::mapper311::Mapper311;
use super::unlicensed::mapper312::Mapper312;
use super::unlicensed::mapper313::Mapper313;
use super::unlicensed::mapper314::Mapper314;
use super::unlicensed::mapper315::Mapper315;
use super::unlicensed::mapper319::Mapper319;
use super::unlicensed::mapper320::Mapper320;
use super::unlicensed::mapper321::Mapper321;
use super::unlicensed::mapper322::Mapper322;
use super::unlicensed::mapper323::Mapper323;
use super::unlicensed::mapper324::Mapper324;
use super::unlicensed::mapper325::Mapper325;
use super::unlicensed::mapper326::Mapper326;
use super::unlicensed::mapper327::Mapper327;
use super::unlicensed::mapper328::Mapper328;
use super::unlicensed::mapper329::Mapper329;
use super::unlicensed::mapper330::Mapper330;
use super::unlicensed::mapper331::Mapper331;
use super::unlicensed::mapper332::Mapper332;
use super::unlicensed::mapper333::Mapper333;
use super::unlicensed::mapper334::Mapper334;
use super::unlicensed::mapper335::Mapper335;
use super::unlicensed::mapper336::Mapper336;
use super::unlicensed::mapper337::Mapper337;
use super::unlicensed::mapper338::Mapper338;
use super::unlicensed::mapper339::Mapper339;
use super::unlicensed::mapper340::Mapper340;
use super::unlicensed::mapper341::Mapper341;
use super::unlicensed::mapper342::Mapper342;
use super::unlicensed::mapper344::Mapper344;
use super::unlicensed::mapper345::Mapper345;
use super::unlicensed::mapper346::Mapper346;
use super::unlicensed::mapper347::Mapper347;
use super::unlicensed::mapper348::Mapper348;
use super::unlicensed::mapper349::Mapper349;
use super::unlicensed::mapper350::Mapper350;
use super::unlicensed::multicart_15::Multicart15Mapper;
use super::unlicensed::ntdec_2722::Ntdec2722Mapper;
use super::unlicensed::super_magic_card::SuperMagicCardMapper;
use super::unlicensed::unrom512::Unrom512Mapper;

/// Metadata for constructing a mapper, containing cartridge header details and
/// derived values (e.g., CRC32) used by the factory.
#[derive(Debug)]
#[allow(dead_code)]
pub struct MapperContext {
    /// iNES/NES 2.0 mapper number. Submapper is kept separately.
    pub mapper: u16,
    /// NES 2.0 submapper id (0 when not specified).
    pub submapper: u8,
    /// PPU nametable mirroring mode from the header.
    pub mirroring: NametableLayout,
    /// Hardware type derived from console type and timing mode.
    pub hardware_type: HardwareType,
    /// PRG ROM bytes.
    pub prg_rom: Vec<u8>,
    /// CHR ROM bytes (empty when CHR-RAM).
    pub chr_rom: Vec<u8>,
    /// Raw PRG-RAM size in 8KB units: 1 when the header leaves the size unspecified, and
    /// possibly 0. Size PRG-RAM through [`header_prg_ram_banks_8k`](Self::header_prg_ram_banks_8k),
    /// which applies the header-sizing rule; override it only through the board exceptions.
    pub prg_ram_banks_8k: u8,
    /// Whether PRG-RAM size was explicitly specified by header metadata. Read it through
    /// [`header_prg_ram_banks_8k`](Self::header_prg_ram_banks_8k), not directly.
    pub prg_ram_size_specified: bool,
    /// Whether PRG-RAM is battery backed.
    pub battery_backed_prg_ram: bool,
    /// CHR-RAM size in bytes from NES 2.0 header (None = use default 8 KiB).
    pub chr_ram_size_bytes: Option<usize>,
    /// CRC32 of concatenated PRG/CHR; may be overridden for tests.
    pub crc32: u32,
    /// VS System hardware type for game-specific protection quirks.
    pub vs_hardware_type: Option<VsHardwareType>,
}

const PRG_RAM_BANK_SIZE: usize = 8 * 1024;
const DEFAULT_PRG_RAM_BANKS_8K: u8 = 1;

impl MapperContext {
    /// Create mapper context from a fully parsed ROM, extracting all relevant
    /// header fields (mapper, submapper, mirroring, PRG-RAM size, battery flag)
    /// and ROM data.
    pub fn from_parsed_rom(parsed: &ParsedRom) -> Self {
        let info = &parsed.header;
        Self {
            mapper: info.mapper,
            submapper: info.submapper,
            mirroring: info.mirroring,
            hardware_type: HardwareType::from_console_type_and_timing(
                info.console_type,
                info.timing_mode,
            ),
            prg_rom: parsed.prg_rom.clone(),
            chr_rom: parsed.chr_rom.clone(),
            prg_ram_banks_8k: Self::prg_ram_banks_8k_total(
                info.prg_ram_size_bytes,
                info.prg_nvram_size_bytes,
            ),
            prg_ram_size_specified: info.prg_ram_size_bytes.is_some()
                || info.prg_nvram_size_bytes.is_some(),
            battery_backed_prg_ram: info.battery_backed_prg_ram,
            chr_ram_size_bytes: match (info.chr_ram_size_bytes, info.chr_nvram_size_bytes) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            },
            crc32: parsed.crc32,
            vs_hardware_type: parsed.header.vs_hardware_type.map(VsHardwareType::from_raw),
        }
    }

    fn prg_ram_banks_8k_total(
        prg_ram_size_bytes: Option<usize>,
        prg_nvram_size_bytes: Option<usize>,
    ) -> u8 {
        // Both PRG-RAM and PRG-NVRAM sizes are 0/unspecified in ParsedRom metadata
        // → use default PRG-RAM bank count (1 × 8KB) for callers that ignore
        //    prg_ram_size_specified.
        if prg_ram_size_bytes.is_none() && prg_nvram_size_bytes.is_none() {
            return DEFAULT_PRG_RAM_BANKS_8K;
        }
        // NES 2.0 states the two separately because they are separate memory: a board with
        // both (MMC5 ETROM, MMC1 SOROM) carries the sum.
        let bytes = prg_ram_size_bytes.unwrap_or(0) + prg_nvram_size_bytes.unwrap_or(0);
        bytes.div_ceil(PRG_RAM_BANK_SIZE).min(u8::MAX as usize) as u8
    }

    /// PRG-RAM the header asks for, in 8 KiB banks: 0 when the header leaves the size
    /// unspecified or specifies none.
    ///
    /// This is the one place the header-sizing rule lives: `BaseMapper::new` allocates
    /// exactly this, and a mapper sizing its own PRG-RAM store reads it too. A board whose
    /// hardware fixes the RAM regardless of the header declares that with
    /// [`set_board_prg_ram`](Self::set_board_prg_ram) or
    /// [`clamp_board_prg_ram`](Self::clamp_board_prg_ram) instead.
    pub fn header_prg_ram_banks_8k(&self) -> u8 {
        if self.prg_ram_size_specified {
            self.prg_ram_banks_8k
        } else {
            0
        }
    }

    /// A PRG-RAM store of exactly [`header_prg_ram_banks_8k`](Self::header_prg_ram_banks_8k)
    /// banks, empty when the cart has none. `BaseMapper::new` and every mapper owning its
    /// own store allocate through this, the only `PrgRam` constructor call a mapper source
    /// may hold; a store with an 8 KiB window declares that with
    /// [`clamp_board_prg_ram`](Self::clamp_board_prg_ram) first, and a store whose size the
    /// board fixes with [`set_board_prg_ram`](Self::set_board_prg_ram).
    pub fn new_prg_ram_store(&self) -> PrgRam {
        PrgRam::new(self.header_prg_ram_banks_8k() as usize * DEFAULT_PRG_RAM_SIZE)
    }

    /// [`header_prg_ram_banks_8k`](Self::header_prg_ram_banks_8k) in KiB, the unit of
    /// `MapperCapabilities::max_prg_ram_kb`.
    pub fn header_prg_ram_kb(&self) -> usize {
        self.header_prg_ram_banks_8k() as usize * 8
    }

    /// Board exception: the cartridge carries exactly `banks_8k` × 8 KiB of PRG-RAM
    /// whatever the header says (0 = none).
    pub fn set_board_prg_ram(&mut self, banks_8k: u8) {
        self.prg_ram_banks_8k = banks_8k;
        self.prg_ram_size_specified = true;
    }

    /// Board exception: the header's PRG-RAM size clamped into `banks_8k`; a header that
    /// leaves the size unspecified gets the minimum. The range must not be empty.
    pub fn clamp_board_prg_ram(&mut self, banks_8k: std::ops::RangeInclusive<u8>) {
        debug_assert!(
            banks_8k.start() <= banks_8k.end(),
            "clamp_board_prg_ram needs a non-empty range, got {banks_8k:?}"
        );
        let banks = self
            .header_prg_ram_banks_8k()
            .clamp(*banks_8k.start(), *banks_8k.end());
        self.set_board_prg_ram(banks);
    }

    /// Create mapper metadata with default submapper 0, 1×8KB PRG-RAM (not battery-backed),
    /// and CRC32 computed from PRG+CHR data. Intended for unit tests.
    #[cfg(test)]
    pub fn new_for_test(
        mapper: u16,
        prg_rom: Vec<u8>,
        chr_rom: Vec<u8>,
        mirroring: NametableLayout,
    ) -> Self {
        let crc32 = rom_db::calculate_rom_crc32(&prg_rom, &chr_rom);
        Self {
            mapper,
            submapper: 0,
            mirroring,
            hardware_type: HardwareType::NesNtsc,
            prg_rom,
            chr_rom,
            prg_ram_banks_8k: 1,
            prg_ram_size_specified: true,
            battery_backed_prg_ram: false,
            chr_ram_size_bytes: None,
            crc32,
            vs_hardware_type: None,
        }
    }

    /// Set NES 2.0 submapper id.
    #[cfg(test)]
    pub fn with_submapper(mut self, submapper: u8) -> Self {
        self.submapper = submapper;
        self
    }

    /// Override PRG-RAM size in 8KB units (clamped to at least one bank).
    #[cfg(test)]
    pub fn with_prg_ram_banks(mut self, prg_ram_banks_8k: u8) -> Self {
        self.prg_ram_banks_8k = prg_ram_banks_8k;
        self
    }

    /// Mark PRG-RAM size as unspecified in metadata.
    #[cfg(test)]
    pub fn with_unspecified_prg_ram_size(mut self) -> Self {
        self.prg_ram_size_specified = false;
        self
    }

    /// Set VS System hardware type for copy protection testing.
    #[cfg(test)]
    pub fn with_vs_hardware_type(mut self, hw_type: VsHardwareType) -> Self {
        self.vs_hardware_type = Some(hw_type);
        self
    }
}

/// Describes the hardware capabilities of a mapper.
///
/// Each mapper should return accurate capabilities from [`Mapper::capabilities()`]
/// to enable runtime feature detection, conditional test execution, and
/// documentation of the mapper feature matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct MapperCapabilities {
    /// Whether the mapper can generate IRQ interrupts.
    pub has_irq: bool,
    /// Whether the mapper supports CHR bank switching.
    pub has_chr_banking: bool,
    /// Whether the mapper can change nametable mirroring mode dynamically.
    pub has_dynamic_mirroring: bool,
    /// Whether the mapper provides expansion audio channels.
    pub has_expansion_audio: bool,
    /// Maximum PRG-RAM size in KB.
    pub max_prg_ram_kb: usize,
    /// Smallest PRG bank size granularity in KB.
    pub prg_bank_size_kb: usize,
    /// Smallest CHR bank size granularity in KB.
    pub chr_bank_size_kb: usize,
    /// Whether the mapper hardware executes the trainer via JSR $7003 before the
    /// game's reset vector (Mapper 6 / SMC-801 specific behaviour).
    pub trainer_jsr: bool,
    /// CPU address at which the 512-byte iNES trainer block is loaded.
    /// Default is $7000 (standard for Mapper 6). Mapper 17 submappers 1–3
    /// use $5D00, $5E00, and $5F00 (scratch RAM) respectively.
    pub trainer_load_address: u16,
}

impl Default for MapperCapabilities {
    fn default() -> Self {
        Self {
            has_irq: false,
            has_chr_banking: false,
            has_dynamic_mirroring: false,
            has_expansion_audio: false,
            max_prg_ram_kb: 0,
            prg_bank_size_kb: 32,
            chr_bank_size_kb: 8,
            trainer_jsr: false,
            trainer_load_address: 0x7000,
        }
    }
}

/// What put an address on the PPU address bus, passed with every `Mapper::ppu_bus_address`
/// notification (nr-42pa). The PPU decides the address once, per dot, and the mapper is told
/// what kind of drive it was, so a mapper that wants only part of the bus filters here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PpuBusAccess {
    /// A rendering nametable or attribute fetch ($2000-$2FFF): the background's, the two
    /// garbage fetches of each sprite slot, and the dummy fetches at dots 337 and 339.
    NametableFetch,
    /// A rendering pattern fetch ($0000-$1FFF), background or sprite.
    PatternFetch,
    /// A CPU $2007 read or write; the address is v, or while rendering whatever the fetches
    /// left on the bus.
    Ppudata,
    /// The bus carries an address without a memory access: v after a $2006 write or a $2007
    /// increment lands, when rendering is turned off or on, from the start of vblank and at
    /// dot 0 of the pre-render line; at dot 0 of a visible line, the pattern address of the
    /// tile the dot-339 fetch named. Sent only when the address changes.
    Idle,
}

pub trait Mapper {
    /// Return a reference to the embedded [`BaseMapper`], if present.
    ///
    /// Return a reference to the embedded [`BaseMapper`].
    ///
    /// All mappers must embed a `BaseMapper` and implement this method.
    /// The default trait methods for mirroring, WRAM, CHR-RAM, capabilities, etc.
    /// then delegate to the `BaseMapper`, eliminating boilerplate.
    ///
    /// [`BaseMapper`]: crate::nes::cartridge::base_mapper::BaseMapper
    fn base(&self) -> &super::base_mapper::BaseMapper;

    /// Return a mutable reference to the embedded [`BaseMapper`].
    ///
    /// See [`base`](Mapper::base) for details.
    fn base_mut(&mut self) -> &mut super::base_mapper::BaseMapper;

    /// Return a reference to an embedded [`MMC3Mapper`] when this mapper wraps MMC3.
    ///
    /// Default returns `None` for non-MMC3 mappers.
    fn mmc3_delegate(&self) -> Option<&MMC3Mapper> {
        None
    }

    /// Return a mutable reference to an embedded [`MMC3Mapper`] when this mapper wraps MMC3.
    ///
    /// Default returns `None` for non-MMC3 mappers.
    fn mmc3_delegate_mut(&mut self) -> Option<&mut MMC3Mapper> {
        None
    }

    /// Read a byte from PRG address space (CPU $6000-$FFFF)
    /// - $6000-$7FFF: PRG-RAM (8KB, battery-backed on some cartridges)
    /// - $8000-$FFFF: PRG-ROM (with bank switching on advanced mappers)
    ///   Returns the byte at the given address after bank translation.
    ///
    /// Default checks for $6000-$7FFF PRG-ROM banking first, then tries
    /// PRG-RAM via `BaseMapper::try_read_prg_ram`, then falls back to
    /// PRG-ROM via `BaseMapper::read_prg_rom` (which auto-detects banked
    /// vs fixed access).
    /// Mappers with custom PRG address decoding must override this.
    fn read_prg(&self, addr: u16) -> u8 {
        if let Some(value) = self.base().try_read_prg_6000(addr) {
            return value;
        }
        if let Some(value) = self.base().try_read_prg_ram(addr) {
            return value;
        }
        match addr {
            0x8000..=0xFFFF => self.base().read_prg_rom(addr),
            _ => 0,
        }
    }

    /// Read a byte from PRG address space (CPU $6000-$FFFF), with open-bus context.
    ///
    /// Mappers that return open bus for disabled regions can override this method
    /// to return `open_bus` when appropriate.
    ///
    /// Default delegates to `BaseMapper` if available, otherwise falls back to
    /// `read_prg` with open-bus below $6000.
    ///
    /// This is the entry point the CPU bus uses (`src/nes/bus/mapper_device.rs`), while most
    /// mapper unit tests read through [`read_prg`](Mapper::read_prg). An override must answer
    /// PRG-ROM ($8000-$FFFF) with what `self.read_prg` returns, or with open bus; never by
    /// handing the address to an inner mapper's `read_prg_open_bus`, which skips this mapper's
    /// own banking while its `read_prg` tests still pass (mappers 199, 121 and 292 each did).
    /// `bus_read_of_prg_rom_agrees_with_read_prg_for_every_mapper` fails for any mapper that
    /// breaks this.
    fn read_prg_open_bus(&self, addr: u16, open_bus: u8) -> u8 {
        self.base()
            .read_prg_open_bus(addr, open_bus, |a| self.read_prg(a))
    }

    /// Write a byte to PRG address space (CPU $6000-$FFFF)
    /// - $6000-$7FFF: PRG-RAM (8KB, writable)
    /// - $8000-$FFFF: Mapper control registers (PRG-ROM is read-only)
    fn write_prg(&mut self, addr: u16, value: u8);

    /// Read a byte from CHR address space (PPU $0000-$1FFF)
    /// Returns the byte at the given address after bank translation.
    ///
    /// Default delegates to `BaseMapper::read_chr`, which auto-detects
    /// banked vs unbanked access based on whether CHR banking is configured.
    fn read_chr(&mut self, addr: u16) -> u8 {
        self.base().read_chr(addr)
    }

    /// Write a byte to CHR address space (PPU $0000-$1FFF)
    /// Only works for CHR-RAM, CHR-ROM is read-only.
    ///
    /// Default delegates to `BaseMapper::write_chr`, which auto-detects
    /// banked vs unbanked access based on whether CHR banking is configured.
    fn write_chr(&mut self, addr: u16, value: u8) {
        self.base_mut().write_chr(addr, value);
    }

    /// The PPU put `addr` ($0000-$3FFF) on its address bus (nr-42pa). This is the one
    /// notification the PPU sends about its bus, at the dot the address goes out, from the
    /// same value a $2007 read during rendering refills its buffer from (`Ppu::drive_bus`).
    ///
    /// Every rendering fetch and every $2007 access is reported, even when the address
    /// repeats; an `Idle` drive only when the address changes. A mapper that wants every
    /// edge of a PPU address line overrides this method. The default hands nametable
    /// fetches and $2007 accesses at $2000 and above to `ppu_nametable_address`, and
    /// everything else, pattern fetches, $2007 accesses below $2000 and idle drives, to
    /// `ppu_address_changed`.
    fn ppu_bus_address(&mut self, addr: u16, access: PpuBusAccess) {
        match access {
            PpuBusAccess::NametableFetch => self.ppu_nametable_address(addr),
            PpuBusAccess::Ppudata if addr >= 0x2000 => self.ppu_nametable_address(addr),
            PpuBusAccess::PatternFetch | PpuBusAccess::Ppudata | PpuBusAccess::Idle => {
                self.ppu_address_changed(addr)
            }
        }
    }

    /// The part of the PPU bus most mappers watch, as `ppu_bus_address` routes it: every
    /// pattern fetch, a $2007 access below $2000, and v (or the dot-0 pattern address)
    /// whenever the bus idles on a new address. Rendering nametable fetches do not arrive
    /// here, so a mapper counting every A12 edge overrides `ppu_bus_address` or also
    /// implements `ppu_nametable_address`. Used for detecting A12 rising edges (for MMC3
    /// IRQ); a mapper that latches on CHR addresses must ignore addresses at $2000 and above.
    /// Default delegates to MMC3 when available, otherwise is a no-op.
    fn ppu_address_changed(&mut self, addr: u16) {
        if let Some(mmc3) = self.mmc3_delegate_mut() {
            mmc3.ppu_address_changed(addr);
        }
    }

    /// The rest of the PPU bus, as `ppu_bus_address` routes it: rendering nametable and
    /// attribute fetches, including the two garbage fetches of each sprite slot, and a $2007
    /// access at $2000-$3FFF (a nametable, a mirror or palette RAM), whose address is what the
    /// bus carries while the byte comes from the nametable underneath. Default implementation
    /// is a no-op.
    fn ppu_nametable_address(&mut self, _addr: u16) {}

    /// Set the current PPU CHR fetch kind.
    ///
    /// Some mappers (e.g., MMC5) need to distinguish between background and sprite CHR fetches.
    /// Default implementation is a no-op.
    fn ppu_set_chr_fetch_is_sprite(&mut self, _is_sprite: bool) {}

    /// Notify mapper that PPUDATA ($2007) is about to read from CHR.
    ///
    /// Some mappers (e.g., MMC5) need to distinguish rendering fetches from PPUDATA reads.
    /// Default implementation is a no-op.
    fn ppu_set_chr_fetch_is_ppudata(&mut self) {}

    /// Notify mapper of a write to PPUCTRL ($2000).
    ///
    /// The MMC5 monitors this to detect 8x16 sprite mode (bit 5).
    /// Default implementation is a no-op.
    fn ppu_write_ctrl(&mut self, _value: u8) {}

    /// Notify mapper of a write to PPUMASK ($2001).
    ///
    /// The MMC5 monitors this to detect rendering enable (bits 3-4).
    /// Default implementation is a no-op.
    fn ppu_write_mask(&mut self, _value: u8) {}

    /// Notify mapper of a CPU write to $4014 (OAMDMA).
    ///
    /// Some mappers (e.g., MMC5) reset scanline counters on OAMDMA writes.
    /// Default implementation is a no-op.
    fn on_oam_dma(&mut self) {}

    /// Notify mapper of a CPU write to a controller port ($4016).
    ///
    /// Called by the bus after ControllerDevice has processed the write.
    /// Mapper 99 (VS System) uses bit 2 of $4016 writes to select CHR/PRG banks.
    /// Default implementation is a no-op.
    fn on_controller_port_write(&mut self, _addr: u16, _value: u8) {}

    /// Notify mapper of a CPU read from an interrupt vector ($FFFA-$FFFF).
    ///
    /// The `_addr` argument indicates which vector was read:
    ///   - $FFFA/$FFFB: NMI
    ///   - $FFFC/$FFFD: Reset
    ///   - $FFFE/$FFFF: IRQ/BRK
    ///
    /// Some mappers (e.g., MMC5) reset scanline/in-frame tracking on interrupt
    /// vector reads. Default implementation is a no-op.
    fn on_irq_vector_read(&mut self, _addr: u16) {}

    /// Notify mapper about the current scanline (during rendering) for PPU-driven IRQ systems.
    /// Default implementation is a no-op.
    fn ppu_scanline(&mut self, _scanline: u16, _rendering_enabled: bool) {}

    /// Notify mapper that a frame has ended.
    /// Default implementation is a no-op.
    fn ppu_end_frame(&mut self) {}

    /// Optional mapper override for PPU nametable reads ($2000-$3EFF).
    ///
    /// If the mapper wishes to supply the byte (e.g., MMC5 ExRAM/fill), return `Some(value)`.
    /// Return `None` to fall back to the PPU's internal nametable VRAM.
    fn read_nametable(&mut self, _addr: u16) -> Option<u8> {
        None
    }

    /// Optional mapper override for PPU nametable writes ($2000-$3EFF).
    ///
    /// Return `true` if the mapper handled the write, `false` to fall back to internal VRAM.
    fn write_nametable(&mut self, _addr: u16, _value: u8) -> bool {
        false
    }

    /// Notify mapper that a CPU cycle has elapsed.
    ///
    /// Some mappers implement CPU-cycle-driven IRQ systems (e.g., Konami VRC IRQ).
    /// Default delegates to MMC3 when available, otherwise is a no-op.
    fn cpu_cycle(&mut self) {
        if let Some(mmc3) = self.mmc3_delegate_mut() {
            mmc3.cpu_cycle();
        }
    }

    /// Reset the mapper to its power-on state.
    ///
    /// This is called when the NES is reset. Mappers should reset their internal
    /// state (bank registers, IRQ counters, etc.) but typically preserve PRG-RAM contents.
    /// Default implementation is a no-op for simple mappers.
    fn reset(&mut self) {}

    /// Re-initialize cartridge RAM (PRG-RAM and CHR-RAM) based on the given mode.
    ///
    /// This is called when a cartridge is inserted or on hard reset to initialize
    /// RAM contents. Soft resets should NOT call this method (RAM should be preserved).
    ///
    /// Default delegates to MMC3 when available, otherwise delegates to `BaseMapper`.
    fn initialize_ram(&mut self, mode: crate::nes::console::RamInitMode) {
        if let Some(mmc3) = self.mmc3_delegate_mut() {
            mmc3.initialize_ram(mode);
        } else {
            self.base_mut().initialize_ram(mode);
        }
    }

    /// Initialize only CHR-RAM, leaving PRG-RAM untouched.
    ///
    /// Called when inserting a battery-backed cartridge whose PRG-RAM was
    /// already restored from disk and must not be overwritten.
    /// Default delegates to `BaseMapper::initialize_chr_ram`.
    fn initialize_chr_ram(&mut self, mode: crate::nes::console::RamInitMode) {
        self.base_mut().initialize_chr_ram(mode);
    }

    /// Whether the mapper is currently asserting IRQ.
    ///
    /// This is used to model mapper-generated IRQs (e.g., MMC3 scanline IRQ).
    /// Default delegates to MMC3 when available, otherwise returns false.
    fn irq_pending(&self) -> bool {
        if let Some(mmc3) = self.mmc3_delegate() {
            mmc3.irq_pending()
        } else {
            false
        }
    }

    /// Current expansion-audio output sample contributed by the mapper.
    ///
    /// Some mappers provide additional sound channels (e.g., Konami VRC6).
    /// The returned value should be a linear sample intended to be added to the
    /// base APU mix (typically in a small range like 0.0..~0.5).
    ///
    /// Default implementation returns 0.0 for mappers without expansion audio.
    fn expansion_audio_sample(&self) -> f32 {
        0.0
    }

    /// Get the current nametable mirroring mode.
    /// Some mappers can change mirroring dynamically.
    ///
    /// Default delegates to `BaseMapper` if available.
    fn get_mirroring(&self) -> NametableLayout {
        self.base().mirroring()
    }

    /// Get the size of cartridge WRAM (PRG-RAM) in bytes.
    ///
    /// Returns the total size of battery-backed PRG-RAM that should be persisted to disk.
    ///
    /// Default delegates to `BaseMapper` if available, otherwise returns
    /// 8KB (0x2000 bytes).
    #[allow(dead_code)]
    fn wram_size(&self) -> usize {
        self.base().wram_size()
    }

    /// Create a snapshot of all cartridge WRAM (PRG-RAM) for persistence.
    ///
    /// This reads the raw WRAM independent of:
    /// - Enable/disable state (e.g., MMC3 PRG-RAM enable)
    /// - Write-protect state
    /// - Current bank mapping (for mappers with banked WRAM like MMC5)
    ///
    /// Returns a Vec containing the complete WRAM contents.
    /// Default delegates to MMC3 when available (an MMC3 keeps its PRG-RAM itself, not in
    /// `BaseMapper`), otherwise to `BaseMapper`.
    /// **Mappers with >8KB WRAM MUST override this method to capture all banks.**
    fn wram_snapshot(&self) -> Vec<u8> {
        if let Some(mmc3) = self.mmc3_delegate() {
            mmc3.wram_snapshot()
        } else {
            self.base().wram_snapshot()
        }
    }

    /// Load a WRAM snapshot from persistence.
    ///
    /// This writes the raw WRAM independent of:
    /// - Enable/disable state (e.g., MMC3 PRG-RAM enable)
    /// - Write-protect state
    /// - Current bank mapping (for mappers with banked WRAM like MMC5)
    ///
    /// The data slice should contain the complete WRAM contents to restore.
    /// Default delegates to MMC3 when available, otherwise to `BaseMapper`.
    /// **Mappers with >8KB WRAM MUST override this method to restore all banks.**
    fn load_wram_snapshot(&mut self, data: &[u8]) {
        if let Some(mmc3) = self.mmc3_delegate_mut() {
            mmc3.load_wram_snapshot(data);
        } else {
            self.base_mut().load_wram_snapshot(data);
        }
    }

    /// Get the mapper number (iNES mapper ID).
    ///
    /// Returns the iNES mapper number for this mapper (e.g., 0 for NROM, 1 for MMC1).
    ///
    /// Default delegates to `BaseMapper` if available, otherwise returns 0.
    fn mapper_number(&self) -> u16 {
        self.base().mapper_number()
    }

    /// Create a snapshot of PRG-RAM for save-state.
    ///
    /// Default implementation uses wram_snapshot.
    fn prg_ram_snapshot(&self) -> Vec<u8> {
        self.wram_snapshot()
    }

    /// Create a snapshot of CHR-RAM for save-state.
    ///
    /// Default delegates to MMC3 when available, otherwise delegates to `BaseMapper`.
    fn chr_ram_snapshot(&self) -> Vec<u8> {
        if let Some(mmc3) = self.mmc3_delegate() {
            mmc3.chr_ram_snapshot()
        } else {
            self.base().chr_ram_snapshot()
        }
    }

    /// Create a snapshot of mapper-specific registers for save-state.
    ///
    /// Default implementation returns empty (for simple mappers with no internal state).
    fn registers_snapshot(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Restore PRG-RAM from a save-state.
    ///
    /// Default implementation uses load_wram_snapshot.
    fn restore_prg_ram(&mut self, data: &[u8]) {
        self.load_wram_snapshot(data);
    }

    /// Restore CHR-RAM from a save-state.
    ///
    /// Default delegates to MMC3 when available, otherwise delegates to `BaseMapper`.
    fn restore_chr_ram(&mut self, data: &[u8]) {
        if let Some(mmc3) = self.mmc3_delegate_mut() {
            mmc3.restore_chr_ram(data);
        } else {
            self.base_mut().restore_chr_ram(data);
        }
    }

    /// Restore mapper-specific registers from a save-state.
    ///
    /// Default implementation is a no-op.
    fn restore_registers(&mut self, _data: &[u8]) {}

    /// Return the hardware capabilities of this mapper.
    ///
    /// Each mapper should override this to accurately describe its features
    /// (IRQ, CHR banking, dynamic mirroring, expansion audio, etc.).
    ///
    /// Default delegates to `BaseMapper` if available, otherwise returns
    /// conservative defaults suitable for the simplest mappers.
    #[allow(dead_code)]
    fn capabilities(&self) -> MapperCapabilities {
        self.base().capabilities()
    }
}

macro_rules! mapper_registry {
    ($($id:expr => $ctor:path),+ $(,)?) => {
        fn create_registry_mapper(
            metadata: MapperContext,
        ) -> Option<Box<dyn Mapper>> {
            match metadata.mapper {
                $(
                    $id => {
                        Some(Box::new($ctor(metadata)))
                    }
                )+
                _ => None,
            }
        }

        /// Every iNES mapper id the registry constructs, in registry order.
        #[cfg(test)]
        const REGISTERED_MAPPERS: &[u16] = &[$($id),+];
    };
}

mapper_registry! {
    0 => NROMMapper::new,
    1 => MMC1Mapper::new,
    2 => UxROMMapper::new,
    3 => CNROMMapper::new,
    4 => MMC3Mapper::new,
    5 => MMC5Mapper::new,
    6 => SuperMagicCardMapper::new,
    7 => AxROMMapper::new,
    8 => SuperMagicCardMapper::new,
    9 => MMC2Mapper::new,
    10 => MMC4Mapper::new,
    11 => ColorDreamsMapper::new,
    12 => Mapper12::new,
    13 => CpromMapper::new,
    14 => Mapper14::new,
    15 => Multicart15Mapper::new,
    16 => BandaiFcgMapper::new,
    17 => SuperMagicCardMapper::new,
    18 => JalecoSs88006Mapper::new,
    19 => Namco163Mapper::new,
    20 => FdsMapper::new,
    21 => Vrc2Vrc4Mapper::new,
    22 => Vrc2Vrc4Mapper::new,
    23 => Vrc2Vrc4Mapper::new,
    24 => VRC6Mapper::new,
    25 => Vrc2Vrc4Mapper::new,
    26 => VRC6Mapper::new,
    27 => Vrc2Vrc4Mapper::new,
    28 => Action53Mapper::new,
    29 => Mapper29::new,
    30 => Unrom512Mapper::new,
    31 => Mapper31::new,
    32 => IremG101Mapper::new,
    33 => TaitoTc0190Mapper::new,
    34 => BnromNinaMapper::new,
    35 => Mapper35::new,
    36 => Mapper36::new,
    37 => Mapper37::new,
    38 => Mapper38::new,
    39 => Mapper39::new,
    40 => Ntdec2722Mapper::new,
    41 => Mapper41::new,
    42 => Mapper42::new,
    43 => Mapper43::new,
    44 => Mapper44::new,
    45 => Mapper45::new,
    46 => Mapper46::new,
    47 => Mapper47::new,
    48 => TaitoTc0350Mapper::new,
    49 => Mapper49::new,
    50 => Mapper50::new,
    51 => Mapper51::new,
    52 => Mapper52::new,
    53 => Mapper53::new,
    54 => Mapper54::new,
    55 => Mapper55::new,
    56 => Mapper56::new,
    57 => Mapper57::new,
    58 => Mapper58::new,
    59 => Mapper59::new,
    60 => Mapper60::new,
    61 => Mapper61::new,
    62 => Mapper62::new,
    63 => Mapper63::new,
    64 => TengenRambo1Mapper::new,
    65 => IremH3001Mapper::new,
    66 => GxROMMapper::new,
    67 => Sunsoft3Mapper::new,
    68 => Sunsoft4Mapper::new,
    69 => SunsoftFme7Mapper::new,
    70 => Mapper70::new,
    71 => CamericaMapper::new,
    72 => JalecoJf17Mapper::new,
    73 => Vrc3Mapper::new,
    74 => Mapper74::new,
    75 => Vrc1Mapper::new,
    76 => Namcot3446Mapper::new,
    77 => IremLrog017Mapper::new,
    78 => NinaTengenMapper::new,
    79 => Mapper79::new,
    80 => TaitoX1005Mapper::new,
    81 => Mapper81::new,
    82 => TaitoX1017Mapper::new,
    83 => Mapper83::new,
    84 => Ntdec2722Mapper::new,
    85 => VRC7Mapper::new,
    86 => JalecoJf13Mapper::new,
    87 => Mapper87::new,
    88 => Namcot3443Mapper::new,
    89 => SunsoftEarlyMapper::new,
    90 => JyCompanyMapper::new,
    91 => Mapper91::new,
    92 => JalecoJf19Mapper::new,
    93 => Sunsoft2Mapper::new,
    94 => Un1romMapper::new,
    95 => Namcot3425Mapper::new,
    96 => Mapper96::new,
    97 => IremTamS1Mapper::new,
    // Mapper 098 has been earmarked for an in-development mapper intended to make GBC -> NES ports easier with modest hardware manufacturing costs.
    99 => Mapper99::new,
    100 => Mapper100::new,
    101 => JalecoJf10Mapper::new,
    102 => NROMMapper::new,
    103 => Mapper103::new,
    104 => Mapper104::new,
    105 => NesEventMapper::new,
    106 => Mapper106::new,
    107 => Mapper107::new,
    108 => Mapper108::new,
    // 109: Duplicate assignment — was incorrectly used for Sachen's 'The Great Wall'. iNES Mapper 137 (Sachen 8259D) should be used instead.
    110 => Mapper110::new,
    111 => GtromMapper::new,
    112 => Mapper112::new,
    113 => Mapper113::new,
    114 => Mapper114::new,
    115 => Mapper115::new,
    116 => Mapper116::new,
    117 => Mapper117::new,
    118 => TxsromMapper::new,
    119 => TqromMapper::new,
    120 => Mapper120::new,
    121 => Mapper121::new,
    122 => Mapper122::new,
    123 => Mapper123::new,
    124 => Mapper124::new,
    125 => Mapper125::new,
    126 => Mapper126::new,
    // iNES Mapper 127 is used for a particular pirate version of Double Dragon II - The Revenge (Japan) - No doc!
    128 => Mapper128::new,
    129 => Mapper58::new,
    130 => Mapper331::new,
    131 => Mapper205::new,
    132 => Mapper132::new,
    133 => Mapper133::new,
    134 => Mapper134::new,
    135 => Sachen8259::new,
    136 => Mapper136::new,
    137 => Sachen8259::new,
    138 => Sachen8259::new,
    139 => Sachen8259::new,
    140 => JalecoJf11Mapper::new,
    141 => Sachen8259::new,
    142 => Mapper142::new,
    143 => Mapper143::new,
    144 => ColorDreamsMapper::new,
    145 => Mapper145::new,
    146 => Mapper79::new,
    147 => Mapper147::new,
    148 => Mapper148::new,
    149 => Mapper149::new,
    150 => Mapper150::new,
    151 => Mapper151::new,
    152 => Mapper152::new,
    153 => Mapper153::new,
    154 => Namcot3453Mapper::new,
    155 => MMC1Mapper::new,
    156 => Mapper156::new,
    157 => Mapper157::new,
    158 => Mapper158::new,
    159 => Mapper159::new,
    160 => JyCompanyMapper::new,
    161 => MMC1Mapper::new,
    162 => Mapper162::new,
    163 => Mapper163::new,
    164 => Mapper164::new,
    165 => Mapper165::new,
    166 => Mapper166::new,
    167 => Mapper167::new,
    168 => Mapper168::new,
    169 => Multicart15Mapper::new,
    170 => Mapper170::new,
    171 => Mapper171::new,
    172 => Mapper172::new,
    173 => Mapper173::new,
    174 => Mapper174::new,
    175 => Mapper175::new,
    176 => Mapper176::new,
    177 => Mapper177::new,
    178 => Mapper178::new,
    179 => Mapper176::new,
    180 => UxromInvertedMapper::new,
    // Mapper 181 is currently being used by FCEUX's checksum patch list to represent Seicross v2
    182 => Mapper114::new,
    183 => Mapper183::new,
    184 => Sunsoft1Mapper::new,
    185 => CnromSecurityMapper::new,
    // 186: Fukutake Study Box BIOS. Requires a headerless .BIN BIOS image, not an iNES ROM — not implementable here.
    187 => Mapper187::new,
    188 => Mapper188::new,
    189 => Mapper189::new,
    190 => Mapper190::new,
    191 => Mapper191::new,
    192 => Mapper192::new,
    193 => Mapper193::new,
    194 => Mapper194::new,
    195 => Mapper195::new,
    196 => Mapper196::new,
    197 => Mapper197::new,
    198 => Mapper198::new,
    199 => Mapper199::new,
    200 => Mapper200::new,
    201 => Mapper201::new,
    202 => Mapper202::new,
    203 => Mapper203::new,
    204 => Mapper204::new,
    205 => Mapper205::new,
    206 => Namco118Mapper::new,
    207 => TaitoX1005_207Mapper::new,
    208 => Mapper208::new,
    209 => JyCompanyMapper::new_standard,
    210 => Mapper210::new,
    211 => Mapper211::new,
    212 => Mapper212::new,
    213 => Mapper213::new,
    214 => Mapper214::new,
    215 => Mapper215::new,
    216 => Mapper216::new,
    217 => Mapper217::new,
    218 => Mapper218::new,
    219 => Mapper219::new,
    // 220: FCEUX debug mapper — not real hardware, never implement.
    221 => Mapper221::new,
    222 => Mapper222::new,
    223 => Mapper223::new,
    224 => Mapper224::new,
    225 => Mapper225::new,
    226 => Mapper226::new,
    227 => Mapper227::new,
    228 => Mapper228::new,
    229 => Mapper229::new,
    230 => Mapper230::new,
    231 => Mapper231::new,
    232 => Mapper232::new,
    233 => Mapper233::new,
    234 => Mapper234::new,
    235 => Mapper235::new,
    236 => Mapper236::new,
    237 => Mapper237::new,
    238 => Mapper238::new,
    // 239: Unknown. No documentation.
    240 => Mapper240::new,
    241 => Mapper241::new,
    242 => Mapper242::new,
    243 => Mapper243::new,
    244 => Mapper244::new,
    245 => Mapper245::new,
    246 => Mapper246::new,
    // 247: Unknown. No documentation.
    248 => Mapper115::new,
    249 => Mapper249::new,
    250 => Mapper250::new,
    251 => Mapper251::new,
    252 => Mapper252::new,
    253 => Mapper253::new,
    254 => Mapper254::new,
    255 => Mapper255::new,
    256 => Mapper256::new,
    257 => Mapper257::new,
    // 258: Tentatively reserved by FCEUX for UNIF MAPR 158B hardware — no proper iNES/NES 2.0 documentation.
    259 => Mapper259::new,
    260 => Mapper260::new,
    261 => Mapper261::new,
    262 => Mapper262::new,
    263 => Mapper263::new,
    264 => Mapper264::new,
    265 => Mapper265::new,
    266 => Mapper266::new,
    267 => Mapper267::new,
    268 => Mapper268::new,
    269 => Mapper269::new,
    270 => Mapper270::new,
    271 => Mapper271::new,
    // 272: No doc. Mapper 272 is used for a bootleg implementation of 悪魔城 Special: ぼくDracula君 (Akumajō Special: Boku Dracula-kun).
    // 273: No doc. Mapper 273 is used for a bootleg version of Gremlins 2: 新種誕生.
    274 => Mapper274::new,
    // 275: Mapper 275 has been assigned by zxbdragon for Nestopia Plus! for unknown games.
    // 276: Mapper 276 has been assigned by zxbdragon for Nestopia Plus! for unknown games.
    // 277: Mapper 276 has been assigned by zxbdragon for Nestopia Plus! for unknown games.
    // 278: Mapper 276 has been assigned by zxbdragon for Nestopia Plus! for unknown games.
    // 279: Mapper 279 has been assigned by zxbdragon for Nestopia Plus! for the UNIF MAPR BMC-PC2-P3127-01, used by 30-in-1 Video Game.
    // 280: Mapper 276 has been assigned by zxbdragon for Nestopia Plus! for unknown games.
    281 => Mapper281::new,
    282 => Mapper282::new,
    283 => Mapper283::new,
    284 => Mapper284::new,
    285 => Mapper285::new,
    286 => Mapper286::new,
    287 => Mapper287::new,
    288 => Mapper288::new,
    289 => Mapper289::new,
    290 => Mapper290::new,
    291 => Mapper291::new,
    292 => Mapper292::new,
    293 => Mapper293::new,
    294 => Mapper294::new,
    295 => Mapper295::new,
    296 => Mapper296::new,
    297 => Mapper297::new,
    298 => Mapper298::new,
    299 => Mapper299::new,
    300 => Mapper300::new,
    301 => Mapper301::new,
    302 => Mapper302::new,
    303 => Mapper303::new,
    304 => Mapper304::new,
    305 => Mapper305::new,
    306 => Mapper306::new,
    307 => Mapper307::new,
    308 => Mapper308::new,
    309 => Mapper309::new,
    310 => Mapper310::new,
    311 => Mapper311::new,
    312 => Mapper312::new,
    313 => Mapper313::new,
    314 => Mapper314::new,
    315 => Mapper315::new,
    // 316: Mapper 316 has been assigned by zxbdragon for Nestopia Plus! for the game Dragon Ball Fighter 2-in-1.
    // 317: Mapper 317 has been assigned by zxbdragon for Nestopia Plus! for the UNIF MAPR 'BMC-810344-C.
    // 318: Mapper 318 has been assigned by zxbdragon for Nestopia Plus! for the UNIF MAPR BTL-UT-1245A (submapper 0) and the UNIF MAPR BTL-BJ-40 (submapper 1).
    319 => Mapper319::new,
    320 => Mapper320::new,
    321 => Mapper321::new,
    322 => Mapper322::new,
    323 => Mapper323::new,
    324 => Mapper324::new,
    325 => Mapper325::new,
    326 => Mapper326::new,
    327 => Mapper327::new,
    328 => Mapper328::new,
    329 => Mapper329::new,
    330 => Mapper330::new,
    331 => Mapper331::new,
    332 => Mapper332::new,
    333 => Mapper333::new,
    334 => Mapper334::new,
    335 => Mapper335::new,
    336 => Mapper336::new,
    337 => Mapper337::new,
    338 => Mapper338::new,
    339 => Mapper339::new,
    340 => Mapper340::new,
    341 => Mapper341::new,
    342 => Mapper342::new,
    343 => Mapper60::new,
    344 => Mapper344::new,
    345 => Mapper345::new,
    346 => Mapper346::new,
    347 => Mapper347::new,
    348 => Mapper348::new,
    349 => Mapper349::new,
    350 => Mapper350::new,
}

/// List of supported iNES mapper IDs handled by the factory, emitted by `mapper_registry!`.
#[cfg(test)]
pub fn supported_mappers() -> &'static [u16] {
    REGISTERED_MAPPERS
}

/// Create a mapper instance based on mapper metadata.
pub fn create_mapper(metadata: MapperContext) -> io::Result<Box<dyn Mapper>> {
    let mapper_number = metadata.mapper;
    create_registry_mapper(metadata).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            format!("Mapper {} not implemented", mapper_number),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cartridge::NametableLayout;

    #[test]
    fn supported_mappers_lists_exactly_the_ids_create_mapper_accepts() {
        // NES 2.0 mapper numbers are 12 bits wide, so 0..4096 is every id a header can name.
        let supported = supported_mappers();
        for id in 0..4096u16 {
            let metadata = MapperContext::new_for_test(
                id,
                vec![0u8; 32 * 1024],
                vec![0u8; 8 * 1024],
                NametableLayout::Horizontal,
            );
            assert_eq!(
                create_mapper(metadata).is_ok(),
                supported.contains(&id),
                "Mapper {} is accepted by create_mapper iff supported_mappers() lists it",
                id
            );
        }
    }

    /// The CPU bus reads cartridge space through `read_prg_open_bus`, while most mapper unit
    /// tests read through `read_prg`. An override that sends $8000-$FFFF to an inner mapper
    /// skips the banking `read_prg` applies, and the `read_prg` tests still pass: mappers 199,
    /// 121 and 292 each shipped that way. For every registered mapper, after each of a run of
    /// pseudo-random register writes, every PRG-ROM byte the bus drives (one that does not
    /// follow the open-bus value) must be the byte `read_prg` returns. A byte the bus drives
    /// only partly (some bits from open bus) is skipped whole, so a wrong bank in its driven
    /// bits would go unseen; no mapper answers PRG-ROM that way today.
    #[test]
    fn bus_read_of_prg_rom_agrees_with_read_prg_for_every_mapper() {
        const PROBES: [u16; 8] = [
            0x8000, 0x9FFF, 0xA000, 0xBFFF, 0xC000, 0xDFFF, 0xE000, 0xFFFC,
        ];
        let mut violations = Vec::new();
        for &id in supported_mappers() {
            let outcome = std::panic::catch_unwind(|| {
                // Every 1 KiB bank and every offset in it holds a different byte pattern, so
                // a read through the wrong bank shows.
                let prg: Vec<u8> = (0..512 * 1024usize)
                    .map(|i| ((i >> 10) as u8).wrapping_mul(31) ^ (i as u8))
                    .collect();
                let chr = vec![0u8; 256 * 1024];
                let mut mapper = create_mapper(MapperContext::new_for_test(
                    id,
                    prg,
                    chr,
                    NametableLayout::Vertical,
                ))
                .expect("every id in supported_mappers() is accepted by create_mapper");
                let mut seed: u32 = 0x1234_5678 ^ u32::from(id);
                let mut next = || {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed
                };
                for step in 0..200 {
                    let addr = 0x4020 + (next() % (0x1_0000 - 0x4020)) as u16;
                    let value = next() as u8;
                    mapper.write_prg(addr, value);
                    for probe in PROBES {
                        let low = mapper.read_prg_open_bus(probe, 0x00);
                        let high = mapper.read_prg_open_bus(probe, 0xFF);
                        if low != high {
                            continue; // open bus, wholly or in part
                        }
                        let direct = mapper.read_prg(probe);
                        if direct != low {
                            return Some(format!(
                                "mapper {id}: after write {step} (${addr:04X} <- ${value:02X}) \
                                 the bus reads ${probe:04X} as ${low:02X}, read_prg as ${direct:02X}"
                            ));
                        }
                    }
                }
                None
            });
            match outcome {
                Ok(None) => {}
                Ok(Some(violation)) => violations.push(violation),
                Err(payload) => {
                    let message = payload
                        .downcast_ref::<&str>()
                        .map(|m| m.to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "non-string payload".to_string());
                    violations.push(format!("mapper {id}: panicked: {message}"));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "the CPU bus and read_prg disagree on PRG-ROM:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn test_supported_mappers_contains_common_ids() {
        let supported = supported_mappers();
        assert!(supported.contains(&0));
        assert!(supported.contains(&1));
        assert!(supported.contains(&2));
        assert!(supported.contains(&3));
        assert!(supported.contains(&4));
        assert!(supported.contains(&5));
        assert!(supported.contains(&7));
        assert!(supported.contains(&8));
        assert!(supported.contains(&95));
    }

    #[test]
    fn create_mapper_accepts_mapper_95() {
        let prg_rom = vec![0u8; 8 * 1024 * 8];
        let chr_rom = vec![0u8; 1024 * 16];
        let metadata = MapperContext::new_for_test(95, prg_rom, chr_rom, NametableLayout::Vertical);

        let mapper = create_mapper(metadata).expect("Mapper 95 should be implemented");
        assert!(!mapper.capabilities().has_irq);
        assert!(mapper.capabilities().has_chr_banking);
    }

    #[test]
    fn create_mapper_uses_metadata_for_mmc5_prg_ram_size() {
        let prg_rom = vec![0u8; 8 * 1024 * 4];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata = MapperContext {
            prg_ram_banks_8k: 2,
            ..MapperContext::new_for_test(5, prg_rom, chr_rom, NametableLayout::Horizontal)
        };

        let mapper = create_mapper(metadata).expect("MMC5 mapper should be created");
        assert_eq!(mapper.wram_size(), 16 * 1024);
    }

    #[test]
    fn create_mapper_accepts_mapper_8_as_mapper_6_alias() {
        // Given mapper 8 metadata (iNES synonym for mapper 6 submapper 4)
        // and PRG-ROM where each 16 KiB bank returns its own index byte.
        let prg_rom = (0u8..16)
            .flat_map(|bank| std::iter::repeat_n(bank, 16 * 1024))
            .collect();
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(8, prg_rom, chr_rom, NametableLayout::Horizontal);

        // When creating a mapper instance
        let mut mapper =
            create_mapper(metadata).expect("Mapper 8 should be created as mapper 6 alias");

        // and selecting 32 KiB PRG bank 1 using bits 5-4 (mode 4 behavior)
        mapper.write_prg(0x8000, 0x10);

        // Then mapper 8 follows mapper 6 submapper 4 PRG behavior:
        // lower half -> 16 KiB bank 2, upper half -> 16 KiB bank 3.
        assert_eq!(mapper.read_prg(0x8000), 2);
        assert_eq!(mapper.read_prg(0xC000), 3);

        // Then mapper 6-specific capabilities are available
        let caps = mapper.capabilities();
        assert!(caps.has_irq);
        assert!(caps.has_chr_banking);
        assert!(caps.trainer_jsr);
    }

    #[test]
    fn mapper_8_reads_chr_rom_banks_in_mode_4() {
        // Given mapper 8 metadata with 4 x 8 KiB CHR-ROM banks.
        let prg_rom = vec![0u8; 32 * 1024];
        let chr_rom = (0u8..4)
            .flat_map(|bank| std::iter::repeat_n(0x10 + bank, 8 * 1024))
            .collect();
        let metadata =
            MapperContext::new_for_test(8, prg_rom, chr_rom, NametableLayout::Horizontal);

        // When selecting CHR bank 1 through mode 4 latch bits 1-0
        let mut mapper =
            create_mapper(metadata).expect("Mapper 8 should be created as mapper 6 alias");
        mapper.write_prg(0x8000, 0x01);

        // Then reads come from CHR-ROM bank 1.
        assert_eq!(mapper.read_chr(0x0000), 0x11);
    }

    #[test]
    fn create_mapper_accepts_mapper_129_as_mapper_58_alias() {
        let prg_rom = (0u8..8)
            .flat_map(|bank| std::iter::repeat_n(bank, 16 * 1024))
            .collect();
        let chr_rom = (0u8..8)
            .flat_map(|bank| std::iter::repeat_n(0x10 + bank, 8 * 1024))
            .collect();
        let metadata =
            MapperContext::new_for_test(129, prg_rom, chr_rom, NametableLayout::Vertical);

        let mut mapper = create_mapper(metadata)
            .expect("Mapper 129 should be created as mapper 58-compatible alias");

        mapper.write_prg(0x8080, 0);

        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);
    }

    fn write_mmc1_serial_register(mapper: &mut dyn Mapper, register_addr: u16, register_value: u8) {
        for shift in 0..5 {
            mapper.write_prg(register_addr, (register_value >> shift) & 1);
            mapper.cpu_cycle();
            mapper.cpu_cycle();
        }
    }

    #[test]
    fn create_mapper_accepts_mapper_155_as_mmc1a_alias() {
        let prg_rom = vec![0u8; 256 * 1024];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(155, prg_rom, chr_rom, NametableLayout::Horizontal);

        let mut mapper = create_mapper(metadata)
            .expect("Mapper 155 should be created as MMC1A-compatible alias");

        mapper.write_prg(0x6000, 0x12);
        assert_eq!(mapper.read_prg(0x6000), 0x12);

        write_mmc1_serial_register(mapper.as_mut(), 0xE000, 0b1_0000);

        mapper.write_prg(0x6000, 0x34);
        assert_eq!(mapper.read_prg(0x6000), 0x34);
    }

    #[test]
    fn create_mapper_accepts_mapper_100_as_mmc3_compatible() {
        let prg_rom = vec![0u8; 8 * 1024 * 48];
        let chr_rom = vec![0u8; 1024 * 96];
        let metadata =
            MapperContext::new_for_test(100, prg_rom, chr_rom, NametableLayout::Horizontal);

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 100 should be created");
    }

    #[test]
    fn mapper_100_matches_mmc3_bank_mirroring_and_irq_capabilities() {
        let prg_rom = (0u8..48)
            .flat_map(|bank| std::iter::repeat_n(bank, 8 * 1024))
            .collect();
        let chr_rom = (0u8..96)
            .flat_map(|bank| std::iter::repeat_n(bank, 1024))
            .collect();
        let mut mapper = create_mapper(MapperContext::new_for_test(
            100,
            prg_rom,
            chr_rom,
            NametableLayout::Horizontal,
        ))
        .expect("Mapper 100 should be created");

        mapper.write_prg(0x8000, 0x06);
        mapper.write_prg(0x8001, 5);
        assert_eq!(mapper.read_prg(0x8000), 5);

        mapper.write_prg(0xA000, 0);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
        mapper.write_prg(0xA000, 1);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);

        let caps = mapper.capabilities();
        assert!(caps.has_irq);
        assert!(!caps.has_expansion_audio);
    }

    #[test]
    fn supported_mappers_includes_mapper_100() {
        assert!(supported_mappers().contains(&100));
    }

    #[test]
    fn create_mapper_accepts_mapper_106() {
        let prg_rom = vec![0u8; 8 * 1024 * 48];
        let chr_rom = vec![0u8; 1024 * 64];
        let metadata =
            MapperContext::new_for_test(106, prg_rom, chr_rom, NametableLayout::Horizontal);

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 106 should be created");
    }

    #[test]
    fn mapper_106_switches_prg_chr_and_reports_irq_without_expansion_audio() {
        let prg_rom = (0u8..48)
            .flat_map(|bank| std::iter::repeat_n(bank, 8 * 1024))
            .collect();
        let chr_rom = (0u8..64)
            .flat_map(|bank| std::iter::repeat_n(bank, 1024))
            .collect();
        let mut mapper = create_mapper(MapperContext::new_for_test(
            106,
            prg_rom,
            chr_rom,
            NametableLayout::Vertical,
        ))
        .expect("Mapper 106 should be created");

        mapper.write_prg(0x8008, 0x03);
        mapper.write_prg(0x8009, 0x05);
        assert_eq!(mapper.read_prg(0x8000), 0x13);
        assert_eq!(mapper.read_prg(0xA000), 0x05);

        mapper.write_prg(0x8000, 0x02);
        mapper.write_prg(0x8001, 0x04);
        assert_eq!(mapper.read_chr(0x0000), 0x02);
        assert_eq!(mapper.read_chr(0x0400), 0x05);

        let caps = mapper.capabilities();
        assert!(caps.has_irq);
        assert!(!caps.has_expansion_audio);
    }

    #[test]
    fn supported_mappers_includes_mapper_106() {
        assert!(supported_mappers().contains(&106));
    }

    #[test]
    fn create_mapper_accepts_mapper_102() {
        let prg_rom = vec![0u8; 32 * 1024];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(102, prg_rom, chr_rom, NametableLayout::Horizontal);

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 102 should be created");
    }

    #[test]
    fn supported_mappers_includes_mapper_102() {
        assert!(supported_mappers().contains(&102));
    }

    #[test]
    fn create_mapper_accepts_mapper_122() {
        let metadata = MapperContext::new_for_test(
            122,
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024 * 4],
            NametableLayout::Horizontal,
        );
        let result = create_mapper(metadata);
        assert!(result.is_ok(), "Mapper 122 should be created");
    }

    #[test]
    fn supported_mappers_includes_mapper_122() {
        assert!(supported_mappers().contains(&122));
    }

    #[test]
    fn create_mapper_accepts_mapper_124() {
        let metadata = MapperContext::new_for_test(
            124,
            vec![0u8; 64 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Horizontal,
        );
        let result = create_mapper(metadata);
        assert!(result.is_ok(), "Mapper 124 should be created");
    }

    #[test]
    fn supported_mappers_includes_mapper_124() {
        assert!(supported_mappers().contains(&124));
    }

    #[test]
    fn create_mapper_accepts_mapper_218() {
        let metadata = MapperContext::new_for_test(
            218,
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Vertical,
        );
        let result = create_mapper(metadata);
        assert!(result.is_ok(), "Mapper 218 should be created");
    }

    #[test]
    fn supported_mappers_includes_mapper_218() {
        assert!(supported_mappers().contains(&218));
    }

    #[test]
    fn mapper_102_behaves_as_nrom() {
        let mut prg_rom = vec![0; 16 * 1024];
        prg_rom[0x0000] = 0x12;
        prg_rom[0x3FFF] = 0x34;
        let mut mapper = create_mapper(MapperContext::new_for_test(
            102,
            prg_rom,
            vec![0x5A; 8 * 1024],
            NametableLayout::Vertical,
        ))
        .expect("Mapper 102 should be created");

        mapper.write_prg(0x8000, 0xFF);

        assert_eq!(mapper.read_prg(0x8000), 0x12);
        assert_eq!(mapper.read_prg(0xBFFF), 0x34);
        assert_eq!(mapper.read_prg(0xC000), 0x12);
        assert_eq!(mapper.read_prg(0xFFFF), 0x34);
        assert_eq!(mapper.read_chr(0x0000), 0x5A);
    }

    #[test]
    fn create_mapper_accepts_mapper_105_nes_event() {
        let prg_rom = vec![0u8; 16 * 1024 * 16];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(105, prg_rom, chr_rom, NametableLayout::Horizontal);

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 105 should be created");
    }

    #[test]
    fn create_mapper_accepts_mapper_344_gn26() {
        let metadata = MapperContext::new_for_test(
            344,
            vec![0u8; 256 * 1024],
            vec![0u8; 128 * 1024],
            NametableLayout::Vertical,
        );

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 344 (GN-26) should be created");
    }

    #[test]
    fn create_mapper_accepts_mapper_340_k3036() {
        let metadata = MapperContext::new_for_test(
            340,
            vec![0u8; 16 * 1024 * 32],
            vec![0u8; 8 * 1024],
            NametableLayout::Vertical,
        );

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 340 (BMC-K-3036) should be created");
    }

    #[test]
    fn create_mapper_accepts_mapper_339_k3006() {
        let metadata = MapperContext::new_for_test(
            339,
            vec![0u8; 16 * 1024 * 32],
            vec![0u8; 8 * 1024],
            NametableLayout::Vertical,
        );

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 339 (BMC-K-3006) should be created");
    }

    #[test]
    fn supported_mappers_includes_mapper_339() {
        let supported = supported_mappers();
        assert!(supported.contains(&339));
    }

    #[test]
    fn mapper_340_supports_unrom_and_nrom128_modes_and_address_mirroring_latch() {
        let prg_rom = (0u8..32)
            .flat_map(|bank| std::iter::repeat_n(bank, 16 * 1024))
            .collect();
        let metadata = MapperContext::new_for_test(340, prg_rom, vec![], NametableLayout::Vertical);
        let mut mapper = create_mapper(metadata).expect("Mapper 340 should be created");

        mapper.write_prg(0x8000, 0x02);
        assert_eq!(mapper.read_prg(0x8000), 2);
        assert_eq!(mapper.read_prg(0xC000), 7);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);

        mapper.write_prg(0x8025, 0x00);
        assert_eq!(mapper.read_prg(0x8000), 5);
        assert_eq!(mapper.read_prg(0xC000), 5);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Horizontal);

        mapper.write_prg(0x8040, 0x00);
        assert_eq!(mapper.read_prg(0x8000), 0);
        assert_eq!(mapper.read_prg(0xC000), 7);
        assert_eq!(mapper.get_mirroring(), NametableLayout::Vertical);
    }

    #[test]
    fn create_mapper_accepts_mapper_341_tj03() {
        let metadata = MapperContext::new_for_test(
            341,
            vec![0u8; 16 * 1024 * 8],
            vec![0u8; 8 * 1024 * 8],
            NametableLayout::Vertical,
        );

        let result = create_mapper(metadata);
        assert!(result.is_ok(), "Mapper 341 (BMC-TJ-03) should be created");
    }

    #[test]
    fn mapper_341_reports_no_irq_and_no_expansion_audio() {
        let metadata = MapperContext::new_for_test(
            341,
            vec![0u8; 16 * 1024 * 8],
            vec![0u8; 8 * 1024 * 8],
            NametableLayout::Vertical,
        );
        let mapper = create_mapper(metadata).expect("Mapper 341 should be created");
        let caps = mapper.capabilities();

        assert!(!caps.has_irq);
        assert!(!caps.has_expansion_audio);
        assert_eq!(caps.prg_bank_size_kb, 16);
        assert_eq!(caps.chr_bank_size_kb, 8);
    }

    #[test]
    fn create_mapper_accepts_mapper_342_coolgirl() {
        let metadata = MapperContext::new_for_test(
            342,
            vec![0u8; 256 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Vertical,
        );

        let result = create_mapper(metadata);

        assert!(result.is_ok(), "Mapper 342 (COOLGIRL) should be created");
    }

    #[test]
    fn test_ppu_address_changed_default_is_noop() {
        // Test that simple mappers can use the default no-op implementation
        let prg_rom = vec![0u8; 32 * 1024];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(0, prg_rom, chr_rom, NametableLayout::Horizontal);

        let mut mapper = create_mapper(metadata).expect("NROM mapper should be created");

        // Call ppu_address_changed - should be a no-op and not panic
        mapper.ppu_address_changed(0x0000);
        mapper.ppu_address_changed(0x1000);
        mapper.ppu_address_changed(0x1FFF);
    }

    // --- MapperCapabilities tests ---

    #[test]
    fn mapper_130_is_alias_for_mapper_331() {
        // Mapper 130 is an alternative assignment for the behavior of iNES Mapper 331.
        let m = make_mapper(130);
        assert_eq!(m.mapper_number(), 331);
    }

    #[test]
    fn mapper_131_is_alias_for_mapper_205() {
        // Mapper 131 is an alternative assignment for the behavior of iNES Mapper 205.
        let m = make_mapper(131);
        assert_eq!(m.mapper_number(), 205);
    }

    #[test]
    fn create_mapper_accepts_mapper_160_as_mapper_90_alias() {
        // Mapper 160 is an alias of mapper 090 (J.Y. Company). NESdev notes mapper 090 fully covers it.
        let m = make_mapper(160);
        assert_eq!(m.mapper_number(), 160);
    }

    #[test]
    fn create_mapper_accepts_mapper_161_as_mmc1_alias() {
        // Mapper 161 was misassigned to 'Hanjuku Hero' before MMC1 behavior was understood. Alias of mapper 001.
        let m = make_mapper(161);
        assert_eq!(m.mapper_number(), 161);
    }

    #[test]
    fn create_mapper_accepts_mapper_169_as_mapper_15_alias() {
        // Mapper 169 was misassigned to 'Contra 168-in-1'; the correct mapper is 015.
        let m = make_mapper(169);
        assert_eq!(m.mapper_number(), 169);
    }

    #[test]
    fn create_mapper_accepts_mapper_182_as_mapper_114_alias() {
        // Mapper 182 NESdev page actually documents mapper 114 hardware. Reports mapper 114.
        let m = make_mapper(182);
        assert_eq!(m.mapper_number(), 114);
    }

    #[test]
    fn create_mapper_accepts_mapper_248_as_mapper_115_alias() {
        // Mapper 248 was misassigned; NESdev notes mapper 115 handles these ROMs. Reports mapper 115.
        let m = make_mapper(248);
        assert_eq!(m.mapper_number(), 115);
    }

    fn make_mapper(id: u16) -> Box<dyn Mapper> {
        let prg_size = 32 * 1024; // Use 32KB PRG-ROM for these tests (MMC5 and others)
        let prg_rom = vec![0u8; prg_size];
        let chr_rom = vec![0u8; 8 * 1024];
        let metadata =
            MapperContext::new_for_test(id, prg_rom, chr_rom, NametableLayout::Horizontal);
        create_mapper(metadata).unwrap_or_else(|_| panic!("Mapper {} should be created", id))
    }

    // Capability: has_irq

    #[test]
    fn nrom_reports_no_irq() {
        assert!(!make_mapper(0).capabilities().has_irq);
    }

    #[test]
    fn mmc3_reports_irq_capability() {
        assert!(make_mapper(4).capabilities().has_irq);
    }

    #[test]
    fn mmc5_reports_irq_capability() {
        assert!(make_mapper(5).capabilities().has_irq);
    }

    #[test]
    fn sunsoft_fme7_reports_irq_capability() {
        assert!(make_mapper(69).capabilities().has_irq);
    }

    // Capability: has_chr_banking

    #[test]
    fn nrom_reports_no_chr_banking() {
        assert!(!make_mapper(0).capabilities().has_chr_banking);
    }

    #[test]
    fn mmc1_reports_chr_banking() {
        assert!(make_mapper(1).capabilities().has_chr_banking);
    }

    #[test]
    fn mmc3_reports_chr_banking() {
        assert!(make_mapper(4).capabilities().has_chr_banking);
    }

    // Capability: has_dynamic_mirroring

    #[test]
    fn nrom_reports_no_dynamic_mirroring() {
        assert!(!make_mapper(0).capabilities().has_dynamic_mirroring);
    }

    #[test]
    fn mmc1_reports_dynamic_mirroring() {
        assert!(make_mapper(1).capabilities().has_dynamic_mirroring);
    }

    #[test]
    fn axrom_reports_dynamic_mirroring() {
        assert!(make_mapper(7).capabilities().has_dynamic_mirroring);
    }

    // Capability: has_expansion_audio

    #[test]
    fn nrom_reports_no_expansion_audio() {
        assert!(!make_mapper(0).capabilities().has_expansion_audio);
    }

    #[test]
    fn mmc5_reports_expansion_audio() {
        assert!(make_mapper(5).capabilities().has_expansion_audio);
    }

    #[test]
    fn vrc6_reports_expansion_audio() {
        assert!(make_mapper(24).capabilities().has_expansion_audio);
    }

    #[test]
    fn namco163_reports_expansion_audio() {
        assert!(make_mapper(19).capabilities().has_expansion_audio);
    }

    // Capability: max_prg_ram_kb

    #[test]
    fn capability_prg_ram_follows_the_header_rule() {
        // Mappers that size PRG-RAM from the header report what header_prg_ram_kb() gives:
        // nothing when the header leaves the size unspecified, the header size otherwise.
        // 34 is built as BNROM (submapper 2); NINA-001 fixes its own 8 KiB.
        for id in [16u16, 18, 28, 30, 31, 34, 35] {
            let ctx = || {
                let chr = if id == 34 {
                    vec![]
                } else {
                    vec![0u8; 8 * 1024]
                };
                MapperContext::new_for_test(
                    id,
                    vec![0u8; 32 * 1024],
                    chr,
                    NametableLayout::Horizontal,
                )
                .with_submapper(if id == 34 { 2 } else { 0 })
            };
            let unspecified = create_mapper(ctx().with_unspecified_prg_ram_size())
                .unwrap_or_else(|_| panic!("mapper {id}"));
            assert_eq!(
                unspecified.capabilities().max_prg_ram_kb,
                0,
                "mapper {id} with an unspecified header size"
            );
            let specified = create_mapper(ctx()).unwrap_or_else(|_| panic!("mapper {id}"));
            assert_eq!(
                specified.capabilities().max_prg_ram_kb,
                8,
                "mapper {id} with 8 KiB in the header"
            );
        }
    }

    #[test]
    fn mmc1_reports_8kb_prg_ram() {
        assert_eq!(make_mapper(1).capabilities().max_prg_ram_kb, 8);
    }

    #[test]
    fn mmc5_reports_64kb_prg_ram() {
        assert_eq!(make_mapper(5).capabilities().max_prg_ram_kb, 64);
    }

    // Capability: prg_bank_size_kb

    #[test]
    fn nrom_reports_32kb_prg_bank_size() {
        assert_eq!(make_mapper(0).capabilities().prg_bank_size_kb, 32);
    }

    #[test]
    fn mmc3_reports_8kb_prg_bank_size() {
        assert_eq!(make_mapper(4).capabilities().prg_bank_size_kb, 8);
    }

    #[test]
    fn uxrom_reports_16kb_prg_bank_size() {
        assert_eq!(make_mapper(2).capabilities().prg_bank_size_kb, 16);
    }

    // Capability: chr_bank_size_kb

    #[test]
    fn nrom_reports_8kb_chr_bank_size() {
        assert_eq!(make_mapper(0).capabilities().chr_bank_size_kb, 8);
    }

    #[test]
    fn mmc3_reports_1kb_chr_bank_size() {
        assert_eq!(make_mapper(4).capabilities().chr_bank_size_kb, 1);
    }

    #[test]
    fn mmc1_reports_4kb_chr_bank_size() {
        assert_eq!(make_mapper(1).capabilities().chr_bank_size_kb, 4);
    }

    // Cross-cutting: all mappers return valid capabilities

    #[test]
    fn all_supported_mappers_return_capabilities() {
        for &id in supported_mappers() {
            let mapper = make_mapper(id);
            let caps = mapper.capabilities();
            // Verify the capabilities struct is populated (no panics)
            let _ = format!("{:?}", caps);
        }
    }

    // Conditional test execution: skip tests for mappers without IRQ

    #[test]
    fn irq_capable_mappers_report_irq_pending_false_initially() {
        for &id in supported_mappers() {
            let mapper = make_mapper(id);
            if mapper.capabilities().has_irq {
                assert!(
                    !mapper.irq_pending(),
                    "Mapper {} should not have IRQ pending initially",
                    id
                );
            }
        }
    }

    #[test]
    fn expansion_audio_mappers_return_silent_initially() {
        for &id in supported_mappers() {
            let mapper = make_mapper(id);
            if mapper.capabilities().has_expansion_audio {
                assert_eq!(
                    mapper.expansion_audio_sample(),
                    0.0,
                    "Mapper {} with expansion audio should be silent initially",
                    id
                );
            }
        }
    }

    #[test]
    fn prg_ram_capable_mappers_report_nonzero_wram_size() {
        for &id in supported_mappers() {
            let mapper = make_mapper(id);
            let caps = mapper.capabilities();
            if caps.max_prg_ram_kb > 0 {
                assert!(
                    mapper.wram_size() > 0,
                    "Mapper {} reports {}KB PRG-RAM capability but wram_size() is 0",
                    id,
                    caps.max_prg_ram_kb
                );
            }
        }
    }

    // --- Acceptance tests for composable mapper traits ---

    fn assert_core_contract<T: Mapper>(mapper: &mut T) {
        let _ = mapper.read_prg(0x8000);
        mapper.write_prg(0x8000, 0x12);
        let _ = mapper.read_chr(0x0000);
        mapper.write_chr(0x0000, 0x34);
        let _ = mapper.get_mirroring();
    }

    fn assert_irq_contract<T: Mapper>(mapper: &mut T) {
        mapper.cpu_cycle();
        let _ = mapper.irq_pending();
    }

    fn assert_ppu_extension_contract<T: Mapper>(mapper: &mut T) {
        mapper.ppu_address_changed(0x1000);
        mapper.ppu_scanline(42, true);
    }

    fn assert_audio_contract<T: Mapper>(mapper: &mut T) {
        let _ = mapper.expansion_audio_sample();
    }

    fn assert_state_contract<T: Mapper>(mapper: &mut T) {
        let wram = mapper.wram_snapshot();
        mapper.load_wram_snapshot(&wram);
        let prg = mapper.prg_ram_snapshot();
        mapper.restore_prg_ram(&prg);
        let chr = mapper.chr_ram_snapshot();
        mapper.restore_chr_ram(&chr);
        let registers = mapper.registers_snapshot();
        mapper.restore_registers(&registers);
    }

    fn assert_composable_contract<T: Mapper>(mapper: &mut T) {
        let _ = mapper.wram_size();
        let _ = mapper.prg_ram_snapshot();
    }

    #[test]
    fn an_mmc3_based_board_battery_saves_the_mmc3_prg_ram() {
        // Mapper 176 delegates to an MMC3 without overriding the WRAM snapshot; before nr-5q9j
        // the trait default read the empty `BaseMapper` RAM, so no battery save was written.
        let mut mapper = make_mapper(176);
        mapper.write_prg(0x6000, 0x42);
        let save = mapper.wram_snapshot();
        assert_eq!(save.first(), Some(&0x42));

        let mut reloaded = make_mapper(176);
        reloaded.load_wram_snapshot(&save);
        assert_eq!(reloaded.read_prg(0x6000), 0x42);
    }

    #[test]
    fn nrom_satisfies_core_and_state_traits() {
        let mut mapper = NROMMapper::new(MapperContext::new_for_test(
            0,
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Horizontal,
        ));
        assert_core_contract(&mut mapper);
        assert_state_contract(&mut mapper);
        assert_composable_contract(&mut mapper);
    }

    #[test]
    fn mmc3_satisfies_core_irq_ppu_and_state_traits() {
        let mut mapper = MMC3Mapper::new(MapperContext::new_for_test(
            4,
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Horizontal,
        ));
        assert_core_contract(&mut mapper);
        assert_irq_contract(&mut mapper);
        assert_ppu_extension_contract(&mut mapper);
        assert_state_contract(&mut mapper);
    }

    #[test]
    fn vrc6_satisfies_core_irq_audio_and_state_traits() {
        let mut mapper = VRC6Mapper::new(MapperContext::new_for_test(
            24,
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Horizontal,
        ));
        assert_core_contract(&mut mapper);
        assert_irq_contract(&mut mapper);
        assert_audio_contract(&mut mapper);
        assert_state_contract(&mut mapper);
    }

    // --- NES 2.0 NVRAM allocation tests ---

    #[test]
    fn from_parsed_rom_allocates_prg_ram_from_nvram_when_volatile_absent() {
        use crate::nes::cartridge::ines::{ConsoleType, InesHeader, ParsedRom, TimingMode};

        // Given: NES 2.0 ROM where only NVRAM (battery-backed) is present — no volatile PRG-RAM.
        // This is the S8K holy-mapperel pattern: header byte 10 = 0x70 → volatile=0, NVRAM=8KB.
        let header = InesHeader {
            mapper: 69,
            submapper: 0,
            console_type: ConsoleType::NesFamicom,
            mirroring: NametableLayout::Horizontal,
            has_trainer: false,
            header_version: "2.0",
            battery_backed_prg_ram: true,
            prg_rom_size_bytes: 128 * 1024,
            chr_rom_size_bytes: 64 * 1024,
            prg_ram_size_bytes: None,         // no volatile RAM
            prg_nvram_size_bytes: Some(8192), // 8KB NVRAM (battery-backed)
            chr_ram_size_bytes: None,
            chr_nvram_size_bytes: None,
            timing_mode: TimingMode::Ntsc,
            vs_ppu_type: None,
            vs_hardware_type: None,
            misc_roms: 0,
            default_expansion_device: 0,
        };
        let parsed = ParsedRom {
            header,
            prg_rom: vec![0u8; 128 * 1024],
            chr_rom: vec![0u8; 64 * 1024],
            trainer: None,
            crc32: 0,
            payload_crc32: 0,
        };

        // When: creating MapperContext from the parsed NES 2.0 ROM
        let ctx = MapperContext::from_parsed_rom(&parsed);

        // Then: 1 bank of PRG-RAM should be allocated (from the NVRAM field)
        assert_eq!(
            ctx.prg_ram_banks_8k, 1,
            "NVRAM should count as PRG-RAM banks when volatile RAM is absent"
        );
        assert!(
            ctx.prg_ram_size_specified,
            "prg_ram_size_specified should be true when NVRAM is present"
        );
    }

    #[test]
    fn from_parsed_rom_adds_volatile_and_nvram_when_both_present() {
        use crate::nes::cartridge::ines::{ConsoleType, InesHeader, ParsedRom, TimingMode};

        // Given: a ROM with both volatile RAM (8KB) and NVRAM (16KB)
        let header = InesHeader {
            mapper: 69,
            submapper: 0,
            console_type: ConsoleType::NesFamicom,
            mirroring: NametableLayout::Horizontal,
            has_trainer: false,
            header_version: "2.0",
            battery_backed_prg_ram: true,
            prg_rom_size_bytes: 128 * 1024,
            chr_rom_size_bytes: 64 * 1024,
            prg_ram_size_bytes: Some(8192),    // 8KB volatile
            prg_nvram_size_bytes: Some(16384), // 16KB NVRAM
            chr_ram_size_bytes: None,
            chr_nvram_size_bytes: None,
            timing_mode: TimingMode::Ntsc,
            vs_ppu_type: None,
            vs_hardware_type: None,
            misc_roms: 0,
            default_expansion_device: 0,
        };
        let parsed = ParsedRom {
            header,
            prg_rom: vec![0u8; 128 * 1024],
            chr_rom: vec![0u8; 64 * 1024],
            trainer: None,
            crc32: 0,
            payload_crc32: 0,
        };

        // When: creating MapperContext from the parsed NES 2.0 ROM
        let ctx = MapperContext::from_parsed_rom(&parsed);

        // Then: should allocate both (8KB + 16KB = 24KB = 3 banks), separate chips
        assert_eq!(
            ctx.prg_ram_banks_8k, 3,
            "Should allocate banks for volatile + nvram"
        );
        assert!(
            ctx.prg_ram_size_specified,
            "prg_ram_size_specified should be true when NVRAM is present"
        );
    }

    fn header_ctx() -> MapperContext {
        MapperContext::new_for_test(
            0,
            vec![0; 0x8000],
            vec![0; 0x2000],
            NametableLayout::Horizontal,
        )
    }

    #[test]
    fn header_prg_ram_is_zero_when_header_leaves_size_unspecified() {
        let ctx = header_ctx().with_unspecified_prg_ram_size();
        assert_eq!(ctx.header_prg_ram_banks_8k(), 0);
        assert_eq!(ctx.header_prg_ram_kb(), 0);
    }

    #[test]
    fn header_prg_ram_is_the_header_size_when_specified() {
        let ctx = header_ctx().with_prg_ram_banks(4);
        assert_eq!(ctx.header_prg_ram_banks_8k(), 4);
        assert_eq!(ctx.header_prg_ram_kb(), 32);
        let none = header_ctx().with_prg_ram_banks(0);
        assert_eq!(none.header_prg_ram_banks_8k(), 0);
        assert_eq!(none.header_prg_ram_kb(), 0);
    }

    #[test]
    fn board_prg_ram_ignores_the_header() {
        let mut unspecified = header_ctx().with_unspecified_prg_ram_size();
        unspecified.set_board_prg_ram(1);
        assert_eq!(unspecified.header_prg_ram_banks_8k(), 1);

        let mut larger = header_ctx().with_prg_ram_banks(4);
        larger.set_board_prg_ram(1);
        assert_eq!(larger.header_prg_ram_banks_8k(), 1);

        let mut none = header_ctx().with_prg_ram_banks(2);
        none.set_board_prg_ram(0);
        assert_eq!(none.header_prg_ram_banks_8k(), 0);
    }

    #[test]
    fn clamped_board_prg_ram_uses_the_minimum_when_unspecified_and_clamps_the_header_size() {
        let clamp = |mut ctx: MapperContext| {
            ctx.clamp_board_prg_ram(1..=4);
            ctx.header_prg_ram_banks_8k()
        };
        assert_eq!(clamp(header_ctx().with_unspecified_prg_ram_size()), 1);
        assert_eq!(clamp(header_ctx().with_prg_ram_banks(0)), 1);
        assert_eq!(clamp(header_ctx().with_prg_ram_banks(8)), 4);
        assert_eq!(clamp(header_ctx().with_prg_ram_banks(2)), 2);
    }

    /// VRC2/4, VRC6, VRC7, Namco 163, 254, 347 and Sunsoft-4 each map one unbanked 8 KiB
    /// PRG-RAM window (NESdev), so the header decides between none and 8 KiB (nr-cniu).
    #[test]
    fn self_sizing_mappers_take_prg_ram_from_the_header_up_to_one_8k_window() {
        let wram = |mapper: u16, ctx: fn(MapperContext) -> MapperContext| {
            create_mapper(ctx(MapperContext::new_for_test(
                mapper,
                vec![0u8; 128 * 1024],
                vec![0u8; 8 * 1024],
                NametableLayout::Horizontal,
            )))
            .expect("mapper is supported")
            .wram_size()
        };
        for mapper in [19, 21, 22, 23, 24, 25, 26, 68, 85, 254, 347] {
            assert_eq!(wram(mapper, |c| c), 8192, "mapper {mapper}: header 8 KiB");
            assert_eq!(
                wram(mapper, |c| c.with_prg_ram_banks(2)),
                8192,
                "mapper {mapper}: header 16 KiB, window 8 KiB"
            );
            assert_eq!(
                wram(mapper, |c| c.with_prg_ram_banks(0)),
                0,
                "mapper {mapper}: header none"
            );
            assert_eq!(
                wram(mapper, MapperContext::with_unspecified_prg_ram_size),
                0,
                "mapper {mapper}: header unspecified"
            );
        }
    }

    /// The MMC3-based wrappers size their PRG-RAM from the header, not a fixed 8 KiB
    /// (nr-0pw1): a header with none leaves $6000 without RAM unless the board declares it.
    #[test]
    fn mmc3_wrappers_take_prg_ram_from_the_header() {
        let wram = |mapper: u16, ctx: fn(MapperContext) -> MapperContext| {
            create_mapper(ctx(MapperContext::new_for_test(
                mapper,
                vec![0u8; 512 * 1024],
                vec![0u8; 256 * 1024],
                NametableLayout::Horizontal,
            )))
            .expect("mapper is supported")
            .wram_size()
        };
        for mapper in [12, 14, 44, 74, 118, 119, 195, 245, 249, 250] {
            assert_eq!(
                wram(mapper, |c| c.with_prg_ram_banks(0)),
                0,
                "mapper {mapper}: none"
            );
            assert_eq!(
                wram(mapper, |c| c.with_prg_ram_banks(1)),
                8192,
                "mapper {mapper}: 8 KiB"
            );
        }
    }

    /// With a header that says no PRG-RAM, $6000 is open bus, yet the $A001 gate the
    /// outer-register wrappers (49, 52, 259, 339, 344, 345) test still follows what the
    /// game writes there: the register must not die with the RAM chip (nr-0pw1).
    #[test]
    fn a_header_without_prg_ram_leaves_6000_open_bus_but_the_a001_gate_works() {
        for mapper in [4u16, 12, 44, 49, 52, 74, 118, 119, 195, 259, 339, 344, 345] {
            let mut m = create_mapper(
                MapperContext::new_for_test(
                    mapper,
                    vec![0u8; 512 * 1024],
                    vec![0u8; 256 * 1024],
                    NametableLayout::Horizontal,
                )
                .with_prg_ram_banks(0),
            )
            .expect("mapper is supported");
            m.write_prg(0xA001, 0x80);
            m.write_prg(0x6000, 0x55);
            assert_eq!(
                m.read_prg_open_bus(0x6000, 0x5C),
                0x5C,
                "mapper {mapper}: $6000 without PRG-RAM is open bus"
            );
        }
        let mut mmc3 = crate::nes::cartridge::nintendo::mmc3::MMC3Mapper::new_with_irq_mode(
            vec![0u8; 32 * 1024],
            vec![0u8; 8 * 1024],
            NametableLayout::Horizontal,
            false,
            0,
        );
        mmc3.write_prg(0xA001, 0x80);
        assert!(mmc3.is_prg_ram_enabled() && mmc3.is_prg_ram_writable());
        mmc3.write_prg(0xA001, 0xC0);
        assert!(mmc3.is_prg_ram_enabled() && !mmc3.is_prg_ram_writable());
        mmc3.write_prg(0xA001, 0x00);
        assert!(!mmc3.is_prg_ram_enabled());
    }

    /// The header-sizing rule lives in `MapperContext` (nr-4q3): every PRG-RAM store is
    /// made by `new_prg_ram_store`, the one `PrgRam::new` outside `common.rs`, where the type
    /// lives. A mapper sizing its own store, whatever the size argument is called, skips the
    /// rule and the ROM database's "no PRG-RAM" with it (nr-cniu, nr-cf72).
    #[test]
    fn no_mapper_allocates_prg_ram_outside_the_header_rule() {
        const NEEDLE: &str = concat!("PrgRam", "::new(");
        fn walk(dir: &std::path::Path, offenders: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("cartridge dir is readable") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    walk(&path, offenders);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let at_root = path.parent().is_some_and(|d| d.ends_with("cartridge"));
                    let allowed = match path.file_name().and_then(|n| n.to_str()) {
                        Some("common.rs") if at_root => usize::MAX,
                        Some("mapper.rs") if at_root => 1,
                        _ => 0,
                    };
                    let text = std::fs::read_to_string(&path).expect("source is readable");
                    if text.matches(NEEDLE).count() > allowed {
                        offenders.push(path.display().to_string());
                    }
                }
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/nes/cartridge");
        let mut offenders = Vec::new();
        walk(&dir, &mut offenders);
        assert!(
            offenders.is_empty(),
            "size PRG-RAM with MapperContext::new_prg_ram_store (declare a board's fixed size with set_board_prg_ram), not PrgRam::new: {offenders:?}"
        );
    }

    /// A fixed-size `vec!` store named like PRG-RAM skips the header rule as surely as
    /// `PrgRam::new` does, and the `PrgRam::new` search cannot see it: the 60 MMC3 wrappers
    /// kept 8 KiB that way, and mappers 103 and 125 and the Super Magic Card still did
    /// (nr-0pw1). Size such a store from `header_prg_ram_banks_8k` after declaring the
    /// board's fixed size with `set_board_prg_ram`. A fixed `[0; N]` array store named like
    /// PRG-RAM dodges the rule the same way (nr-lw4w); the ones the hardware really fixes are
    /// in `BOARD_FIXED_RAM`, each with its reason.
    #[test]
    fn no_mapper_holds_a_fixed_size_vec_prg_ram_store() {
        /// Fixed-size RAM the hardware itself fixes, whatever the header says: (file, the
        /// line that holds it, why). Anything else sizes from the header rule.
        const BOARD_FIXED_RAM: &[(&str, &str, &str)] = &[
            (
                "taito_x1005.rs",
                "prg_ram: [0;",
                "NESdev INES_Mapper_080: \"128 bytes of mapper-internal WRAM\" on the X1-005 chip itself",
            ),
            (
                "taito_x1005_207.rs",
                "prg_ram: [0;",
                "NESdev INES_Mapper_080/207: the same X1-005 chip, 128 bytes of mapper-internal WRAM",
            ),
            (
                "fds.rs",
                "work_ram: Box::new([0u8;",
                "the Famicom Disk System RAM adapter carries a fixed 32 KiB of work RAM; no cartridge header exists for a disk",
            ),
            (
                "mapper198.rs",
                "extra_wram: [0;",
                "NESdev INES_Mapper_198: \"an additional non-backed 4 KiB of WRAM at $5000-$5FFF\"; the header sizes only $6000-$7FFF",
            ),
            (
                "mapper198.rs",
                "extra_wram = [0;",
                "reset of the same fixed 4 KiB WRAM at $5000-$5FFF (NESdev INES_Mapper_198)",
            ),
            (
                "mapper329.rs",
                "wram: [0;",
                "NESdev wiki \"UNIF to NES 2.0 Mapping\": `*-EDU2000` is mapper 329.0 with PRG-RAM 32K, so the board carries 32 KiB whatever the header says (the \"NES 2.0 Mapper 329\" page assigns 329 to the Keyboard Transformer and notes EDU2000 was its original use with more than 8 KiB PRG-RAM, giving no exact size; the four 8 KiB pages are behind register bits 7:6)",
            ),
            (
                "mapper307.rs",
                "wram: [0;",
                "NESdev wiki \"NES 2.0 Mapper 307\": \"CPU $6000-$6FFF: 4 KiB fixed PRG-RAM bank #0\" and \"CPU $B000-$BFFF: 4 KiB fixed PRG-RAM bank #1\", i.e. 8 KiB (also UNIF to NES 2.0 Mapping: `*-KS7037` 307.0, PRG-RAM 8K)",
            ),
        ];
        fn is_fixed_size(expr: &str) -> bool {
            let expr = expr.trim();
            expr.starts_with(|c: char| c.is_ascii_digit())
                || (!expr.is_empty()
                    && expr
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
        }
        fn walk(dir: &std::path::Path, offenders: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("cartridge dir is readable") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    walk(&path, offenders);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source is readable");
                    for (n, line) in text.lines().enumerate() {
                        let lower = line.to_ascii_lowercase();
                        let names_prg_ram = ["prg_ram", "wram", "work_ram", "sram"]
                            .iter()
                            .any(|name| lower.contains(name));
                        let text_line = line.trim_start();
                        if !names_prg_ram
                            || text_line.starts_with("//")
                            || text_line.starts_with('"')
                        {
                            continue;
                        }
                        if let Some(at) = line.find("[0") {
                            let rest = &line[at..];
                            let is_array = !line.contains("vec![0")
                                && rest
                                    .trim_start_matches("[0")
                                    .trim_start_matches("u8")
                                    .starts_with(';');
                            if is_array {
                                let size = rest.split_once(';').map_or("", |(_, s)| s);
                                let size = size.split(']').next().unwrap_or("");
                                let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                                let allowed = BOARD_FIXED_RAM.iter().any(|(f, needle, reason)| {
                                    !reason.is_empty() && *f == file && line.contains(needle)
                                });
                                if (is_fixed_size(size) || size.trim().starts_with("0x"))
                                    && !allowed
                                {
                                    offenders.push(format!("{}:{}", path.display(), n + 1));
                                }
                                continue;
                            }
                        }
                        let Some(at) = line.find("vec![0") else {
                            continue;
                        };
                        let rest = &line[at..];
                        let Some(size) = rest.split_once("; ").map(|(_, s)| s) else {
                            continue;
                        };
                        let size = size.split(']').next().unwrap_or("");
                        let size = size.split(['*', '<', '/']).next().unwrap_or("");
                        if is_fixed_size(size) {
                            offenders.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/nes/cartridge");
        let mut offenders = Vec::new();
        walk(&dir, &mut offenders);
        assert!(
            offenders.is_empty(),
            "size PRG-RAM from MapperContext::header_prg_ram_banks_8k after set_board_prg_ram, not a fixed vec! or [0; N] (hardware-fixed RAM goes in BOARD_FIXED_RAM with its reason): {offenders:?}"
        );
    }

    #[test]
    fn from_parsed_rom_propagates_vs_hardware_type() {
        use crate::nes::cartridge::ines::{ConsoleType, InesHeader, ParsedRom, TimingMode};
        use crate::nes::cartridge::rom_db::VsHardwareType;

        // Given: a VS System ROM with vs_hardware_type=1 (RbiBaseball) in the header
        let header = InesHeader {
            mapper: 99,
            submapper: 0,
            console_type: ConsoleType::VsSystem,
            mirroring: NametableLayout::Horizontal,
            has_trainer: false,
            header_version: "2.0",
            battery_backed_prg_ram: false,
            prg_rom_size_bytes: 32 * 1024,
            chr_rom_size_bytes: 8 * 1024,
            prg_ram_size_bytes: None,
            prg_nvram_size_bytes: None,
            chr_ram_size_bytes: None,
            chr_nvram_size_bytes: None,
            timing_mode: TimingMode::Ntsc,
            vs_ppu_type: Some(0),
            vs_hardware_type: Some(1),
            misc_roms: 0,
            default_expansion_device: 0,
        };
        let parsed = ParsedRom {
            header,
            prg_rom: vec![0u8; 32 * 1024],
            chr_rom: vec![0u8; 8 * 1024],
            trainer: None,
            crc32: 0,
            payload_crc32: 0,
        };

        // When
        let ctx = MapperContext::from_parsed_rom(&parsed);

        // Then: vs_hardware_type should be propagated as a typed enum
        assert_eq!(ctx.vs_hardware_type, Some(VsHardwareType::RbiBaseball));
    }

    #[test]
    fn from_parsed_rom_non_vs_rom_has_no_vs_hardware_type() {
        use crate::nes::cartridge::ines::{ConsoleType, InesHeader, ParsedRom, TimingMode};

        // Given: a standard NES ROM (not VS System)
        let header = InesHeader {
            mapper: 0,
            submapper: 0,
            console_type: ConsoleType::NesFamicom,
            mirroring: NametableLayout::Horizontal,
            has_trainer: false,
            header_version: "1.0",
            battery_backed_prg_ram: false,
            prg_rom_size_bytes: 32 * 1024,
            chr_rom_size_bytes: 8 * 1024,
            prg_ram_size_bytes: None,
            prg_nvram_size_bytes: None,
            chr_ram_size_bytes: None,
            chr_nvram_size_bytes: None,
            timing_mode: TimingMode::Ntsc,
            vs_ppu_type: None,
            vs_hardware_type: None,
            misc_roms: 0,
            default_expansion_device: 0,
        };
        let parsed = ParsedRom {
            header,
            prg_rom: vec![0u8; 32 * 1024],
            chr_rom: vec![0u8; 8 * 1024],
            trainer: None,
            crc32: 0,
            payload_crc32: 0,
        };

        // When
        let ctx = MapperContext::from_parsed_rom(&parsed);

        // Then
        assert_eq!(ctx.vs_hardware_type, None);
    }

    /// Records which of the two routed hooks the default `ppu_bus_address` calls.
    struct HookSpy {
        base: crate::nes::cartridge::BaseMapper,
        calls: Vec<(&'static str, u16)>,
    }

    impl Mapper for HookSpy {
        fn base(&self) -> &crate::nes::cartridge::BaseMapper {
            &self.base
        }

        fn base_mut(&mut self) -> &mut crate::nes::cartridge::BaseMapper {
            &mut self.base
        }

        fn read_prg(&self, _addr: u16) -> u8 {
            0
        }

        fn write_prg(&mut self, _addr: u16, _value: u8) {}

        fn ppu_address_changed(&mut self, addr: u16) {
            self.calls.push(("address_changed", addr));
        }

        fn ppu_nametable_address(&mut self, addr: u16) {
            self.calls.push(("nametable", addr));
        }

        fn get_mirroring(&self) -> NametableLayout {
            NametableLayout::Horizontal
        }
    }

    /// nr-42pa: the PPU sends one bus notification; its default keeps the split the PPU used
    /// to make itself, so a mapper implementing only the two older hooks hears what it did.
    #[test]
    fn test_ppu_bus_address_default_routes_to_the_two_hooks() {
        let ctx = MapperContext::new_for_test(
            0,
            vec![0; 0x8000],
            vec![0; 8192],
            NametableLayout::Horizontal,
        );
        let mut spy = HookSpy {
            base: crate::nes::cartridge::BaseMapper::new(&ctx, MapperCapabilities::default()),
            calls: Vec::new(),
        };

        spy.ppu_bus_address(0x23C1, PpuBusAccess::NametableFetch);
        spy.ppu_bus_address(0x1FF8, PpuBusAccess::PatternFetch);
        spy.ppu_bus_address(0x0123, PpuBusAccess::Ppudata);
        spy.ppu_bus_address(0x3F00, PpuBusAccess::Ppudata);
        spy.ppu_bus_address(0x2400, PpuBusAccess::Idle);

        assert_eq!(
            spy.calls,
            vec![
                ("nametable", 0x23C1),
                ("address_changed", 0x1FF8),
                ("address_changed", 0x0123),
                ("nametable", 0x3F00),
                ("address_changed", 0x2400),
            ]
        );
    }
}
