//! The cartridge image: the three byte orders a ROM dump comes in, and the header at its start.
//!
//! Specification: n64brew `ROM Header` and `PIF-NUS` (the CIC variants). A dump is `.z64` (the
//! cartridge's own big-endian order), `.v64` (each pair of bytes swapped) or `.n64` (each word
//! byte-reversed). The order is read from the first word, never from the file extension, since
//! players rename files.

/// What can be wrong with an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CartridgeError {
    /// Shorter than the 0x1000 bytes a header and its boot code take.
    TooShort(usize),
    /// The first word is none of the three byte orders' signature.
    UnknownByteOrder(u32),
}

impl CartridgeError {
    /// The sentence a player reads when the file can't start.
    pub fn player_message(&self) -> String {
        match *self {
            CartridgeError::TooShort(len) => format!(
                "The file is {}; a Nintendo 64 game is at least 4 KB.",
                crate::platform::file_size::rounded_down(len)
            ),
            CartridgeError::UnknownByteOrder(_) => "No Nintendo 64 game header was found; \
                 the file may be damaged or not a Nintendo 64 game."
                .to_string(),
        }
    }
}

impl std::fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CartridgeError::TooShort(len) => write!(
                f,
                "the image is {len} bytes, shorter than a Nintendo 64 header and its boot code (4096)"
            ),
            CartridgeError::UnknownByteOrder(word) => write!(
                f,
                "the image starts with {word:#010X}, which no Nintendo 64 byte order (.z64, .v64, .n64) does"
            ),
        }
    }
}

impl std::error::Error for CartridgeError {}

/// The boot chip a cartridge carries, told apart by the IPL3 boot code at 0x40..0x1000. It decides
/// the seed and the register state the boot leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cic {
    Nus6101,
    Nus6102,
    Nus6103,
    Nus6105,
    Nus6106,
}

impl Cic {
    /// The IPL3 seed the CIC hands the console (n64brew `PIF-NUS`, "IPL3 Seed").
    pub fn seed(self) -> u8 {
        match self {
            Cic::Nus6101 | Cic::Nus6102 => 0x3F,
            Cic::Nus6103 => 0x78,
            Cic::Nus6105 => 0x91,
            Cic::Nus6106 => 0x85,
        }
    }

    /// What the CIC's IPL3 subtracts from the header's entry point before copying the game there
    /// and jumping (n64brew `ROM Header`).
    pub fn entry_offset(self) -> u32 {
        match self {
            Cic::Nus6103 => 0x10_0000,
            Cic::Nus6106 => 0x20_0000,
            _ => 0,
        }
    }
}

/// The fields of the header (n64brew `ROM Header`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    /// PI domain 1 timing bytes (LAT, PWD, PGS, RLS packed as the first word's low 24 bits).
    pub pi_timing: u32,
    pub clock_rate: u32,
    /// The program counter the boot jumps to (virtual address).
    pub entry: u32,
    pub release: u32,
    pub crc1: u32,
    pub crc2: u32,
    /// The 20-byte title, trailing spaces and NULs removed.
    pub title: String,
    /// Category, two-letter cartridge id, destination (region) code and revision.
    pub category: u8,
    pub cartridge_id: [u8; 2],
    pub region: u8,
    pub version: u8,
}

#[derive(Debug, Clone)]
pub struct Cartridge {
    rom: Vec<u8>,
    header: Header,
    cic: Cic,
    /// Whether the boot code is one of Nintendo's (else homebrew's, taken as a 6102).
    cic_known: bool,
}

impl Cartridge {
    /// The empty slot a deserialized save state has until the console's own cartridge is put
    /// back in it.
    pub(crate) fn absent() -> Self {
        Self {
            rom: Vec::new(),
            header: Header::default(),
            cic: Cic::Nus6102,
            cic_known: false,
        }
    }

    /// Identifies the image, so a save state is only loaded over the game it was made from.
    pub(crate) fn crc32(&self) -> u32 {
        crate::platform::crc32::crc32(&[&self.rom])
    }

