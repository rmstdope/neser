//! The console: the VR4300 and the physical bus the RCP presents to it.
//!
//! Specification: n64brew `Memory map`. [`SystemBus`] owns everything the CPU can address:
//! RDRAM, the RSP's DMEM and IMEM, the RCP register windows, the cartridge, PIF RAM. The
//! register blocks of hardware not built yet (RDP, VI, RI) are stubs, each named
//! below with the bead that replaces it.

use crate::n64::ai::Ai;
use crate::n64::bus::Bus;
use crate::n64::bus_timing;
use crate::n64::cartridge::Cartridge;
use crate::n64::cpu::Vr4300;
use crate::n64::flash::{CIR_OFFSET, Flash};
use crate::n64::mi::{Mi, Source};
use crate::n64::pi::{Pi, in_domain_2, plan_dma};
use crate::n64::rdp::Rdp;
use crate::n64::rdram::Rdram;
use crate::n64::rsp::{Env, Rsp};
use crate::n64::si::{Completed, ControllerState, Si};
use crate::n64::vi::{Frame, Region, Vi};

/// RDRAM as the console boots with it: the 4 MiB on the board plus the Expansion Pak's 4 MiB.
pub const RDRAM_SIZE: usize = 8 * 1024 * 1024;
const DMEM_SIZE: usize = 0x2000;
/// CP0 Cause's IP2, the interrupt line MI drives.
const CAUSE_IP2: u32 = 1 << 10;
/// Where the registers start: below are RDRAM and nothing a timed device owns.
const DEVICE_BASE: u32 = 0x0430_0000;
/// Where the RSP's and RDP's registers start, below the timed devices': a write from here up can
/// start the RSP or change MI's interrupt line, so it makes the devices due (see [`N64::run`]).
const RCP_REGISTERS: u32 = 0x0404_0000;
/// SP memory, the RSP's registers and the RDP's: what the CPU sees or changes of the RSP's work
/// lies from [`SP_MEMORY`] up to here, so an access there runs the RSP up to date first.
const SP_MEMORY: u32 = 0x0400_0000;
const RSP_REACH: u32 = 0x0420_0000;
const ISVIEWER_BASE: u32 = 0x13FF_0000;

/// ISViewer: the debug window homebrew prints through (libdragon's `isviewer`): a 512-byte text
/// buffer at 0x13FF0020, and a length word at 0x13FF0014 whose write flushes that many bytes.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct IsViewer {
    buffer: Vec<u8>,
    output: String,
}

/// How long a word written to the cartridge bus stays visible to reads: nemu64-test sees it after
/// 10 loop iterations of 3 instructions and gone after 110, the cut-off "around 70 iterations". The 3 is
/// 3 instructions at one cycle each, an assumption.
const CART_LATCH_CYCLES: u64 = 70 * 3;

#[serde_with::serde_as]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SystemBus {
    pub rdram: Rdram,
    /// DMEM then IMEM (0x04000000..0x04002000).
    pub sp_mem: Vec<u8>,
    /// Not part of a save state: loading one keeps the cartridge that is in.
    #[serde(skip, default = "Cartridge::absent")]
    pub cartridge: Cartridge,
    pub mi: Mi,
    pub pi: Pi,
    /// The RDP and its DPC registers (0x04100000).
    pub rdp: Rdp,
    pub si: Si,
    pub ai: Ai,
    pub rsp: Rsp,
    /// A word written to the cartridge bus and for how many more cycles it stays visible: until
    /// then (or the first read) every read of the bus returns it (n64brew `Memory map`, PI external
    /// bus). It outlives the PI's busy time.
    cart_latch: Option<(u32, u64)>,
    /// For how many more cycles the PI is busy with a write to the cartridge bus.
    cart_write_busy: u64,
    /// PIF RAM, 0x1FC007C0..0x1FC00800.
    #[serde_as(as = "[_; 64]")]
    pub pif_ram: [u8; 64],
    /// The cartridge's SRAM, at PI 0x08000000 and mirrored through to 0x0FFFFFFF; empty when the
    /// cartridge has none. Part of a save state, as the EEPROM is.
    #[serde(default)]
    pub sram: Vec<u8>,
    /// The cartridge's Flash chip, at PI 0x08000000 (nr-2ibk); absent (an empty array) when the
    /// cartridge has none. Part of a save state, as the SRAM is.
    #[serde(default)]
    pub flash: Flash,
    /// RI, AI, RDP and the RSP's registers: reads return what was last written until the hardware
    /// behind them is built (nr-qwhh.6, .7, .9, .10).
    /// The RDRAM chip's registers as the console leaves them after boot: device type, delay and RAS
    /// interval are what nemu64-test reads on the console; nothing models the chip itself.
    rdram_regs: [u32; 16],
    stub_regs: std::collections::BTreeMap<u32, u32>,
    pub vi: Vi,
    isviewer: IsViewer,
    /// CPU cycles the timed devices (VI, AI, PI, SI and the cartridge bus) have not been
    /// advanced by yet, and how many they may owe before one of them has something to do. An
    /// access to anything they change catches them up first, so none of this shows; the RSP's and
    /// RDP's registers hold nothing of theirs (DPC_CLOCK counts `owed` itself).
    owed: u64,
    due: u64,
    /// CPU cycles the timed devices have been advanced by, in all: with `owed`, the time the RDP's
    /// clock counter tells.
    #[serde(default)]
    advanced: u64,
    /// Cycles of the instruction running that were already given to `owed` by [`Bus::elapse`].
    #[serde(skip)]
    credited: u64,
    /// CPU cycles the RSP has been left behind the CPU by ([`Self::sync_rsp`]), how many it may
    /// be ([`Rsp::quiet_cycles`], 0 when not asked since it last ran or was looked at), and
    /// whether the last step left behind was one cycle. Both counts are 0 outside [`N64::run`].
    #[serde(skip)]
    lag: u64,
    #[serde(skip)]
    slack: u64,
    #[serde(skip)]
    lag_single: bool,
}

impl SystemBus {
    pub fn new(cartridge: Cartridge) -> Self {
        let region = if cartridge.is_pal() {
            Region::Pal
        } else {
            Region::Ntsc
        };
        let mut si = Si::default();
        si.pif.set_eeprom(cartridge.eeprom_size());
        let sram_size = cartridge.sram_size();
        let flash = Flash::new(cartridge.flash_size());
        Self {
            rdram: Rdram::new(RDRAM_SIZE),
            sp_mem: vec![0; DMEM_SIZE],
            cartridge,
            mi: Mi::new(),
            pi: Pi::new(),
            rdp: Rdp::new(),
            si,
            ai: Ai::new(),
            rsp: Rsp::new(),
            cart_latch: None,
            cart_write_busy: 0,
            pif_ram: [0; 64],
            // What a blank SRAM holds is unknown; games check their own saves, so it is 0xFF,
            // as the EEPROM is.
            sram: vec![0xFF; sram_size],
            flash,
            rdram_regs: [
                0xB419_0010,
                0,
                0x2B3B_1A0B,
                0,
                0,
                0,
                0x101C_0A04,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ],
            stub_regs: Default::default(),
            vi: Vi::new(region),
            isviewer: IsViewer {
                buffer: vec![0; 0x200],
                output: String::new(),
            },
            owed: 0,
            due: 0,
            advanced: 0,
            credited: 0,
            lag: 0,
            slack: 0,
            lag_single: false,
        }
    }

    /// Everything the program has printed through ISViewer.
    pub fn isviewer_output(&self) -> &str {
        &self.isviewer.output
    }

    /// The frame buffer the program set up through VI: (RDRAM offset, width in pixels).
    pub fn frame_buffer(&self) -> (usize, usize) {
        (self.vi.origin() as usize, self.vi.width() as usize)
    }

    /// Takes back what [`Bus::elapse`] told of instructions that no [`Self::tick`] will follow:
    /// the boot's decompressor runs on the CPU with the machine's clocks standing still.
    pub(crate) fn discard_elapsed(&mut self) {
        // A register access may already have given some of it to the devices.
        self.owed = self.owed.saturating_sub(std::mem::take(&mut self.credited));
    }

    /// Advances the RCP by `cycles` CPU cycles: the RSP at once, the timed devices when one of
    /// them is due.
    ///
    /// Runs after every instruction, so the common case (RSP halted, nothing due) is kept to a
    /// couple of tests inlined in the caller.
    #[inline]
    pub fn tick(&mut self, cycles: u64) {
        if self.rsp.needs_tick() {
            self.slack = 0;
            if self.lag != 0 || !self.rsp.bank(cycles) {
                self.run_rsp(cycles);
            }
        }
        self.owed += cycles - std::mem::take(&mut self.credited);
        if self.owed >= self.due {
            self.advance_devices();
        }
    }

    #[inline(never)]
    fn run_rsp(&mut self, cycles: u64) {
        // The time at the end of these cycles, which `owed` does not hold yet.
        let end = (self.advanced + self.owed + cycles - self.credited) * 2;
        let lag = std::mem::take(&mut self.lag);
        let mut env = Env {
            sp: &mut self.sp_mem,
            rdram: &mut self.rdram,
            dp: &mut self.rdp,
            dp_synced: false,
        };
        if lag == 0 {
            env.dp.clock3 = end;
            self.rsp.tick(cycles, &mut env);
        } else {
            // The steps left behind and this one, at once.
            self.rsp
                .run_lagged(lag + cycles, cycles == 1, end, &mut env);
        }
        if env.dp_synced {
            self.mi.raise(Source::Dp);
        }
        self.sync_sp_interrupt();
    }

    /// [`Self::tick`] for a step of [`N64::run`]'s in which the RSP is run, then how far it may
    /// be left behind from here. Out of line, so the closure that calls it for every step stays
    /// small enough to be inlined in the CPU's loop (and named for the speed benchmark's
    /// profile, which counts `run_rsp*` as the RSP).
    #[inline(never)]
    fn run_rsp_step(&mut self, cycles: u64) {
        self.tick(cycles);
        self.slack = self.rsp.quiet_cycles(&self.sp_mem);
    }

    /// Runs the RSP for the steps of the CPU it was left behind by, and forgets how far it may
    /// be: whatever follows may look at it, its registers or SP memory, or change them. Until
    /// then all it had to do was its own ([`Rsp::quiet_cycles`]).
    #[inline]
    fn sync_rsp(&mut self) {
        self.slack = 0;
        if self.lag != 0 {
            self.run_rsp_lag();
        }
    }

    /// Named for the speed benchmark's profile, which counts `run_rsp*` as the RSP.
    #[inline(never)]
    fn run_rsp_lag(&mut self) {
        let lag = std::mem::take(&mut self.lag);
        // The time the last step left behind ended: the step running now is not among them.
        let end = (self.advanced + self.owed - self.credited) * 2;
        let mut env = Env {
            sp: &mut self.sp_mem,
            rdram: &mut self.rdram,
            dp: &mut self.rdp,
            dp_synced: false,
        };
        self.rsp.run_lagged(lag, self.lag_single, end, &mut env);
    }

    /// Up to `most` cycles of [`Self::tick`]`(1)` with no device due among them and nothing for
    /// the CPU to tell: the RSP runs them in one stretch ([`Rsp::run_stretch`]). Returns how many
    /// passed, 0 when the next cycle has to be ticked on its own.
    #[inline(never)]
    fn run_rsp_stretch(&mut self, most: u64) -> u64 {
        let mut env = Env {
            sp: &mut self.sp_mem,
            rdram: &mut self.rdram,
            dp: &mut self.rdp,
            dp_synced: false,
        };
        let time = (self.advanced + self.owed) * 2;
        let ran = self.rsp.run_stretch(most, time, &mut env);
        if env.dp_synced {
            self.mi.raise(Source::Dp);
        }
        if ran > 0 {
            self.sync_sp_interrupt();
            self.owed += ran;
        }
        ran
    }

