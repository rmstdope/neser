//! The serial interface and the PIF's joybus: how a game reads the controller.
//!
//! Specification: n64brew `Serial Interface`, `PIF-NUS` ("Joybus frame") and `Joybus Protocol`.
//! A game writes a joybus frame into PIF RAM (a 64-byte SI DMA, RDRAM to PIF); the PIF parses it
//! when the command byte (offset 63) has bit 0x01 set. A 64-byte SI DMA read makes the PIF run the
//! handshakes, last channel first, and the SI then copies PIF RAM to RDRAM. Only the standard
//! controller and the cartridge's EEPROM (channel 4) are modelled: no accessories. SI_PIF_AD_WR4B and RD4B (the
//! wiki calls the first broken) are not modelled: writes are ignored and they read as 0.

/// The 16-bit state word of the standard controller, as Controller State returns it (high byte
/// first on the wire).
pub mod button {
    pub const C_RIGHT: u16 = 0x0001;
    pub const C_LEFT: u16 = 0x0002;
    pub const C_DOWN: u16 = 0x0004;
    pub const C_UP: u16 = 0x0008;
    pub const R: u16 = 0x0010;
    pub const L: u16 = 0x0020;
    /// Set by the controller itself when L, R and Start are held together.
    pub const RESET: u16 = 0x0080;
    pub const RIGHT: u16 = 0x0100;
    pub const LEFT: u16 = 0x0200;
    pub const DOWN: u16 = 0x0400;
    pub const UP: u16 = 0x0800;
    pub const START: u16 = 0x1000;
    pub const Z: u16 = 0x2000;
    pub const B: u16 = 0x4000;
    pub const A: u16 = 0x8000;
}

/// What a standard controller is doing: the buttons held and the analog stick, each axis
/// -128..=127 (n64brew `Joybus Protocol`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ControllerState {
    pub buttons: u16,
    pub x: i8,
    pub y: i8,
}

impl ControllerState {
    /// The four bytes Controller State (0x01) answers with. L, R and Start together read as the
    /// reset combination: RST set, Start cleared, the stick at the origin.
    fn response(self) -> [u8; 4] {
        let mut s = self;
        if s.buttons & (button::L | button::R | button::START)
            == button::L | button::R | button::START
        {
            s.buttons = (s.buttons & !button::START) | button::RESET;
            s.x = 0;
            s.y = 0;
        }
        let b = s.buttons.to_be_bytes();
        [b[0], b[1], s.x as u8, s.y as u8]
    }
}

const CHANNELS: usize = 5;
/// RX byte error flags (n64brew `PIF-NUS`, "RX byte: special flags").
const NO_DEVICE: u8 = 0x80;
const TIMEOUT: u8 = 0x40;
const COMMAND_BYTE: usize = 63;

/// The size of the cartridge's EEPROM (n64brew `Joybus Protocol`, "EEPROM"): 4 Kbit is 64 blocks
/// of 8 bytes, 16 Kbit 256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EepromSize {
    Kbit4,
    Kbit16,
}

impl EepromSize {
    fn blocks(self) -> usize {
        match self {
            Self::Kbit4 => 64,
            Self::Kbit16 => 256,
        }
    }

    /// The second byte Identify answers with.
    fn id(self) -> u8 {
        match self {
            Self::Kbit4 => 0x80,
            Self::Kbit16 => 0xC0,
        }
    }
}

/// The PIF's joybus side: the controllers on the four front ports and the parsed frame.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Pif {
    controllers: [Option<ControllerState>; 4],
    /// Where each channel's handshake starts in PIF RAM, from the last parse.
    handshakes: [Option<usize>; CHANNELS],
    /// The cartridge's EEPROM, blank (0xFF) until the game writes it. The browser keeps it between
    /// visits through `eeprom_contents` and `restore_eeprom`; the desktop does not keep it yet.
    eeprom: Option<(EepromSize, Vec<u8>)>,
}

impl Default for Pif {
    fn default() -> Self {
        // A console with one controller in port 1.
        Self {
            controllers: [Some(ControllerState::default()), None, None, None],
            handshakes: [None; CHANNELS],
            eeprom: None,
        }
    }
}