    /// Reads an image in any of the three byte orders.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CartridgeError> {
        if bytes.len() < 0x1000 {
            return Err(CartridgeError::TooShort(bytes.len()));
        }
        let first = u32::from_be_bytes(bytes[0..4].try_into().unwrap());
        let mut rom = bytes.to_vec();
        match first {
            0x8037_1240 => {}
            0x3780_4012 => rom
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|p| p.swap(0, 1)),
            0x4012_3780 => rom
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|w| w.reverse()),
            other => return Err(CartridgeError::UnknownByteOrder(other)),
        }
        // A dump whose length is not a multiple of the word size is padded, so word reads stay whole.
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let header = Header::parse(&rom);
        let (cic, cic_known) = match detect_cic(&rom[0x40..0x1000]) {
            Some(cic) => (cic, true),
            None => (Cic::Nus6102, false),
        };
        Ok(Self {
            rom,
            header,
            cic,
            cic_known,
        })
    }

    /// The image in the cartridge's own (big-endian) order.
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// The EEPROM libdragon's `n64tool` declares in the header (cartridge id "ED", the save type in
    /// the high nibble of the last byte: 1 is 4 Kbit, 2 is 16 Kbit), which a game finds by asking the
    /// PIF. Commercial images carry no such declaration.
    pub fn eeprom_size(&self) -> Option<crate::n64::si::EepromSize> {
        use crate::n64::si::EepromSize;
        if self.rom.get(0x3C..0x3E)? != b"ED" {
            return None;
        }
        match self.rom.get(0x3F)? >> 4 {
            1 => Some(EepromSize::Kbit4),
            2 => Some(EepromSize::Kbit16),
            _ => None,
        }
    }

    /// How many bytes of SRAM the cartridge carries: 32 KiB (256 Kbit) when libdragon's header
    /// declares it (save type 3, n64brew `ROM Header`) or the game is one of the commercial titles
    /// known to carry it, else none. Commercial images declare nothing, so they are known by their
    /// game id (category and cartridge id, 0x3B..0x3E), as emulators do.
    pub fn sram_size(&self) -> usize {
        const SIZE: usize = 32 * 1024;
        if self.rom.get(0x3C..0x3E) == Some(b"ED") {
            return if self.rom.get(0x3F).map(|b| b >> 4) == Some(3) {
                SIZE
            } else {
                0
            };
        }
        match self.rom.get(0x3B..0x3E) {
            Some(id) if SRAM_GAME_IDS.iter().any(|known| known[..] == *id) => SIZE,
            _ => 0,
        }
    }

    /// How many bytes of Flash the cartridge carries: 128 KiB (1 Mbit) when libdragon's header
    /// declares it (save type 5, n64brew `ROM Header`) or the game is one of the commercial titles
    /// known to carry it, else none. Known by game id, as `sram_size` is.
    pub fn flash_size(&self) -> usize {
        const SIZE: usize = 128 * 1024;
        if self.rom.get(0x3C..0x3E) == Some(b"ED") {
            return if self.rom.get(0x3F).map(|b| b >> 4) == Some(5) {
                SIZE
            } else {
                0
            };
        }
        match self.rom.get(0x3B..0x3E) {
            Some(id) if FLASH_GAME_IDS.iter().any(|known| known[..] == *id) => SIZE,
            _ => 0,
        }
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn cic(&self) -> Cic {
        self.cic
    }

    /// Whether the boot code is one of Nintendo's IPL3s; a homebrew boot code (libdragon's) is not.
    pub fn has_nintendo_ipl3(&self) -> bool {
        self.cic_known
    }

    /// The same cartridge as if its boot code belonged to `cic` (for tests of the boot).
    pub fn with_cic(mut self, cic: Cic) -> Self {
        self.cic = cic;
        self.cic_known = true;
        self
    }

    /// Whether the region code names a PAL console (the header's destination byte).
    pub fn is_pal(&self) -> bool {
        b"DFIPSUXY".contains(&self.header.region)
    }
}

impl Header {
    fn parse(rom: &[u8]) -> Self {
        let word = |at: usize| u32::from_be_bytes(rom[at..at + 4].try_into().unwrap());
        let title = String::from_utf8_lossy(&rom[0x20..0x34])
            .trim_end_matches(['\0', ' '])
            .to_string();
        Header {
            pi_timing: word(0) & 0x00FF_FFFF,
            clock_rate: word(4),
            entry: word(8),
            release: word(12),
            crc1: word(0x10),
            crc2: word(0x14),
            title,
            category: rom[0x3B],
            cartridge_id: [rom[0x3C], rom[0x3D]],
            region: rom[0x3E],
            version: rom[0x3F],
        }
    }
}