    /// Lets up to `most` cycles pass while the CPU only waits, its interrupt line showing
    /// `shown`: how many passed, and whether the line moved in the last of them. They stop short
    /// of the next device event, which a step of the CPU's then reaches. The RSP, while it runs,
    /// does what that many one-cycle steps tick it to do, a stretch at a time.
    #[inline]
    fn pass_waiting(&mut self, most: u64, shown: bool) -> (u64, bool) {
        let most = most.min(self.due.saturating_sub(self.owed + 1));
        self.sync_rsp();
        let mut passed = 0;
        while passed < most && self.rsp.needs_tick() {
            match self.run_rsp_stretch(most - passed) {
                0 => {
                    self.tick(1);
                    passed += 1;
                }
                ran => passed += ran,
            }
            if self.mi.line() != shown {
                return (passed, true);
            }
        }
        self.owed += most - passed;
        (most, false)
    }

    /// Before a register write: a timed device's are caught up ([`Self::catch_up`]); the RSP's and
    /// RDP's leave the devices be but make them due at once all the same, so the step that made it
    /// ends with the whole of [`Self::tick`] (see [`N64::run`]). Advancing the devices at any
    /// cycle is exact, so an early due changes nothing.
    #[inline]
    fn touch_registers_to_write(&mut self, addr: u32) {
        if addr >= DEVICE_BASE {
            self.catch_up();
        } else {
            self.due = 0;
        }
    }

    /// Before a register access: the devices are brought up to this instruction, and looked at
    /// again right after it, as the access may change when they are next due.
    fn catch_up(&mut self) {
        if self.owed > 0 {
            self.advance_devices();
        }
        self.due = 0;
    }

    /// Brings the timed devices up to now, so that machines which behave the same are also
    /// stored the same, however late each advanced its devices (see
    /// [`crate::n64::lockstep::machine_hash`]).
    pub(crate) fn settle(&mut self) {
        self.advance_devices();
    }

    /// Gives the timed devices the cycles they are owed, and works out when one is next due.
    #[inline(never)]
    fn advance_devices(&mut self) {
        let cycles = std::mem::take(&mut self.owed);
        self.advanced += cycles;
        if self.vi.tick(cycles) {
            self.mi.raise(Source::Vi);
        }
        if let Some(latch) = &mut self.cart_latch {
            if latch.1 <= cycles {
                self.cart_latch = None;
            } else {
                latch.1 -= cycles;
            }
        }
        if self.cart_write_busy > 0 {
            self.cart_write_busy = self.cart_write_busy.saturating_sub(cycles);
            self.pi.set_io_busy(self.cart_write_busy > 0);
        }
        if self.ai.tick(cycles, &self.rdram) {
            self.mi.raise(Source::Ai);
        }
        if let Some(t) = self.pi.tick(cycles) {
            if t.to_cart {
                // RDRAM to the cartridge bus: the SRAM keeps the bytes, the Flash takes them as its
                // mode says, the ROM ignores them.
                for i in 0..t.length {
                    let at = (t.dram_addr.wrapping_add(i) & 0x00FF_FFFF) as usize;
                    let byte = self.rdram.get8(at).unwrap_or(0);
                    let pi_addr = t.cart_addr.wrapping_add(i);
                    if let Some(slot) = self.sram_slot(pi_addr) {
                        *slot = byte;
                    } else if let Some(offset) = self.flash_offset(pi_addr) {
                        self.flash.write_byte(offset, byte);
                    }
                }
            } else {
                for chunk in plan_dma(t.dram_addr, t.cart_addr, t.length).chunks {
                    for i in 0..chunk.len {
                        let byte = self.cart_byte(chunk.cart.wrapping_add(i));
                        let at = ((chunk.dram + i) & 0x00FF_FFFF) as usize;
                        self.rdram.set8(at, byte);
                    }
                }
            }
            self.mi.raise(Source::Pi);
        }
        match self.si.tick(cycles) {
            Some(Completed::ToRdram { dram_addr }) => {
                let at = dram_addr as usize;
                if at + 64 <= self.rdram.len() {
                    self.rdram.copy_from_be(at, &self.pif_ram);
                }
                self.mi.raise(Source::Si);
            }
            Some(Completed::ToPif { dram_addr }) => {
                let at = dram_addr as usize;
                // All 64 or, past the end of RDRAM, none.
                self.rdram.copy_to_be(at, &mut self.pif_ram);
                self.si.pif.parse(&mut self.pif_ram);
                self.mi.raise(Source::Si);
            }
            Some(Completed::Direct) => self.mi.raise(Source::Si),
            None => {}
        }
        let busy = |cycles: u64| if cycles > 0 { cycles } else { u64::MAX };
        self.due = self
            .vi
            .cycles_to_event()
            .min(self.ai.cycles_to_event())
            .min(self.pi.cycles_to_event())
            .min(self.si.cycles_to_event())
            .min(self.cart_latch.map_or(u64::MAX, |latch| latch.1))
            .min(busy(self.cart_write_busy));
    }

    /// MI's SP interrupt follows the RSP's: set by BREAK with INTBREAK or SET_INTR, cleared by CLR_INTR.
    fn sync_sp_interrupt(&mut self) {
        if self.rsp.interrupt() {
            self.mi.raise(Source::Sp);
        } else {
            self.mi.clear(Source::Sp);
        }
    }

    /// The cartridge's own save, whatever keeps it: the EEPROM's bytes, else the SRAM's, else the
    /// Flash's; `None` for a cartridge that keeps no save.
    pub fn cartridge_save(&self) -> Option<&[u8]> {
        self.si
            .pif
            .eeprom_contents()
            .or((!self.sram.is_empty()).then_some(&self.sram[..]))
            .or(self.flash.is_present().then_some(&self.flash.array[..]))
    }

    /// Puts a kept save back on the cartridge; refused, and nothing changed, when the cartridge
    /// keeps no save or the save is not its size.
    pub fn restore_cartridge_save(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.si.pif.eeprom_contents().is_some() {
            return self.si.pif.restore_eeprom(bytes);
        }
        if self.sram.is_empty() {
            if self.flash.is_present() {
                return self.flash.restore(bytes);
            }
            return Err("the cartridge keeps no save".to_string());
        }
        if bytes.len() != self.sram.len() {
            return Err(format!(
                "the save is {} bytes, the cartridge's SRAM {}",
                bytes.len(),
                self.sram.len()
            ));
        }
        self.sram.copy_from_slice(bytes);
        Ok(())
    }

    /// Where in the SRAM a PI bus address lands: 0x08000000..0x0FFFFFFF, the SRAM repeating
    /// through it; `None` outside it or with no SRAM.
    fn sram_offset(&self, pi_addr: u32) -> Option<usize> {
        let len = self.sram.len();
        (len > 0 && (0x0800_0000..=0x0FFF_FFFF).contains(&pi_addr))
            .then(|| (pi_addr - 0x0800_0000) as usize % len)
    }

    fn sram_slot(&mut self, pi_addr: u32) -> Option<&mut u8> {
        let at = self.sram_offset(pi_addr)?;
        self.sram.get_mut(at)
    }

    fn sram_byte(&self, pi_addr: u32) -> Option<u8> {
        self.sram_offset(pi_addr).map(|at| self.sram[at])
    }

    /// Where in the Flash chip's address space a PI bus address lands: 0x08000000..0x0FFFFFFF,
    /// repeating every 128 KiB; `None` outside it or with no Flash.
    fn flash_offset(&self, pi_addr: u32) -> Option<u32> {
        (self.flash.is_present() && (0x0800_0000..=0x0FFF_FFFF).contains(&pi_addr))
            .then(|| (pi_addr - 0x0800_0000) & 0x1_FFFF)
    }

    /// Whether a device on the cartridge bus (the SRAM or the Flash) answers a read at `pi_addr`.
    fn device_answers(&self, pi_addr: u32) -> bool {
        self.sram_offset(pi_addr).is_some() || self.flash_offset(pi_addr).is_some()
    }

    /// The byte at a PI bus address: the SRAM, the Flash, the cartridge ROM from 0x10000000, else
    /// the open bus's.
    fn cart_byte(&self, pi_addr: u32) -> u8 {
        if let Some(byte) = self.sram_byte(pi_addr) {
            return byte;
        }
        if let Some(offset) = self.flash_offset(pi_addr) {
            return self.flash.read_byte(offset);
        }
        match pi_addr
            .checked_sub(0x1000_0000)
            .and_then(|a| self.cartridge.rom().get(a as usize))
        {
            Some(&b) => b,
            None => open_bus(pi_addr & !1).to_be_bytes()[(pi_addr & 1) as usize],
        }
    }

    /// An RDRAM write in MI's repeat mode: `pattern`, repeated, fills the bytes of RepeatCount + 1
    /// counted from the 8-byte boundary below `addr`; then the mode ends (n64brew `MIPS Interface`).
    fn repeat_write(&mut self, addr: u32, pattern: u64) {
        let bytes = pattern.to_be_bytes();
        // The count runs from the 8-byte boundary below `addr`; only the bytes from `addr` on are
        // written (nemu64-test "MI Repeat").
        let end = (addr & !7) + self.mi.repeat_count() + 1;
        for a in addr..end {
            let at = (addr & !0x7FF) | (a & 0x7FF);
            let held = self.rdram.set8(at as usize, bytes[(at & 7) as usize]);
            assert!(held, "repeat mode writes inside RDRAM");
        }
        self.mi.end_repeat();
    }

    /// A cartridge-bus read starting at `addr` itself, for the narrow reads that do not start on a word.
    fn read32_at(&mut self, addr: u32) -> u32 {
        self.catch_up();
        match self.cart_latch.take() {
            // A device that drives the bus answers itself: the latch is the open bus's held value.
            Some(_) if self.device_answers(addr & !1) => {
                self.cart_write_busy = 0;
                self.pi.set_io_busy(false);
                self.read_cart(addr)
            }
            Some((value, _)) => {
                self.cart_write_busy = 0;
                self.pi.set_io_busy(false);
                value
            }
            None => self.read_cart(addr),
        }
    }

    /// The word a PI read at `addr` returns: two 16-bit bus reads, at `addr` (bit 0 ignored) and 2
    /// bytes on, so a read that is not word-aligned returns the word *starting there*.
    fn read_cart(&self, addr: u32) -> u32 {
        let a = addr & !1;
        if self.device_answers(a) {
            return u32::from_be_bytes(std::array::from_fn(|i| self.cart_byte(a + i as u32)));
        }
        match (a - 0x1000_0000) as usize {
            offset if offset + 4 <= self.cartridge.rom().len() => {
                u32::from_be_bytes(self.cartridge.rom()[offset..offset + 4].try_into().unwrap())
            }
            _ => open_bus(a),
        }
    }
}

/// What a PI read finds where no device answers: the low 16 address bits in both halves.
fn open_bus(addr: u32) -> u32 {
    (addr & 0xFFFF) * 0x0001_0001
}

impl Bus for SystemBus {
    fn elapse(&mut self, cycles: u64) {
        self.owed += cycles;
        self.credited += cycles;
    }

    fn read_wait(&mut self, addr: u32, size: u64) -> u64 {
        let cycles = match addr {
            0..=0x03EF_FFFF => bus_timing::rdram_read(size, self.vi.shows_from_bank(addr)),
            0x0500_0000..=0x1FBF_FFFF | 0x1FD0_0000..=0x7FFF_FFFF => {
                self.catch_up();
                // The latch is the RCP's own answer, unless a device drives the bus or the latch
                // fades before the answer is back.
                let latched = self
                    .cart_latch
                    .is_some_and(|(_, left)| left >= bus_timing::RCP_READ);
                if latched && !self.device_answers(addr & !1) {
                    bus_timing::RCP_READ
                } else if in_domain_2(addr) {
                    bus_timing::cartridge_read(self.pi.dom2)
                } else {
                    bus_timing::cartridge_read(self.pi.dom1)
                }
            }
            _ => bus_timing::register_read(addr),
        };
        cycles - 1
    }

