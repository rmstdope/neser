//! The cartridge's 1 Mbit Flash chip (nr-2ibk), on the PI bus at 0x08000000 (domain 2).
//!
//! Specification: n64brew `Flash`. The chip is driven through its write-only Command Internal
//! Register (CIR) at flash offset 0x10000; what its base address shows depends on the mode the
//! last command left: the data array (ReadArray, the mode at power-on), the 8-bit status register,
//! the 64-bit silicon id, or the 128-byte page buffer (LoadBytePage). Writing is erase (a sector of
//! 16 KiB or the whole chip, to 0xFF), then program (a 128-byte page from the page buffer).
//!
//! The chip presented is the MX29L1101_A (Macronix, device 0x001D), byte-indexed, as ares does
//! for a game whose model is unknown: libultra reads the silicon id and addresses any chip but
//! the old word-indexed ones by bytes. Not modelled: the operations' busy time (they finish at
//! once, so a game polling the busy bits sees them clear), the other models' quirks, open bus at
//! bit 17, and the DMA wrap-around at a 256-page boundary.

/// The silicon id: the flash type, then the manufacturer (Macronix) and device (MX29L1101_A).
const SILICON_ID: [u8; 8] = [0x11, 0x11, 0x80, 0x01, 0x00, 0xC2, 0x00, 0x1D];

/// Where the CIR sits in the chip's address space.
pub const CIR_OFFSET: u32 = 0x1_0000;

const PAGE: usize = 128;
const SECTOR: usize = 128 * PAGE;

/// Status bits (n64brew `Flash`, "Status Mode").
const WSM_READY: u8 = 0x80;
const ERASE_OK: u8 = 0x08;
const PROGRAM_OK: u8 = 0x04;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    ReadArray,
    Status,
    SiliconId,
    LoadBytePage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum EraseSetup {
    #[default]
    None,
    Chip,
    /// The sector the setup named, 0..8.
    Sector(u8),
}

#[serde_with::serde_as]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Flash {
    /// The data array; empty when the cartridge has no Flash.
    pub(crate) array: Vec<u8>,
    mode: Mode,
    status: u8,
    erase_setup: EraseSetup,
    #[serde_as(as = "[_; 128]")]
    page_buffer: [u8; PAGE],
}

impl Default for Flash {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Flash {
    /// A chip of `size` bytes as it comes erased (0 for none), in ReadArray mode.
    pub fn new(size: usize) -> Self {
        Self {
            array: vec![0xFF; size],
            mode: Mode::ReadArray,
            status: WSM_READY | ERASE_OK | PROGRAM_OK,
            erase_setup: EraseSetup::None,
            page_buffer: [0xFF; PAGE],
        }
    }

    pub fn is_present(&self) -> bool {
        !self.array.is_empty()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Puts a kept save back; refused, and nothing changed, when it is not the array's size.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), String> {
        if !self.is_present() {
            return Err("the cartridge has no Flash".to_string());
        }
        if bytes.len() != self.array.len() {
            return Err(format!(
                "the save is {} bytes, the cartridge's Flash {}",
                bytes.len(),
                self.array.len()
            ));
        }
        self.array.copy_from_slice(bytes);
        Ok(())
    }

    /// A word written to the CIR: the command is its top byte, a page number its low 10 bits.
    pub fn command(&mut self, value: u32) {
        let page = (value & 0x3FF) as usize;
        match value >> 24 {
            0x3C => self.erase_setup = EraseSetup::Chip,
            0x4B => self.erase_setup = EraseSetup::Sector((page >> 7) as u8),
            0x78 => {
                let range = match std::mem::take(&mut self.erase_setup) {
                    EraseSetup::None => return,
                    EraseSetup::Chip => 0..self.array.len(),
                    EraseSetup::Sector(s) => s as usize * SECTOR..(s as usize + 1) * SECTOR,
                };
                if let Some(bytes) = self.array.get_mut(range) {
                    bytes.fill(0xFF);
                }
                self.mode = Mode::Status;
            }
            0xA5 => {
                if let Some(bytes) = self.array.get_mut(page * PAGE..(page + 1) * PAGE) {
                    for (byte, loaded) in bytes.iter_mut().zip(self.page_buffer) {
                        *byte &= loaded;
                    }
                }
                self.page_buffer = [0xFF; PAGE];
                self.mode = Mode::Status;
            }
            0xB4 => self.mode = Mode::LoadBytePage,
            0xD2 => self.mode = Mode::Status,
            0xE1 => self.mode = Mode::SiliconId,
            0xF0 => self.mode = Mode::ReadArray,
            _ => {}
        }
    }

    /// The byte the chip shows at `offset` (0..0x20000) in its current mode.
    pub fn read_byte(&self, offset: u32) -> u8 {
        let offset = offset as usize;
        match self.mode {
            Mode::ReadArray => self.array.get(offset).copied().unwrap_or(0xFF),
            // Each 16-bit half is `00 <status>`.
            Mode::Status => {
                if offset & 1 == 0 {
                    0
                } else {
                    self.status
                }
            }
            Mode::SiliconId => SILICON_ID[offset & 7],
            Mode::LoadBytePage => self.page_buffer[offset % PAGE],
        }
    }