/// The commercial games with a 256 Kbit SRAM, by game id (category letter and two-letter cartridge
/// id). The list is the one ares keeps (`mia/medium/nintendo-64.cpp`, its "32KB SRAM" entries);
/// n64brew has none.
const SRAM_GAME_IDS: &[[u8; 3]] = &[
    *b"NTE", // 1080 Snowboarding
    *b"NVB", // Bass Rush - ECOGEAR PowerWorm Championship (J)
    *b"NB5", // Biohazard 2 (J)
    *b"CFZ", // F-Zero X (J)
    *b"NFZ", // F-Zero X (U + E)
    *b"NSI", // Fushigi no Dungeon: Fuurai no Shiren 2
    *b"NG6", // Ganmare Goemon: Dero Dero Douchuu Obake Tenkomori
    *b"NGP", // Goemon: Mononoke Sugoroku
    *b"NYW", // Harvest Moon 64
    *b"NHY", // Hybrid Heaven (J)
    *b"NIB", // Itoi Shigesato no Bass Tsuri No. 1 Kettei Ban!
    *b"NPS", // Jikkyou J.League 1999: Perfect Striker 2
    *b"NPA", // Jikkyou Powerful Pro Yakyuu 2000
    *b"NP4", // Jikkyou Powerful Pro Yakyuu 4
    *b"NJ5", // Jikkyou Powerful Pro Yakyuu 5
    *b"NP6", // Jikkyou Powerful Pro Yakyuu 6
    *b"NPE", // Jikkyou Powerful Pro Yakyuu Basic Ban 2001
    *b"NJG", // Jinsei Game 64
    *b"CZL", // The Legend of Zelda: Ocarina of Time (J)
    *b"NZL", // The Legend of Zelda: Ocarina of Time (U + E)
    *b"NKG", // Major League Baseball featuring Ken Griffey Jr.
    *b"NMF", // Mario Golf
    *b"NRI", // The New Tetris
    *b"NUT", // Nushi Zuri 64
    *b"NUM", // Nushi Zuri 64: Shiokaze ni Notte
    *b"NOB", // Ogre Battle 64: Person of Lordly Caliber
    *b"CPS", // Pocket Monsters Stadium (J)
    *b"NPM", // Premier Manager 64
    *b"NRE", // Resident Evil 2
    *b"NAL", // Super Smash Bros.
    *b"NT3", // Shin Nihon Pro Wrestling - Toukon Road 2 (J)
    *b"NS4", // Super Robot Taisen 64
    *b"NA2", // Virtual Pro Wrestling 2
    *b"NVP", // Virtual Pro Wrestling 64
    *b"NWL", // Waialae Country Club: True Golf Classics
    *b"NW2", // WCW-nWo Revenge
    *b"NWX", // WWF WrestleMania 2000
];

/// The commercial games with a 1 Mbit Flash, by game id. The list is the one ares keeps
/// (`mia/medium/nintendo-64.cpp`, its "128KB Flash" entries); n64brew has none.
const FLASH_GAME_IDS: &[[u8; 3]] = &[
    *b"NCC", // Command & Conquer
    *b"NCV", // Cubivore
    *b"NDA", // Derby Stallion 64
    *b"NAF", // Doubutsu no Mori
    *b"NJF", // Jet Force Gemini
    *b"NKJ", // Ken Griffey Jr.'s Slugfest
    *b"NZS", // The Legend of Zelda: Majora's Mask
    *b"NM6", // Mega Man 64
    *b"NCK", // NBA Courtside 2 featuring Kobe Bryant
    *b"NMQ", // Paper Mario
    *b"NPN", // Pokemon Puzzle League
    *b"NPF", // Pokemon Snap
    *b"NPO", // Pokemon Stadium
    *b"CP2", // Pocket Monsters Stadium 2 (J)
    *b"NP3", // Pokemon Stadium 2
    *b"NRH", // Rockman Dash - Hagane no Boukenshin (J)
    *b"NSQ", // StarCraft 64
    *b"NT9", // Tigger's Honey Hunt
    *b"NW4", // WWF No Mercy
    *b"NDP", // Dinosaur Planet
];