    fn write_drain(&mut self, addr: u32) -> u64 {
        bus_timing::write_drain(addr)
    }

    // The PI bus reads a halfword pair from the address, whatever the width asked for, and the CPU
    // picks its part from the word it assumes starts at the aligned address (n64brew `Memory map`).
    fn read8(&mut self, addr: u32) -> u8 {
        if (0x1000_0000..=0x1FBF_FFFF).contains(&addr) {
            (self.read32_at(addr & !1) >> ((3 - (addr & 3)) * 8)) as u8
        } else {
            let word = self.read32(addr & !3);
            (word >> ((3 - (addr & 3)) * 8)) as u8
        }
    }

    fn read16(&mut self, addr: u32) -> u16 {
        if (0x1000_0000..=0x1FBF_FFFF).contains(&addr) {
            (self.read32_at(addr) >> ((2 - (addr & 2)) * 8)) as u16
        } else {
            let word = self.read32(addr & !3);
            (word >> ((2 - (addr & 2)) * 8)) as u16
        }
    }

    fn store8(&mut self, addr: u32, register: u64) {
        if self.mi.repeat() && addr < 0x0080_0000 {
            let word = ((register as u32) << ((3 - (addr & 3)) * 8)) as u64;
            self.repeat_write(addr, (word << 32) | word);
        } else if size_blind(addr) {
            self.store_narrow(addr, register, (3 - (addr & 3)) * 8);
        } else {
            self.write8(addr, register as u8);
        }
    }

    fn store16(&mut self, addr: u32, register: u64) {
        if self.mi.repeat() && addr < 0x0080_0000 {
            let word = ((register as u32) << ((2 - (addr & 2)) * 8)) as u64;
            self.repeat_write(addr, (word << 32) | word);
        } else if size_blind(addr) {
            self.store_narrow(addr, register, (2 - (addr & 2)) * 8);
        } else {
            self.write16(addr, register as u16);
        }
    }

    fn write64(&mut self, addr: u32, value: u64) {
        if self.mi.repeat() && addr < 0x0080_0000 {
            self.repeat_write(addr, value);
            return;
        }
        self.write32(addr & !7, (value >> 32) as u32);
        if !size_blind(addr) {
            self.write32((addr & !7) + 4, value as u32);
        }
    }

    // The RCP register windows are listed before the stub that catches the rest of 0x04xxxxxx.
    #[allow(clippy::match_overlapping_arm)]
    fn read32(&mut self, addr: u32) -> u32 {
        let a = (addr & !3) as usize;
        // A read of the RSP's or RDP's registers can neither start the RSP nor move MI's line, and
        // the timed devices change nothing it returns; what it may see is the RSP's own work.
        if (SP_MEMORY..RSP_REACH).contains(&addr) {
            self.sync_rsp();
        }
        if addr >= DEVICE_BASE {
            self.catch_up();
        }
        match addr {
            0..=0x007F_FFFF => self.rdram.read32(a),
            // DMEM and IMEM repeat through the 256 KiB window.
            0x0400_0000..=0x0403_FFFF => {
                let a = a & 0x1FFF;
                u32::from_be_bytes(self.sp_mem[a..a + 4].try_into().unwrap())
            }
            0x0404_0000..=0x0407_FFFF => self.rsp.read_reg(addr >> 2),
            0x0408_0000..=0x040F_FFFF if addr & 4 == 0 => self.rsp.pc(),
            0x0410_0000..=0x041F_FFFF => {
                self.rdp.clock3 = (self.advanced + self.owed) * 2;
                self.rdp.read(addr)
            }
            0x0430_0000..=0x043F_FFFF => self.mi.read(addr),
            0x0440_0000..=0x044F_FFFF => self.vi.read(addr),
            0x0450_0000..=0x045F_FFFF => self.ai.read(addr),
            0x0460_0000..=0x046F_FFFF => self.pi.read(addr),
            0x0480_0000..=0x048F_FFFF => self
                .si
                .read(addr, self.mi.interrupt() & Source::Si as u32 != 0),
            // The RDRAM registers repeat every 64 bytes (nemu64-test, "rdram-regs").
            0x03F0_0000..=0x03F7_FFFF => self.rdram_regs[((addr >> 2) & 15) as usize],
            0x0404_0000..=0x04FF_FFFF => self.stub_regs.get(&(addr & !3)).copied().unwrap_or(0),
            0x13FF_0020..=0x13FF_021F => {
                let a = (addr - 0x13FF_0020) as usize & !3;
                u32::from_be_bytes(self.isviewer.buffer[a..a + 4].try_into().unwrap())
            }
            // A read completes a pending write: it sees the latched word once, then the bus is free.
            0x1000_0000..=0x1FBF_FFFF => self.read32_at(addr),
            0x0800_0000..=0x0FFF_FFFF if self.device_answers(addr) => self.read32_at(addr),
            0x1FC0_07C0..=0x1FC0_07FF => {
                let a = (addr - 0x1FC0_07C0) as usize & !3;
                u32::from_be_bytes(self.pif_ram[a..a + 4].try_into().unwrap())
            }
            0x0500_0000..=0x0FFF_FFFF | 0x1FD0_0000..=0x7FFF_FFFF => open_bus(addr),
            _ => 0,
        }
    }

    #[allow(clippy::match_overlapping_arm)]
    fn write32(&mut self, addr: u32, value: u32) {
        let a = (addr & !3) as usize;
        if (SP_MEMORY..RSP_REACH).contains(&addr) {
            self.sync_rsp();
        }
        if addr >= RCP_REGISTERS {
            self.touch_registers_to_write(addr);
        }
        match addr {
            0..=0x007F_FFFF if self.mi.repeat() => {
                let word = value as u64;
                self.repeat_write(addr, (word << 32) | word);
            }
            0..=0x007F_FFFF => self.rdram.write32(a, value),
            0x0400_0000..=0x0403_FFFF => {
                let a = a & 0x1FFF;
                self.sp_mem[a..a + 4].copy_from_slice(&value.to_be_bytes());
                self.rsp.imem_written(a as u32, 4);
            }
            0x0404_0000..=0x0407_FFFF => {
                let mut env = Env {
                    sp: &mut self.sp_mem,
                    rdram: &mut self.rdram,
                    dp: &mut self.rdp,
                    dp_synced: false,
                };
                self.rsp.write_reg(addr >> 2, value, &mut env);
                let synced = env.dp_synced;
                if synced {
                    self.mi.raise(Source::Dp);
                }
                self.sync_sp_interrupt();
            }
            0x0408_0000..=0x040F_FFFF if addr & 4 == 0 => self.rsp.set_pc(value),
            0x0410_0000..=0x041F_FFFF => {
                if self.rdp.write(addr, value, &mut self.rdram, &self.sp_mem) {
                    self.mi.raise(Source::Dp);
                }
            }
            0x0430_0000..=0x043F_FFFF => self.mi.write(addr, value),
            0x0440_0000..=0x044F_FFFF => {
                if self.vi.write(addr, value) {
                    self.mi.clear(Source::Vi);
                }
            }
            0x0450_0000..=0x045F_FFFF => {
                if self.ai.write(addr, value) {
                    self.mi.clear(Source::Ai);
                }
            }
            0x0460_0000..=0x046F_FFFF => {
                if self.pi.write(addr, value) {
                    self.mi.clear(Source::Pi);
                }
            }
            0x0480_0000..=0x048F_FFFF => {
                if self.si.write(addr, value, &mut self.pif_ram) {
                    self.mi.clear(Source::Si);
                }
            }
            0x03F0_0000..=0x03F7_FFFF => self.rdram_regs[((addr >> 2) & 15) as usize] = value,
            0x0404_0000..=0x04FF_FFFF => {
                self.stub_regs.insert(addr & !3, value);
            }
            0x13FF_0014 => {
                let len = (value as usize).min(self.isviewer.buffer.len());
                let text = String::from_utf8_lossy(&self.isviewer.buffer[..len]).into_owned();
                self.isviewer.output.push_str(&text);
            }
            0x13FF_0020..=0x13FF_021F => {
                let a = (addr - ISVIEWER_BASE - 0x20) as usize & !3;
                self.isviewer.buffer[a..a + 4].copy_from_slice(&value.to_be_bytes());
            }
            0x1FC0_07C0..=0x1FC0_07FF => {
                let a = (addr - 0x1FC0_07C0) as usize & !3;
                self.pif_ram[a..a + 4].copy_from_slice(&value.to_be_bytes());
                self.si.direct_write(&mut self.pif_ram);
            }
            // The PI latches a write to the cartridge bus and is busy with it a while; the ROM
            // itself ignores it. A write while busy is ignored, and so is one that no device
            // answers while the bus still holds the last word: only the first of several matters
            // (nemu64-test, cart-writing), however far apart line fills put them.
            0x0500_0000..=0x1FBF_FFFF | 0x1FD0_0000..=0x7FFF_FFFF
                if self.cart_write_busy == 0
                    && (self.cart_latch.is_none() || self.device_answers(addr)) =>
            {
                let d = if in_domain_2(addr) {
                    self.pi.dom2
                } else {
                    self.pi.dom1
                };
                // The SRAM keeps the word, the Flash takes it as a command or as its mode says;
                // every other device here ignores it.
                if let Some(offset) = self.flash_offset(addr & !3) {
                    if offset == CIR_OFFSET {
                        self.flash.command(value);
                    } else {
                        for (i, byte) in value.to_be_bytes().into_iter().enumerate() {
                            self.flash.write_byte(offset + i as u32, byte);
                        }
                    }
                }
                for (i, byte) in value.to_be_bytes().into_iter().enumerate() {
                    if let Some(slot) = self.sram_slot((addr & !3) + i as u32) {
                        *slot = byte;
                    }
                }
                self.cart_write_busy = bus_timing::cartridge_write_busy(d);
                self.cart_latch = Some((value, CART_LATCH_CYCLES.max(self.cart_write_busy)));
                self.pi.set_io_busy(true);
            }
            _ => {}
        }
    }
}

/// Whether the RCP, not the RDRAM, answers: it ignores the access size (n64brew `Memory map`).
fn size_blind(addr: u32) -> bool {
    addr >= 0x03F0_0000
}

/// Narrow and wide stores, which the register and memory windows of the RCP, the PI bus and the PIF
/// take as one 32-bit write of whatever the CPU put on the bus: the register, shifted into place
/// for SB and SH, and for SD its upper word only.
impl SystemBus {
    fn store_narrow(&mut self, addr: u32, register: u64, shift: u32) {
        self.write32(addr & !3, (register as u32) << shift);
    }
}

/// The console: CPU and bus, stepped together.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct N64 {
    pub cpu: Vr4300,
    pub bus: SystemBus,
}

impl N64 {
    /// A console with `cartridge` inserted, not yet booted (see [`crate::n64::boot`]).
    pub fn new(cartridge: Cartridge) -> Self {
        Self {
            cpu: Vr4300::new(),
            bus: SystemBus::new(cartridge),
        }
    }

    /// The picture the video interface is showing now, if it shows one.
    pub fn frame(&self) -> Option<Frame> {
        self.bus
            .vi
            .scan_out(&self.bus.rdram, &self.bus.rdp.hidden_bits())
    }

    /// Plugs a standard controller into `port` (0..4) in the given state, or unplugs it. A game
    /// sees the state at its next controller read.
    pub fn set_controller(&mut self, port: usize, state: Option<ControllerState>) {
        self.bus.si.pif.set_controller(port, state);
    }

    /// Whether [`Self::take_audio`] has anything to hand over.
    pub(crate) fn has_audio(&self) -> bool {
        self.bus.ai.has_samples()
    }

    /// The stereo frames the audio interface has played since the last call, at
    /// [`Self::audio_sample_rate`].
    pub fn take_audio(&mut self) -> Vec<(i16, i16)> {
        self.bus.ai.take_samples()
    }

    /// The rate, in Hz, the DAC is set to play at.
    pub fn audio_sample_rate(&self) -> f64 {
        self.bus.ai.sample_rate()
    }