    /// A byte written at `offset` (not the CIR): the page buffer takes it in LoadBytePage mode;
    /// otherwise the chip keeps nothing (clearing the status, which this model always leaves OK).
    pub fn write_byte(&mut self, offset: u32, value: u8) {
        if self.mode == Mode::LoadBytePage {
            self.page_buffer[offset as usize % PAGE] = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 128 * 1024;

    fn read(f: &Flash, offset: u32, len: u32) -> Vec<u8> {
        (offset..offset + len).map(|o| f.read_byte(o)).collect()
    }

    fn written(contents: u8) -> Flash {
        let mut f = Flash::new(SIZE);
        f.restore(&vec![contents; SIZE]).unwrap();
        f
    }

    #[test]
    fn a_new_chip_is_erased_and_shows_its_array() {
        let f = Flash::new(SIZE);
        assert!(f.is_present());
        assert!(!Flash::new(0).is_present());
        assert_eq!(f.mode(), Mode::ReadArray);
        assert_eq!(f.array, vec![0xFF; SIZE]);
        let mut f = Flash::new(SIZE);
        f.restore(&(0..SIZE).map(|i| (i % 251) as u8).collect::<Vec<_>>())
            .unwrap();
        assert_eq!(f.read_byte(0x1_2345), (0x1_2345 % 251) as u8);
    }

    #[test]
    fn restore_refuses_the_wrong_size() {
        let mut f = written(7);
        assert!(f.restore(&[0; 512]).is_err());
        assert_eq!(f.array, vec![7; SIZE]);
        assert!(Flash::new(0).restore(&[0; SIZE]).is_err());
    }

    #[test]
    fn the_silicon_id_names_a_byte_indexed_macronix_chip() {
        let mut f = Flash::new(SIZE);
        f.command(0xE100_0000);
        assert_eq!(f.mode(), Mode::SiliconId);
        assert_eq!(read(&f, 0, 8), SILICON_ID);
        assert_eq!(
            read(&f, 8, 4),
            &SILICON_ID[..4],
            "a longer burst repeats it"
        );
        f.command(0xF000_0000);
        assert_eq!(f.mode(), Mode::ReadArray);
        assert_eq!(f.read_byte(0), 0xFF);
    }

    #[test]
    fn status_mode_shows_the_ready_and_ok_bits_in_every_half() {
        let mut f = Flash::new(SIZE);
        f.command(0xD200_0000);
        assert_eq!(read(&f, 0, 4), [0x00, 0x8C, 0x00, 0x8C]);
        f.write_byte(0, 0); // clearing the status keeps a Macronix chip's OK bits
        assert_eq!(read(&f, 0x40, 2), [0x00, 0x8C]);
    }

    #[test]
    fn erase_without_a_setup_does_nothing() {
        let mut f = written(0);
        f.command(0x7800_0000);
        assert_eq!(f.array, vec![0; SIZE]);
    }

    #[test]
    fn sector_erase_blanks_the_sector_of_the_page_named() {
        let mut f = written(0);
        f.command(0x4B00_0123); // page 0x123 lies in sector 2
        f.command(0x7800_0000);
        assert_eq!(f.mode(), Mode::Status);
        assert!(f.array[..2 * SECTOR].iter().all(|&b| b == 0));
        assert!(f.array[2 * SECTOR..3 * SECTOR].iter().all(|&b| b == 0xFF));
        assert!(f.array[3 * SECTOR..].iter().all(|&b| b == 0));
        // The setup is used up.
        f.restore(&vec![0; SIZE]).unwrap();
        f.command(0x7800_0000);
        assert_eq!(f.array, vec![0; SIZE]);
    }

    #[test]
    fn chip_erase_blanks_everything() {
        let mut f = written(0);
        f.command(0x3C00_0000);
        f.command(0x7800_0000);
        assert_eq!(f.array, vec![0xFF; SIZE]);
    }

    #[test]
    fn a_page_is_loaded_into_the_buffer_then_programmed() {
        let mut f = Flash::new(SIZE);
        f.command(0xB400_0000);
        assert_eq!(f.mode(), Mode::LoadBytePage);
        assert_eq!(read(&f, 0, PAGE as u32), vec![0xFF; PAGE]);
        for i in 0..100 {
            f.write_byte(i, i as u8);
        }
        assert_eq!(f.read_byte(5), 5);
        assert_eq!(f.read_byte(0x85), 5, "the buffer repeats every 128 bytes");
        f.command(0xA500_0005);
        assert_eq!(f.mode(), Mode::Status);
        let page = &f.array[5 * PAGE..6 * PAGE];
        assert_eq!(&page[..100], &(0..100).collect::<Vec<u8>>()[..]);
        assert!(
            page[100..].iter().all(|&b| b == 0xFF),
            "unwritten bytes stay 0xFF"
        );
        assert!(f.array[..5 * PAGE].iter().all(|&b| b == 0xFF));
        f.command(0xB400_0000);
        assert_eq!(f.read_byte(5), 0xFF, "programming empties the buffer");
    }

    #[test]
    fn programming_only_clears_bits() {
        let mut f = written(0xF0);
        f.command(0xB400_0000);
        f.write_byte(0, 0x3C);
        f.command(0xA500_0000);
        assert_eq!(f.array[0], 0x30);
        assert_eq!(f.array[1], 0xF0);
    }

    #[test]
    fn writes_outside_the_page_buffer_mode_change_nothing() {
        let mut f = Flash::new(SIZE);
        f.write_byte(0, 0);
        assert_eq!(f.read_byte(0), 0xFF);
        f.command(0xB400_0000);
        assert_eq!(f.read_byte(0), 0xFF);
    }
}