impl Pif {
    #[cfg(test)]
    pub(crate) fn controller(&self, port: usize) -> Option<ControllerState> {
        self.controllers[port]
    }

    /// Plugs a controller into `port` (0..4) in the given state, or unplugs it.
    pub fn set_controller(&mut self, port: usize, state: Option<ControllerState>) {
        // A port that does not exist is ignored.
        if let Some(slot) = self.controllers.get_mut(port) {
            *slot = state;
        }
    }

    /// Puts an EEPROM of the given size on the cartridge (channel 4), or takes it away.
    pub fn set_eeprom(&mut self, size: Option<EepromSize>) {
        self.eeprom = size.map(|s| (s, vec![0xFF; s.blocks() * 8]));
    }

    /// The cartridge's EEPROM as the game has written it; `None` when the cartridge has none.
    pub fn eeprom_contents(&self) -> Option<&[u8]> {
        self.eeprom.as_ref().map(|(_, data)| data.as_slice())
    }

    /// Puts kept contents back into the cartridge's EEPROM; refused when there is no EEPROM or
    /// they are not its size, leaving it as it was.
    pub fn restore_eeprom(&mut self, bytes: &[u8]) -> Result<(), String> {
        let Some((_, data)) = self.eeprom.as_mut() else {
            return Err("the cartridge has no EEPROM".to_string());
        };
        if bytes.len() != data.len() {
            return Err(format!(
                "the save is {} bytes, the cartridge's EEPROM {}",
                bytes.len(),
                data.len()
            ));
        }
        data.copy_from_slice(bytes);
        Ok(())
    }

    /// The EEPROM's answer to a command: Identify, Read block or Write block.
    fn eeprom_reply(&mut self, command: &[u8]) -> Option<Vec<u8>> {
        let (size, data) = self.eeprom.as_mut()?;
        match command {
            [0x00] => Some(vec![0x00, size.id(), 0x00]),
            [0x04, block] if (*block as usize) < size.blocks() => {
                let at = *block as usize * 8;
                Some(data[at..at + 8].to_vec())
            }
            [0x05, block, bytes @ ..] if bytes.len() == 8 && (*block as usize) < size.blocks() => {
                let at = *block as usize * 8;
                data[at..at + 8].copy_from_slice(bytes);
                Some(vec![0x00])
            }
            _ => None,
        }
    }

    /// If the command byte asks for it, finds each channel's handshake and clears the request.
    pub fn parse(&mut self, ram: &mut [u8; 64]) {
        if ram[COMMAND_BYTE] & 0x01 == 0 {
            return;
        }
        ram[COMMAND_BYTE] &= !0x01;
        self.handshakes = [None; CHANNELS];
        let (mut pos, mut channel) = (0, 0);
        while channel < CHANNELS && pos < COMMAND_BYTE {
            match ram[pos] {
                // Skip channel, and reset (nothing is reset in a model with no device state).
                0x00 | 0xFD => {
                    channel += 1;
                    pos += 1;
                }
                0xFE => break,
                0xFF => pos += 1,
                tx => {
                    let rx = ram[pos + 1] & 0x3F;
                    let len = 2 + (tx & 0x3F) as usize + rx as usize;
                    if pos + len > COMMAND_BYTE {
                        break;
                    }
                    self.handshakes[channel] = Some(pos);
                    channel += 1;
                    pos += len;
                }
            }
        }
    }

    /// Runs every parsed handshake, channel 4 down to 0, writing the answers into `ram`.
    pub fn execute(&mut self, ram: &mut [u8; 64]) {
        for channel in (0..CHANNELS).rev() {
            let Some(at) = self.handshakes[channel] else {
                continue;
            };
            if ram[at] & 0x80 != 0 {
                continue;
            }
            let tx = (ram[at] & 0x3F) as usize;
            let rx = (ram[at + 1] & 0x3F) as usize;
            ram[at + 1] &= 0x3F;
            let reply: Option<Vec<u8>> = if channel == 4 {
                if self.eeprom.is_none() {
                    ram[at + 1] |= NO_DEVICE;
                    continue;
                }
                let command = ram[at + 2..at + 2 + tx].to_vec();
                self.eeprom_reply(&command)
            } else {
                let state = self.controllers.get(channel).copied().flatten();
                let Some(state) = state else {
                    ram[at + 1] |= NO_DEVICE;
                    continue;
                };
                match (tx, ram[at + 2]) {
                    (1, 0x00 | 0xFF) => Some(vec![0x05, 0x00, 0x02]),
                    (1, 0x01) => Some(state.response().to_vec()),
                    _ => None,
                }
            };
            // The device sends what it has; asking for more than that only sets the timeout flag.
            let bytes = reply.unwrap_or_default();
            let n = bytes.len().min(rx);
            ram[at + 2 + tx..at + 2 + tx + n].copy_from_slice(&bytes[..n]);
            if n < rx || bytes.is_empty() {
                ram[at + 1] |= TIMEOUT;
            }
        }
    }
}