    /// One CPU step, then the RCP catches up and MI drives the CPU's interrupt line.
    ///
    /// Inlined into [`Self::run`]'s loop, so a batch pays no call per instruction around the CPU's.
    #[inline(always)]
    pub fn step(&mut self) {
        let before = self.cpu.cycles();
        self.cpu.step(&mut self.bus);
        self.bus.tick(self.cpu.cycles() - before);
        self.cpu.set_interrupt_line(0, self.bus.mi.line());
    }

    /// Runs up to `steps` steps, each exactly [`Self::step`], and returns how many ran. It stops
    /// early after the step in which the video interface ended a frame or the audio interface
    /// played the first sound since it was last taken, and before any step that would start at
    /// or past CPU cycle `until_cycle`: the moments a frontend has something to look at.
    ///
    /// A frontend runs this once per batch instead of a step per call (nr-99pa.6); what the
    /// machine does is the same either way. The steps of a loop that only waits are counted
    /// without being run (nr-99pa.16).
    pub fn run(&mut self, steps: u64, until_cycle: u64) -> u64 {
        let frames = self.bus.vi.frames();
        let had_audio = self.has_audio();
        let mut ran = 0;
        while ran < steps && self.cpu.cycles() < until_cycle {
            let line_shown = self.cpu.cp0().cause() & CAUSE_IP2 != 0;
            if line_shown != self.bus.mi.line() {
                self.step();
                ran += 1;
            } else {
                let most = (steps - ran).min(until_cycle - self.cpu.cycles());
                ran += self.run_cpu(line_shown, most, until_cycle);
            }
            if self.bus.vi.frames() != frames || (!had_audio && self.has_audio()) {
                break;
            }
        }
        self.bus.sync_rsp();
        ran
    }