/// Finds the CIC from the IPL3 boot code by its CRC-32. An unrecognised boot code (homebrew with its
/// own, such as libdragon's, which is made to pass as a 6102) is taken as the 6102, the commonest.
fn detect_cic(boot_code: &[u8]) -> Option<Cic> {
    Some(match crc32(boot_code) {
        0x6170_A4A1 => Cic::Nus6101,
        0x90BB_6CB5 => Cic::Nus6102,
        0x0B05_0EE0 => Cic::Nus6103,
        0x98BC_2C86 => Cic::Nus6105,
        0xACC8_580A => Cic::Nus6106,
        _ => return None,
    })
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4 KiB big-endian image with a recognisable header.
    fn z64() -> Vec<u8> {
        let mut rom = vec![0u8; 0x1000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[4..8].copy_from_slice(&0x0000_000Fu32.to_be_bytes());
        rom[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        rom[12..16].copy_from_slice(&0x0000_144Bu32.to_be_bytes());
        rom[0x10..0x14].copy_from_slice(&0x1122_3344u32.to_be_bytes());
        rom[0x14..0x18].copy_from_slice(&0x5566_7788u32.to_be_bytes());
        rom[0x20..0x20 + 7].copy_from_slice(b"NESER 6");
        for b in &mut rom[0x27..0x34] {
            *b = b' ';
        }
        rom[0x3B] = b'N';
        rom[0x3C..0x3E].copy_from_slice(b"ZZ");
        rom[0x3E] = b'E';
        rom[0x3F] = 2;
        rom[0x100] = 0xAB;
        rom
    }

    fn to_v64(z: &[u8]) -> Vec<u8> {
        z.chunks(2).flat_map(|p| [p[1], p[0]]).collect()
    }

    fn to_n64(z: &[u8]) -> Vec<u8> {
        z.chunks(4).flat_map(|w| w.iter().rev().copied()).collect()
    }

    #[test]
    fn z64_v64_and_n64_images_of_the_same_game_normalise_identically() {
        let z = z64();
        let from_z = Cartridge::from_bytes(&z).unwrap();
        let from_v = Cartridge::from_bytes(&to_v64(&z)).unwrap();
        let from_n = Cartridge::from_bytes(&to_n64(&z)).unwrap();
        assert_eq!(from_z.rom(), &z[..]);
        assert_eq!(from_v.rom(), &z[..]);
        assert_eq!(from_n.rom(), &z[..]);
    }

    #[test]
    fn the_byte_order_comes_from_the_content_not_from_a_file_name() {
        // Nothing but bytes goes in, so a renamed file cannot confuse it.
        assert!(Cartridge::from_bytes(&to_v64(&z64())).is_ok());
    }

    #[test]
    fn header_fields_are_read_big_endian() {
        let h = Cartridge::from_bytes(&z64()).unwrap().header().clone();
        assert_eq!(h.clock_rate, 0xF);
        assert_eq!(h.entry, 0x8000_0400);
        assert_eq!(h.release, 0x144B);
        assert_eq!((h.crc1, h.crc2), (0x1122_3344, 0x5566_7788));
        assert_eq!(h.title, "NESER 6");
        assert_eq!(h.category, b'N');
        assert_eq!(h.cartridge_id, *b"ZZ");
        assert_eq!(h.region, b'E');
        assert_eq!(h.version, 2);
        assert_eq!(h.pi_timing, 0x0037_1240);
    }

    #[test]
    fn region_code_tells_pal_from_ntsc() {
        let mut rom = z64();
        assert!(!Cartridge::from_bytes(&rom).unwrap().is_pal());
        rom[0x3E] = b'P';
        assert!(Cartridge::from_bytes(&rom).unwrap().is_pal());
    }

    #[test]
    fn an_unrecognised_boot_code_is_taken_as_cic_6102() {
        let cart = Cartridge::from_bytes(&z64()).unwrap();
        assert_eq!(cart.cic(), Cic::Nus6102);
        assert_eq!(cart.cic().seed(), 0x3F);
    }

    #[test]
    fn only_the_6103_and_6106_move_the_entry_point() {
        assert_eq!(Cic::Nus6102.entry_offset(), 0);
        assert_eq!(Cic::Nus6103.entry_offset(), 0x10_0000);
        assert_eq!(Cic::Nus6106.entry_offset(), 0x20_0000);
    }

    #[test]
    fn a_homebrew_boot_code_is_not_a_nintendo_ipl3() {
        assert!(!Cartridge::from_bytes(&z64()).unwrap().has_nintendo_ipl3());
    }

    #[test]
    fn cic_seeds_follow_the_wiki_table() {
        assert_eq!(Cic::Nus6101.seed(), 0x3F);
        assert_eq!(Cic::Nus6103.seed(), 0x78);
        assert_eq!(Cic::Nus6105.seed(), 0x91);
        assert_eq!(Cic::Nus6106.seed(), 0x85);
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn a_short_image_is_an_error() {
        assert_eq!(
            Cartridge::from_bytes(&[0x80, 0x37, 0x12, 0x40]).unwrap_err(),
            CartridgeError::TooShort(4)
        );
    }

    #[test]
    fn an_image_in_no_known_byte_order_is_an_error() {
        let rom = vec![0x12u8; 0x1000];
        assert_eq!(
            Cartridge::from_bytes(&rom).unwrap_err(),
            CartridgeError::UnknownByteOrder(0x1212_1212)
        );
    }

    #[test]
    fn an_odd_length_image_is_padded_to_whole_words() {
        let mut rom = z64();
        rom.push(1);
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().rom().len() % 4, 0);
    }

    #[test]
    fn a_libdragon_header_declares_the_eeprom() {
        use crate::n64::si::EepromSize;
        let mut rom = z64();
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().eeprom_size(), None);
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        for (byte, size) in [
            (0x10, Some(EepromSize::Kbit4)),
            (0x20, Some(EepromSize::Kbit16)),
            (0x30, None),
            (0x00, None),
        ] {
            rom[0x3F] = byte;
            assert_eq!(Cartridge::from_bytes(&rom).unwrap().eeprom_size(), size);
        }
    }

    #[test]
    fn sram_is_found_by_the_libdragon_header_and_by_game_id() {
        let mut rom = z64();
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().sram_size(), 0);
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        for (byte, size) in [(0x30, 32 * 1024), (0x10, 0), (0x40, 0), (0x60, 0)] {
            rom[0x3F] = byte;
            assert_eq!(Cartridge::from_bytes(&rom).unwrap().sram_size(), size);
        }
        // Commercial images declare nothing: Ocarina of Time (E) and F-Zero X (J) are known by id.
        for id in [*b"NZL", *b"CFZ"] {
            rom[0x3B..0x3E].copy_from_slice(&id);
            rom[0x3F] = 0;
            assert_eq!(Cartridge::from_bytes(&rom).unwrap().sram_size(), 32 * 1024);
        }
        // Majora's Mask keeps its save in FlashRAM, which is not SRAM.
        rom[0x3B..0x3E].copy_from_slice(b"NZS");
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().sram_size(), 0);
    }

    #[test]
    fn flash_is_found_by_the_libdragon_header_and_by_game_id() {
        let mut rom = z64();
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().flash_size(), 0);
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        for (byte, size) in [(0x50, 128 * 1024), (0x30, 0), (0x10, 0), (0x60, 0)] {
            rom[0x3F] = byte;
            assert_eq!(Cartridge::from_bytes(&rom).unwrap().flash_size(), size);
        }
        // Commercial images declare nothing: Majora's Mask and Pokemon Snap are known by id.
        for id in [*b"NZS", *b"NPF"] {
            rom[0x3B..0x3E].copy_from_slice(&id);
            rom[0x3F] = 0;
            assert_eq!(
                Cartridge::from_bytes(&rom).unwrap().flash_size(),
                128 * 1024
            );
        }
        // Ocarina of Time keeps its save in SRAM, which is not Flash.
        rom[0x3B..0x3E].copy_from_slice(b"NZL");
        assert_eq!(Cartridge::from_bytes(&rom).unwrap().flash_size(), 0);
    }

    #[test]
    fn player_messages_say_why_in_words() {
        assert_eq!(
            CartridgeError::TooShort(1000).player_message(),
            "The file is 1000 bytes; a Nintendo 64 game is at least 4 KB."
        );
        assert_eq!(
            CartridgeError::TooShort(4095).player_message(),
            "The file is 3 KB; a Nintendo 64 game is at least 4 KB."
        );
        assert_eq!(
            CartridgeError::UnknownByteOrder(0x1212_1212).player_message(),
            "No Nintendo 64 game header was found; \
             the file may be damaged or not a Nintendo 64 game."
        );
    }
}