/// How long a 64-byte DMA keeps the SI busy, in CPU cycles, and a direct PIF RAM write. The
/// specification gives no duration and no public test suite measures one; these are ares's.
const DMA_CYCLES: u64 = 4065;
const DIRECT_WRITE_CYCLES: u64 = 2150;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Kind {
    /// SI_PIF_AD_RD64B: PIF RAM to RDRAM, the handshakes run first.
    ToRdram,
    /// SI_PIF_AD_WR64B: RDRAM to PIF RAM.
    ToPif,
    /// A direct write to the PIF window.
    Direct,
}

/// What a finished SI transfer asks the bus to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completed {
    /// Copy RDRAM at `dram_addr` into PIF RAM (and parse it).
    ToPif { dram_addr: u32 },
    /// Copy PIF RAM to RDRAM at `dram_addr`.
    ToRdram { dram_addr: u32 },
    /// Only the interrupt.
    Direct,
}

/// The serial interface's registers and the PIF behind it (0x04800000).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Si {
    pub pif: Pif,
    dram_addr: u32,
    read_addr: u32,
    write_addr: u32,
    pending: Option<(Kind, u64)>,
    dma_error: bool,
}

impl Si {
    /// Whether a transfer is under way.
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// SI_STATUS without the interrupt bit (12), which is MI's line: DMA_BUSY, IO_BUSY, DMA_ERROR.
    fn status(&self) -> u32 {
        let busy = self.pending.is_some() as u32;
        let io_busy = matches!(self.pending, Some((Kind::Direct, _))) as u32;
        busy | io_busy << 1 | (self.dma_error as u32) << 3
    }

    /// A register read; `interrupt` is whether MI's SI bit is up.
    pub fn read(&self, addr: u32, interrupt: bool) -> u32 {
        match (addr & 0x1F) >> 2 {
            0 => self.dram_addr,
            1 => self.read_addr,
            4 => self.write_addr,
            6 => self.status() | (interrupt as u32) << 12,
            _ => 0,
        }
    }

    /// A register write. Returns true when it acknowledges the interrupt (any SI_STATUS write).
    pub fn write(&mut self, addr: u32, value: u32, pif_ram: &mut [u8; 64]) -> bool {
        match (addr & 0x1F) >> 2 {
            0 => self.dram_addr = value & 0x00FF_FFF8,
            1 => {
                self.read_addr = value & !1;
                // The PIF answers before the ACK, so the handshakes run when the DMA starts.
                if self.start(Kind::ToRdram, DMA_CYCLES) {
                    self.pif.execute(pif_ram);
                }
            }
            4 => {
                self.write_addr = value & !1;
                self.start(Kind::ToPif, DMA_CYCLES);
            }
            6 => return true,
            _ => {}
        }
        false
    }

    /// The window is written directly: parse a requested frame, and the SI is busy a while.
    pub fn direct_write(&mut self, pif_ram: &mut [u8; 64]) {
        self.pif.parse(pif_ram);
        if self.pending.is_none() {
            self.pending = Some((Kind::Direct, DIRECT_WRITE_CYCLES));
        }
    }

    /// Begins a transfer; overlapping another sets DMA_ERROR and is dropped.
    fn start(&mut self, kind: Kind, cycles: u64) -> bool {
        if self.pending.is_some() {
            self.dma_error = true;
            return false;
        }
        self.pending = Some((kind, cycles));
        true
    }