    /// Up to `most` steps (at least one), none starting at or past CPU cycle `until`, while the
    /// CPU's interrupt line shows MI's, which is `shown`. Each is [`Self::step`] less what cannot
    /// change: MI's line is folded into CP0 only when it moves, and the devices are only counted
    /// the cycles they are owed until one is due. A register write that could move the line makes
    /// them due ([`SystemBus::touch_registers_to_write`]); the RSP, while it runs, is ticked after
    /// every step that might show what it does, and can move the line itself; over work of its own
    /// it is left behind and run at once (nr-99pa.23). The run ends after the step in which a device was due,
    /// which is where a frame or a first sound appears, or in which the line moved.
    #[inline(always)]
    fn run_cpu(&mut self, shown: bool, most: u64, until: u64) -> u64 {
        let ran = self.cpu.run_steps(
            &mut self.bus,
            most,
            until,
            |bus, cycles| {
                if bus.owed + cycles - bus.credited >= bus.due {
                    bus.tick(cycles);
                    true
                } else if bus.lag + cycles < bus.slack {
                    // All the RSP would do is its own, and the step touched nothing of its:
                    // an access zeroes the slack. So MI's line cannot have moved either.
                    bus.lag += cycles;
                    bus.lag_single = cycles == 1;
                    bus.owed += cycles - std::mem::take(&mut bus.credited);
                    false
                } else if bus.rsp.needs_tick() {
                    bus.run_rsp_step(cycles);
                    bus.mi.line() != shown
                } else {
                    bus.owed += cycles - std::mem::take(&mut bus.credited);
                    false
                }
            },
            |bus, most| bus.pass_waiting(most, shown),
        );
        if self.bus.mi.line() != shown {
            self.cpu.set_interrupt_line(0, !shown);
        }
        ran
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cart(fill: impl Fn(&mut Vec<u8>)) -> Cartridge {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        fill(&mut rom);
        Cartridge::from_bytes(&rom).unwrap()
    }

    fn bus() -> SystemBus {
        SystemBus::new(cart(|_| {}))
    }

    // ---- A CPU that only waits (nr-99pa.16). ----

    /// A console whose CPU sits in `b .` with its interrupt line enabled, and `handler` at the
    /// interrupt vector, ended by ERET.
    fn waiting(handler: &[u32], setup: impl Fn(&mut SystemBus)) -> N64 {
        const ERET: u32 = 0x4200_0018;
        let mut n = N64::new(cart(|_| {}));
        n.bus.write32(0x1000, 0x1000_FFFF); // b .
        n.bus.write32(0x1004, 0);
        for (i, word) in handler.iter().chain(&[ERET]).enumerate() {
            n.bus.write32(0x180 + 4 * i as u32, *word);
        }
        setup(&mut n.bus);
        n.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        // Status: IE and IM2, the line MI drives.
        n.cpu.cp0_mut().write(12, 0x401);
        n
    }

    /// Runs `steps` steps of `n` both ways, in batches, and compares what is left.
    fn runs_as_stepped(n: N64, steps: u64) {
        let (mut stepped, mut run) = (n.clone(), n);
        for _ in 0..steps {
            stepped.step();
        }
        let mut left = steps;
        while left > 0 {
            left -= run.run(left.min(1009), u64::MAX);
        }
        assert_eq!(
            crate::n64::lockstep::compare(&mut stepped, &mut run),
            vec![],
            "after {steps} steps"
        );
    }

    /// How often the handler has counted an interrupt after `steps` steps.
    fn taken(n: &N64, steps: u64) -> u64 {
        let mut n = n.clone();
        for _ in 0..steps {
            n.step();
        }
        n.cpu.gpr(8)
    }

    /// LUI k0, `upper`; SW `value` (in k1, which this sets), `offset`(k0).
    fn store(upper: u32, offset: u32, value: u32) -> [u32; 3] {
        [
            0x3C1A_0000 | upper,
            0x241B_0000 | value,
            0xAF5B_0000 | offset,
        ]
    }

    // ---- A CPU that works beside the RSP (nr-99pa.23). ----

    const fn lw(rt: u32, rs: u32, offset: u32) -> u32 {
        0x8C00_0000 | rs << 21 | rt << 16 | offset
    }
    const fn sw(rt: u32, rs: u32, offset: u32) -> u32 {
        0xAC00_0000 | rs << 21 | rt << 16 | offset
    }
    const fn lui(rt: u32, upper: u32) -> u32 {
        0x3C00_0000 | rt << 16 | upper
    }
    const fn addiu(rt: u32, rs: u32, imm: u32) -> u32 {
        0x2400_0000 | rs << 21 | rt << 16 | (imm & 0xFFFF)
    }
    const fn addu(rd: u32, rs: u32, rt: u32) -> u32 {
        rs << 21 | rt << 16 | rd << 11 | 0x21
    }
    const fn bne(rs: u32, rt: u32, words: i32) -> u32 {
        0x1400_0000 | rs << 21 | rt << 16 | (words as u32 & 0xFFFF)
    }

    /// An RSP program that over and over counts into DMEM, adds what the CPU left there, spins
    /// `spins` times on its own, and fetches by DMA what the CPU wrote to RDRAM.
    fn working_rsp(spins: u32) -> Vec<u32> {
        vec![
            addiu(1, 1, 1),
            sw(1, 0, 0x100),
            lw(2, 0, 0x104),
            addu(3, 3, 2),
            addiu(9, 0, spins),
            bne(9, 0, -1),
            addiu(9, 9, 0xFFFF),
            sw(3, 0, 0x108),
            addiu(4, 0, 0x200),
            0x4084_0000, // mtc0 r4,DMA_SPADDR
            addiu(5, 0, 0x2000),
            0x4085_0800, // mtc0 r5,DMA_RAMADDR
            addiu(6, 0, 7),
            0x4086_1000, // mtc0 r6,DMA_RDLEN
            0x4007_3000, // mfc0 r7,DMA_BUSY
            bne(7, 0, -2),
            0,
            lw(8, 0, 0x200),
            sw(8, 0, 0x10C),
            0x400A_6000, // mfc0 r10,DPC_CLOCK
            sw(10, 0, 0x110),
            0x0800_0000, // j 0
            0,
        ]
    }

    /// A console whose CPU runs `body` over and over (r8 the SP memory, r9 the SP registers,
    /// r10 SP_PC, r11 the DPC registers, r12 cached and r13 uncached RDRAM; r14 counts the
    /// loops) while the RSP runs `rsp`.
    fn beside(body: &[u32], rsp: &[u32]) -> N64 {
        let mut n = N64::new(cart(|_| {}));
        let mut program = vec![
            lui(8, 0xA400),
            lui(9, 0xA404),
            lui(10, 0xA408),
            lui(11, 0xA410),
            lui(12, 0x8000),
            lui(13, 0xA000),
        ];
        let top = 0x8000_1000 + 4 * program.len() as u32;
        program.extend_from_slice(body);
        program.extend([addiu(14, 14, 1), 0x0800_0000 | (top >> 2 & 0x03FF_FFFF), 0]);
        for (i, word) in program.iter().enumerate() {
            n.bus.write32(0x1000 + 4 * i as u32, *word);
        }
        for (i, word) in rsp.iter().enumerate() {
            n.bus.write32(0x0400_1000 + 4 * i as u32, *word);
        }
        n.bus.write32(0x0404_0010, 1); // CLR_HALT
        n.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        n
    }

    /// Work of the CPU's own, `loops` times round.
    fn busy(loops: u32) -> [u32; 4] {
        [
            addiu(15, 0, loops),
            addu(16, 16, 15),
            bne(15, 0, -2),
            addiu(15, 15, 0xFFFF),
        ]
    }

    /// Runs `body` beside [`working_rsp`] both ways, for RSP loops of several lengths.
    fn works_as_stepped(body: &[u32]) {
        for spins in [0, 7, 40] {
            let n = beside(body, &working_rsp(spins));
            runs_as_stepped(n, 20_000 + u64::from(spins));
        }
    }

    #[test]
    fn a_cpu_reading_what_a_working_rsp_writes_sees_what_stepping_sees() {
        // DMEM, SP_PC, SP_STATUS and the DP clock, each kept in RDRAM.
        for (base, offset) in [(8, 0x100), (8, 0x108), (10, 0), (9, 0x10), (11, 0x10)] {
            for loops in [1, 30] {
                let mut body = busy(loops).to_vec();
                body.extend([lw(17, base, offset), addu(18, 18, 17), sw(18, 12, 0x3000)]);
                works_as_stepped(&body);
            }
        }
    }

    #[test]
    fn a_cpu_writing_what_a_working_rsp_reads_leaves_what_stepping_leaves() {
        // DMEM, and RDRAM the RSP fetches by DMA.
        for (base, offset) in [(8, 0x104), (13, 0x2000)] {
            for loops in [1, 30] {
                let mut body = busy(loops).to_vec();
                body.push(sw(14, base, offset));
                works_as_stepped(&body);
            }
        }
    }

    #[test]
    fn a_cpu_patching_a_working_rsps_code_leaves_what_stepping_leaves() {
        // The first instruction becomes addiu r1,r1,k for a k that changes, then SP_PC is written.
        let mut body = busy(30).to_vec();
        body.extend([lui(17, 0x2421), addu(17, 17, 14), sw(17, 8, 0x1000)]);
        works_as_stepped(&body);
        let mut body = busy(200).to_vec();
        body.push(sw(0, 10, 0));
        works_as_stepped(&body);
    }

    #[test]
    fn a_waiting_machine_takes_the_video_interrupt_as_stepping_does() {
        // The handler acknowledges VI and counts in r8.
        let mut handler = store(0xA440, 0x10, 0).to_vec();
        handler.push(0x2508_0001); // addiu r8,r8,1
        let n = waiting(&handler, |b| {
            b.write32(0x0430_000C, 0b10 << 6); // MI_MASK: VI on
            b.write32(0x0440_0000, 3);
            b.write32(0x0440_0018, 10); // V_TOTAL: a frame every few thousand cycles
            b.write32(0x0440_001C, 3093);
            b.write32(0x0440_000C, 2);
        });
        assert!(
            taken(&n, 200_001) > 3,
            "the interrupt is taken again and again"
        );
        for steps in [1, 100_000, 200_001] {
            runs_as_stepped(n.clone(), steps);
        }
    }

    /// An RSP program that counts down from `spins`, raises its interrupt, and starts over.
    fn start_interrupting_rsp(b: &mut SystemBus, spins: u32) {
        let program = [
            0x2401_0000 | spins, // addiu r1,r0,spins
            0x1420_FFFF,         // bne r1,r0,.
            0x2421_FFFF,         // addiu r1,r1,-1
            0x2402_0010,         // addiu r2,r0,SET_INTR
            0x4082_2000,         // mtc0 r2,SP_STATUS
            0x0800_0000,         // j 0
            0,
        ];
        for (i, w) in program.iter().enumerate() {
            b.write32(0x0400_1000 + 4 * i as u32, *w);
        }
        b.write32(0x0404_0010, 1); // CLR_HALT
    }

    #[test]
    fn a_waiting_machine_takes_the_video_interrupt_while_the_rsp_runs_as_stepping_does() {
        // The handler acknowledges VI and the RSP, and counts in r8.
        let mut handler = store(0xA440, 0x10, 0).to_vec();
        handler.extend(store(0xA404, 0x10, 1 << 3)); // SP_STATUS: CLR_INTR
        handler.push(0x2508_0001); // addiu r8,r8,1
        let n = waiting(&handler, |b| {
            start_interrupting_rsp(b, 0x4000); // long enough for the video to interrupt first
            b.write32(0x0430_000C, 0b10 | 0b10 << 6); // MI_MASK: SP and VI on
            b.write32(0x0440_0000, 3);
            b.write32(0x0440_0018, 10);
            b.write32(0x0440_001C, 3093);
            b.write32(0x0440_000C, 6); // V_INTR: not where the frame ends
        });
        assert!(taken(&n, 200_000) > 3, "both interrupts are taken");
        // A run still ends on the step in which a frame did.
        let mut stepped = n.clone();
        let mut steps = 0;
        while stepped.bus.vi.frames() == 0 {
            stepped.step();
            steps += 1;
        }
        assert_eq!(n.clone().run(u64::MAX, u64::MAX), steps);
        runs_as_stepped(n, 200_001);
    }

    #[test]
    fn a_waiting_machine_runs_the_rsp_and_takes_its_interrupt_as_stepping_does() {
        // The handler drops the RSP's interrupt and counts in r8.
        let mut handler = store(0xA404, 0x10, 1 << 3).to_vec(); // SP_STATUS: CLR_INTR
        handler.push(0x2508_0001); // addiu r8,r8,1
        // However long the RSP's own loop is, its interrupt lands on either step of the CPU's.
        for spins in 20..32 {
            let n = waiting(&handler, |b| {
                start_interrupting_rsp(b, spins);
                b.write32(0x0430_000C, 0b10); // MI_MASK: SP on
            });
            assert!(
                taken(&n, 20_000) > 3,
                "the interrupt is taken again and again"
            );
            runs_as_stepped(n, 20_000 + u64::from(spins));
        }
    }

    #[test]
    fn a_waiting_machine_runs_the_rsps_dmas_and_rdp_commands_as_stepping_does() {
        // The handler drops the RDP's and the RSP's interrupts and counts in r8.
        let mut handler = store(0xA430, 0, 1 << 11).to_vec(); // MI_MODE: clear DP
        handler.extend(store(0xA404, 0x10, 1 << 3)); // SP_STATUS: CLR_INTR
        handler.push(0x2508_0001); // addiu r8,r8,1
        // Over and over: a DMA into DMEM, a Sync Full, the RDP's clock stored, the interrupt.
        let program = [
            0x4080_0000, // mtc0 r0,DMA_SPADDR
            0x2401_2000, // addiu r1,r0,0x2000
            0x4081_0800, // mtc0 r1,DMA_RAMADDR
            0x2402_00FF, // addiu r2,r0,0xFF
            0x4082_1000, // mtc0 r2,DMA_RDLEN
            0x4003_3000, // mfc0 r3,DMA_BUSY
            0x1460_FFFE, // bne r3,r0,.-4
            0,
            0x2404_3000, // addiu r4,r0,0x3000
            0x4084_4000, // mtc0 r4,DPC_START
            0x2484_0008, // addiu r4,r4,8
            0x4084_4800, // mtc0 r4,DPC_END
            0x4005_6000, // mfc0 r5,DPC_CLOCK
            0xAC05_0100, // sw r5,0x100(r0)
            0x2406_0010, // addiu r6,r0,SET_INTR
            0x4086_2000, // mtc0 r6,SP_STATUS
            0x0800_0000, // j 0
            0,
        ];
        let n = waiting(&handler, |b| {
            b.write32(0x3000, 0x2900_0000); // Sync Full
            for (i, w) in program.iter().enumerate() {
                b.write32(0x0400_1000 + 4 * i as u32, *w);
            }
            b.write32(0x0430_000C, 0b10 | 0b10 << 10); // MI_MASK: SP and DP on
            b.write32(0x0404_0010, 1); // CLR_HALT
        });
        assert!(
            taken(&n, 20_000) > 3,
            "the interrupts are taken again and again"
        );
        for steps in [1, 77, 20_000, 20_001] {
            runs_as_stepped(n.clone(), steps);
        }
    }

    #[test]
    fn the_dpc_window_reaches_the_rdp_and_sync_full_raises_the_dp_interrupt() {
        let mut b = bus();
        b.write32(0x0000_1000, 0x2900_0000);
        b.write32(0x0000_1004, 0);
        b.write32(0x0430_000C, 1 << 11); // MI_MASK: set the DP mask bit
        b.write32(0x0410_0000, 0x1000);
        // The window mirrors every 0x20 bytes.
        assert_eq!(b.read32(0x0411_0020), 0x1000);
        assert!(!b.mi.line());
        b.write32(0x0410_0024, 0x1008);
        assert_eq!(b.read32(0x0410_0008), 0x1008);
        assert!(b.mi.line());
    }

    #[test]
    fn the_rdp_clock_runs_at_four_thirds_of_the_cpu_clock_in_24_bits_and_ignores_writes() {
        let mut b = bus();
        let first = b.read32(0x0410_0010);
        b.tick(30_000);
        let delta = b.read32(0x0410_0010).wrapping_sub(first) & 0x00FF_FFFF;
        // The RDP clock is the CPU's Count (half the CPU clock) times 4/3: 2/3 of the CPU cycles.
        assert_eq!(delta, 20_000);
        b.write32(0x0410_0010, 0x00AB_CDEF);
        let after = b.read32(0x0410_0010);
        assert!(
            after.wrapping_sub(first) & 0x00FF_FFFF < 20_100,
            "a write moved it"
        );
        // 24 bits: far past 2^24 RDP cycles the upper byte is still zero.
        b.tick(30_000_000);
        assert_eq!(b.read32(0x0410_0010) >> 24, 0);
        // 30,030,000 CPU cycles in all: 20,020,000 RDP cycles, wrapped.
        assert_eq!(
            b.read32(0x0410_0010).wrapping_sub(first) & 0x00FF_FFFF,
            20_020_000 & 0x00FF_FFFF
        );
    }

    #[test]
    fn an_rsp_instruction_takes_one_rdp_clock_cycle() {
        // One CPU cycle per tick runs at most one RSP instruction a tick; one big tick runs them
        // all, each of which must still read its own time.
        for (ticks, cycles) in [(200, 1), (1, 200), (7, 29)] {
            an_rsp_program_reads_ten_clock_cycles_across_ten_instructions(ticks, cycles);
        }
    }

    fn an_rsp_program_reads_ten_clock_cycles_across_ten_instructions(ticks: u32, cycles: u64) {
        let mut b = bus();
        const NOP: u32 = 0;
        let mfc0 = |rt: u32| 0x4000_0000 | rt << 16 | 12 << 11; // MFC0 rt, DPC_CLOCK
        let sw = |rt: u32, at: u32| 0xAC00_0000 | rt << 16 | at;
        let program = [
            mfc0(26),
            NOP,
            NOP,
            NOP,
            NOP,
            0x0005_2140, // SLL a0, a1, 5
            NOP,
            NOP,
            NOP,
            NOP,
            mfc0(27),
            sw(26, 0xFF8),
            sw(27, 0xFFC),
            0x0000_000D, // BREAK
        ];
        for (i, w) in program.iter().enumerate() {
            b.write32(0x0400_1000 + 4 * i as u32, *w);
        }
        b.write32(0x0404_0010, 1); // SP_STATUS: clear halt
        for _ in 0..ticks {
            b.tick(cycles);
        }
        let delta = b.read32(0x0400_0FFC).wrapping_sub(b.read32(0x0400_0FF8)) & 0x00FF_FFFF;
        // Ten instructions from one read to the next, SLL among them.
        assert_eq!(delta, 10);
    }

    #[test]
    fn the_vi_interrupt_reaches_the_cpu_line_and_a_v_current_write_drops_it() {
        let mut b = bus();
        b.write32(0x0430_000C, 0b10 << 6); // MI_MASK: VI on
        b.write32(0x0440_0000, 3);
        b.write32(0x0440_0018, 525);
        b.write32(0x0440_001C, 3093);
        b.write32(0x0440_000C, 2);
        assert!(!b.mi.line());
        b.tick(5_960);
        assert_eq!(b.read32(0x0440_0010), 2);
        assert!(b.mi.line());
        assert_eq!(b.read32(0x0430_0008) & 8, 8);
        b.write32(0x0440_0010, 0);
        assert!(!b.mi.line());
    }

    #[test]
    fn rdram_round_trips_every_access_width() {
        let mut b = bus();
        b.write64(0x100, 0x0123_4567_89AB_CDEF);
        assert_eq!(b.read64(0x100), 0x0123_4567_89AB_CDEF);
        assert_eq!(b.read32(0x104), 0x89AB_CDEF);
        assert_eq!(b.read16(0x106), 0xCDEF);
        assert_eq!(b.read8(0x101), 0x23);
        b.write8(0x103, 0xFF);
        assert_eq!(b.read32(0x100), 0x0123_45FF);
    }

    #[test]
    fn rdram_ends_where_the_installed_memory_does() {
        let mut b = bus();
        b.write32(0x007F_FFFC, 7);
        assert_eq!(b.read32(0x007F_FFFC), 7);
        b.write32(0x0080_0000, 9);
        assert_eq!(b.read32(0x0080_0000), 0);
    }

    #[test]
    fn rsp_dmem_and_imem_are_one_8k_window() {
        let mut b = bus();
        b.write32(0x0400_0000, 1);
        b.write32(0x0400_1FFC, 2);
        assert_eq!(b.sp_mem[3], 1);
        assert_eq!(b.read32(0x0400_1FFC), 2);
    }

    #[test]
    fn code_the_cpu_writes_over_rsp_code_that_has_run_is_what_runs_next() {
        const IMEM: u32 = 0x0400_1000;
        const SP_STATUS: u32 = 0x0404_0010;
        const SP_PC: u32 = 0x0408_0000;
        let mut b = bus();
        b.write32(IMEM, 0x2401_0001); // addiu r1,r0,1
        b.write32(IMEM + 4, 0x0000_000D); // break
        b.write32(SP_STATUS, 1); // CLR_HALT
        b.tick(100);
        assert_eq!(b.rsp.gpr[1], 1);
        b.write32(IMEM, 0x2401_0002); // addiu r1,r0,2
        b.write32(SP_PC, 0);
        b.write32(SP_STATUS, 1 | 1 << 2); // CLR_HALT | CLR_BROKE
        b.tick(100);
        assert_eq!(b.rsp.gpr[1], 2);
    }

    #[test]
    fn cartridge_rom_reads_big_endian_at_0x10000000() {
        let mut b = SystemBus::new(cart(|r| {
            r[0x100..0x108].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8])
        }));
        assert_eq!(b.read32(0x1000_0100), 0x0102_0304);
        assert_eq!(b.read16(0x1000_0100), 0x0102);
        assert_eq!(b.read8(0x1000_0101), 2);
        assert_eq!(b.read64(0x1000_0100), 0x0102_0304_0506_0708);
    }

    #[test]
    fn narrow_cartridge_reads_take_their_part_of_the_word_that_starts_at_the_address() {
        // n64brew: a halfword read at 0x10000002 returns the halfword at 0x10000004.
        let mut b = SystemBus::new(cart(|r| {
            r[0x100..0x106].copy_from_slice(&[1, 2, 3, 4, 5, 6])
        }));
        assert_eq!(b.read16(0x1000_0102), 0x0506);
        assert_eq!(b.read8(0x1000_0102), 5);
        assert_eq!(b.read8(0x1000_0103), 6);
        assert_eq!(b.read16(0x1000_0100), 0x0102);
    }

    #[test]
    fn writes_to_the_rom_are_dropped() {
        let mut b = bus();
        b.write32(0x1000_0100, 0xFFFF_FFFF);
        b.tick(1_000);
        assert_eq!(b.read32(0x1000_0100), 0);
    }

    #[test]
    fn a_cartridge_bus_write_is_read_back_while_the_pi_is_busy_with_it() {
        let mut b = bus();
        b.write32(0x1000_0100, 0x1234_5678);
        assert_eq!(b.read32(0x0460_0010) & 2, 2, "PI_STATUS I/O busy");
        b.write32(0x1000_0100, 0xFFFF_FFFF); // ignored: the PI is busy
        assert_eq!(
            b.read32(0x1000_0200),
            0x1234_5678,
            "any address reads the latch"
        );
        assert_eq!(b.read32(0x0460_0010) & 2, 0, "the read ends it");
        assert_eq!(
            b.read32(0x1000_0200),
            0,
            "the second read finds the ROM again"
        );
    }

    #[test]
    fn a_second_cartridge_bus_write_is_ignored_while_the_latch_is_held() {
        // The PI is done long before the latch fades; only the first of several writes matters
        // (nemu64-test, cart-writing), however far apart line fills put them.
        let mut b = bus();
        b.write32(0x1000_0100, 0x1234_5678);
        b.tick(60);
        assert_eq!(b.read32(0x0460_0010) & 2, 0, "the PI is done");
        b.write32(0x1000_0100, 0xFFFF_FFFF);
        assert_eq!(b.read32(0x1000_0100), 0x1234_5678);
    }

    #[test]
    fn discarded_cycles_never_reach_the_clocks() {
        let mut b = bus();
        let first = b.read32(0x0410_0010);
        b.elapse(3_000);
        b.discard_elapsed();
        assert_eq!(b.read32(0x0410_0010), first);
        // The next instruction's cycles are all its own.
        b.tick(30);
        assert_eq!(b.read32(0x0410_0010) - first, 20);
    }

    #[test]
    fn cycles_the_cpu_has_already_spent_show_in_the_clocks_and_count_once() {
        let mut b = bus();
        let first = b.read32(0x0410_0010);
        b.elapse(3_000);
        let elapsed = b.read32(0x0410_0010);
        assert_eq!(elapsed - first, 2_000);
        // The instruction's cycles hold the 3000 already told.
        b.tick(3_000);
        assert_eq!(b.read32(0x0410_0010), elapsed);
    }

    #[test]
    fn a_cartridge_bus_write_stays_visible_after_the_pi_is_done_with_it_and_then_decays() {
        let mut b = bus();
        b.write32(0x1000_0100, 0x1234_5678);
        b.tick(60);
        assert_eq!(b.read32(0x0460_0010) & 2, 0, "the PI is done");
        assert_eq!(b.read32(0x1000_0100), 0x1234_5678, "still visible");
        let mut b = bus();
        b.write32(0x1000_0100, 0x1234_5678);
        b.tick(330);
        assert_eq!(b.read32(0x1000_0100), 0, "decayed");
    }

    #[test]
    fn a_slow_cartridge_write_keeps_its_latch_for_as_long_as_the_pi_is_busy() {
        let mut b = bus();
        b.write32(0x0460_0014, 0x40); // PI_BSD_DOM1_LAT
        b.write32(0x0460_0018, 0x40); // PI_BSD_DOM1_PWD
        b.write32(0x1000_0100, 0x1234_5678);
        b.tick(300);
        assert_eq!(b.read32(0x0460_0010) & 2, 2, "still busy");
        assert_eq!(b.read32(0x1000_0100), 0x1234_5678);
    }

    /// Writes a word to the cartridge bus and returns whether the PI is still busy `cycles` on.
    fn cartridge_busy_after(b: &mut SystemBus, cycles: u64) -> bool {
        b.write32(0x1000_0100, 0x1234_5678);
        b.tick(cycles);
        b.read32(0x0460_0010) & 2 != 0
    }

    fn retail_timing(b: &mut SystemBus) {
        b.write32(0x0460_0014, 0x40);
        b.write32(0x0460_0018, 0x12);
        b.write32(0x0460_0020, 0x03);
    }

    #[test]
    fn a_cartridge_write_keeps_the_pi_busy_for_the_measured_134_rcp_cycles() {
        let mut b = bus();
        retail_timing(&mut b);
        assert!(cartridge_busy_after(&mut b, 200));
        let mut b = bus();
        retail_timing(&mut b);
        assert!(!cartridge_busy_after(&mut b, 201));
    }

    #[test]
    fn a_cartridge_write_with_its_timing_zeroed_still_keeps_the_pi_busy_a_while() {
        assert!(cartridge_busy_after(&mut bus(), 41));
        assert!(!cartridge_busy_after(&mut bus(), 42));
    }

    #[test]
    fn a_load_the_latch_fades_before_answering_takes_the_cartridge_buss_time() {
        let mut b = bus();
        retail_timing(&mut b);
        b.write32(0x1000_0100, 0x1234_5678);
        // The latch lasts 210 cycles: with 22 left it still answers, with 21 it has faded by then.
        b.tick(188);
        assert_eq!(b.read_wait(0x1000_0000, 4), 21);
        b.tick(1);
        assert_eq!(b.read_wait(0x1000_0000, 4), 215);
    }

    #[test]
    fn the_rsp_interrupt_follows_set_and_clear_intr_through_mi() {
        let mut b = bus();
        b.write32(0x0430_000C, 1 << 1); // MI mask: SET_SP
        b.write32(0x0404_0010, 1 << 4); // SET_INTR
        assert!(b.mi.line());
        assert_eq!(b.read32(0x0430_0008), 1);
        b.write32(0x0404_0010, 1 << 3); // CLR_INTR
        assert!(!b.mi.line());
    }

    #[test]
    fn the_rsp_runs_two_cycles_for_every_three_cpu_cycles() {
        let mut b = bus();
        b.write32(0x0400_1000, 0x2401_0001); // addiu r1,r0,1 in IMEM
        b.write32(0x0404_0010, 1); // CLR_HALT
        b.tick(1); // 2 RSP cycles' worth of budget: not yet one instruction (needs 3 units)
        assert_eq!(b.rsp.pc(), 0);
        b.tick(1);
        assert_eq!(b.rsp.pc(), 4);
        assert_eq!(b.read32(0x0408_0000), 4, "SP_PC reads the program counter");
    }

    #[test]
    fn dmem_and_imem_repeat_through_their_window() {
        let mut b = bus();
        b.write32(0x0400_0010, 0xCAFE_F00D);
        assert_eq!(b.read32(0x0400_2010), 0xCAFE_F00D);
        assert_eq!(b.read32(0x0402_0010), 0xCAFE_F00D);
    }

    #[test]
    fn narrow_stores_to_the_rcp_write_the_shifted_register_whole() {
        // n64brew: SB of 0x12345678 at offset 1 puts 0x56780000 on the bus, upper bits and all.
        let mut b = bus();
        b.write32(0x0400_0000, 0xFFFF_FFFF);
        b.store8(0x0400_0001, 0x1234_5678);
        assert_eq!(b.read32(0x0400_0000), 0x5678_0000);
        b.store16(0x0400_0006, 0x1234_5678);
        b.store16(0x0400_0004, 0x1234_5678);
        assert_eq!(b.read32(0x0400_0004), 0x5678_0000);
        // RDRAM does take the bytes.
        b.write32(0x100, 0xFFFF_FFFF);
        b.store8(0x101, 0x1234_5678);
        assert_eq!(b.read32(0x100), 0xFF78_FFFF);
    }

    #[test]
    fn a_doubleword_store_to_the_rcp_writes_its_upper_word_only() {
        let mut b = bus();
        b.write32(0x0400_0004, 0xBADD_ECAF);
        b.write64(0x0400_0000, 0x0102_0304_0506_0708);
        assert_eq!(b.read32(0x0400_0000), 0x0102_0304);
        assert_eq!(b.read32(0x0400_0004), 0xBADD_ECAF);
    }

    #[test]
    fn the_first_rdram_register_reads_as_the_device_type() {
        assert_eq!(bus().read64(0x03F0_0000), 0xB419_0010_0000_0000);
    }

    #[test]
    fn reads_past_the_rom_see_the_open_bus() {
        // n64brew, "Open bus behavior": the low 16 address bits in both halves.
        let mut b = bus();
        assert_eq!(b.read32(0x1000_DCB8), 0xDCB8_DCB8);
        assert_eq!(b.read32(0x0600_1234), 0x1234_1234);
    }

    #[test]
    fn pif_ram_is_the_last_64_bytes_of_the_pif_window() {
        let mut b = bus();
        // The last byte is the PIF command byte; bit 0 would ask for a joybus parse and be cleared.
        b.write32(0x1FC0_07FC, 0xAABB_CCDC);
        assert_eq!(b.pif_ram[60..], [0xAA, 0xBB, 0xCC, 0xDC]);
        assert_eq!(b.read32(0x1FC0_07FC), 0xAABB_CCDC);
    }

    #[test]
    fn mi_registers_are_reached_through_the_bus() {
        let mut b = bus();
        assert_eq!(b.read32(0x0430_0004), 0x0202_0102);
    }

    /// A bus whose cartridge carries 32 KiB of SRAM (libdragon's header, save type 3).
    fn sram_bus() -> SystemBus {
        SystemBus::new(cart(|r| {
            r[0x3C..0x3E].copy_from_slice(b"ED");
            r[0x3F] = 0x30;
        }))
    }

    #[test]
    fn sram_reads_back_what_the_cpu_wrote_and_mirrors() {
        let mut b = sram_bus();
        assert_eq!(b.sram.len(), 0x8000);
        b.write32(0x0800_0010, 0x1122_3344);
        b.tick(1_000);
        assert_eq!(b.read32(0x0800_0010), 0x1122_3344);
        assert_eq!(b.read32(0x0800_8010), 0x1122_3344, "32 KiB mirrors");
        assert_eq!(&b.sram[0x10..0x14], &[0x11, 0x22, 0x33, 0x44]);
        let mut none = bus();
        assert!(none.sram.is_empty());
        assert_eq!(
            none.read32(0x0800_0010),
            0x0010_0010,
            "open bus without SRAM"
        );
    }

    #[test]
    fn an_sram_read_straight_after_a_write_is_the_srams_and_not_the_written_word() {
        // The SRAM drives the bus, so the latch (the open bus's held value) is not what comes back.
        let mut b = sram_bus();
        b.sram[0x20..0x24].copy_from_slice(&[1, 2, 3, 4]);
        b.write32(0x0800_0010, 0x1122_3344);
        assert_eq!(b.read32(0x0800_0020), 0x0102_0304);
    }

    #[test]
    fn a_pi_rd_len_dma_writes_rdram_into_sram_and_wr_len_reads_it_back() {
        let mut b = sram_bus();
        for i in 0..0x40u32 {
            b.write8(0x2000 + i, i as u8 + 1);
        }
        b.write32(0x0460_0000, 0x2000);
        b.write32(0x0460_0004, 0x0800_0100);
        b.write32(0x0460_0008, 0x3F);
        b.tick(1_000_000);
        assert_eq!(b.read32(0x0430_0008) & 0x10, 0x10, "the PI interrupt");
        assert_eq!(b.sram[0x100], 1);
        assert_eq!(b.sram[0x13F], 0x40);
        b.write32(0x0460_0010, 2);
        b.write32(0x0460_0000, 0x3000);
        b.write32(0x0460_0004, 0x0800_0100);
        b.write32(0x0460_000C, 0x3F);
        b.tick(1_000_000);
        assert_eq!(b.read32(0x3000), 0x0102_0304);
        assert_eq!(b.read32(0x3000 + 0x3C), 0x3D3E_3F40);
    }

    /// A bus whose cartridge carries a 1 Mbit Flash (libdragon's header, save type 5).
    fn flash_bus() -> SystemBus {
        SystemBus::new(cart(|r| {
            r[0x3C..0x3E].copy_from_slice(b"ED");
            r[0x3F] = 0x50;
        }))
    }

    /// A CIR write, as libultra's `osEPiWriteIo` makes it, then the bus left until the PI is free.
    fn flash_command(b: &mut SystemBus, command: u32) {
        b.write32(0x0801_0000, command);
        b.tick(100);
        assert_eq!(b.read32(0x0460_0010) & 3, 0, "the PI is free again");
    }

    /// A PI DMA, `to_cart` from RDRAM to the cartridge bus (PI_RD_LEN) or back, run to its end.
    fn pi_dma(b: &mut SystemBus, dram: u32, cart: u32, len: u32, to_cart: bool) {
        b.write32(0x0460_0000, dram);
        b.write32(0x0460_0004, cart);
        b.write32(if to_cart { 0x0460_0008 } else { 0x0460_000C }, len - 1);
        b.tick(1_000_000);
        b.write32(0x0460_0010, 2);
    }

    #[test]
    fn a_flash_game_erases_programs_and_reads_back_a_page_as_libultra_does() {
        let mut b = flash_bus();
        assert_eq!(b.flash.array.len(), 128 * 1024);
        b.flash.restore(&vec![0; 128 * 1024]).unwrap();
        // osFlashReadId: the silicon id by an 8-byte DMA.
        flash_command(&mut b, 0xE100_0000);
        pi_dma(&mut b, 0x1000, 0x0800_0000, 8, false);
        assert_eq!(b.read32(0x1000), 0x1111_8001);
        assert_eq!(b.read32(0x1004), 0x00C2_001D);
        // osFlashSectorErase(0x80): sector 1.
        flash_command(&mut b, 0x4B00_0080);
        flash_command(&mut b, 0x7800_0000);
        assert!(b.flash.array[0x4000..0x8000].iter().all(|&x| x == 0xFF));
        assert_eq!(b.flash.array[0x3FFF], 0);
        // osFlashWriteBuffer, then osFlashWriteArray(0x80).
        for i in 0..128u32 {
            b.write8(0x2000 + i, i as u8 ^ 0x5A);
        }
        flash_command(&mut b, 0xB400_0000);
        pi_dma(&mut b, 0x2000, 0x0800_0000, 128, true);
        flash_command(&mut b, 0xA500_0080);
        // osFlashReadArray: page 0x80 by DMA.
        flash_command(&mut b, 0xF000_0000);
        pi_dma(&mut b, 0x3000, 0x0800_4000, 128, false);
        for i in 0..128u32 {
            assert_eq!(b.read8(0x3000 + i), i as u8 ^ 0x5A, "byte {i}");
        }
        assert_eq!(b.cartridge_save().map(|s| s.len()), Some(128 * 1024));
        assert_eq!(b.cartridge_save().unwrap()[0x4000], 0x5A);
    }

    #[test]
    fn a_flash_status_read_is_the_chips_and_not_the_written_command() {
        // osFlashReadStatus writes 0xD2 to the CIR and reads at once: the chip drives the bus,
        // so the word just written is not what comes back.
        let mut b = flash_bus();
        b.write32(0x0801_0000, 0xD200_0000);
        b.tick(20);
        assert_eq!(b.read32(0x0800_0000), 0x008C_008C);
    }

    #[test]
    fn flash_and_the_cartridge_save_are_absent_without_a_declaring_cartridge() {
        let mut b = bus();
        assert!(!b.flash.is_present());
        assert_eq!(b.cartridge_save(), None);
        b.write32(0x0801_0000, 0xE100_0000);
        b.tick(1_000);
        assert_eq!(b.read32(0x0800_0000), 0x0000_0000, "open bus");
    }

    #[test]
    fn the_cartridge_save_of_a_flash_game_is_its_flash() {
        let mut b = flash_bus();
        let kept: Vec<u8> = (0..128 * 1024).map(|i| (i * 3) as u8).collect();
        b.restore_cartridge_save(&kept).unwrap();
        assert_eq!(b.cartridge_save(), Some(&kept[..]));
        assert!(b.restore_cartridge_save(&[0; 0x8000]).is_err());
        assert_eq!(b.cartridge_save(), Some(&kept[..]));
    }

    #[test]
    fn a_pi_rd_len_dma_to_the_rom_changes_nothing() {
        let mut b = bus();
        b.write32(0x2000, 0xDEAD_BEEF);
        let before = b.cartridge.rom().to_vec();
        b.write32(0x0460_0000, 0x2000);
        b.write32(0x0460_0004, 0x1000_0000);
        b.write32(0x0460_0008, 3);
        b.tick(1_000_000);
        assert_eq!(b.cartridge.rom(), &before[..]);
        assert_eq!(b.read32(0x0430_0008) & 0x10, 0x10);
    }

    #[test]
    fn a_pi_dma_copies_the_cartridge_to_rdram_and_raises_the_pi_interrupt() {
        let mut b = SystemBus::new(cart(|r| {
            for (i, byte) in r[0x1000..0x1040].iter_mut().enumerate() {
                *byte = i as u8 + 1;
            }
        }));
        b.write32(0x0460_0000, 0x2000);
        b.write32(0x0460_0004, 0x1000_1000);
        b.write32(0x0460_000C, 0x3F);
        assert_eq!(b.read32(0x0460_0010) & 1, 1);
        assert_eq!(
            b.read32(0x2000),
            0,
            "nothing arrives before the transfer ends"
        );
        b.tick(1_000_000);
        assert_eq!(b.read32(0x0460_0010), 8);
        assert_eq!(b.read32(0x2000), 0x0102_0304);
        assert_eq!(b.read32(0x2000 + 0x3C), 0x3D3E_3F40);
        assert_eq!(b.read32(0x0430_0008) & 0x10, 0x10);
    }

    #[test]
    fn clearing_the_pi_status_interrupt_lowers_mi_s_pi_bit() {
        let mut b = bus();
        b.write32(0x0460_000C, 7);
        b.tick(1_000_000);
        b.write32(0x0460_0010, 2);
        assert_eq!(b.read32(0x0430_0008), 0);
        assert_eq!(b.read32(0x0460_0010), 0);
    }

    #[test]
    fn dma_past_the_end_of_the_rom_reads_the_open_bus() {
        let mut b = bus();
        b.write32(0x0460_0004, 0x1000_4000);
        b.write32(0x0460_000C, 3);
        b.tick(1_000_000);
        assert_eq!(b.read16(0), 0x4000);
    }

    #[test]
    fn isviewer_prints_the_buffer_up_to_the_length_written() {
        let mut b = bus();
        b.write32(0x13FF_0020, u32::from_be_bytes(*b"Hi!\n"));
        b.write32(0x13FF_0014, 4);
        assert_eq!(b.isviewer_output(), "Hi!\n");
    }

    /// The frame Krom's InputCPU sends: one controller poll on channel 0.
    fn write_poll_frame(b: &mut SystemBus, at: u32) {
        for (i, w) in [
            0xFF01_0401u32,
            0,
            0,
            0,
            0xFE00_0000,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
        ]
        .iter()
        .enumerate()
        {
            b.write32(at + 4 * i as u32, *w);
        }
    }

    fn si_write_dma(b: &mut SystemBus, dram: u32) {
        b.write32(0x0480_0000, dram);
        b.write32(0x0480_0010, 0x1FC0_07C0);
        b.tick(1_000_000);
    }

    fn si_read_dma(b: &mut SystemBus, dram: u32) {
        b.write32(0x0480_0000, dram);
        b.write32(0x0480_0004, 0x1FC0_07C0);
        b.tick(1_000_000);
    }

    #[test]
    fn a_game_reads_the_controller_through_the_si_dma_round_trip() {
        let mut n = N64::new(cart(|_| {}));
        n.set_controller(
            0,
            Some(ControllerState {
                buttons: crate::n64::si::button::A | crate::n64::si::button::UP,
                x: -128,
                y: 127,
            }),
        );
        write_poll_frame(&mut n.bus, 0x1000);
        si_write_dma(&mut n.bus, 0x1000);
        si_read_dma(&mut n.bus, 0x2000);
        assert_eq!(n.bus.read32(0x2000), 0xFF01_0401);
        // buttons at PIF offset 4..6, stick at 6 and 7 (Krom: PIF_HWORD, PIF_XBYTE, PIF_YBYTE).
        assert_eq!(n.bus.read32(0x2004), 0x8800_807F);
        // The way Krom reads it: `lhu` buttons, `lb` X and Y.
        assert_eq!(n.bus.read16(0x1FC0_07C4), 0x8800);
        assert_eq!(n.bus.read8(0x1FC0_07C6) as i8, -128);
        assert_eq!(n.bus.read8(0x1FC0_07C7) as i8, 127);
    }

    #[test]
    fn an_si_dma_is_busy_then_raises_the_si_interrupt_until_status_is_written() {
        let mut b = bus();
        b.write32(0x0430_000C, 1 << 3); // SI interrupt on
        b.write32(0x0480_0004, 0x1FC0_07C0);
        assert_eq!(b.read32(0x0480_0018), 1, "DMA_BUSY");
        assert!(!b.mi.line());
        b.tick(1_000_000);
        assert_eq!(b.read32(0x0480_0018), 1 << 12, "interrupt, no longer busy");
        assert!(b.mi.line());
        b.write32(0x0480_0018, 0);
        assert_eq!(b.read32(0x0480_0018), 0);
        assert!(!b.mi.line());
    }

    #[test]
    fn a_second_si_dma_while_busy_sets_dma_error_and_is_dropped() {
        let mut b = bus();
        b.write32(0x0480_0004, 0x1FC0_07C0);
        b.write32(0x0480_0010, 0x1FC0_07C0);
        assert_eq!(b.read32(0x0480_0018) & 8, 8);
    }

    #[test]
    fn a_direct_write_to_pif_ram_parses_a_frame_and_interrupts_like_a_dma() {
        let mut b = bus();
        b.write32(0x1FC0_07C0, 0xFF01_0401);
        b.write32(0x1FC0_07C4, 0);
        b.write32(0x1FC0_07FC, 1);
        assert_eq!(b.read32(0x0480_0018), 3, "DMA_BUSY and IO_BUSY");
        assert_eq!(b.read32(0x1FC0_07FC), 0, "the request bit is gone");
        b.tick(1_000_000);
        assert_eq!(b.read32(0x0480_0018), 1 << 12);
    }

    #[test]
    fn si_dram_address_is_24_bits_and_8_byte_aligned() {
        let mut b = bus();
        b.write32(0x0480_0000, 0xFFFF_FFFF);
        assert_eq!(b.read32(0x0480_0000), 0x00FF_FFF8);
    }

    #[test]
    fn the_ai_interrupt_rises_as_a_buffer_starts_and_the_status_write_lowers_it() {
        let mut b = bus();
        b.write32(0x0450_0008, 1);
        b.write32(0x0450_0010, 1103);
        b.write32(0x0450_0004, 16);
        b.tick(1);
        assert_eq!(b.read32(0x0430_0008) & 4, 4);
        b.write32(0x0450_000C, 0);
        assert_eq!(b.read32(0x0430_0008) & 4, 0);
        b.tick(10_000);
        assert_eq!(b.ai.take_samples().len(), 4);
    }

    #[test]
    fn an_unmasked_mi_interrupt_raises_cp0_interrupt_line_0() {
        let mut n = N64::new(cart(|_| {}));
        n.bus.write32(0x0430_000C, 1 << 9); // PI interrupt on
        n.bus.write32(0x0460_000C, 7);
        n.bus.tick(1_000_000);
        n.step();
        assert_ne!(n.cpu.cp0().cause() & (1 << 10), 0);
        n.bus.write32(0x0460_0010, 2);
        n.step();
        assert_eq!(n.cpu.cp0().cause() & (1 << 10), 0);
    }

    /// The video interface on, with its interrupt at line 2.
    fn video_on(b: &mut SystemBus) {
        b.write32(0x0430_000C, 0b10 << 6);
        b.write32(0x0440_0000, 3);
        b.write32(0x0440_0018, 525);
        b.write32(0x0440_001C, 3093);
        b.write32(0x0440_000C, 2);
    }

    #[test]
    fn ticking_a_cycle_at_a_time_raises_the_vi_interrupt_on_the_same_cycle_as_one_long_tick() {
        let mut first = None;
        let mut stepped = bus();
        video_on(&mut stepped);
        for cycle in 1..10_000u64 {
            stepped.tick(1);
            if stepped.mi.line() {
                first = Some(cycle);
                break;
            }
        }
        let first = first.expect("the interrupt fires");
        let mut early = bus();
        video_on(&mut early);
        early.tick(first - 1);
        assert!(!early.mi.line());
        early.tick(1);
        assert!(early.mi.line());
    }

    /// A console whose CPU loops for ever (`j .` at 0x80001000, cached), with nothing else on.
    fn spinning() -> N64 {
        let mut n = N64::new(cart(|_| {}));
        n.bus.rdram.write32(0x1000, 0x0800_0400);
        n.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        // The loop has its line: the tests count one cycle a step.
        n.cpu.warm_icache(&mut n.bus);
        n
    }

    /// The AI playing a buffer at 0x1000 at the DAC rate the ai tests use (about 2126 cycles a frame).
    fn sound_on(b: &mut SystemBus) {
        b.write32(0x0450_0010, 1103);
        b.write32(0x0450_0008, 1);
        b.write32(0x0450_0000, 0x1000);
        b.write32(0x0450_0004, 0x1000);
    }

    #[test]
    fn an_rsp_or_rdp_register_write_makes_the_devices_due_and_a_read_does_not() {
        let mut b = bus();
        b.tick(0);
        assert_eq!(b.due, u64::MAX, "nothing is on");
        b.read32(0x0000_1000);
        b.write32(0x0400_0000, 1);
        assert_eq!(b.due, u64::MAX, "RDRAM and SP memory");
        b.read32(0x0404_0010);
        b.read32(0x0408_0000);
        b.read32(0x0410_000C);
        assert_eq!(b.due, u64::MAX, "SP_STATUS, SP_PC and DPC_STATUS reads");
        b.write32(0x0404_001C, 0);
        assert_eq!(b.due, 0, "SP_SEMAPHORE write");
        b.tick(0);
        b.write32(0x0410_000C, 0);
        assert_eq!(b.due, 0, "DPC_STATUS write");
        b.tick(0);
        b.read32(0x0430_0008);
        assert_eq!(b.due, 0, "a timed device's read: MI_INTERRUPT");
    }

    #[test]
    fn run_reading_rsp_and_rdp_registers_is_a_step_at_a_time() {
        // The CPU reads SP_STATUS, SP_SEMAPHORE, SP_PC and DPC_CLOCK and stores each, over and
        // over, with VI on and the RSP running to a BREAK and then halted.
        let mut n = N64::new(cart(|_| {}));
        video_on(&mut n.bus);
        let program = [
            0x3C08_A404u32, // lui t0, 0xA404       (SP registers, uncached)
            0x3C09_A410,    // lui t1, 0xA410       (DP registers, uncached)
            0x3C0A_A408,    // lui t2, 0xA408       (SP_PC, uncached)
            0x3C0B_A000,    // lui t3, 0xA000       (RDRAM, uncached)
            0x8D02_0010,    // lw v0, 0x10(t0)      (SP_STATUS)
            0x8D03_001C,    // lw v1, 0x1C(t0)      (SP_SEMAPHORE)
            0x8D44_0000,    // lw a0, 0(t2)         (SP_PC)
            0x8D25_0010,    // lw a1, 0x10(t1)      (DPC_CLOCK)
            0xAD62_2000,    // sw v0, 0x2000(t3)
            0xAD63_2004,    // sw v1, 0x2004(t3)
            0xAD64_2008,    // sw a0, 0x2008(t3)
            0x0800_0404,    // j 0x80001010
            0xAD65_200C,    // sw a1, 0x200C(t3)    (delay slot)
        ];
        for (k, word) in program.iter().enumerate() {
            n.bus.write32(0x1000 + 4 * k as u32, *word);
        }
        n.bus.write32(0x0400_1000 + 4 * 200, 0x0000_000D); // nops, then BREAK
        n.bus.write32(0x0404_0010, 1); // SP_STATUS: run
        n.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        // Short of the BREAK, then well past it; the CPU is in its loop all along.
        let (short, long) = (12, 20_000);
        let mut probe = n.clone();
        for step in 1..=long {
            probe.step();
            if step == short {
                assert!(!probe.bus.rsp.is_halted(), "the RSP is still running");
            }
        }
        assert!(probe.bus.rsp.is_halted(), "the RSP broke");
        assert_eq!(
            probe.bus.rdram.read32(0x2000),
            3,
            "SP_STATUS: halted, broke"
        );
        assert_ne!(probe.bus.rdram.read32(0x200C), 0, "DPC_CLOCK");
        assert!(
            (0x8000_1010..0x8000_1034).contains(&(probe.cpu.pc() as u32)),
            "the CPU left its loop"
        );
        runs_as_stepped(n.clone(), short);
        runs_as_stepped(n, long);
    }

    #[test]
    fn run_shows_the_cpu_an_mi_line_set_before_it_as_a_step_would() {
        // MI's line rises while nothing steps (a test, a loaded state): the CPU sees it after the
        // first step, not before it.
        let mut stepped = spinning();
        stepped.bus.write32(0x0430_000C, 1 << 9); // MI_MASK: PI on
        stepped.bus.mi.raise(Source::Pi);
        let mut batched = stepped.clone();
        stepped.step();
        assert_eq!(batched.run(1, u64::MAX), 1);
        assert_eq!(batched.cpu.cp0().cause(), stepped.cpu.cp0().cause());
        assert_ne!(batched.cpu.cp0().cause() & CAUSE_IP2, 0);
    }

    #[test]
    fn run_with_the_rsp_running_is_a_step_at_a_time() {
        // The CPU counts in a loop while the RSP runs 200 instructions and BREAKs with INTBREAK:
        // MI's line rises in the middle of a batch, and the CPU takes it on the same step.
        let mut stepped = N64::new(cart(|_| {}));
        let program = [0x2442_0001u32, 0x0800_0400, 0]; // addiu r2,r2,1 ; j . - 4 ; nop
        for (k, word) in program.iter().enumerate() {
            stepped.bus.write32(0x1000 + 4 * k as u32, *word);
        }
        stepped.bus.write32(0x180, 0x0800_0060); // the interrupt vector spins: j .
        stepped.bus.write32(0x0400_1000 + 4 * 200, 0x0000_000D); // nops, then BREAK
        stepped.bus.write32(0x0430_000C, 1 << 1); // MI_MASK: SP on
        stepped.bus.write32(0x0404_0010, 1 | 1 << 8); // SP_STATUS: run, interrupt on break
        stepped
            .cpu
            .cp0_mut()
            .write(crate::n64::cpu::cp0::STATUS, 0x401); // IE, IM2
        stepped.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        let mut batched = stepped.clone();
        for _ in 0..1000 {
            stepped.step();
        }
        assert_eq!(batched.run(1000, u64::MAX), 1000);
        assert!(stepped.bus.rsp.is_halted(), "the RSP broke");
        assert_ne!(
            stepped.cpu.cp0().epc(),
            u64::MAX,
            "the CPU took the interrupt"
        );
        let whole = |n: &N64| postcard::to_allocvec(n).expect("serialises");
        assert!(whole(&batched) == whole(&stepped), "the machines differ");
    }

    #[test]
    fn run_runs_every_step_asked_when_nothing_happens() {
        let mut n = spinning();
        let before = n.cpu.cycles();
        assert_eq!(n.run(10_000, u64::MAX), 10_000);
        assert_eq!(n.cpu.cycles() - before, 10_000);
    }

    #[test]
    fn run_stops_after_the_step_that_ends_a_vi_frame() {
        let mut stepped = spinning();
        video_on(&mut stepped.bus);
        let mut batched = stepped.clone();
        let mut steps = 0;
        while stepped.bus.vi.frames() == 0 {
            stepped.step();
            steps += 1;
        }
        assert_eq!(batched.run(u64::MAX, u64::MAX), steps);
        assert_eq!(batched.bus.vi.frames(), 1);
        assert_eq!(batched.cpu.cycles(), stepped.cpu.cycles());
    }

    #[test]
    fn run_stops_after_the_step_that_first_makes_sound() {
        let mut stepped = spinning();
        sound_on(&mut stepped.bus);
        let mut batched = stepped.clone();
        let mut steps = 0;
        while !stepped.has_audio() {
            stepped.step();
            steps += 1;
        }
        assert_eq!(batched.run(u64::MAX, u64::MAX), steps);
        assert!(batched.has_audio());
        // Sound already waiting is not a reason to stop again.
        assert_eq!(batched.run(100, u64::MAX), 100);
    }

    #[test]
    fn run_stops_at_the_cycle_asked() {
        let mut n = spinning();
        let until = n.cpu.cycles() + 777;
        assert_eq!(n.run(u64::MAX, until), 777);
        assert_eq!(n.cpu.cycles(), until);
        assert_eq!(
            n.run(u64::MAX, until),
            0,
            "nothing runs at or past the cycle"
        );
    }

    #[test]
    fn run_starts_no_step_at_or_past_the_cycle_asked_when_steps_take_several_cycles() {
        // MTC0 takes two cycles: a step budget of `until - cycles` steps would run on past it.
        let mut n = N64::new(cart(|_| {}));
        let program = [0x4080_0000u32, 0x0800_0400, 0x4080_0000]; // mtc0 $0, Index ; j . ; mtc0
        for (k, word) in program.iter().enumerate() {
            n.bus.rdram.write32(0x1000 + 4 * k, *word);
        }
        n.cpu.reset_to(0xFFFF_FFFF_8000_1000);
        let until = n.cpu.cycles() + 777;
        n.run(u64::MAX, until);
        assert!(
            (until..until + 2).contains(&n.cpu.cycles()),
            "stopped at {} for {until}",
            n.cpu.cycles()
        );
    }

    #[test]
    fn a_register_read_between_events_sees_the_device_caught_up() {
        let mut b = bus();
        b.write32(0x0460_0000, 0x1000);
        b.write32(0x0460_0004, 0x1000_0000);
        b.write32(0x0460_000C, 0x0FFF);
        assert_eq!(b.read32(0x0460_0010) & 1, 1, "the transfer runs");
        b.write32(0x0450_0010, 1103);
        b.write32(0x0450_0008, 1);
        b.write32(0x0450_0004, 0x1000);
        b.tick(1);
        for _ in 0..1000 {
            b.tick(1);
        }
        // 1001 cycles at 2126 cycles a frame: nothing played yet; 1200 more play one.
        assert_eq!(b.read32(0x0450_0004), 0x1000);
        for _ in 0..1200 {
            b.tick(1);
        }
        assert_eq!(b.read32(0x0450_0004), 0x0FFC);
    }
}