    /// CPU cycles until the pending transfer completes; `u64::MAX` with none.
    pub fn cycles_to_event(&self) -> u64 {
        self.pending.as_ref().map_or(u64::MAX, |(_, left)| *left)
    }

    /// Advances the transfer by `cycles`; returns it when it ends.
    pub fn tick(&mut self, cycles: u64) -> Option<Completed> {
        let (kind, left) = self.pending.as_mut()?;
        if *left > cycles {
            *left -= cycles;
            return None;
        }
        let kind = *kind;
        self.pending = None;
        Some(match kind {
            Kind::ToRdram => Completed::ToRdram {
                dram_addr: self.dram_addr,
            },
            Kind::ToPif => Completed::ToPif {
                dram_addr: self.dram_addr,
            },
            Kind::Direct => Completed::Direct,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_to_event_is_the_cycle_the_transfer_completes_on() {
        let mut si = Si::default();
        assert_eq!(si.cycles_to_event(), u64::MAX);
        si.start(Kind::Direct, 100);
        assert_eq!(si.cycles_to_event(), 100);
        assert!(si.tick(99).is_none());
        assert_eq!(si.cycles_to_event(), 1);
        assert!(si.tick(1).is_some());
        assert_eq!(si.cycles_to_event(), u64::MAX);
    }

    /// A PIF RAM holding one controller poll on channel 0 (Krom's InputCPU frame) and the
    /// command byte asking for a parse.
    fn poll_frame() -> [u8; 64] {
        let mut ram = [0u8; 64];
        ram[0..6].copy_from_slice(&[0x01, 0x04, 0x01, 0x00, 0x00, 0x00]);
        ram[7] = 0xFE;
        ram[63] = 0x01;
        ram
    }

    fn pif_with(state: ControllerState) -> Pif {
        let mut pif = Pif::default();
        pif.set_controller(0, Some(state));
        pif
    }

    #[test]
    fn controller_state_answers_buttons_high_byte_first_then_the_stick() {
        let mut pif = pif_with(ControllerState {
            buttons: button::A | button::RIGHT | button::C_UP,
            x: -128,
            y: 127,
        });
        let mut ram = poll_frame();
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[3..7], &[0x81, 0x08, 0x80, 0x7F]);
        assert_eq!(ram[1], 0x04, "no error flags on the RX byte");
    }

    #[test]
    fn every_button_has_its_place_in_the_state_word() {
        let all = [
            (button::A, [0x80, 0x00]),
            (button::B, [0x40, 0x00]),
            (button::Z, [0x20, 0x00]),
            (button::START, [0x10, 0x00]),
            (button::UP, [0x08, 0x00]),
            (button::DOWN, [0x04, 0x00]),
            (button::LEFT, [0x02, 0x00]),
            (button::RIGHT, [0x01, 0x00]),
            (button::L, [0x00, 0x20]),
            (button::R, [0x00, 0x10]),
            (button::C_UP, [0x00, 0x08]),
            (button::C_DOWN, [0x00, 0x04]),
            (button::C_LEFT, [0x00, 0x02]),
            (button::C_RIGHT, [0x00, 0x01]),
        ];
        for (mask, wire) in all {
            let r = ControllerState {
                buttons: mask,
                x: 0,
                y: 0,
            }
            .response();
            assert_eq!(&r[..2], &wire, "mask {mask:#06x}");
        }
    }

    #[test]
    fn holding_l_r_and_start_reads_as_reset_with_the_stick_centred() {
        let r = ControllerState {
            buttons: button::L | button::R | button::START | button::A,
            x: 50,
            y: -50,
        }
        .response();
        assert_eq!(r, [0x80, 0x80 | 0x20 | 0x10, 0, 0]);
    }

    #[test]
    fn info_and_reset_info_report_a_controller_with_no_pak() {
        for command in [0x00, 0xFF] {
            let mut pif = Pif::default();
            let mut ram = [0u8; 64];
            ram[0..3].copy_from_slice(&[0x01, 0x03, command]);
            ram[63] = 0x01;
            pif.parse(&mut ram);
            pif.execute(&mut ram);
            assert_eq!(&ram[3..6], &[0x05, 0x00, 0x02]);
        }
    }

    #[test]
    fn parsing_clears_the_request_bit_and_leaves_the_other_command_bits() {
        let mut ram = poll_frame();
        ram[63] = 0x0D;
        Pif::default().parse(&mut ram);
        assert_eq!(ram[63], 0x0C);
    }

    #[test]
    fn nothing_executes_until_a_frame_has_been_parsed() {
        let mut ram = poll_frame();
        ram[63] = 0;
        let mut pif = pif_with(ControllerState {
            buttons: button::A,
            x: 1,
            y: 1,
        });
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[3..7], &[0, 0, 0, 0]);
    }

    #[test]
    fn an_empty_port_sets_no_device_on_the_rx_byte() {
        let mut pif = Pif::default();
        let mut ram = [0u8; 64];
        // Channel 0 skipped by its escape code; channel 1 polled.
        ram[0] = 0x00;
        ram[1..7].copy_from_slice(&[0x01, 0x04, 0x01, 0, 0, 0]);
        ram[63] = 0x01;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(ram[2], 0x04 | NO_DEVICE);
        assert_eq!(&ram[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn a_command_the_controller_does_not_know_times_out() {
        let mut pif = Pif::default();
        let mut ram = [0u8; 64];
        ram[0..7].copy_from_slice(&[0x03, 0x01, 0x02, 0, 0, 0, 0]); // accessory read, no pak
        ram[63] = 0x01;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(ram[1], 0x01 | TIMEOUT);
    }

    #[test]
    fn a_reply_shorter_than_the_receive_area_fills_what_it_has_and_times_out() {
        let mut pif = pif_with(ControllerState {
            buttons: button::A,
            x: 0,
            y: 0,
        });
        let mut ram = [0u8; 64];
        ram[0..9].copy_from_slice(&[0x01, 0x06, 0x01, 0, 0, 0, 0, 0xEE, 0xEE]);
        ram[63] = 0x01;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[3..9], &[0x80, 0, 0, 0, 0xEE, 0xEE]);
        assert_eq!(ram[1], 0x06 | TIMEOUT);
    }

    #[test]
    fn a_port_that_does_not_exist_is_ignored() {
        Pif::default().set_controller(4, None);
    }

    #[test]
    fn the_skip_bit_leaves_the_handshake_untouched() {
        let mut pif = pif_with(ControllerState {
            buttons: button::A,
            x: 0,
            y: 0,
        });
        let mut ram = poll_frame();
        ram[0] |= 0x80;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[3..7], &[0, 0, 0, 0]);
    }

    #[test]
    fn a_frame_is_executed_again_on_every_read_without_being_rewritten() {
        let mut pif = Pif::default();
        let mut ram = poll_frame();
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[3..5], &[0, 0]);
        pif.set_controller(
            0,
            Some(ControllerState {
                buttons: button::B,
                x: 0,
                y: 0,
            }),
        );
        pif.execute(&mut ram);
        assert_eq!(ram[3], 0x40);
    }

    #[test]
    fn a_handshake_that_does_not_fit_in_pif_ram_is_ignored() {
        let mut pif = Pif::default();
        let mut ram = [0u8; 64];
        ram[58..60].copy_from_slice(&[0x01, 0x04]);
        ram[63] = 0x01;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(&ram[58..64], &[0x01, 0x04, 0, 0, 0, 0]);
    }

    #[test]
    fn escape_codes_nop_and_end_of_frame() {
        let mut pif = pif_with(ControllerState {
            buttons: button::Z,
            x: 0,
            y: 0,
        });
        let mut ram = [0u8; 64];
        ram[0] = 0xFF; // nop: does not use up the channel
        ram[1..8].copy_from_slice(&[0x01, 0x04, 0x01, 0, 0, 0, 0]);
        ram[8] = 0xFE;
        ram[9..16].copy_from_slice(&[0x01, 0x04, 0x01, 0, 0, 0, 0]); // after the end: never run
        ram[63] = 0x01;
        pif.parse(&mut ram);
        pif.execute(&mut ram);
        assert_eq!(ram[4], 0x20);
        assert_eq!(&ram[12..16], &[0, 0, 0, 0]);
    }

    fn eeprom_frame(tx: &[u8], rx: u8) -> [u8; 64] {
        // Channel 0 and 3 skipped, channel 4 (the cartridge) addressed.
        let mut ram = [0u8; 64];
        ram[0..4].copy_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        ram[4] = tx.len() as u8;
        ram[5] = rx;
        ram[6..6 + tx.len()].copy_from_slice(tx);
        ram[63] = 0x01;
        ram
    }

    fn run(pif: &mut Pif, ram: &mut [u8; 64]) {
        pif.parse(ram);
        pif.execute(ram);
    }

    #[test]
    fn a_cartridge_without_eeprom_leaves_channel_4_empty() {
        let mut pif = Pif::default();
        let mut ram = eeprom_frame(&[0x00], 3);
        run(&mut pif, &mut ram);
        assert_eq!(ram[5] & NO_DEVICE, NO_DEVICE);
    }

    #[test]
    fn eeprom_identifies_as_4_or_16_kilobit() {
        for (size, id) in [(EepromSize::Kbit4, 0x80), (EepromSize::Kbit16, 0xC0)] {
            let mut pif = Pif::default();
            pif.set_eeprom(Some(size));
            let mut ram = eeprom_frame(&[0x00], 3);
            run(&mut pif, &mut ram);
            assert_eq!(&ram[7..10], &[0x00, id, 0x00]);
            assert_eq!(ram[5] & 0xC0, 0);
        }
    }

    #[test]
    fn eeprom_blocks_are_written_and_read_back_eight_bytes_at_a_time() {
        let mut pif = Pif::default();
        pif.set_eeprom(Some(EepromSize::Kbit4));
        let mut write = [0x05, 3, 1, 2, 3, 4, 5, 6, 7, 8];
        let mut ram = eeprom_frame(&write, 1);
        run(&mut pif, &mut ram);
        assert_eq!(ram[5] & 0xC0, 0, "the write is answered");
        write[0] = 0x04;
        let mut ram = eeprom_frame(&write[..2], 8);
        run(&mut pif, &mut ram);
        assert_eq!(&ram[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
        // Another block is still blank.
        let mut ram = eeprom_frame(&[0x04, 4], 8);
        run(&mut pif, &mut ram);
        assert_eq!(&ram[8..16], &[0xFF; 8]);
    }

    #[test]
    fn eeprom_contents_are_given_out_and_restored() {
        let mut pif = Pif::default();
        assert_eq!(pif.eeprom_contents(), None);
        pif.set_eeprom(Some(EepromSize::Kbit4));
        assert_eq!(pif.eeprom_contents(), Some(&[0xFF; 512][..]));
        let mut ram = eeprom_frame(&[0x05, 3, 1, 2, 3, 4, 5, 6, 7, 8], 1);
        run(&mut pif, &mut ram);
        let kept = pif.eeprom_contents().unwrap().to_vec();
        assert_eq!(&kept[24..32], &[1, 2, 3, 4, 5, 6, 7, 8]);

        let mut other = Pif::default();
        other.set_eeprom(Some(EepromSize::Kbit4));
        other.restore_eeprom(&kept).unwrap();
        let mut ram = eeprom_frame(&[0x04, 3], 8);
        run(&mut other, &mut ram);
        assert_eq!(&ram[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn a_restored_eeprom_of_the_wrong_size_or_without_eeprom_is_refused() {
        let mut pif = Pif::default();
        assert!(pif.restore_eeprom(&[0; 512]).is_err());
        pif.set_eeprom(Some(EepromSize::Kbit16));
        assert!(pif.restore_eeprom(&[0; 512]).is_err());
        assert_eq!(pif.eeprom_contents(), Some(&[0xFF; 2048][..]));
        assert!(pif.restore_eeprom(&[0; 2048]).is_ok());
        assert_eq!(pif.eeprom_contents(), Some(&[0; 2048][..]));
    }

    #[test]
    fn eeprom_blocks_past_the_end_time_out() {
        let mut pif = Pif::default();
        pif.set_eeprom(Some(EepromSize::Kbit4));
        let mut ram = eeprom_frame(&[0x04, 64], 8);
        run(&mut pif, &mut ram);
        assert_eq!(ram[5] & TIMEOUT, TIMEOUT);
    }
}
