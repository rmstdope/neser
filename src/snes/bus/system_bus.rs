use crate::platform::config::RamInitMode;
use crate::snes::apu::SnesApu;
use crate::snes::bus::SnesBus;
use crate::snes::bus::dma::{DmaABus, DmaController, HDMA_KIND_INIT, HDMA_KIND_LINE};
use crate::snes::cartridge::Cartridge;
use crate::snes::cartridge::EnhancementChip;
use crate::snes::cartridge::Mapping;
use crate::snes::console::save_state::{SnesBusState, SnesPpuState, SnesRomIdentity, SnesSa1State};
use crate::snes::cx4::Cx4;
use crate::snes::dsp::{self, DspModel};
use crate::snes::gsu::Gsu;
use crate::snes::gsu::memory::{self as gsu_memory, SnesTarget as GsuTarget};
use crate::snes::input::InputPorts;
use crate::snes::obc1;
use crate::snes::ppu::{DRAM_REFRESH_STOLEN_CLOCKS, Ppu, SnesVideoRegion};
use crate::snes::sa1::{
    self, Sa1Arithmetic, Sa1ControlRegisters, Sa1Core, Sa1IRam, Sa1MemoryControl, SnesBusActivity,
    SnesCartAccess, decode_mirror_offset,
};
use crate::snes::sdd1::Sdd1;
use crate::snes::spc7110::Spc7110;
use crate::snes::srtc::{Srtc, SrtcTime};
use crate::snes::upd77c25::{Upd77c25, Upd77c25Firmware};
use crate::trace_apu;
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;

const WRAM_SIZE: usize = 128 * 1024;

/// Cap on the test-only B-bus write log (see [`SnesSystemBus::b_bus_writes`]).
/// Far above anything an assertion inspects; it exists so ROM integration
/// tests, which never drain the log, cannot grow it without bound.
#[cfg(test)]
const B_BUS_WRITE_LOG_LIMIT: usize = 1024;

/// SNES system bus.
///
/// This bus currently implements:
/// - WRAM direct and low-RAM mirror windows
/// - cartridge ROM mapping (LoROM/HiROM/ExHiROM)
/// - battery SRAM windows
/// - open-bus/MDR read semantics
/// - the PPU register file (`$2100-$213F`, plus `$4200`/`$4210`/`$4211`/`$4212`), routed to the
///   owned [`Ppu`]
/// - CPU/MMIO registers needed for early bring-up (`$2180-$2183`, `$4202-$4206`,
///   `$420D`, and `$4300-$437F` register latches)
pub struct SnesSystemBus {
    _cartridge: Cartridge,
    mapping: Mapping,
    rom: Rc<Vec<u8>>,
    sram: Rc<RefCell<Vec<u8>>>,
    wram: Vec<u8>,
    wmadd: Cell<u32>,
    wrmpya: u8,
    wrdiv: u16,
    rddiv: u16,
    rdmpy: u16,
    memsel: u8,
    hdmaen: u8,
    dma: DmaController,
    /// A `$420B` write armed a general-purpose DMA: `(cycles_until_start,
    /// mdmaen, fallback_clock)`. The CPU's cycle hook decrements the countdown
    /// and runs the transfer at the start of the second CPU cycle after the
    /// write (Mesen2 start delay); the fallback clock (armed + 8) covers
    /// CPU-less callers (unit tests) at the same boundary an 8-clock fetch
    /// would produce.
    pending_gpdma: Option<(u8, u8, u64)>,
    /// Armed-but-not-run HDMA work as `(cpu_cycle_countdown, kind, fallback_clock)`
    /// where kind 0 = frame init, 1 = per-line transfer. Mesen2's
    /// `BeginHdmaTransfer`/`BeginHdmaInit` set `_dmaStartDelay` alongside the
    /// pending flag, so the work runs at the START of the SECOND CPU cycle
    /// after the PPU trigger (the first cycle entry only consumes the delay);
    /// the fallback clock (trigger + two CPU cycles) covers bus-only callers
    /// with no CPU driving the cycle hook.
    pending_hdma: Option<(u8, u8, u64)>,
    /// Master clocks the CPU cycle currently being entered will take (Mesen2
    /// `SnesMemoryManager::_cpuSpeed`). The CPU sets it before every cycle; the only reader
    /// is `DmaController::sync_end_pad`, so it is always written before it is read and needs
    /// no save-state entry. Initialised to the SlowROM 8 that the reset vector fetch uses.
    cpu_speed: u8,
    /// Whether anything has ever driven `gpdma_cycle_hook`, i.e. whether a CPU is defining
    /// this bus's CPU-cycle boundaries. Latches true and never clears; it selects between the
    /// real hook and the bus-only clock fallback (see `run_overdue_pending_dma`).
    ///
    /// Not save-stated, and safe not to be: `Cpu` calls the hook at the START of every cycle,
    /// before any `bus.tick()` of that cycle, so a restored CPU-driven bus re-latches this on
    /// its first cycle before the fallback can observe a single clock. A restored bus-only
    /// harness never latches it and keeps the fallback, which is correct for that case.
    cpu_drives_dma_hook: bool,
    apu: RefCell<SnesApu>,
    /// The PPU. Wrapped in a `RefCell` because PPU register reads have side effects
    /// (address auto-increment, RDNMI acknowledge) yet the bus read path takes `&self`, and in
    /// an `Rc` so `Sa1Core`'s own `Sa1Bus` can share it read-only for the `$2302-$2305` H/V
    /// counter registers (see `Sa1ControlRegisters::latch_hv_counter`).
    ppu: Rc<RefCell<Ppu>>,
    /// The controller ports and auto-joypad sequencer. Wrapped in a `RefCell`
    /// because manual serial reads (`$4016`/`$4017`) clock the shift register
    /// yet the bus read path takes `&self`.
    input: RefCell<InputPorts>,
    mdr: Cell<u8>,
    ticks: Cell<u64>,
    /// `$2200-$220F` SA-1 control/vector register state, shared with [`Sa1Core`]'s own
    /// `Sa1Bus` so both CPU sides see the same registers. `None` for non-SA-1 cartridges.
    sa1_registers: Option<Rc<RefCell<Sa1ControlRegisters>>>,
    /// SA-1's 2KB I-RAM, shared with `Sa1Bus` so both CPU sides see the same bytes and their
    /// own independent write-protection registers (`$2229`/`$222A`). `None` for non-SA-1
    /// cartridges.
    sa1_iram: Option<Rc<RefCell<Sa1IRam>>>,
    /// `$2220-$2228` SA-1 Super MMC ROM banking and BW-RAM mapping/write-protection registers,
    /// shared with `Sa1Bus`. `None` for non-SA-1 cartridges.
    sa1_memory_control: Option<Rc<RefCell<Sa1MemoryControl>>>,
    /// The second 65816 CPU core for SA-1. `None` for non-SA-1 cartridges.
    sa1_core: Option<Sa1Core>,
    /// The S-CPU's current cartridge access, shared with the SA-1 bus so it can wait on a
    /// conflict. `None` for non-SA-1 cartridges.
    sa1_snes_access: Option<Rc<Cell<SnesBusActivity>>>,
    /// The Capcom CX4 coprocessor, mapped at `$00-$3F/$80-$BF:$6000-$7FFF`. `None` for
    /// cartridges without one.
    cx4: Option<Cx4>,
    /// Whether this cartridge has an OBC1 (Metal Combat: Falcon's Revenge), whose ports and
    /// SRAM answer at `$00-$3F/$80-$BF:$6000-$7FFF`. The chip keeps its registers in `sram`.
    obc1: bool,
    /// The Super FX. `None` for other cartridges. A `RefCell` because reading its `$3031` status
    /// clears the IRQ flag while the bus read path takes `&self`. It shares `rom` and `sram`
    /// (Game Pak RAM) with the bus.
    gsu: Option<RefCell<Gsu>>,
    /// The S-DD1 decompressor, which also maps the whole cartridge (ROM banks, SRAM) and
    /// answers `$4800-$4807`. A `RefCell` because DMA reads advance its decompression on the
    /// `&self` read paths. `None` for cartridges without one.
    sdd1: Option<RefCell<Sdd1>>,
    /// The SPC7110 decompressor, which also maps the whole cartridge (program ROM, the three
    /// data ROM windows, SRAM), answers `$4800-$4842` and `$50:xxxx`, and carries the
    /// RTC-4513 on one board. A `RefCell` because `$4800`, `$4810` and `$4841` reads advance
    /// it on the `&self` read paths. `None` for cartridges without one.
    spc7110: Option<RefCell<Spc7110>>,
    /// The Sharp S-RTC clock, whose ports answer at `$2800-$2801` of the system banks. A
    /// `RefCell` because a `$2800` read advances its read index on the `&self` read paths.
    /// `None` for cartridges without one.
    srtc: Option<RefCell<Srtc>>,
    /// The DSP's uPD77C25, present when the cartridge has a DSP and firmware was supplied.
    /// A `RefCell` because reading its DR port advances the transfer while the bus read path
    /// takes `&self`.
    dsp: Option<RefCell<Upd77c25>>,
    /// The first bank of the LoROM `xx:8000-FFFF` DSP window, which depends on the board
    /// ([`DspModel::lorom_port_first_bank`]): `$20` for the DSP-2, `$30` for the DSP-1.
    dsp_lorom_first_bank: u32,
    /// Every `(b_addr, value)` pair a DMA/HDMA A->B transfer has driven onto the
    /// B-bus, in order. Test-only instrument: it observes what the controller
    /// actually wrote, which is what the transfer tests are about, and replaces
    /// the non-physical readback they used to perform (a B->A transfer back
    /// through an internal port shadow -- see #3061).
    ///
    /// Recording stops at [`B_BUS_WRITE_LOG_LIMIT`] entries. Assertions drain
    /// a handful of bytes right after the burst that produced them, but this
    /// field is compiled into the whole `--lib` test binary, including the ROM
    /// integration tests, where an HDMA-heavy title would otherwise accumulate
    /// millions of entries nobody reads.
    #[cfg(test)]
    b_bus_writes: RefCell<Vec<(u8, u8)>>,
}

/// Everything a frontend can configure about a freshly powered-on SNES.
///
/// Grouped into a struct rather than added as further positional parameters:
/// the constructor chain had already grown to
/// `new_with_spc_ipl_path_and_region`, and each new knob would have extended
/// that name again.
#[derive(Debug, Clone)]
pub struct SnesBusOptions {
    /// Path to a custom 64-byte SPC700 IPL ROM image (`snes-spc-ipl-path`).
    /// `None` uses the built-in clean-room IPL.
    pub spc_ipl_path: Option<String>,
    /// Video timing region, resolved from `snes-hardware` or the cartridge header.
    pub video_region: SnesVideoRegion,
    /// Power-on pattern for every volatile RAM (`ram_init_mode`).
    pub ram_init_mode: RamInitMode,
    /// The DSP-1 firmware for a DSP cartridge (`Snes::load_rom` resolves it). `None` leaves a
    /// DSP cartridge without its chip.
    pub dsp_firmware: Option<Rc<Upd77c25Firmware>>,
    /// The time an S-RTC cartridge's clock starts at (`Snes::load_rom` passes the host's).
    pub rtc_start: SrtcTime,
}

impl Default for SnesBusOptions {
    /// Defaults to NTSC, the built-in IPL, and a zero-filled power-on.
    ///
    /// The zero default is deliberately *not* the platform default
    /// ([`RamInitMode::Random`] on native): it keeps [`SnesSystemBus::new`]
    /// deterministic for the unit tests that use it. A frontend always passes
    /// the configured mode explicitly via [`SnesSystemBus::new_with_options`].
    fn default() -> Self {
        Self {
            spc_ipl_path: None,
            video_region: SnesVideoRegion::Ntsc,
            ram_init_mode: RamInitMode::Zero,
            dsp_firmware: None,
            rtc_start: SrtcTime::default(),
        }
    }
}

/// Which /RES the console sees: the button (RAM survives) or a power cycle, which refills the
/// work RAM with the given power-on pattern. Same split as the NES core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetKind {
    Soft,
    Hard(RamInitMode),
}

impl SnesSystemBus {
    pub fn new(cartridge: Cartridge) -> Self {
        Self::new_with_options(cartridge, &SnesBusOptions::default())
    }

    pub fn new_with_options(cartridge: Cartridge, options: &SnesBusOptions) -> Self {
        let spc_ipl_path = options.spc_ipl_path.as_deref();
        let video_region = options.video_region;
        let mapping = cartridge.mapping();
        let rom = Rc::new(cartridge.rom().to_vec());
        let sram = Rc::new(RefCell::new(vec![0; cartridge.sram_size()]));
        let spc_ipl = Self::load_spc_ipl_override(spc_ipl_path);
        let ppu = Rc::new(RefCell::new(Ppu::new_with_region(video_region)));
        let (sa1_registers, sa1_iram, sa1_memory_control, sa1_core) =
            if cartridge.enhancement_chip() == Some(EnhancementChip::Sa1) {
                let registers = Rc::new(RefCell::new(Sa1ControlRegisters::new()));
                let iram = Rc::new(RefCell::new(Sa1IRam::new()));
                let memory_control = Rc::new(RefCell::new(Sa1MemoryControl::new()));
                let core = Sa1Core::new(
                    Rc::clone(&registers),
                    Rc::clone(&iram),
                    Rc::clone(&memory_control),
                    Rc::clone(&rom),
                    Rc::clone(&sram),
                    Rc::clone(&ppu),
                );
                (
                    Some(registers),
                    Some(iram),
                    Some(memory_control),
                    Some(core),
                )
            } else {
                (None, None, None, None)
            };
        let cx4 = (cartridge.enhancement_chip() == Some(EnhancementChip::Cx4))
            .then(|| Cx4::new(Rc::clone(&rom), video_region));
        let obc1 = cartridge.enhancement_chip() == Some(EnhancementChip::Obc1);
        let gsu = (cartridge.enhancement_chip() == Some(EnhancementChip::SuperFx))
            .then(|| RefCell::new(Gsu::new(Rc::clone(&rom), Rc::clone(&sram))));
        let sdd1 = (cartridge.enhancement_chip() == Some(EnhancementChip::Sdd1))
            .then(|| RefCell::new(Sdd1::new(Rc::clone(&rom))));
        let spc7110 = (cartridge.enhancement_chip() == Some(EnhancementChip::Spc7110)).then(|| {
            RefCell::new(Spc7110::new(
                Rc::clone(&rom),
                cartridge.has_spc7110_rtc().then_some(options.rtc_start),
                video_region,
            ))
        });
        let srtc = (cartridge.enhancement_chip() == Some(EnhancementChip::Srtc))
            .then(|| RefCell::new(Srtc::new(options.rtc_start, video_region)));
        let dsp = options
            .dsp_firmware
            .as_ref()
            .filter(|_| cartridge.enhancement_chip() == Some(EnhancementChip::Dsp))
            .map(|firmware| RefCell::new(Upd77c25::new(Rc::clone(firmware), video_region)));
        let dsp_lorom_first_bank = dsp::identify(&cartridge)
            .map_or(0x30, DspModel::lorom_port_first_bank)
            .into();
        let mut bus = Self {
            _cartridge: cartridge,
            mapping,
            rom,
            sram,
            wram: vec![0; WRAM_SIZE],
            wmadd: Cell::new(0),
            wrmpya: 0,
            wrdiv: 0,
            rddiv: 0,
            rdmpy: 0,
            memsel: 0,
            hdmaen: 0,
            dma: DmaController::new(),
            pending_gpdma: None,
            pending_hdma: None,
            cpu_speed: 8,
            cpu_drives_dma_hook: false,
            apu: RefCell::new(SnesApu::new_with_region(spc_ipl, video_region)),
            ppu,
            input: RefCell::new(InputPorts::new()),
            mdr: Cell::new(0),
            ticks: Cell::new(0),
            sa1_registers,
            sa1_iram,
            sa1_memory_control,
            sa1_snes_access: sa1_core.as_ref().map(Sa1Core::snes_access),
            sa1_core,
            cx4,
            obc1,
            gsu,
            sdd1,
            spc7110,
            srtc,
            dsp,
            dsp_lorom_first_bank,
            #[cfg(test)]
            b_bus_writes: RefCell::new(Vec::new()),
        };
        bus.initialize_power_on_ram(options.ram_init_mode);
        bus
    }

    /// Applies the configured power-on pattern to every volatile RAM on the
    /// SNES side: WRAM, the PPU's VRAM/CGRAM/OAM, ARAM, SA-1 I-RAM when the
    /// cartridge has an SA-1, and cartridge RAM when it is *not* battery-backed.
    ///
    /// Battery-backed cartridge SRAM (which SA-1 BW-RAM aliases) is the one
    /// exclusion: it is restored from the `.sav` file, so filling it would
    /// either be overwritten or corrupt a save on a cartridge whose `.sav` does
    /// not exist yet. The NES core draws the line in the same place --
    /// `Cartridge::initialize_ram` spares PRG-RAM only when
    /// `battery_backed_prg_ram` is set. Plain ROM+RAM carts carry volatile work
    /// RAM and are filled like anything else, matching Mesen2 (`BaseCartridge`
    /// initialises `_saveRam` from `RamPowerOnState` and relies on the `.srm`
    /// load to overwrite it).
    ///
    /// Called at power-on and again on a hard reset; a soft reset preserves RAM.
    /// On a live console, reset through [`SnesSystemBus::reset`] with
    /// [`ResetKind::Hard`] rather than calling this: it puts the SA-1 back under
    /// reset-hold first, so I-RAM is not refilled underneath a running SA-1.
    pub fn initialize_power_on_ram(&mut self, mode: RamInitMode) {
        crate::platform::ram_init::initialize_ram(&mut self.wram, mode);
        self.ppu.borrow_mut().initialize_power_on_ram(mode);
        self.apu.borrow_mut().initialize_power_on_ram(mode);
        if let Some(iram) = self.sa1_iram.as_ref() {
            iram.borrow_mut().initialize_power_on_ram(mode);
        }
        if let Some(cx4) = self.cx4.as_mut() {
            crate::platform::ram_init::initialize_ram(cx4.data_ram_mut(), mode);
        }
        if let Some(dsp) = self.dsp.as_mut() {
            let ram = dsp.get_mut().data_ram_mut();
            let mut bytes: Vec<u8> = ram.iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::platform::ram_init::initialize_ram(&mut bytes, mode);
            for (word, pair) in ram.iter_mut().zip(bytes.as_chunks::<2>().0) {
                *word = u16::from_le_bytes([pair[0], pair[1]]);
            }
        }
        if !self.has_battery() {
            crate::platform::ram_init::initialize_ram(self.sram.borrow_mut().as_mut_slice(), mode);
        }
    }

    /// The console's /RES, visited component by component, in the order that matters. This is
    /// the one place that says what a reset clears; each `reset_*` helper below states, for its
    /// component, what clears and what survives.
    ///
    /// The 65816 (`Cpu::do_reset`) is not on the bus; `Snes::reset` runs it after this.
    ///
    /// **PPU and DMA registers are deliberately not reset.** fullsnes "SNES Controllers Other
    /// Inputs / Reset Button" says only that /RES "resets various CPU/PPU/APU registers" and
    /// lists none of the PPU or DMA ones, so only what a source lists is reset (WRIO, the one
    /// I/O port with a documented reset value, is). A hard reset is therefore RAM-level only:
    /// not yet a full power cycle.
    pub fn reset(&mut self, kind: ResetKind) {
        // The GSU stops first, on either kind, so it is not running while RAM is refilled.
        self.reset_gsu();
        if let ResetKind::Hard(mode) = kind {
            // Order matters: the SA-1 must be back under CCNT.5 reset-hold before I-RAM is
            // refilled, or it keeps executing from its old PC through the new contents.
            self.reset_sa1_to_power_on();
            self.initialize_power_on_ram(mode);
        }
        // The S-SMP, its ports, timers and DSP pipeline, and the debugger's stops and hold on
        // it (they belong to the run before); ARAM survives.
        self.reset_apu();
        self.reset_cx4();
        self.reset_sdd1();
        self.reset_spc7110();
        self.reset_wrio();
        self.reset_dsp();
    }

    /// Returns the SA-1 control registers and core to their power-on state.
    ///
    /// Only meaningful on a hard reset. `Sa1ControlRegisters::new` asserts
    /// CCNT.5 (`$2200 = $20`, SA-1 held in reset), and `Sa1Core` re-runs its own
    /// `do_reset` the next time it sees that bit released -- so this is what
    /// makes refilling I-RAM safe. Without it the SA-1 would keep executing
    /// from its old PC through a `ram_init_mode`-randomised I-RAM.
    fn reset_sa1_to_power_on(&mut self) {
        if let Some(registers) = self.sa1_registers.as_ref() {
            *registers.borrow_mut() = Sa1ControlRegisters::new();
        }
        // fullsnes "Reset" table: MCNT = $00. The operand and result registers are not listed;
        // they return to 0 like the rest of this unit's power-on state.
        if let Some(core) = self.sa1_core.as_mut() {
            *core.arithmetic_mut() = Sa1Arithmetic::new();
        }
    }

    /// Resets the CX4's registers and execution on the /RES line (soft and hard reset alike);
    /// its data RAM survives, as in Mesen2. No-op without a CX4.
    fn reset_cx4(&mut self) {
        if let Some(cx4) = self.cx4.as_mut() {
            cx4.reset();
        }
    }

    /// Returns the S-DD1 to its power-on banks with nothing armed on the /RES line (soft and
    /// hard reset alike, as Mesen2 `Sdd1::Reset`). No-op without an S-DD1.
    fn reset_sdd1(&mut self) {
        if let Some(sdd1) = self.sdd1.as_mut() {
            sdd1.get_mut().reset();
        }
    }

    /// A read of the cartridge on an S-DD1 board: SRAM, or ROM through the chip (decompressed
    /// when a DMA from ROM is being decompressed there, unless `peek`), and `open_bus` for
    /// everything else the board leaves unmapped. `None` for cartridges without an S-DD1.
    fn sdd1_read(&self, addr: u32, open_bus: u8, peek: bool) -> Option<u8> {
        let sdd1 = self.sdd1.as_ref()?;
        if let Some(offset) = Sdd1::sram_offset(addr) {
            let sram = self.sram.borrow();
            return Some(if sram.is_empty() {
                open_bus
            } else {
                sram[offset % sram.len()]
            });
        }
        let byte = if peek {
            sdd1.borrow().peek_rom(addr)
        } else {
            sdd1.borrow_mut().read_rom(addr)
        };
        Some(byte.unwrap_or(open_bus))
    }

    /// A write to the cartridge on an S-DD1 board: only SRAM takes it. `false` for cartridges
    /// without an S-DD1.
    fn sdd1_write(&self, addr: u32, value: u8) -> bool {
        if self.sdd1.is_none() {
            return false;
        }
        if let Some(offset) = Sdd1::sram_offset(addr) {
            let mut sram = self.sram.borrow_mut();
            let len = sram.len();
            if len != 0 {
                sram[offset % len] = value;
            }
        }
        true
    }

    /// /RES drives the programmable I/O port back to its reset value $FF (fullsnes "4201h -
    /// WRIO", reset value FFh), re-arming the $2137 software latch that a game may have shut
    /// off by writing bit 7 low. A 0-to-1 change never latches.
    fn reset_wrio(&mut self) {
        self.ppu.borrow_mut().write_register(0x4201, 0xFF);
        self.input.get_mut().write_wrio(0xFF);
    }

    /// Returns the SPC7110 to its power-on banks and registers on the /RES line (soft and hard
    /// reset alike, as Mesen2 `Spc7110::Reset`); the clock keeps running. No-op without one.
    fn reset_spc7110(&mut self) {
        if let Some(spc7110) = self.spc7110.as_mut() {
            spc7110.get_mut().reset();
        }
    }

    /// A read of the cartridge on an SPC7110 board: a chip register or the `$50`/`$58`
    /// decompressed-data windows, SRAM, or ROM through the chip's banking, and `open_bus` for
    /// everything else the board leaves unmapped. `peek` reads without consuming the data
    /// ports. `None` for cartridges without an SPC7110.
    fn spc7110_read(&self, addr: u32, open_bus: u8, peek: bool) -> Option<u8> {
        let spc7110 = self.spc7110.as_ref()?;
        if let Some(offset) = Spc7110::register_offset(addr) {
            let value = if peek {
                spc7110.borrow().peek_register(offset)
            } else {
                spc7110.borrow_mut().read_register(offset)
            };
            return Some(value.unwrap_or(open_bus));
        }
        if let Some(offset) = Spc7110::sram_offset(addr) {
            let sram = self.sram.borrow();
            return Some(if sram.is_empty() {
                open_bus
            } else {
                sram[offset % sram.len()]
            });
        }
        Some(spc7110.borrow().rom_read(addr).unwrap_or(open_bus))
    }

    /// A write to the cartridge on an SPC7110 board: only SRAM takes it (the chip registers
    /// are written through `write_mmio`; `$50`/`$58` ignore writes). `false` for cartridges
    /// without an SPC7110.
    fn spc7110_write(&self, addr: u32, value: u8) -> bool {
        if self.spc7110.is_none() {
            return false;
        }
        if let Some(offset) = Spc7110::sram_offset(addr) {
            let mut sram = self.sram.borrow_mut();
            let len = sram.len();
            if len != 0 {
                sram[offset % len] = value;
            }
        }
        true
    }

    /// The CX4's offset for `addr` when this cartridge has one and `addr` is in its window,
    /// `$00-$3F/$80-$BF:$6000-$7FFF` (fullsnes "CX4 Memory Map": "I/O 00-3F,80-BF:6000-7FFF").
    fn cx4_offset(&self, addr: u32) -> Option<u16> {
        self.cx4.as_ref()?;
        let offset = Self::decode_system_offset(addr)?;
        (0x6000..=0x7FFF).contains(&offset).then_some(offset)
    }

    /// The OBC1's offset (`addr & 0x1FFF`) for `addr` when this cartridge has one with SRAM and
    /// `addr` is in its window, `$00-$3F/$80-$BF:$6000-$7FFF` (fullsnes "SNES Cart OBC1": "bytes
    /// at 6000h..7FFFh contain 8Kbyte battery-backed SRAM"; the banks follow Mesen2 `Obc1.cpp`).
    fn obc1_offset(&self, addr: u32) -> Option<u16> {
        if !self.obc1 || self.sram.borrow().is_empty() {
            return None;
        }
        let offset = Self::decode_system_offset(addr)?;
        (0x6000..=0x7FFF)
            .contains(&offset)
            .then_some(offset & 0x1FFF)
    }

    /// The S-RTC port (`$2800` read, `$2801` write) `addr` selects, when this cartridge has the
    /// chip (fullsnes "S-RTC I/O Ports": `002800h`/`002801h`; ares maps `00-3f,80-bf:2800-2801`).
    fn srtc_port(&self, addr: u32) -> Option<u16> {
        self.srtc.as_ref()?;
        let offset = Self::decode_system_offset(addr)?;
        matches!(offset, 0x2800 | 0x2801).then_some(offset & 1)
    }

    /// Resets the DSP-1 on the /RES line, soft and hard reset alike (fullsnes "Reset (Vector
    /// 000h)" keeps the other registers and the data RAM). No-op without a DSP.
    fn reset_dsp(&mut self) {
        if let Some(dsp) = self.dsp.as_mut() {
            dsp.get_mut().reset();
        }
    }

    /// Whether `addr` is one of the DSP's ports, and if so whether it is SR (`true`) or DR.
    ///
    /// fullsnes "SNES Cart DSP-n/ST010/ST011" lists, per board, DR/SR at
    /// `30-3F:8000-BFFF`/`C000-FFFF` (LoROM 1 MB), `20-3F` for the same on the 1 MB+RAM boards
    /// of the DSP-2/3, `60-6F:0000-3FFF`/`4000-7FFF` (LoROM 2 MB) and
    /// `00-1F:6000-6FFF`/`7000-7FFF` (HiROM), all mirrored at `$80-$FF`. This decodes Mesen2's
    /// union of them (`NecDsp` constructor), both LoROM windows with A14 choosing SR and the
    /// HiROM window with A12, except that the first LoROM bank follows the board
    /// (`dsp_lorom_first_bank`): Mesen2 maps the DSP-2 at `30-3F` only, while fullsnes and
    /// ares (`SHVC-1B5B-02`: `20-3f,a0-bf:8000-ffff`) put it at `20-3F`. The `00-0F,20-2F`
    /// MAD-2 HiROM range is not decoded: no emulated DSP game uses it.
    fn dsp_port(&self, addr: u32) -> Option<bool> {
        self.dsp.as_ref()?;
        let bank = (addr >> 16) & 0x7F;
        let offset = addr & 0xFFFF;
        match self.mapping {
            Mapping::LoRom => {
                let window = ((self.dsp_lorom_first_bank..=0x3F).contains(&bank)
                    && offset >= 0x8000)
                    || ((0x60..=0x6F).contains(&bank) && offset < 0x8000);
                window.then_some(offset & 0x4000 != 0)
            }
            Mapping::HiRom | Mapping::ExHiRom => (bank <= 0x1F
                && (0x6000..=0x7FFF).contains(&offset))
            .then_some(offset & 0x1000 != 0),
        }
    }

    #[cfg(test)]
    pub(crate) fn dsp_port_for_test(&self, addr: u32) -> Option<bool> {
        self.dsp_port(addr)
    }

    fn dsp_read(&self, is_sr: bool) -> u8 {
        let dsp = self.dsp.as_ref().expect("dsp_port found a DSP");
        if is_sr {
            dsp.borrow().read_sr()
        } else {
            dsp.borrow_mut().read_dr()
        }
    }

    /// Resets the Super FX, if the cartridge has one: the cartridge /RESET line follows the
    /// console's on every reset, soft or hard (Mesen2 resets its GSU on both as well).
    fn reset_gsu(&mut self) {
        if let Some(gsu) = &mut self.gsu {
            gsu.get_mut().reset();
        }
    }

    /// Whether the SA-1 is currently held in reset via CCNT.5. `false` for a
    /// cartridge without an SA-1.
    #[cfg(test)]
    pub(crate) fn sa1_held_in_reset_for_tests(&self) -> bool {
        self.sa1_registers
            .as_ref()
            .is_some_and(|registers| registers.borrow().is_held_in_reset())
    }

    /// Drains the recorded A->B B-bus write log (see [`SnesSystemBus::b_bus_writes`]).
    #[cfg(test)]
    fn take_b_bus_writes(&self) -> Vec<(u8, u8)> {
        self.b_bus_writes.borrow_mut().drain(..).collect()
    }

    fn load_spc_ipl_override(path: Option<&str>) -> Option<[u8; 64]> {
        let path = path?;

        let data = match fs::read(path) {
            Ok(data) => data,
            Err(err) => {
                crate::platform::debugging::log_info(format!(
                    "Warning: failed to read SNES SPC IPL file {}: {err}",
                    path
                ));
                return None;
            }
        };

        if data.len() != 64 {
            crate::platform::debugging::log_info(format!(
                "Warning: ignoring SNES SPC IPL file {} due to invalid size {} (expected 64 bytes)",
                path,
                data.len()
            ));
            return None;
        }

        let mut arr = [0u8; 64];
        arr.copy_from_slice(&data);
        Some(arr)
    }

    fn decode_wram_index(addr: u32) -> Option<usize> {
        let addr = addr & 0xFF_FFFF;
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = (addr & 0xFFFF) as u16;

        if (0x7E..=0x7F).contains(&bank) {
            return Some((((bank as usize - 0x7E) << 16) | offset as usize) & (WRAM_SIZE - 1));
        }

        if matches!(bank, 0x00..=0x3F | 0x80..=0xBF) && offset <= 0x1FFF {
            return Some(offset as usize);
        }

        None
    }

    fn decode_rom_index(&self, addr: u32) -> Option<usize> {
        let addr = addr & 0xFF_FFFF;
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = (addr & 0xFFFF) as u16;

        match self.mapping {
            Mapping::LoRom => {
                if (bank <= 0x7D || bank >= 0x80) && offset >= 0x8000 {
                    let bank_index = (bank & 0x7F) as usize;
                    Some(bank_index * 0x8000 + (offset as usize - 0x8000))
                } else {
                    None
                }
            }
            Mapping::HiRom => {
                if (0xC0..=0xFF).contains(&bank) {
                    Some((bank as usize - 0xC0) * 0x10000 + offset as usize)
                } else if (0x40..=0x7D).contains(&bank) {
                    Some((bank as usize - 0x40) * 0x10000 + offset as usize)
                } else if (matches!(bank, 0x00..=0x3F | 0x80..=0xBF)) && offset >= 0x8000 {
                    Some((bank as usize & 0x3F) * 0x10000 + offset as usize)
                } else {
                    None
                }
            }
            Mapping::ExHiRom => {
                if (0xC0..=0xFF).contains(&bank) {
                    Some((bank as usize - 0xC0) * 0x10000 + offset as usize)
                } else if (0x40..=0x7D).contains(&bank) {
                    Some(0x400000 + (bank as usize - 0x40) * 0x10000 + offset as usize)
                } else if (0x80..=0xBF).contains(&bank) && offset >= 0x8000 {
                    // First-half system-bank mirror.
                    Some((bank as usize & 0x3F) * 0x10000 + offset as usize)
                } else if (0x00..=0x3F).contains(&bank) && offset >= 0x8000 {
                    // A22-inverted second-half mirror: the $00-3F system window
                    // (including the reset/interrupt vectors at $00:FFxx) maps to
                    // the upper 4 MiB.
                    Some(0x400000 + (bank as usize & 0x3F) * 0x10000 + offset as usize)
                } else {
                    None
                }
            }
        }
    }

    fn decode_sram_index(&self, addr: u32) -> Option<usize> {
        let addr = addr & 0xFF_FFFF;
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = (addr & 0xFFFF) as u16;

        match self.mapping {
            Mapping::LoRom => {
                if (0x70..=0x7D).contains(&bank) && offset <= 0x7FFF {
                    Some((bank as usize - 0x70) * 0x8000 + offset as usize)
                } else {
                    None
                }
            }
            Mapping::HiRom => {
                if (matches!(bank, 0x20..=0x3F | 0xA0..=0xBF))
                    && (0x6000..=0x7FFF).contains(&offset)
                {
                    Some((bank as usize & 0x1F) * 0x2000 + (offset as usize - 0x6000))
                } else {
                    None
                }
            }
            Mapping::ExHiRom => {
                // ExHiROM SRAM lives at $80-BF:6000-7FFF (the $80-BF system
                // banks' sub-$8000 region is free, unlike HiROM's $A0-BF), with
                // $20-3F:6000-7FFF kept as a romhack-compat mirror.
                if (matches!(bank, 0x20..=0x3F | 0x80..=0xBF))
                    && (0x6000..=0x7FFF).contains(&offset)
                {
                    Some((bank as usize & 0x1F) * 0x2000 + (offset as usize - 0x6000))
                } else {
                    None
                }
            }
        }
    }

    fn decode_system_offset(addr: u32) -> Option<u16> {
        let addr = addr & 0xFF_FFFF;
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = (addr & 0xFFFF) as u16;
        if matches!(bank, 0x00..=0x3F | 0x80..=0xBF) {
            Some(offset)
        } else {
            None
        }
    }

    fn is_system_bank(bank: u8) -> bool {
        matches!(bank, 0x00..=0x3F | 0x80..=0xBF)
    }

    fn is_dma_a_bus_mmio(addr: u32) -> bool {
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = (addr & 0xFFFF) as u16;
        Self::is_system_bank(bank)
            && (matches!(offset, 0x2100..=0x21FF | 0x4000..=0x41FF | 0x4200..=0x421F)
                || (0x4300..=0x437F).contains(&offset))
    }

    /// SA-1 Super MMC ROM decode, used instead of the generic LoROM/HiROM/ExHiROM decode for
    /// SA-1-chipped cartridges (fullsnes: "The registers do affect both SNES and SA-1
    /// mapping"). `None` for non-SA-1 cartridges.
    fn sa1_rom_index(&self, addr: u32) -> Option<usize> {
        let control = self.sa1_memory_control.as_ref()?.borrow();
        sa1::decode_rom_index(addr, &control)
    }

    /// SA-1 BW-RAM linear offset from the SNES CPU's own perspective: its `$2224` BMAPS block
    /// select for the windowed `$6000-$7FFF` view, or the direct `$40-$4F` banks. `None` for
    /// non-SA-1 cartridges.
    fn sa1_bwram_index(&self, addr: u32) -> Option<usize> {
        let control = self.sa1_memory_control.as_ref()?.borrow();
        if let Some(window_offset) = sa1::decode_bwram_windowed_offset(addr) {
            Some(control.snes_bwram_block() * 0x2000 + window_offset)
        } else {
            sa1::decode_bwram_direct_offset(addr)
        }
    }

    /// SNES-side optional NMI/IRQ vector-override interception: reads of `$00FFEA`/`$00FFEB`
    /// return `$220C`/`$220D` SNV instead of ROM when `$2209` SCNT bit 4 is set; reads of
    /// `$00FFEE`/`$00FFEF` return `$220E`/`$220F` SIV instead when SCNT bit 6 is set (confirmed
    /// against bsnes's `SA1::ROM::readCPU`, since fullsnes documents the switch bits but not
    /// this exact interception mechanism). fullsnes notes real games rarely use this for actual
    /// vector redirection ("used only by Jumpin Derby") -- the absindx RAM protection test
    /// instead repurposes the IRQ pair as a data side-channel: its own IRQ handler, entered via
    /// the ROM's ordinary fixed IRQ vector, deliberately re-reads `$00FFEE` as *data* to recover
    /// a byte SA-1 stashed in SIV (see `Sa1ControlRegisters::snes_irq_vector`'s doc comment).
    /// `None` for non-SA-1 cartridges or when the matching override switch is off.
    fn sa1_snes_vector_override_byte(&self, addr: u32) -> Option<u8> {
        let registers = self.sa1_registers.as_ref()?.borrow();
        let (vector, low_byte) = match addr & 0xFF_FFFF {
            0x00_FFEA if registers.snes_nmi_vector_override_enabled() => {
                (registers.snes_nmi_vector(), true)
            }
            0x00_FFEB if registers.snes_nmi_vector_override_enabled() => {
                (registers.snes_nmi_vector(), false)
            }
            0x00_FFEE if registers.snes_irq_vector_override_enabled() => {
                (registers.snes_irq_vector(), true)
            }
            0x00_FFEF if registers.snes_irq_vector_override_enabled() => {
                (registers.snes_irq_vector(), false)
            }
            _ => return None,
        };
        Some(if low_byte {
            (vector & 0xFF) as u8
        } else {
            (vector >> 8) as u8
        })
    }

    /// An S-CPU-side read on a Super FX cartridge, for every address the S-CPU itself does not
    /// own (WRAM and its I/O are decoded first). `None` is open bus. `peek` skips the one read
    /// side effect (`$3031` clearing the GSU IRQ flag), for the debugger.
    fn gsu_cart_read(&self, gsu: &RefCell<Gsu>, addr: u32, peek: bool) -> Option<u8> {
        match gsu_memory::decode_snes(addr & 0xFF_FFFF)? {
            GsuTarget::Registers(offset) if peek => gsu.borrow().peek_register(offset),
            GsuTarget::Registers(offset) => gsu.borrow_mut().read_register(offset),
            // fullsnes "GSU Interrupt Vectors": while the GSU runs with RON set, the S-CPU sees
            // fixed words instead of ROM.
            GsuTarget::Rom(_) if gsu.borrow().snes_rom_blocked() => {
                Some(gsu_memory::rom_bus_blocked_byte(addr))
            }
            GsuTarget::Rom(index) => {
                (!self.rom.is_empty()).then(|| self.rom[index % self.rom.len()])
            }
            // While the GSU owns the RAM bus (GO and RAN), the S-CPU is not connected to it.
            // fullsnes lists no value, so this is open bus; Mesen2 returns 0 with a TODO.
            GsuTarget::Ram(_) if gsu.borrow().snes_ram_blocked() => None,
            GsuTarget::Ram(index) => {
                let sram = self.sram.borrow();
                (!sram.is_empty()).then(|| sram[index % sram.len()])
            }
        }
    }

    /// An S-CPU-side write on a Super FX cartridge; see [`Self::gsu_cart_read`].
    fn gsu_cart_write(&self, gsu: &RefCell<Gsu>, addr: u32, value: u8) {
        match gsu_memory::decode_snes(addr & 0xFF_FFFF) {
            Some(GsuTarget::Registers(offset)) => gsu.borrow_mut().write_register(offset, value),
            Some(GsuTarget::Ram(index)) if !gsu.borrow().snes_ram_blocked() => {
                let mut sram = self.sram.borrow_mut();
                let len = sram.len();
                if len != 0 {
                    sram[index % len] = value;
                }
            }
            _ => {}
        }
    }

    /// Record which SA-1 cartridge memory the S-CPU (or its DMA) is touching, for the SA-1's
    /// bus-conflict waits. A no-op on other cartridges.
    fn note_sa1_snes_access(&self, addr: u32) {
        let Some(cell) = &self.sa1_snes_access else {
            return;
        };
        let access = if self.sa1_rom_index(addr).is_some() {
            SnesCartAccess::Rom
        } else if self.sa1_bwram_index(addr).is_some() {
            SnesCartAccess::BwRam
        } else if decode_mirror_offset(addr).is_some() {
            SnesCartAccess::IRam
        } else {
            SnesCartAccess::Other
        };
        cell.set(SnesBusActivity {
            access,
            fast_cycle: self.cpu_speed == 6,
        });
    }

    fn dma_read_a_bus_impl(&self, addr: u32, open_bus: u8) -> u8 {
        if Self::is_dma_a_bus_mmio(addr) {
            // Mesen2 `ReadDma` leaves `_memTypeBusA` alone on a register access.
            return open_bus;
        }
        self.note_sa1_snes_access(addr);

        if let Some(byte) = self.sa1_snes_vector_override_byte(addr) {
            return byte;
        }
        if let Some(index) = Self::decode_wram_index(addr) {
            return self.wram[index];
        }
        if let (Some(cx4), Some(offset)) = (&self.cx4, self.cx4_offset(addr)) {
            return cx4.read(offset);
        }
        if let Some(offset) = self.obc1_offset(addr) {
            return obc1::read(&self.sram.borrow(), offset);
        }
        if let (Some(srtc), Some(offset)) = (&self.srtc, self.srtc_port(addr)) {
            return srtc.borrow_mut().read(u32::from(offset), open_bus);
        }
        if let Some(byte) = self.sdd1_read(addr, open_bus, false) {
            return byte;
        }
        if let Some(byte) = self.spc7110_read(addr, open_bus, false) {
            return byte;
        }
        if let Some(is_sr) = self.dsp_port(addr) {
            return self.dsp_read(is_sr);
        }
        if let (Some(iram), Some(offset)) = (&self.sa1_iram, decode_mirror_offset(addr)) {
            return iram.borrow().read(offset);
        }
        if self.sa1_memory_control.is_some() {
            if let Some(index) = self.sa1_bwram_index(addr) {
                let sram = self.sram.borrow();
                return if sram.is_empty() {
                    open_bus
                } else {
                    sram[index % sram.len()]
                };
            }
            return self
                .sa1_rom_index(addr)
                .and_then(|index| self.rom.get(index).copied())
                .unwrap_or(open_bus);
        }
        if let Some(gsu) = &self.gsu {
            return self.gsu_cart_read(gsu, addr, false).unwrap_or(open_bus);
        }
        if let Some(index) = self.decode_rom_index(addr) {
            return self.rom.get(index).copied().unwrap_or(open_bus);
        }
        if let Some(index) = self.decode_sram_index(addr) {
            let sram = self.sram.borrow();
            return if sram.is_empty() {
                open_bus
            } else {
                sram[index % sram.len()]
            };
        }
        open_bus
    }

    /// The PPU, read-only, for the debugger.
    pub(crate) fn ppu_for_debugger(&self) -> std::cell::Ref<'_, Ppu> {
        self.ppu.borrow()
    }

    /// The APU, read-only, for the debugger's SPC700 window.
    pub(crate) fn apu_for_debugger(&self) -> std::cell::Ref<'_, SnesApu> {
        self.apu.borrow()
    }

    /// The APU, for the debugger's SPC700 stops.
    pub(crate) fn apu_mut_for_debugger(&mut self) -> &mut SnesApu {
        self.apu.get_mut()
    }

    /// The debugger's read: the byte at `addr`, or `None` where the memory map has nothing or
    /// where reading would change the machine (`$4210`/`$4211` acknowledge, `$2180` advances,
    /// PPU and joypad-serial reads latch). The CPU I/O registers that read without side
    /// effects are shown. A cartridge with a coprocessor is read through
    /// [`SnesBus::read_for_debugger`], since coprocessors are not mapped here.
    pub(crate) fn debug_peek(&self, addr: u32) -> Option<u8> {
        let addr = addr & 0xFF_FFFF;
        if let Some(index) = Self::decode_wram_index(addr) {
            return Some(self.wram[index]);
        }
        if let (Some(srtc), Some(offset)) = (&self.srtc, self.srtc_port(addr)) {
            return Some(srtc.borrow().peek(u32::from(offset), self.mdr.get()));
        }
        if let Some(offset @ 0x2000..=0x5FFF) = Self::decode_system_offset(addr) {
            return match offset {
                0x420C | 0x420D | 0x4214..=0x421F | 0x4300..=0x437F => self.read_mmio(addr),
                _ => None,
            };
        }
        let coprocessor = self.cx4.is_some()
            || self.obc1
            || self.gsu.is_some()
            || self.sdd1.is_some()
            || self.spc7110.is_some()
            || self.dsp.is_some()
            || self.sa1_memory_control.is_some();
        if coprocessor {
            return Some(self.read_for_debugger_impl(addr));
        }
        if let Some(index) = self.decode_rom_index(addr) {
            return self.rom.get(index).copied();
        }
        let index = self.decode_sram_index(addr)?;
        let sram = self.sram.borrow();
        (!sram.is_empty()).then(|| sram[index % sram.len()])
    }

    /// The first CPU address that reaches save RAM byte 0, or `None` without save RAM.
    pub(crate) fn sram_cpu_address(&self) -> Option<u32> {
        if self.sram.borrow().is_empty() {
            return None;
        }
        (0x00..=0xFFu32)
            .flat_map(|bank| [bank << 16, (bank << 16) | 0x6000])
            .find(|&addr| self.decode_sram_index(addr) == Some(0))
    }

    fn read_for_debugger_impl(&self, addr: u32) -> u8 {
        if let Some(byte) = self.sa1_snes_vector_override_byte(addr) {
            return byte;
        }

        if let Some(index) = Self::decode_wram_index(addr) {
            return self.wram[index];
        }

        if let (Some(cx4), Some(offset)) = (&self.cx4, self.cx4_offset(addr)) {
            return cx4.read(offset);
        }
        if let Some(offset) = self.obc1_offset(addr) {
            return obc1::read(&self.sram.borrow(), offset);
        }
        if let (Some(srtc), Some(offset)) = (&self.srtc, self.srtc_port(addr)) {
            return srtc.borrow().peek(u32::from(offset), self.mdr.get());
        }
        if let (Some(dsp), Some(is_sr)) = (&self.dsp, self.dsp_port(addr)) {
            return dsp.borrow().peek(is_sr);
        }

        if let Some(byte) = self.sdd1_read(addr, self.mdr.get(), true) {
            return byte;
        }
        if let Some(byte) = self.spc7110_read(addr, self.mdr.get(), true) {
            return byte;
        }

        if let (Some(iram), Some(offset)) = (&self.sa1_iram, decode_mirror_offset(addr)) {
            return iram.borrow().read(offset);
        }

        if self.sa1_memory_control.is_some() {
            if let Some(index) = self.sa1_bwram_index(addr) {
                let sram = self.sram.borrow();
                return if sram.is_empty() {
                    self.mdr.get()
                } else {
                    sram[index % sram.len()]
                };
            }
            return self
                .sa1_rom_index(addr)
                .and_then(|index| self.rom.get(index).copied())
                .unwrap_or(self.mdr.get());
        }

        if let Some(gsu) = &self.gsu {
            return self
                .gsu_cart_read(gsu, addr, true)
                .unwrap_or(self.mdr.get());
        }

        if let Some(index) = self.decode_rom_index(addr) {
            return self.rom.get(index).copied().unwrap_or(self.mdr.get());
        }

        if let Some(index) = self.decode_sram_index(addr) {
            let sram = self.sram.borrow();
            return if sram.is_empty() {
                self.mdr.get()
            } else {
                sram[index % sram.len()]
            };
        }

        self.mdr.get()
    }

    fn dma_write_a_bus_impl(&mut self, addr: u32, value: u8) {
        if Self::is_dma_a_bus_mmio(addr) {
            // Mesen2 `WriteDma` leaves `_memTypeBusA` alone on a register access.
            return;
        }
        self.note_sa1_snes_access(addr);

        if let Some(index) = Self::decode_wram_index(addr) {
            self.wram[index] = value;
            return;
        }
        if let Some(offset) = self.cx4_offset(addr) {
            if let Some(cx4) = self.cx4.as_mut() {
                cx4.write(offset, value);
            }
            return;
        }
        if let Some(offset) = self.obc1_offset(addr) {
            obc1::write(&mut self.sram.borrow_mut(), offset, value);
            return;
        }
        if self.srtc_port(addr).is_some() {
            if let Some(srtc) = self.srtc.as_mut() {
                srtc.get_mut().write(addr & 1, value);
            }
            return;
        }
        if self.sdd1_write(addr, value) {
            return;
        }
        if self.spc7110_write(addr, value) {
            return;
        }
        if let Some(is_sr) = self.dsp_port(addr) {
            // SR is read-only from the SNES side (Mesen2 `NecDsp::Write` ignores it).
            if !is_sr && let Some(dsp) = self.dsp.as_mut() {
                dsp.get_mut().write_dr(value);
            }
            return;
        }
        if let (Some(iram), Some(offset)) = (&self.sa1_iram, decode_mirror_offset(addr)) {
            iram.borrow_mut().write_from_snes(offset, value);
            return;
        }
        if self.sa1_memory_control.is_some() {
            if let Some(index) = self.sa1_bwram_index(addr) {
                self.write_sa1_bwram(index, value);
            }
            // ROM is read-only.
            return;
        }
        if let Some(gsu) = &self.gsu {
            self.gsu_cart_write(gsu, addr, value);
            return;
        }
        if let Some(index) = self.decode_sram_index(addr) {
            let mut sram = self.sram.borrow_mut();
            let len = sram.len();
            if len != 0 {
                sram[index % len] = value;
            }
        }
    }

    /// Writes `value` to BW-RAM at linear offset `index`, honoring the shared write-protection
    /// rule (`$2226`/`$2227`/`$2228`; see [`Sa1MemoryControl::is_bwram_write_protected`]).
    fn write_sa1_bwram(&self, index: usize, value: u8) {
        let Some(control) = &self.sa1_memory_control else {
            return;
        };
        let mut sram = self.sram.borrow_mut();
        let len = sram.len();
        if len == 0 {
            return;
        }
        // Protection is checked against the *linear* bus offset, BEFORE physical-size wrapping:
        // BWPA's comparator sits on the address bus (fullsnes: protected bytes are "originated
        // at 400000h"), while wrapping onto a smaller chip happens afterward at the RAM's own
        // address pins. So a mirrored write addressed beyond the protected linear range goes
        // through -- and physically lands on a protected byte via wraparound. Conformance-tested
        // by absindx `SA1RamProtectionTest` TEST ID 50 (BWPA=$09 = exactly its cart's 128KB:
        // the probe write at $420000 must stick for the reported area to come out as $09).
        if control.borrow().is_bwram_write_protected(index) {
            return;
        }
        sram[index % len] = value;
    }

    fn start_dma_transfer(&mut self, mdmaen: u8) {
        let mut dma = std::mem::take(&mut self.dma);
        // `start_dma` advances the system live via `dma_tick` (which increments
        // `self.ticks` one clock at a time), so the returned tick total must not be
        // added again here.
        let base_clock = self.ppu.borrow().total_master_clocks();
        let (_consumed_ticks, dma_open_bus) =
            dma.start_dma(mdmaen, self, self.mdr.get(), base_clock, self.cpu_speed);

        self.mdr.set(dma_open_bus);
        self.dma = dma;
    }

    pub fn hdma_init(&mut self) {
        let mut dma = std::mem::take(&mut self.dma);
        // `hdma_init` advances the system live via `dma_tick` (which increments
        // `self.ticks` one clock at a time), so the returned tick total must
        // not be added again here.
        let base_clock = self.ppu.borrow().total_master_clocks();
        // Standalone: this path is only reached from the CPU cycle hook, i.e. with no
        // general-purpose transfer holding the bus. The nested case goes through
        // `DmaController::run_nested_hdma` instead. Read from the controller taken out
        // above, not `self.dma`, which is a placeholder for the duration of the call.
        let need_sync = Self::standalone_hdma_needs_sync(&dma);
        let (_consumed_ticks, dma_open_bus) = dma.hdma_init(
            self.hdmaen,
            self,
            self.mdr.get(),
            base_clock,
            self.cpu_speed,
            need_sync,
        );
        self.mdr.set(dma_open_bus);
        self.dma = dma;
    }

    /// Run the per-scanline HDMA transfer. The hardware envelope (SyncStartDma pad, per-slot
    /// bus advance, direct B-bus writes at their true clocks, SyncEndDma pad) runs live via
    /// `dma_tick`, so the returned tick total must not be added to `self.ticks` again. The two
    /// pads are paid only when [`Self::standalone_hdma_needs_sync`] says so.
    pub fn hdma_do_line(&mut self) {
        let base_clock = self.ppu.borrow().total_master_clocks();
        let mut dma = std::mem::take(&mut self.dma);
        // Standalone; see `hdma_init`.
        let need_sync = Self::standalone_hdma_needs_sync(&dma);
        let (_consumed_ticks, dma_open_bus) = dma.hdma_do_line(
            self.hdmaen,
            self,
            self.mdr.get(),
            base_clock,
            self.cpu_speed,
            need_sync,
        );
        self.mdr.set(dma_open_bus);
        self.dma = dma;
    }

    /// Whether an HDMA running outside a general-purpose transfer pays the SyncStartDma and
    /// SyncEndDma pads: Mesen2's `needSync = !HasActiveDmaChannel()`. Channels are armed on
    /// the `$420B` write, so an HDMA that runs in the start-delay window between that write
    /// and the burst skips both pads, exactly as a nested one does (nr-4cl) -- unless an
    /// earlier HDMA already cancelled every armed channel (nr-3qn).
    fn standalone_hdma_needs_sync(dma: &DmaController) -> bool {
        !dma.has_active_dma_channel()
    }

    /// Run an armed `pending_hdma` slot (kind 0 = frame init, 1 = line transfer).
    /// Runs an armed HDMA slot and reports whether it actually transferred anything, which
    /// is what the CPU turns into its one-cycle interrupt lock.
    ///
    /// With HDMAEN == 0 both `hdma_init` and `hdma_do_line` return immediately having charged
    /// no clocks, and Mesen2 reports that as no lock -- `InitHdmaChannels` and
    /// `ProcessHdmaChannels` both `return false` when `!_state.HdmaChannels`. The frame-init
    /// slot is armed unconditionally (as in Mesen2's `BeginHdmaInit`), so without this check
    /// every ROM would take one spurious lock cycle per frame (#3074).
    fn run_pending_hdma(&mut self, kind: u8) -> bool {
        // Sampled BEFORE the run, and the run happens either way: `hdma_init` resets the
        // channel bookkeeping (active mask, per-channel line counters) and only THEN returns
        // early on HDMAEN == 0, exactly as Mesen2's `InitHdmaChannels` does. Skipping the
        // call to avoid the lock would drop that reset and desynchronise HDMA state.
        let did_work = self.hdmaen != 0;
        if kind == HDMA_KIND_INIT {
            self.hdma_init();
        } else {
            self.hdma_do_line();
        }
        did_work
    }

    /// Fallback for bus-only callers with no CPU driving `gpdma_cycle_hook`:
    /// run any armed transfer once the clock reaches its fallback deadline
    /// (one CPU cycle after arming).
    ///
    /// Inert as soon as anything has driven the cycle hook. The deadline is only 8-16 clocks
    /// after arming and this runs after EVERY master clock, so with a real CPU it used to win
    /// the race whenever the start-delay cycle was 8 or 12 clocks -- the common case, since
    /// `STA $420B` is normally followed by a SlowROM opcode fetch. The transfer then ran on
    /// the last tick of that cycle instead of at the start of the next one, putting it in the
    /// wrong CPU cycle for the interrupt lock to key off (#3074). Mesen2 has no such path at
    /// all: `ProcessPendingTransfers` runs only from `ProcessCpuCycle`.
    fn run_overdue_pending_dma(&mut self) {
        if self.cpu_drives_dma_hook {
            return;
        }
        let now = self.ppu.borrow().total_master_clocks();
        if let Some((_, kind, fallback)) = self.pending_hdma
            && now >= fallback
        {
            self.pending_hdma = None;
            self.run_pending_hdma(kind);
        }
        if let Some((_, mdmaen, fallback)) = self.pending_gpdma
            && now >= fallback
        {
            self.pending_gpdma = None;
            self.start_dma_transfer(mdmaen);
        }
    }

    /// Arms the once-per-frame HDMA channel reload and once-per-active-scanline HDMA
    /// transfer at their hardware-timed trigger clocks (see [`Ppu::hdma_init_due`] /
    /// [`Ppu::hdma_transfer_due`]). The armed work runs at the start of the SECOND
    /// CPU cycle after the trigger -- the first cycle entry only consumes Mesen2's
    /// `_dmaStartDelay` -- see `gpdma_cycle_hook` and the `pending_hdma` field doc.
    fn check_hdma_triggers(&mut self) {
        // Both `_due` checks are read-only; compute them under a single immutable borrow
        // instead of two separate `RefCell` runtime checks on this once-per-tick hot path.
        let (init_due, transfer_due) = {
            let ppu = self.ppu.borrow();
            (ppu.hdma_init_due(), ppu.hdma_transfer_due())
        };
        if init_due {
            let fallback = self.ppu.borrow().total_master_clocks() + 16;
            self.pending_hdma = Some((2, HDMA_KIND_INIT, fallback));
        }
        // The per-line transfer is only ARMED when HDMAEN is non-zero at the
        // trigger clock (Mesen2 `BeginHdmaTransfer`). A ROM that enables a
        // channel mid-scanline -- after the trigger but before the armed run
        // -- must therefore wait for the NEXT scanline, even though the run
        // itself reads the by-then-updated HDMAEN.
        if transfer_due && self.hdmaen != 0 {
            let fallback = self.ppu.borrow().total_master_clocks() + 16;
            self.pending_hdma = Some((2, HDMA_KIND_LINE, fallback));
        }
    }

    /// Returns the size of the cartridge SRAM in bytes.
    pub fn sram_size(&self) -> usize {
        self._cartridge.sram_size()
    }

    /// Returns whether the cartridge has battery-backed RAM.
    pub fn has_battery(&self) -> bool {
        self._cartridge.has_battery()
    }

    /// Returns a snapshot of the current SRAM contents.
    pub fn sram_snapshot(&self) -> Vec<u8> {
        self.sram.borrow().clone()
    }

    /// Snapshot the PPU's visible framebuffer as packed RGB888.
    pub fn ppu_screen_snapshot(&self) -> Vec<u8> {
        self.ppu.borrow().screen_snapshot_rgb()
    }

    #[cfg(test)]
    pub(crate) fn ppu_screen_snapshot_rgba(&self) -> Vec<u8> {
        self.ppu.borrow().screen_snapshot_rgba()
    }

    pub(crate) fn ppu_write_rgba_into(&self, out: &mut Vec<u8>) {
        self.ppu.borrow().write_rgba_into(out);
    }

    /// The PPU's video region: fixed at power-on, replaced by a save-state restore.
    pub fn ppu_video_region(&self) -> SnesVideoRegion {
        self.ppu.borrow().video_region()
    }

    /// Return the active PPU frame dimensions.
    pub fn ppu_screen_dimensions(&self) -> (u32, u32) {
        self.ppu.borrow().frame_dimensions()
    }

    /// Returns the PPU's SETINI overscan bit directly. Unlike a debugger MMIO read of
    /// `$2133` (write-only; reads yield only open-bus/MDR), this observes the real
    /// internal register state.
    #[cfg(test)]
    pub(crate) fn ppu_overscan_239_enabled_for_tests(&self) -> bool {
        self.ppu.borrow().overscan_239_enabled()
    }

    /// Returns and clears the PPU frame-complete flag (set when the PPU enters VBlank).
    pub fn take_ppu_completed_frames(&mut self) -> u32 {
        self.ppu.borrow_mut().take_completed_frames()
    }

    /// The controller ports, for a frontend or test to query what is plugged in and its state.
    /// Frontend-facing input queries and setters live on `InputPorts` alone; the bus does not
    /// forward them.
    /// The returned `Ref` borrows the ports' `RefCell`, which the CPU's joypad reads borrow
    /// mutably: drop it before the CPU steps, or the next `$4016`/`$4218` read panics.
    pub fn input_ports(&self) -> std::cell::Ref<'_, InputPorts> {
        self.input.borrow()
    }

    /// The controller ports, for a frontend or test to plug devices in and feed them input.
    pub fn input_ports_mut(&mut self) -> &mut InputPorts {
        self.input.get_mut()
    }

    /// Capture the PPU state for a save-state.
    pub(crate) fn ppu_capture_state(&self) -> SnesPpuState {
        self.ppu.borrow().capture_state()
    }

    /// Restore the PPU state from a save-state.
    pub(crate) fn ppu_restore_state(&mut self, state: &SnesPpuState) -> Result<(), String> {
        self.ppu.borrow_mut().restore_state(state)
    }

    /// Retunes the APU's region-derived SPC-to-master clock ratio and audio
    /// pacing. The console calls this *before* restoring any state, so the
    /// APU's own restore lands its saved (and therefore saved-region-derived)
    /// pacing values on top of an already-correct denominator.
    pub(crate) fn apu_set_video_region(&mut self, video_region: SnesVideoRegion) {
        self.apu.get_mut().set_video_region(video_region);
    }

    /// Retunes the CX4's clock to the region's master clock. Called beside
    /// [`Self::apu_set_video_region`], before the state is restored, so the restored
    /// fractional clock budget is read against the rate it was saved under.
    pub(crate) fn cx4_set_video_region(&mut self, video_region: SnesVideoRegion) {
        if let Some(cx4) = self.cx4.as_mut() {
            cx4.set_video_region(video_region);
        }
        if let Some(dsp) = self.dsp.as_mut() {
            dsp.get_mut().set_video_region(video_region);
        }
    }

    #[cfg(test)]
    pub(crate) fn apu_output_sample_rate_for_test(&self) -> f32 {
        self.apu.borrow().output_sample_rate_for_test()
    }

    #[cfg(test)]
    pub(crate) fn apu_pending_sample_count_for_test(&self) -> usize {
        self.apu.borrow().pending_sample_count_for_test()
    }

    /// Restores SRAM from a byte slice. If the slice is larger than SRAM,
    /// only the first `sram_size()` bytes are used.
    pub fn restore_sram(&mut self, data: &[u8]) {
        let mut sram = self.sram.borrow_mut();
        let len = sram.len().min(data.len());
        if len > 0 {
            sram[..len].copy_from_slice(&data[..len]);
        }
    }

    pub(crate) fn rom_identity(&self) -> SnesRomIdentity {
        SnesRomIdentity {
            mapping: Some(self.mapping),
            crc32: crate::platform::crc32::crc32(&[&self.rom]),
        }
    }

    pub(crate) fn capture_state(&self) -> SnesBusState {
        // Every field is named, so a new one fails to build until it is saved or marked transient.
        let &Self {
            _cartridge: _, // transient: the loaded cartridge, not machine state
            mapping: _,    // transient: cartridge board, checked by the ROM identity
            rom: _,        // transient: the loaded cartridge, checked by the ROM identity
            ref sram,
            ref wram,
            ref wmadd,
            wrmpya,
            wrdiv,
            rddiv,
            rdmpy,
            memsel,
            hdmaen,
            ref dma,
            pending_gpdma,
            pending_hdma,
            cpu_speed: _,           // intra-cycle: the CPU writes it before every cycle
            cpu_drives_dma_hook: _, // re-latched by a restored CPU on its first cycle
            ref apu,
            ppu: _, // captured separately by Cpu::capture_save_state
            ref input,
            ref mdr,
            ref ticks,
            sa1_registers: _,      // captured by capture_sa1_state
            sa1_iram: _,           // captured by capture_sa1_state
            sa1_memory_control: _, // captured by capture_sa1_state
            sa1_core: _,           // captured by capture_sa1_state
            sa1_snes_access: _,    // captured by capture_sa1_state
            ref cx4,
            obc1: _, // transient: cartridge board; the OBC1 keeps its registers in sram
            ref gsu,
            ref sdd1,
            ref spc7110,
            ref srtc,
            ref dsp,
            dsp_lorom_first_bank: _, // transient: cartridge board
            #[cfg(test)]
                b_bus_writes: _, // transient: test-only instrument
        } = self;
        SnesBusState {
            wram: wram.clone(),
            wmadd: wmadd.get(),
            wrmpya,
            wrdiv,
            rddiv,
            rdmpy,
            memsel,
            hdmaen,
            dma: dma.capture_state(),
            mdr: mdr.get(),
            ticks: ticks.get(),
            sram: sram.borrow().clone(),
            apu: apu.borrow().capture_state(),
            input: input.borrow().capture_state(),
            sa1: self.capture_sa1_state(),
            cx4: cx4.as_ref().map(Cx4::capture_state),
            dsp: dsp.as_ref().map(|dsp| dsp.borrow().capture_state()),
            gsu: gsu.as_ref().map(|gsu| gsu.borrow().capture_state()),
            sdd1: sdd1.as_ref().map(|sdd1| sdd1.borrow().capture_state()),
            spc7110: spc7110
                .as_ref()
                .map(|spc7110| spc7110.borrow().capture_state()),
            srtc: srtc.as_ref().map(|srtc| srtc.borrow().capture_state()),
            pending_gpdma,
            pending_hdma,
        }
    }

    /// `None` for non-SA-1 cartridges; see the [`SnesSa1State`] doc comment.
    fn capture_sa1_state(&self) -> Option<SnesSa1State> {
        let registers = self.sa1_registers.as_ref()?.borrow();
        let iram = self
            .sa1_iram
            .as_ref()
            .expect("sa1_iram is constructed alongside sa1_registers")
            .borrow();
        let memory_control = self
            .sa1_memory_control
            .as_ref()
            .expect("sa1_memory_control is constructed alongside sa1_registers")
            .borrow();
        let core = self
            .sa1_core
            .as_ref()
            .expect("sa1_core is constructed alongside sa1_registers");
        let (math_control, math_ma, math_mb, math_mr, math_overflow) = core.arithmetic().raw();
        let (cpu, booted, master_clock_debt) = core.save_parts();
        let activity = self
            .sa1_snes_access
            .as_ref()
            .expect("sa1_snes_access is constructed alongside sa1_core")
            .get();
        Some(SnesSa1State {
            ccnt: registers.ccnt(),
            sie: registers.sie(),
            reset_vector: registers.reset_vector(),
            nmi_vector: registers.nmi_vector(),
            irq_vector: registers.irq_vector(),
            scnt: registers.scnt(),
            cie: registers.cie(),
            snes_nmi_vector: registers.snes_nmi_vector(),
            snes_irq_vector: registers.snes_irq_vector(),
            iram: iram.data().to_vec(),
            iram_snes_write_protect: iram.snes_write_protect_raw(),
            iram_sa1_write_protect: iram.sa1_write_protect_raw(),
            cxb: memory_control.cxb(),
            dxb: memory_control.dxb(),
            exb: memory_control.exb(),
            fxb: memory_control.fxb(),
            bmaps: memory_control.bmaps(),
            bmap: memory_control.bmap(),
            sbwe: memory_control.sbwe(),
            cbwe: memory_control.cbwe(),
            bwpa: memory_control.bwpa(),
            cpu,
            booted,
            master_clock_debt,
            sa1_irq_pending: registers.sa1_irq_pending(),
            sa1_nmi_pending: registers.sa1_nmi_pending(),
            snes_irq_pending: registers.snes_irq_pending(),
            math_control,
            math_ma,
            math_mb,
            math_mr,
            math_overflow,
            sa1_last_access: core.last_access(),
            snes_cart_access: activity.access,
            snes_fast_cycle: activity.fast_cycle,
        })
    }

    pub(crate) fn restore_state(&mut self, state: &SnesBusState) -> Result<(), String> {
        // Every saved field is named; one never restored is an unused binding the gate rejects.
        let &SnesBusState {
            ref wram,
            wmadd,
            wrmpya,
            wrdiv,
            rddiv,
            rdmpy,
            memsel,
            hdmaen,
            ref dma,
            mdr,
            ticks,
            ref sram,
            ref apu,
            ref input,
            ref sa1,
            ref cx4,
            ref dsp,
            ref gsu,
            ref sdd1,
            ref spc7110,
            ref srtc,
            pending_gpdma,
            pending_hdma,
        } = state;
        if wram.len() != self.wram.len() {
            return Err(format!(
                "WRAM size mismatch (expected {}, found {})",
                self.wram.len(),
                wram.len()
            ));
        }
        if dma.regs.len() != 0x80 {
            return Err(format!(
                "DMA register state size mismatch (expected 128, found {})",
                dma.regs.len()
            ));
        }
        if dma.hdma_do_transfer.len() != 8 {
            return Err("DMA HDMA state size mismatch".to_string());
        }
        if sram.len() != self.sram.borrow().len() {
            return Err(format!(
                "SRAM size mismatch (expected {}, found {})",
                self.sram.borrow().len(),
                sram.len()
            ));
        }

        self.wram.copy_from_slice(wram);
        self.wmadd.set(wmadd & 0x1_FFFF);
        self.wrmpya = wrmpya;
        self.wrdiv = wrdiv;
        self.rddiv = rddiv;
        self.rdmpy = rdmpy;
        self.memsel = memsel & 0x01;
        self.hdmaen = hdmaen;
        self.dma.restore_state(dma)?;
        // A state saved before the armed mask was (nr-3qn): arm the pending burst with its
        // whole MDMAEN, which is what the build that saved it would have transferred.
        if dma.dma_active_mask.is_none()
            && let Some((_, mdmaen, _)) = pending_gpdma
        {
            self.dma.arm_dma(mdmaen);
        }
        self.mdr.set(mdr);
        self.ticks.set(ticks);
        self.sram.borrow_mut().copy_from_slice(sram);
        self.apu.get_mut().restore_state(apu)?;
        self.input.get_mut().restore_state(input);
        self.restore_sa1_state(sa1.as_ref());
        // Like SA-1, a state without CX4 data (or a cartridge without the chip) leaves the
        // chip as it is.
        if let (Some(cx4), Some(cx4_state)) = (self.cx4.as_mut(), cx4.as_ref()) {
            cx4.restore_state(cx4_state)?;
        }
        if let (Some(dsp), Some(dsp_state)) = (self.dsp.as_mut(), dsp.as_ref()) {
            dsp.get_mut().restore_state(dsp_state)?;
        }
        // As for the SA-1: a state without a GSU section (another cartridge, or saved before
        // Super FX support) leaves the GSU as it is.
        if let (Some(gsu), Some(gsu_state)) = (&mut self.gsu, gsu) {
            gsu.get_mut().restore_state(gsu_state);
        }
        if let (Some(sdd1), Some(sdd1_state)) = (self.sdd1.as_mut(), sdd1.as_ref()) {
            sdd1.get_mut().restore_state(sdd1_state);
        }
        if let (Some(spc7110), Some(spc7110_state)) = (self.spc7110.as_mut(), spc7110.as_ref()) {
            spc7110.get_mut().restore_state(spc7110_state);
        }
        if let (Some(srtc), Some(srtc_state)) = (self.srtc.as_mut(), srtc.as_ref()) {
            srtc.get_mut().restore_state(srtc_state);
        }
        self.pending_gpdma = pending_gpdma;
        self.pending_hdma = pending_hdma;
        Ok(())
    }

    /// `None` (e.g. non-SA-1 cartridge, or a save state predating SA-1 support) leaves SA-1 at
    /// its current power-on-reset state rather than erroring -- matches this codebase's general
    /// `#[serde(default)]` backward-compatibility approach elsewhere in save states.
    ///
    /// Since #3128 that power-on state is only deterministic under
    /// `ram_init_mode=zero`: I-RAM now carries the configured power-on pattern, so restoring
    /// one of those pre-SA-1 save states under `random` yields different I-RAM contents each
    /// time. The registers (including CCNT's reset-hold) are unaffected, so the SA-1 still
    /// re-boots rather than running from the noise.
    fn restore_sa1_state(&mut self, state: Option<&SnesSa1State>) {
        let Some(state) = state else { return };
        // Every saved field is named; one never restored is an unused binding the gate rejects.
        let &SnesSa1State {
            ccnt,
            sie,
            reset_vector,
            nmi_vector,
            irq_vector,
            scnt,
            cie,
            snes_nmi_vector,
            snes_irq_vector,
            iram: ref saved_iram,
            iram_snes_write_protect,
            iram_sa1_write_protect,
            cxb,
            dxb,
            exb,
            fxb,
            bmaps,
            bmap,
            sbwe,
            cbwe,
            bwpa,
            ref cpu,
            booted,
            master_clock_debt,
            sa1_irq_pending,
            sa1_nmi_pending,
            snes_irq_pending,
            math_control,
            math_ma,
            math_mb,
            math_mr,
            math_overflow,
            sa1_last_access,
            snes_cart_access,
            snes_fast_cycle,
        } = state;
        let (Some(registers), Some(iram), Some(memory_control), Some(core)) = (
            &self.sa1_registers,
            &self.sa1_iram,
            &self.sa1_memory_control,
            &mut self.sa1_core,
        ) else {
            return;
        };
        registers.borrow_mut().restore_raw(
            ccnt,
            sie,
            reset_vector,
            nmi_vector,
            irq_vector,
            scnt,
            cie,
            snes_nmi_vector,
            snes_irq_vector,
            sa1_irq_pending,
            sa1_nmi_pending,
            snes_irq_pending,
        );
        iram.borrow_mut()
            .restore_raw(saved_iram, iram_snes_write_protect, iram_sa1_write_protect);
        memory_control
            .borrow_mut()
            .restore_raw(cxb, dxb, exb, fxb, bmaps, bmap, sbwe, cbwe, bwpa);
        core.restore_cpu_state(cpu);
        core.set_booted(booted);
        core.set_master_clock_debt(master_clock_debt);
        core.set_last_access(sa1_last_access);
        if let Some(activity) = &self.sa1_snes_access {
            activity.set(SnesBusActivity {
                access: snes_cart_access,
                fast_cycle: snes_fast_cycle,
            });
        }
        core.arithmetic_mut()
            .restore_raw(math_control, math_ma, math_mb, math_mr, math_overflow);
    }

    pub(crate) fn sample_ready(&self) -> bool {
        self.apu.borrow().sample_ready()
    }

    pub(crate) fn take_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.apu.get_mut().take_stereo_sample()
    }

    pub(crate) fn take_sample(&mut self) -> Option<f32> {
        self.apu.get_mut().take_sample()
    }

    pub(crate) fn set_audio_sample_rate(&mut self, rate: f32) {
        self.apu.get_mut().set_sample_rate(rate);
    }

    #[cfg(test)]
    fn apu_read_spc_port_for_test(&self, port: usize) -> u8 {
        self.apu.borrow().read_spc_port(port)
    }

    #[cfg(test)]
    fn apu_write_spc_port_for_test(&mut self, port: usize, value: u8) {
        self.apu.get_mut().write_spc_port(port, value);
    }

    #[cfg(test)]
    fn apu_read_spc_memory_for_test(&mut self, addr: u16) -> u8 {
        self.apu.get_mut().read_spc_memory_for_test(addr)
    }

    /// Returns the SA-1 CPU's program counter, or `None` for non-SA-1 cartridges.
    #[cfg(test)]
    pub(crate) fn sa1_cpu_pc_for_tests(&self) -> Option<u16> {
        self.sa1_core.as_ref().map(|core| core.cpu().read_pc())
    }

    /// The SA-1 CPU's own bus, or `None` for non-SA-1 cartridges -- the only way a test can reach
    /// SA-1-side registers such as the arithmetic unit without running SA-1 code.
    #[cfg(test)]
    pub(crate) fn sa1_bus_mut_for_tests(&mut self) -> Option<&mut crate::snes::sa1::Sa1Bus> {
        self.sa1_core.as_mut().map(|core| core.bus_mut_for_tests())
    }

    /// Returns the SA-1 CPU's accumulator, or `None` for non-SA-1 cartridges.
    #[cfg(test)]
    pub(crate) fn sa1_cpu_a_for_tests(&self) -> Option<u16> {
        self.sa1_core.as_ref().map(|core| core.cpu().read_a())
    }

    /// Simulates the SA-1 CPU itself writing one of its side-writable registers (e.g. `$2209`
    /// SCNT, `$220A` CIE, `$220B` CIC), without needing a running fixture program. No-op for
    /// non-SA-1 cartridges.
    #[cfg(test)]
    pub(crate) fn write_sa1_side_register_for_tests(&self, port: u16, value: u8) {
        if let Some(registers) = &self.sa1_registers {
            registers.borrow_mut().write(port, value);
        }
    }

    fn read_mmio(&self, addr: u32) -> Option<u8> {
        let offset = Self::decode_system_offset(addr)?;
        let open_bus = self.mdr.get();
        let value = match offset {
            0x2180 => {
                let wmadd = self.wmadd.get() & 0x1_FFFF;
                let value = self.wram[(wmadd as usize) & (WRAM_SIZE - 1)];
                self.wmadd.set((wmadd + 1) & 0x1_FFFF);
                value
            }
            // WMADDL/M/H ($2181-$2183): write-only on hardware (fullsnes "SNES
            // Memory Work RAM Access"), so no read arm here -- they fall
            // through to `_ => return None` like every other write-only
            // register in this range (issue #3113).
            0x4214 => (self.rddiv & 0x00FF) as u8,
            0x4215 => (self.rddiv >> 8) as u8,
            0x4216 => (self.rdmpy & 0x00FF) as u8,
            0x4217 => (self.rdmpy >> 8) as u8,
            0x420D => self.memsel,
            0x420C => self.hdmaen,
            // The four APU comm ports are mirrored every four bytes across the
            // whole $2140-$217F span -- fullsnes lists "2144h..217Fh - APU Ports
            // 2140-2143h mirrored to 2144h..217Fh" and then says it again under
            // "Unused Addresses in the System Region": "Ports 2144h..217Fh are
            // APU mirrors, NOT open bus". Mesen2 `RegisterHandlerB::Read`
            // decodes the same span as `addr & 0x03`. byuu's `test_irqb.smc`
            // sub-test 5 jumps into the mirror and executes from it (#3147).
            0x2140..=0x217F => {
                let port = (offset & 3) as usize;
                let value = self.apu.borrow().read_main_port(port);
                trace_apu!(3; "CPU reads port[{}] -> ${:02X}", port, value);
                value
            }
            // SLHV: the strobe doesn't drive the PPU1/PPU2 data bus at all, so the CPU sees
            // whatever was already on the bus (real open bus) rather than a fresh value --
            // `read_register` still runs for its H/V-latch side effect, but its return value
            // is discarded here in favor of the bus's own `open_bus`.
            0x2137 => {
                self.ppu.borrow_mut().read_register(offset);
                open_bus
            }
            0x2134..=0x213F => self.ppu.borrow_mut().read_register(offset),
            // HVBJOY: bit 0 reports auto-joypad busy, owned by the input ports. Only bits
            // 7/6/0 are driven; bits 5-1 are CPU open bus (fullsnes "Unused bits").
            0x4212 => {
                let raw = self.ppu.borrow_mut().read_register(offset);
                (raw & 0xC0) | (open_bus & 0x3E) | (self.input.borrow().auto_busy() as u8)
            }
            // RDNMI: only bit 7 (NMI flag) and bits 3-0 (CPU version) are driven; bits 6-4
            // are CPU open bus. PeterLemon's WaitNMI (`bit.w $4210`) relies on bit 6
            // reflecting the $42 operand fetch to set V (issue #2975).
            0x4210 => {
                let raw = self.ppu.borrow_mut().read_register(offset);
                (raw & 0x8F) | (open_bus & 0x70)
            }
            // TIMEUP: only bit 7 (IRQ flag) is driven; bits 6-0 are CPU open bus.
            0x4211 => {
                let raw = self.ppu.borrow_mut().read_register(offset);
                (raw & 0x80) | (open_bus & 0x7F)
            }
            0x4016 => self.input.borrow_mut().read_joya(open_bus),
            0x4017 => self.input.borrow_mut().read_joyb(open_bus),
            0x4218..=0x421F => self.input.borrow().read_joy_register(offset)?,
            // $2300 SFR: SNES-side status flag read (message from SA-1, vector-override
            // switches, IRQ-from-SA-1 pending). `None` for non-SA-1 cartridges, matching every
            // other SA-1 register's fall-through-to-open-bus behavior.
            0x2300 => self.sa1_registers.as_ref()?.borrow().sfr(),
            0x4300..=0x437F => self.dma.read_register(offset)?,
            0x4800..=0x4842 if self.spc7110.is_some() => {
                self.spc7110.as_ref()?.borrow_mut().read_register(offset)?
            }
            0x4800..=0x4807 => self.sdd1.as_ref()?.borrow().read_register(offset)?,
            _ => return None,
        };
        Some(value)
    }

    fn write_mmio(&mut self, addr: u32, value: u8) -> bool {
        let Some(offset) = Self::decode_system_offset(addr) else {
            return false;
        };

        match offset {
            0x2180 => {
                let wmadd = self.wmadd.get() & 0x1_FFFF;
                let index = (wmadd as usize) & (WRAM_SIZE - 1);
                self.wram[index] = value;
                self.wmadd.set((wmadd + 1) & 0x1_FFFF);
                true
            }
            0x2181 => {
                let wmadd = self.wmadd.get();
                self.wmadd.set((wmadd & !0x0000_00FF) | value as u32);
                true
            }
            0x2182 => {
                let wmadd = self.wmadd.get();
                self.wmadd
                    .set((wmadd & !0x0000_FF00) | ((value as u32) << 8));
                true
            }
            0x2183 => {
                let wmadd = self.wmadd.get();
                self.wmadd
                    .set((wmadd & !0x0001_0000) | (((value & 0x01) as u32) << 16));
                true
            }
            0x4202 => {
                self.wrmpya = value;
                true
            }
            0x4203 => {
                self.rdmpy = (self.wrmpya as u16).wrapping_mul(value as u16);
                true
            }
            0x4204 => {
                self.wrdiv = (self.wrdiv & 0xFF00) | value as u16;
                true
            }
            0x4205 => {
                self.wrdiv = (self.wrdiv & 0x00FF) | ((value as u16) << 8);
                true
            }
            0x4206 => {
                let dividend = self.wrdiv;
                if value == 0 {
                    self.rddiv = 0xFFFF;
                    self.rdmpy = dividend;
                } else {
                    self.rddiv = dividend / value as u16;
                    self.rdmpy = dividend % value as u16;
                }
                true
            }
            0x420D => {
                self.memsel = value & 0x01;
                true
            }
            0x420C => {
                self.hdmaen = value;
                // No special handling - HDMA logic will pick up changes naturally
                true
            }
            // Mirrored every four bytes up to $217F, exactly as on the read
            // side above.
            0x2140..=0x217F => {
                trace_apu!(2; "CPU writes port[{}] = ${:02X}", offset & 3, value);
                self.apu
                    .borrow_mut()
                    .write_main_port((offset & 3) as usize, value);
                true
            }
            0x420B => {
                // The transfer does not start at the write: the CPU runs one
                // more full cycle first (Mesen2 _dmaStartDelay), then the DMA
                // begins at the START of the second cycle after the write --
                // see gpdma_cycle_hook.
                if value != 0 {
                    // ...but the channels are armed now (Mesen2 sets `DmaActive` here), so an
                    // HDMA in the start-delay window both skips its sync pads and cancels any
                    // of them it shares a channel with (nr-4cl, nr-3qn).
                    self.dma.arm_dma(value);
                    let fallback = self.ppu.borrow().total_master_clocks() + 8;
                    self.pending_gpdma = Some((2, value, fallback));
                }
                true
            }
            0x2100..=0x213F => {
                self.ppu.borrow_mut().write_register(offset, value);
                true
            }
            0x4016 => {
                self.input.get_mut().write_joywr(value);
                true
            }
            0x4200 => {
                self.ppu.borrow_mut().write_register(offset, value);
                // NMITIMEN bit 0: auto-joypad enable.
                self.input.get_mut().set_auto_enable(value & 0x01 != 0);
                true
            }
            0x4201 => {
                self.ppu.borrow_mut().write_register(offset, value);
                self.input.get_mut().write_wrio(value);
                true
            }
            0x4207..=0x420A => {
                self.ppu.borrow_mut().write_register(offset, value);
                true
            }
            // $2200-$2208 are the SNES-side-writable subset of the control/vector register
            // block; $2209-$220F (SCNT/CIE/CIC/SNV/SIV) are SA-1-side-writable instead (handled
            // by `Sa1Bus`). All are write-only (fullsnes "Write Only Registers"), so no
            // read_mmio arm -- $2300 SFR is the separate read-only status register.
            0x2200..=0x2208 => match &self.sa1_registers {
                Some(registers) => {
                    // A CCNT write that releases a held reset also clears the SA-1-side I-RAM
                    // protection register (bsnes `SA1::writeIOCPU`: "CIWP is set to 0 at
                    // reset"); the SNES-side SIWP is untouched. Conformance-tested by absindx
                    // `SA1RamProtectionTest` TEST ID 221.
                    if offset == 0x2200
                        && registers.borrow().is_held_in_reset()
                        && value & 0x20 == 0
                        && let Some(iram) = &self.sa1_iram
                    {
                        iram.borrow_mut().set_sa1_write_protect(0x00);
                    }
                    registers.borrow_mut().write(offset, value);
                    true
                }
                None => false,
            },
            // $2229 SIWP: write-only (fullsnes "Write Only Registers"), so no read_mmio arm.
            0x2229 => match &self.sa1_iram {
                Some(iram) => {
                    iram.borrow_mut().set_snes_write_protect(value);
                    true
                }
                None => false,
            },
            // $2220-$2224/$2226/$2228 are the SNES-side-writable subset of the Super MMC/BW-RAM
            // register block; $2225 BMAP and $2227 CBWE are SA-1-side-writable instead (handled
            // by `Sa1Bus`). All are write-only (fullsnes "Write Only Registers"), so no
            // read_mmio arm.
            0x2220..=0x2224 | 0x2226 | 0x2228 => match &self.sa1_memory_control {
                Some(memory_control) => {
                    memory_control.borrow_mut().write(offset, value);
                    true
                }
                None => false,
            },
            0x4300..=0x437F => {
                // The S-DD1 watches each channel's source address and byte count.
                if let Some(sdd1) = self.sdd1.as_mut() {
                    sdd1.get_mut().snoop_dma_register(offset, value);
                }
                self.dma.write_register(offset, value)
            }
            0x4800..=0x4842 if self.spc7110.is_some() => match self.spc7110.as_mut() {
                Some(spc7110) => spc7110.get_mut().write_register(offset, value),
                None => false,
            },
            0x4800..=0x4807 => match self.sdd1.as_mut() {
                Some(sdd1) => sdd1.get_mut().write_register(offset, value),
                None => false,
            },
            _ => false,
        }
    }

    /// Console reset: forwards the /RES line to the S-SMP (see
    /// `SnesApu::reset`); ARAM survives, ports/timers/SPC clock restart.
    fn reset_apu(&mut self) {
        self.apu.borrow_mut().reset();
    }

    /// Advances the APU, PPU, and input latch by exactly one master clock.
    ///
    /// DRAM refresh (see [`Ppu::dram_refresh_due`]) is a CPU/bus-wide stall, not a PPU-only
    /// event: every one of its stolen clocks must tick the APU and input the same way a normal
    /// clock does, or they'd desynchronize from the PPU's (and the bus's own `ticks` counter's)
    /// timeline. `SnesBus::tick()` loops this single-clock step an extra
    /// `DRAM_REFRESH_STOLEN_CLOCKS` times whenever the just-ticked clock was the refresh trigger.
    fn tick_one_master_clock(&mut self) {
        self.ticks.set(self.ticks.get().wrapping_add(1));
        self.apu.borrow_mut().tick();
        // Single `borrow_mut()` scope for both calls -- this runs once per master clock, so two
        // separate `RefCell` runtime checks here would be needless overhead on a hot path.
        let (auto_joypad_latch, frame_start) = {
            let mut ppu = self.ppu.borrow_mut();
            ppu.tick();
            (ppu.poll_auto_joypad_latch(), ppu.take_frame_start())
        };
        // The sequencer ticks before a new read is triggered, so the strobe clock is step 0
        // and the busy flag rises exactly one step (128 clocks) later.
        self.input.get_mut().tick();
        if auto_joypad_latch {
            self.input.get_mut().trigger_auto_read();
        }
        // At the top of each frame, re-arm the PPU location latch from a Super
        // Scope aimed on-screen with the fire/cursor held, so the beam can latch
        // OPHCT/OPVCT at the aimed position during this frame's rendering.
        if frame_start && let Some((x, y)) = self.input.get_mut().superscope_latch_request() {
            self.ppu.borrow_mut().set_location_latch_request(x, y);
        }
        if let Some(sa1_core) = &mut self.sa1_core {
            sa1_core.tick_one_master_clock();
        }
        if let Some(cx4) = &mut self.cx4 {
            cx4.tick_master_clock();
        }
        if let Some(srtc) = &mut self.srtc {
            srtc.get_mut().tick_master_clock();
        }
        if let Some(spc7110) = &mut self.spc7110 {
            spc7110.get_mut().tick_master_clock();
        }
        if let Some(dsp) = &mut self.dsp {
            dsp.get_mut().tick_master_clock();
        }
        // The GSU runs off the cartridge's copy of the 21.47 MHz master clock (fullsnes: 10.74
        // MHz or 21.4 MHz by CLSR), so it advances with every master clock, including the ones
        // DRAM refresh and DMA steal from the S-CPU.
        if let Some(gsu) = &mut self.gsu {
            gsu.get_mut().tick_one_master_clock();
        }
    }
}

impl DmaABus for SnesSystemBus {
    fn dma_read_a_bus(&mut self, addr: u32, open_bus: u8) -> u8 {
        self.dma_read_a_bus_impl(addr, open_bus)
    }

    fn dma_write_a_bus(&mut self, addr: u32, value: u8) {
        self.dma_write_a_bus_impl(addr, value);
    }

    fn dma_tick(&mut self, master_clocks: u64) {
        // Advance the PPU/APU/input while the DMA controller owns the bus, arming any HDMA
        // trigger the transfer sweeps past. `check_hdma_triggers` only reads the PPU and sets
        // `pending_hdma`; it never touches `self.dma`, so it is safe to run while the
        // controller is `mem::take`n. The armed slot is claimed by `take_due_hdma` from
        // inside the running transfer (Mesen2 re-enters `ProcessPendingTransfers` from
        // `RunDma`) -- until #3127 nothing polled here at all, so a transfer spanning the
        // dot-276 trigger silently swallowed that scanline's HDMA outright.
        //
        // `run_overdue_pending_dma` is deliberately NOT called here: it is the no-CPU
        // fallback and would re-enter `start_dma_transfer` on the emptied stand-in.
        //
        // The DRAM-refresh stall IS paid mid-transfer (#2985, matching Mesen2's
        // `SnesMemoryManager::Exec()`): a transfer crossing the once-per-scanline
        // refresh trigger takes 40 extra master clocks, ticking the whole bus so
        // every device stays on the same timeline (see `Ppu::tick`'s stall doc).
        // (Enabling this was long blocked by the CLI;RTI recognition-delay defect
        // it exposed in the SNES<->SA-1 handshake -- fixed alongside #2985.)
        for _ in 0..master_clocks {
            self.tick_one_master_clock();
            self.check_hdma_triggers();
            if self.ppu.borrow_mut().dram_refresh_due() {
                for _ in 0..DRAM_REFRESH_STOLEN_CLOCKS {
                    self.tick_one_master_clock();
                    self.check_hdma_triggers();
                }
            }
        }
    }

    /// Hand an armed HDMA slot to the general-purpose transfer that is currently running, so
    /// it can be executed nested (Mesen2 `ProcessPendingTransfers` re-entered from `RunDma`).
    ///
    /// The countdown is the same one `gpdma_cycle_hook` walks -- Mesen2's `_dmaStartDelay`,
    /// which swallows exactly one `ProcessPendingTransfers` call. Inside a transfer those
    /// calls come once per byte slot rather than once per CPU cycle, which is precisely
    /// Mesen2's behaviour: an HDMA raised mid-burst starts one byte-slot late.
    ///
    /// HDMAEN is read HERE and not at the trigger, matching `ProcessHdmaChannels`, so a
    /// channel disabled between the two is not transferred.
    fn take_due_hdma(&mut self) -> Option<(u8, u8)> {
        let (countdown, kind, fallback) = self.pending_hdma?;
        if countdown > 1 {
            self.pending_hdma = Some((countdown - 1, kind, fallback));
            return None;
        }
        self.pending_hdma = None;
        Some((kind, self.hdmaen))
    }

    fn dma_write_b_bus(&mut self, addr: u8, value: u8) {
        match addr {
            0x00..=0x3F => self
                .ppu
                .borrow_mut()
                .write_register(0x2100 + u16::from(addr), value),
            // $2140-$217F: the four comm ports, mirrored every four bytes (see
            // the same span in `read_mmio`). This path decodes the bare B-bus
            // address itself, so it needs the mirror independently.
            0x40..=0x7F => self
                .apu
                .borrow_mut()
                .write_main_port((addr & 3) as usize, value),
            // WMDATA/WMADD ($2180-$2183): DMA is a common way to fill WRAM
            // (e.g. transferring test/result tables), so it must go through
            // the same auto-incrementing WRAM port a direct CPU store would.
            0x80..=0x83 => {
                self.write_mmio(0x00_2100 + u32::from(addr), value);
            }
            _ => {}
        }
        #[cfg(test)]
        {
            let mut log = self.b_bus_writes.borrow_mut();
            if log.len() < B_BUS_WRITE_LOG_LIMIT {
                log.push((addr, value));
            }
        }
    }

    fn dma_read_b_bus(&mut self, addr: u8, open_bus: u8) -> u8 {
        // Publish the DMA's current open-bus byte as MDR before the read, so
        // the open-bus-blended arms inside `read_mmio` (within the B-bus
        // window, only $2137 SLHV) see what the DMA itself last drove rather
        // than whatever the CPU left there before the pause. ares gets the
        // same effect by assigning `cpu.r.mdr` on every B-bus read and passing
        // it back in as the next read's fallback. The controller keeps
        // threading its own `open_bus` either way; this only affects reads
        // that return MDR.
        self.mdr.set(open_bus);
        // `read_mmio` is the live, side-effecting register path and already
        // decodes the whole $2100-$21FF B-bus window; every port with no read
        // driver falls through to `None`, which is open bus.
        self.read_mmio(0x00_2100 | u32::from(addr))
            .unwrap_or(open_bus)
    }

    fn dma_a_bus_is_wram(&self, addr: u32) -> bool {
        // Same decoder every other A-bus path uses, so the WRAM map has exactly
        // one definition. Mesen2 asks the equivalent question through
        // `SnesMemoryManager::IsWorkRam` (handler type == SnesWorkRam).
        Self::decode_wram_index(addr).is_some()
    }
}

impl SnesBus for SnesSystemBus {
    fn read(&self, addr: u32) -> u8 {
        self.note_sa1_snes_access(addr);
        if let Some(value) = self.read_mmio(addr) {
            self.mdr.set(value);
            return value;
        }
        if let Some(offset) = self.srtc_port(addr) {
            let value = self.srtc.as_ref().map_or(0, |srtc| {
                srtc.borrow_mut().read(u32::from(offset), self.mdr.get())
            });
            self.mdr.set(value);
            return value;
        }

        if let Some(byte) = self.sa1_snes_vector_override_byte(addr) {
            self.mdr.set(byte);
            return byte;
        }

        if let Some(index) = Self::decode_wram_index(addr) {
            let value = self.wram[index];
            self.mdr.set(value);
            return value;
        }
        if let (Some(cx4), Some(offset)) = (&self.cx4, self.cx4_offset(addr)) {
            let value = cx4.read(offset);
            self.mdr.set(value);
            return value;
        }
        if let Some(offset) = self.obc1_offset(addr) {
            let value = obc1::read(&self.sram.borrow(), offset);
            self.mdr.set(value);
            return value;
        }
        if let Some(value) = self.sdd1_read(addr, self.mdr.get(), false) {
            self.mdr.set(value);
            return value;
        }
        if let Some(value) = self.spc7110_read(addr, self.mdr.get(), false) {
            self.mdr.set(value);
            return value;
        }
        if let Some(is_sr) = self.dsp_port(addr) {
            let value = self.dsp_read(is_sr);
            self.mdr.set(value);
            return value;
        }
        if let (Some(iram), Some(offset)) = (&self.sa1_iram, decode_mirror_offset(addr)) {
            let value = iram.borrow().read(offset);
            self.mdr.set(value);
            return value;
        }
        if self.sa1_memory_control.is_some() {
            if let Some(index) = self.sa1_bwram_index(addr) {
                let sram = self.sram.borrow();
                let value = if sram.is_empty() {
                    self.mdr.get()
                } else {
                    sram.get(index % sram.len())
                        .copied()
                        .unwrap_or_else(|| self.mdr.get())
                };
                self.mdr.set(value);
                return value;
            }
            return if let Some(index) = self.sa1_rom_index(addr) {
                if let Some(&value) = self.rom.get(index) {
                    self.mdr.set(value);
                    value
                } else {
                    self.mdr.get()
                }
            } else {
                self.mdr.get()
            };
        }
        if let Some(gsu) = &self.gsu {
            return match self.gsu_cart_read(gsu, addr, false) {
                Some(value) => {
                    self.mdr.set(value);
                    value
                }
                None => self.mdr.get(),
            };
        }
        if let Some(index) = self.decode_rom_index(addr) {
            if let Some(&value) = self.rom.get(index) {
                self.mdr.set(value);
                return value;
            }
            return self.mdr.get();
        }
        if let Some(index) = self.decode_sram_index(addr) {
            let sram = self.sram.borrow();
            if sram.is_empty() {
                return self.mdr.get();
            }
            if let Some(&value) = sram.get(index % sram.len()) {
                self.mdr.set(value);
                return value;
            }
            return self.mdr.get();
        }
        self.mdr.get()
    }

    fn read_for_debugger(&self, addr: u32) -> u8 {
        self.read_for_debugger_impl(addr)
    }

    fn write(&mut self, addr: u32, value: u8) {
        self.note_sa1_snes_access(addr);
        if self.write_mmio(addr, value) {
            return;
        }
        if self.srtc_port(addr).is_some() {
            if let Some(srtc) = self.srtc.as_mut() {
                srtc.get_mut().write(addr & 1, value);
            }
            return;
        }

        if let Some(index) = Self::decode_wram_index(addr) {
            self.wram[index] = value;
            return;
        }
        if let Some(offset) = self.cx4_offset(addr) {
            if let Some(cx4) = self.cx4.as_mut() {
                cx4.write(offset, value);
            }
            return;
        }
        if let Some(offset) = self.obc1_offset(addr) {
            obc1::write(&mut self.sram.borrow_mut(), offset, value);
            return;
        }
        if self.sdd1_write(addr, value) {
            return;
        }
        if self.spc7110_write(addr, value) {
            return;
        }
        if let Some(is_sr) = self.dsp_port(addr) {
            // SR is read-only from the SNES side (Mesen2 `NecDsp::Write` ignores it).
            if !is_sr && let Some(dsp) = self.dsp.as_mut() {
                dsp.get_mut().write_dr(value);
            }
            return;
        }
        if let (Some(iram), Some(offset)) = (&self.sa1_iram, decode_mirror_offset(addr)) {
            iram.borrow_mut().write_from_snes(offset, value);
            return;
        }
        if self.sa1_memory_control.is_some() {
            if let Some(index) = self.sa1_bwram_index(addr) {
                self.write_sa1_bwram(index, value);
            }
            // ROM is read-only.
            return;
        }
        if let Some(gsu) = &self.gsu {
            self.gsu_cart_write(gsu, addr, value);
            return;
        }
        if let Some(index) = self.decode_sram_index(addr) {
            let mut sram = self.sram.borrow_mut();
            let len = sram.len();
            if len != 0 {
                let wrapped = index % len;
                if let Some(slot) = sram.get_mut(wrapped) {
                    *slot = value;
                }
            }
        }
    }

    fn gpdma_cycle_hook(&mut self) -> bool {
        // Being called at all means a CPU owns the cycle boundaries, so the clock-based
        // fallback must stand down (see `run_overdue_pending_dma`).
        self.cpu_drives_dma_hook = true;
        // Pending HDMA has priority over an armed GPDMA (Mesen2's
        // ProcessPendingTransfers checks _hdmaPending first), and only one
        // pending transfer runs per CPU cycle.
        if let Some((countdown, kind, fallback)) = self.pending_hdma {
            if countdown > 1 {
                self.pending_hdma = Some((countdown - 1, kind, fallback));
            } else {
                self.pending_hdma = None;
                return self.run_pending_hdma(kind);
            }
        }
        if let Some((countdown, mdmaen, fallback)) = self.pending_gpdma {
            if countdown > 1 {
                self.pending_gpdma = Some((countdown - 1, mdmaen, fallback));
            } else {
                self.pending_gpdma = None;
                self.start_dma_transfer(mdmaen);
                return true;
            }
        }
        false
    }

    fn tick(&mut self) {
        self.tick_one_master_clock();
        self.check_hdma_triggers();
        self.run_overdue_pending_dma();
        if self.ppu.borrow_mut().dram_refresh_due() {
            for _ in 0..DRAM_REFRESH_STOLEN_CLOCKS {
                self.tick_one_master_clock();
                self.check_hdma_triggers();
                self.run_overdue_pending_dma();
            }
        }
    }

    fn poll_nmi(&mut self) -> u8 {
        self.ppu.borrow_mut().poll_nmi()
    }

    fn poll_irq(&self) -> bool {
        // CPU-dispatch-visible signal (one-dot delayed vs. the raw PPU line) -- see
        // `Ppu::poll_irq_dispatch` and the `SnesBus::poll_irq` trait doc. OR'd with SA-1's own
        // cross-CPU IRQ line (SCNT bit 7 pending && SIE bit 7 enabled), which has no equivalent
        // dispatch-pipeline delay to model.
        self.ppu.borrow().poll_irq_dispatch()
            || self
                .sa1_registers
                .as_ref()
                .is_some_and(|registers| registers.borrow().snes_irq_line())
            || self.cx4.as_ref().is_some_and(Cx4::irq_line)
            // The GSU's STOP IRQ (SFR bit 15 unless CFGR masks it) is a plain level on the
            // cartridge /IRQ pin, like the SA-1's.
            || self.gsu.as_ref().is_some_and(|gsu| gsu.borrow().irq_line())
    }

    fn set_cpu_speed(&mut self, speed: u8) {
        self.cpu_speed = speed;
        if let Some(cell) = &self.sa1_snes_access {
            cell.set(SnesBusActivity {
                fast_cycle: speed == 6,
                ..cell.get()
            });
        }
    }

    fn master_clock(&self) -> u64 {
        self.ppu.borrow().total_master_clocks()
    }

    fn screen_dimensions(&self) -> (u32, u32) {
        self.ppu_screen_dimensions()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::input::{SnesButton, SnesControllerType};
    use crate::snes::ppu::{
        CGRAM_SIZE, DOTS_PER_SCANLINE, HDMA_TRANSFER_POSITION, MASTER_CYCLES_PER_DOT,
        NTSC_SCANLINES_PER_FRAME, OAM_SIZE, VRAM_SIZE,
    };

    fn build_cart(
        rom: &mut [u8],
        header_base: usize,
        map_mode: u8,
        ram_size_field: u8,
    ) -> Cartridge {
        let base = header_base;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = map_mode;
        rom[base + 0x16] = 0x00;
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = ram_size_field;
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        Cartridge::from_bytes(rom).expect("valid test cartridge")
    }

    fn lorom_test_cart() -> Cartridge {
        let mut rom = vec![0u8; 0x10000];
        build_cart(&mut rom, 0x7FC0, 0x20, 0x00)
    }

    fn lorom_cart_with_sram() -> Cartridge {
        let mut rom = vec![0u8; 0x20000];
        build_cart(&mut rom, 0x7FC0, 0x20, 0x05)
    }

    /// Every volatile RAM reachable from the bus, as (name, sampled contents),
    /// so a memory left out of the power-on fill is named by the failure.
    fn volatile_rams(bus: &SnesSystemBus) -> Vec<(&'static str, Vec<u8>)> {
        let ppu = bus.ppu.borrow();
        let mut rams = vec![
            ("WRAM", bus.wram.clone()),
            ("VRAM", (0..VRAM_SIZE).map(|i| ppu.vram_byte(i)).collect()),
            (
                "CGRAM",
                (0..CGRAM_SIZE).map(|i| ppu.cgram_byte(i)).collect(),
            ),
            ("OAM", (0..OAM_SIZE).map(|i| ppu.oam_byte(i)).collect()),
            ("ARAM", bus.apu.borrow().capture_state().aram),
        ];
        if let Some(sa1) = bus.capture_state().sa1 {
            rams.push(("SA-1 I-RAM", sa1.iram));
        }
        rams
    }

    #[test]
    fn power_on_ram_defaults_to_zero_so_existing_bus_tests_are_unaffected() {
        // The plain constructor keeps the historical zero-fill; only callers
        // that pass a mode (Snes::load_rom) can see a randomised power-on.
        let bus = SnesSystemBus::new(sa1_test_cart_with_bwram());

        for (name, contents) in volatile_rams(&bus) {
            assert!(
                contents.iter().all(|&byte| byte == 0x00),
                "{name} should still be zero-filled by SnesSystemBus::new"
            );
        }
    }

    #[test]
    fn power_on_seeded_mode_fills_every_volatile_ram_but_not_save_ram() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        assert!(
            !bus.sram.borrow().is_empty(),
            "fixture must have SRAM for the exclusion to mean anything"
        );

        bus.initialize_power_on_ram(RamInitMode::SeededRandom(42));

        let rams = volatile_rams(&bus);
        assert_eq!(rams.len(), 6, "an SA-1 cart exposes six volatile RAMs");
        for (name, contents) in rams {
            assert!(
                contents.iter().any(|&byte| byte != 0x00),
                "{name} was left zeroed -- it is not wired into the power-on fill"
            );
        }
        assert!(
            bus.sram.borrow().iter().all(|&byte| byte == 0x00),
            "battery-backed save RAM is restored from .sav and must not be filled"
        );
    }

    /// Cartridge SRAM is excluded from the power-on fill only when it is
    /// battery-backed -- that is the memory restored from the `.sav` file. A
    /// plain ROM+RAM cartridge (chipset low nibble 1, no battery) carries
    /// volatile work RAM that powers up like any other RAM, which is what both
    /// references do: Mesen2 fills `_saveRam` from `RamPowerOnState`
    /// unconditionally (`BaseCartridge.cpp`), and the NES core spares PRG-RAM
    /// only when `battery_backed_prg_ram` is set.
    #[test]
    fn power_on_fills_sram_only_when_it_is_not_battery_backed() {
        let mut battery = SnesSystemBus::new(lorom_cart_with_battery_sram());
        assert!(battery.has_battery(), "fixture must be battery-backed");
        let mut volatile = SnesSystemBus::new(lorom_cart_with_sram());
        assert!(
            !volatile.has_battery(),
            "fixture must NOT be battery-backed"
        );
        assert!(
            !volatile.sram.borrow().is_empty(),
            "fixture must have SRAM for this to mean anything"
        );

        battery.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        volatile.initialize_power_on_ram(RamInitMode::SeededRandom(42));

        assert!(
            battery.sram.borrow().iter().all(|&byte| byte == 0x00),
            "battery-backed save RAM is restored from .sav and must not be filled"
        );
        assert!(
            volatile.sram.borrow().iter().any(|&byte| byte != 0x00),
            "non-battery cartridge work RAM must be filled like any other RAM"
        );
    }

    /// A hard reset must put the SA-1 back under reset-hold *before* I-RAM is
    /// refilled.
    ///
    /// `Sa1ControlRegisters::new` powers CCNT up as `$20` (fullsnes "Reset"
    /// table: SA-1 held in reset), and `Sa1Core` only re-runs `do_reset` after
    /// seeing that bit. Nothing else in the console reset path touches the
    /// SA-1, so without this a hard reset would replace I-RAM with noise
    /// underneath an SA-1 CPU still executing from its old PC -- which is the
    /// normal state for an SA-1 game, since they run code copied into I-RAM.
    #[test]
    fn sa1_power_on_reset_holds_the_sa1_before_iram_is_refilled() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        // Release SA-1 from reset the way a game does, via $2200 CCNT.
        bus.write(0x00_2200, 0x00);
        assert!(
            !bus.sa1_held_in_reset_for_tests(),
            "the SA-1 must actually be released, or the test proves nothing"
        );

        bus.reset_sa1_to_power_on();

        assert!(
            bus.sa1_held_in_reset_for_tests(),
            "a hard reset must re-assert CCNT.5 so the SA-1 re-boots"
        );
    }

    #[test]
    fn power_on_zero_mode_clears_every_volatile_ram() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.initialize_power_on_ram(RamInitMode::SeededRandom(7));

        bus.initialize_power_on_ram(RamInitMode::Zero);

        for (name, contents) in volatile_rams(&bus) {
            assert!(
                contents.iter().all(|&byte| byte == 0x00),
                "{name} should be all zero after a Zero power-on fill"
            );
        }
    }

    fn sa1_test_cart() -> Cartridge {
        let mut rom = vec![0u8; 0x10000];
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x35; // SA-1 chipset (matches the vendored absindx ROMs' own header)
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x00;
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        Cartridge::from_bytes(&rom).expect("valid SA-1 test cartridge")
    }

    /// Same as [`sa1_test_cart`] but with a non-zero BW-RAM (SRAM) size, for BW-RAM tests.
    fn sa1_test_cart_with_bwram() -> Cartridge {
        let mut rom = vec![0u8; 0x10000];
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x35; // SA-1 chipset
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x05; // 32 KB BW-RAM
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        Cartridge::from_bytes(&rom).expect("valid SA-1 test cartridge with BW-RAM")
    }

    /// A DSP-1 bus whose synthetic firmware sets SR's user flags to `$60`, outputs `$1234` on DR
    /// and waits for the SNES to take it.
    fn dsp_test_bus(hirom: bool) -> SnesSystemBus {
        dsp_test_bus_titled(b"SUPER MARIOKART", hirom)
    }

    /// As [`dsp_test_bus`], for the DSP the header `title` identifies.
    fn dsp_test_bus_titled(title: &[u8], hirom: bool) -> SnesSystemBus {
        use crate::snes::upd77c25::asm::{DST_DR, DST_SR, JRQM, NOP, jp, ld};
        use crate::snes::upd77c25::{DATA_WORDS, PROGRAM_WORDS};
        let mut program = vec![NOP; PROGRAM_WORDS];
        program[..3].copy_from_slice(&[ld(DST_SR, 0x6000), ld(DST_DR, 0x1234), jp(JRQM, 2)]);
        let firmware = Upd77c25Firmware::from_words(program, vec![0; DATA_WORDS]);
        let rom = crate::snes::test_support::dsp_rom(title, hirom);
        let mut bus = SnesSystemBus::new_with_options(
            Cartridge::from_bytes(&rom).unwrap(),
            &SnesBusOptions {
                dsp_firmware: Some(Rc::new(firmware)),
                ..SnesBusOptions::default()
            },
        );
        for _ in 0..40 {
            bus.tick_one_master_clock();
        }
        bus
    }

    #[test]
    fn lorom_dsp_ports_at_30_3f_and_60_6f_with_a14_selecting_sr() {
        let bus = dsp_test_bus(false);
        // SR = RQM | USF1 | USF0 → high byte $E0, at A14 = 1, in both windows and mirrors.
        for addr in [
            0x30_C000, 0x3F_FFFF, 0xB0_C000, 0xBF_F123, 0x60_4000, 0x6F_7FFF, 0xE0_4000,
        ] {
            assert_eq!(bus.read(addr), 0xE0, "SR at {addr:06X}");
        }
        // DR at A14 = 0: the low byte, then the high byte.
        assert_eq!(bus.read(0x30_8000), 0x34);
        assert_eq!(bus.read(0x6F_3FFF), 0x12);
        assert_eq!(
            bus.read(0x30_C000) & 0x80,
            0,
            "RQM clears once both halves are read"
        );
        // Just outside the windows the bus decodes something else.
        for addr in [
            0x2F_C000, 0x40_C000, 0x30_7FFF, 0x5F_4000, 0x70_4000, 0x60_8000,
        ] {
            assert_eq!(bus.dsp_port(addr), None, "{addr:06X} is not a DSP port");
        }
    }

    #[test]
    fn dsp2_lorom_ports_at_20_3f_and_a0_bf() {
        let bus = dsp_test_bus_titled(b"DUNGEON MASTER", false);
        for addr in [
            0x20_C000, 0x2F_FFFF, 0x3F_C000, 0xA0_C000, 0xAF_E000, 0x60_4000,
        ] {
            assert_eq!(bus.dsp_port(addr), Some(true), "SR at {addr:06X}");
        }
        for addr in [0x20_8000, 0x2A_BFFF, 0xA0_8000] {
            assert_eq!(bus.dsp_port(addr), Some(false), "DR at {addr:06X}");
        }
        assert_eq!(bus.read(0x20_C000), 0xE0);
        for addr in [0x1F_C000, 0x9F_8000, 0x20_7FFF, 0x40_C000] {
            assert_eq!(bus.dsp_port(addr), None, "{addr:06X} is not a DSP port");
        }
    }

    #[test]
    fn dsp1_lorom_keeps_30_3f_with_20_2f_as_rom() {
        let bus = dsp_test_bus(false);
        for addr in [0x20_C000, 0x2F_8000, 0xA0_C000, 0xAF_FFFF] {
            assert_eq!(
                bus.dsp_port(addr),
                None,
                "{addr:06X} is ROM on a DSP-1 board"
            );
        }
        assert_eq!(bus.dsp_port(0x30_C000), Some(true));
    }

    #[test]
    fn hirom_dsp_ports_at_00_1f_6000_7fff_with_a12_selecting_sr() {
        let bus = dsp_test_bus(true);
        for addr in [0x00_7000, 0x1F_7FFF, 0x80_7000, 0x9F_7ABC] {
            assert_eq!(bus.read(addr), 0xE0, "SR at {addr:06X}");
        }
        assert_eq!(bus.read(0x00_6000), 0x34);
        assert_eq!(bus.read(0x1F_6FFF), 0x12);
        for addr in [0x20_7000, 0x00_5FFF, 0x00_8000, 0xA0_6000, 0x30_C000] {
            assert_eq!(bus.dsp_port(addr), None, "{addr:06X} is not a DSP port");
        }
    }

    #[test]
    fn snes_writes_reach_dr_and_sr_writes_are_ignored() {
        let mut bus = dsp_test_bus(false);
        bus.read(0x30_8000);
        bus.read(0x30_8000);
        bus.write(0x30_8000, 0xCD);
        bus.write(0x30_8000, 0xAB);
        bus.write(0x30_C000, 0xFF);
        let dsp = bus.dsp.as_ref().unwrap().borrow();
        assert_eq!(dsp.state.dr, 0xABCD);
        assert_eq!(dsp.state.sr & 0x6000, 0x6000, "SR is read-only to the SNES");
    }

    #[test]
    fn debugger_peek_of_dr_does_not_advance_the_transfer() {
        let bus = dsp_test_bus(false);
        assert_eq!(bus.read_for_debugger_impl(0x30_8000), 0x34);
        assert_eq!(bus.read_for_debugger_impl(0x30_8000), 0x34);
        assert_eq!(bus.read(0x30_8000), 0x34);
    }

    #[test]
    fn dsp_cart_without_firmware_or_non_dsp_cart_has_no_ports() {
        let rom = crate::snes::test_support::dsp_rom(b"SUPER MARIOKART", false);
        let bus = SnesSystemBus::new(Cartridge::from_bytes(&rom).unwrap());
        assert!(bus.dsp.is_none());
        assert_eq!(bus.dsp_port(0x30_C000), None);
    }

    #[test]
    fn dsp_state_in_snapshot_and_reset_keeps_ram() {
        let mut bus = dsp_test_bus(false);
        bus.dsp.as_mut().unwrap().get_mut().state.ram[7] = 0x7777;
        let saved = bus.capture_state();
        assert_eq!(saved.dsp.as_ref().map(|d| d.ram[7]), Some(0x7777));
        bus.dsp.as_mut().unwrap().get_mut().state.ram[7] = 0;
        bus.restore_state(&saved).unwrap();
        assert_eq!(bus.dsp.as_ref().unwrap().borrow().state.ram[7], 0x7777);

        bus.reset_dsp();
        let dsp = bus.dsp.as_ref().unwrap().borrow();
        assert_eq!((dsp.state.pc, dsp.state.sr), (0, 0));
        assert_eq!(dsp.state.ram[7], 0x7777);
    }

    /// A 128 KB LoROM CX4 cartridge (chipset `$F3`, subtype `$10` as in Mega Man X2/X3) whose
    /// ROM holds `program` as the CX4 program page at `$02:8000`.
    fn cx4_test_cart(program: &[u16]) -> Cartridge {
        let mut rom = vec![0u8; 0x20000];
        for (i, word) in program.iter().enumerate() {
            rom[0x1_0000 + i * 2..0x1_0000 + i * 2 + 2].copy_from_slice(&word.to_le_bytes());
        }
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base - 1] = 0x10; // custom chip subtype: CX4
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0xF3; // ROM + custom chip
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x00;
        Cartridge::from_bytes(&rom).expect("valid CX4 test cartridge")
    }

    /// Starts the CX4 program at `$02:8000` from the SNES side and ticks until it stops.
    fn run_cx4_program(bus: &mut SnesSystemBus) {
        for (addr, value) in [(0x00_7F49, 0x00), (0x00_7F4A, 0x80), (0x00_7F4B, 0x02)] {
            bus.write(addr, value);
        }
        bus.write(0x00_7F4F, 0x00);
        for _ in 0..100_000 {
            bus.tick();
            if bus.read(0x00_7F5E) & 0x40 == 0 {
                return;
            }
        }
        panic!("CX4 program did not stop");
    }

    #[test]
    fn cx4_cart_maps_the_chip_at_6000_7fff_of_every_system_bank() {
        let mut bus = SnesSystemBus::new(cx4_test_cart(&[]));
        bus.write(0x00_6005, 0x42);
        assert_eq!(
            bus.read(0x80_7005),
            0x42,
            "data RAM mirrors across banks and $6000/$7000"
        );
        bus.write(0x3F_7F80, 0x99);
        assert_eq!(bus.read(0xBF_7F80), 0x99, "R0 low byte");
        assert_eq!(bus.read_for_debugger(0x00_7F80), 0x99);
        // Capture the open-bus value first: a read sets `mdr` to what it returns, so comparing
        // against `mdr` afterwards could never fail.
        let open_bus = bus.mdr.get();
        assert_ne!(open_bus, 0x42);
        assert_eq!(bus.read(0x40_6005), open_bus, "not in banks $40-$7F");
    }

    #[test]
    fn plain_lorom_cart_leaves_6000_7fff_as_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x00_6005, 0x42);
        bus.read(0x00_8000);
        assert_eq!(bus.read(0x00_6005), bus.mdr.get());
    }

    #[test]
    fn dma_reaches_cx4_data_ram_over_the_a_bus() {
        let mut bus = SnesSystemBus::new(cx4_test_cart(&[]));
        bus.dma_write_a_bus(0x00_6100, 0x5A);
        assert_eq!(bus.dma_read_a_bus(0x00_6100, 0x00), 0x5A);
        assert_eq!(bus.read(0x00_6100), 0x5A);
    }

    #[test]
    fn cx4_program_runs_on_the_master_clock_and_its_stop_raises_the_irq() {
        // mov A,2Ah / mov R0,A / stop
        let mut bus = SnesSystemBus::new(cx4_test_cart(&[0x642A, 0xE060, 0xFC00]));
        assert!(!bus.poll_irq());
        run_cx4_program(&mut bus);
        assert_eq!(bus.read(0x00_7F80), 0x2A);
        assert!(bus.poll_irq(), "the CX4 raises the SNES IRQ when it stops");
        assert_eq!(bus.read(0x00_7F5E) & 0x02, 0x02, "its IRQ flag reads set");
        bus.write(0x00_7F5E, 0x00);
        assert_eq!(bus.read(0x00_7F5E) & 0x02, 0x00, "$7F5E clears the flag");
        assert!(bus.poll_irq(), "but leaves the SNES IRQ line high (Mesen2)");
        bus.write(0x00_7F51, 0x01);
        assert!(!bus.poll_irq(), "$7F51 bit 0 releases it");
    }

    #[test]
    fn cx4_state_round_trips_through_a_save_state() {
        let mut bus = SnesSystemBus::new(cx4_test_cart(&[0x642A, 0xE060, 0xFC00]));
        bus.write(0x00_6123, 0x77);
        for (addr, value) in [(0x00_7F49, 0x00), (0x00_7F4A, 0x80), (0x00_7F4B, 0x02)] {
            bus.write(addr, value);
        }
        bus.write(0x00_7F4F, 0x00);
        for _ in 0..1000 {
            bus.tick(); // stop mid cache fill
        }
        let saved = bus.capture_state();
        assert!(saved.cx4.is_some());

        let mut restored = SnesSystemBus::new(cx4_test_cart(&[0x642A, 0xE060, 0xFC00]));
        restored.restore_state(&saved).expect("restore");
        assert_eq!(restored.capture_state().cx4, saved.cx4);
        assert_eq!(restored.read(0x00_6123), 0x77);
        assert_eq!(restored.read(0x00_7F5E) & 0x40, 0x40, "still running");
        for _ in 0..100_000 {
            restored.tick();
            if restored.read(0x00_7F5E) & 0x40 == 0 {
                break;
            }
        }
        assert_eq!(
            restored.read(0x00_7F80),
            0x2A,
            "the restored program finishes"
        );
    }

    /// A state saved before CX4 support has no `cx4` key; it still loads, as "no CX4 state".
    #[test]
    fn bus_state_without_a_cx4_key_deserializes() {
        let state = SnesSystemBus::new(cx4_test_cart(&[])).capture_state();
        let mut json = serde_json::to_value(&state).expect("serialize");
        json.as_object_mut().expect("object").remove("cx4");
        let restored: SnesBusState = serde_json::from_value(json).expect("deserialize");
        assert!(restored.cx4.is_none());
    }

    #[test]
    fn non_cx4_cart_saves_no_cx4_state() {
        assert!(
            SnesSystemBus::new(lorom_test_cart())
                .capture_state()
                .cx4
                .is_none()
        );
    }

    #[test]
    fn power_on_fill_covers_cx4_data_ram_and_a_reset_stops_the_chip() {
        let mut bus = SnesSystemBus::new(cx4_test_cart(&[0x0000]));
        bus.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        let ram: Vec<u8> = (0x6000..0x6C00).map(|a| bus.read(a)).collect();
        assert!(
            ram.iter().any(|&b| b != 0),
            "CX4 data RAM is filled at power-on"
        );

        bus.write(0x00_7F4F, 0x00);
        assert_eq!(bus.read(0x00_7F5E) & 0x40, 0x40);
        bus.reset_cx4();
        assert_eq!(bus.read(0x00_7F5E) & 0x40, 0x00, "a reset stops the CX4");
    }

    /// A 128 KB LoROM OBC1 cartridge with the Metal Combat header: chipset `$25` (ROM + RAM +
    /// battery + OBC1) and 8 KiB SRAM.
    fn obc1_test_cart() -> Cartridge {
        let mut rom = vec![0u8; 0x20000];
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x25; // ROM + RAM + battery + OBC1
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x03; // 8 KiB SRAM
        Cartridge::from_bytes(&rom).expect("valid OBC1 test cartridge")
    }

    #[test]
    fn obc1_cart_maps_ports_and_sram_at_6000_7fff_of_every_system_bank() {
        let mut bus = SnesSystemBus::new(obc1_test_cart());
        bus.write(0x00_6005, 0x42);
        assert_eq!(bus.read(0x80_6005), 0x42, "SRAM mirrors into the $80 banks");
        assert_eq!(bus.read_for_debugger(0x3F_6005), 0x42);
        bus.write(0x00_7FF6, 5); // object 5, base $7C00
        bus.write(0xBF_7FF1, 0x99);
        assert_eq!(
            bus.read(0x00_7C15),
            0x99,
            "Yloc of object 5 at $7C00 + 5*4 + 1"
        );
        assert_eq!(bus.read(0x00_7FF1), 0x99, "the port reads it back");
        bus.read(0x00_8000);
        // Capture the open-bus value first: a read sets `mdr` to what it returns, so comparing
        // against `mdr` afterwards could never fail.
        let open_bus = bus.mdr.get();
        assert_ne!(open_bus, 0x42);
        assert_eq!(bus.read(0x40_6005), open_bus, "not in banks $40-$6F");
    }

    #[test]
    fn obc1_sram_is_shared_with_the_70_window() {
        let mut bus = SnesSystemBus::new(obc1_test_cart());
        bus.write(0x00_7FF6, 1);
        bus.write(0x00_7FF0, 0x5A);
        assert_eq!(bus.read(0x70_1C04), 0x5A);
        bus.write(0x70_0010, 0x77);
        assert_eq!(bus.read(0x00_6010), 0x77);
    }

    #[test]
    fn dma_reaches_obc1_over_the_a_bus() {
        let mut bus = SnesSystemBus::new(obc1_test_cart());
        bus.dma_write_a_bus(0x00_7FF6, 2);
        bus.dma_write_a_bus(0x00_7FF2, 0x3C);
        assert_eq!(
            bus.read(0x00_7C0A),
            0x3C,
            "Tile of object 2, written through the port"
        );
        assert_eq!(bus.dma_read_a_bus(0x00_7FF2, 0x00), 0x3C);
    }

    #[test]
    fn obc1_registers_survive_a_save_state() {
        let mut bus = SnesSystemBus::new(obc1_test_cart());
        bus.write(0x00_7FF5, 0x01); // base $7800
        bus.write(0x00_7FF6, 3);
        let saved = bus.capture_state();

        let mut restored = SnesSystemBus::new(obc1_test_cart());
        restored.restore_state(&saved).expect("restore");
        restored.write(0x00_7FF3, 0xE1);
        assert_eq!(restored.read(0x00_780F), 0xE1, "Attr of object 3 at $7800");
    }

    /// A 128 KB LoROM cartridge with chipset `$55` (ROM + RAM + battery + S-RTC), as Daikaijuu
    /// Monogatari II declares it, and 8 KiB SRAM.
    fn srtc_test_cart() -> Cartridge {
        let mut rom = vec![0u8; 0x20000];
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x55;
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x03;
        Cartridge::from_bytes(&rom).expect("valid S-RTC test cartridge")
    }

    /// fullsnes "S-RTC Communication": set 1998-03-27 14:25:36 (digits low first).
    fn srtc_set_time(bus: &mut SnesSystemBus, bank: u32) {
        for nibble in [
            0x0E, 0x04, 0x0D, 0x0E, 0x00, 6, 3, 5, 2, 4, 1, 7, 2, 3, 8, 9, 9, 0x0D,
        ] {
            bus.write((bank << 16) | 0x2801, nibble);
        }
    }

    #[test]
    fn srtc_ports_answer_at_2800_and_2801_of_every_system_bank() {
        for bank in [0x00, 0x3F, 0x80, 0xBF] {
            let mut bus = SnesSystemBus::new(srtc_test_cart());
            srtc_set_time(&mut bus, bank);
            let frame: Vec<u8> = (0..15)
                .map(|_| bus.read((bank << 16) | 0x2800) & 0x0F)
                .collect();
            assert_eq!(
                frame,
                [15, 6, 3, 5, 2, 4, 1, 7, 2, 3, 8, 9, 9, 5, 15],
                "bank {bank:02X}"
            );
        }
    }

    #[test]
    fn srtc_ports_are_reachable_by_dma_on_the_a_bus() {
        let mut bus = SnesSystemBus::new(srtc_test_cart());
        for nibble in [
            0x0E, 0x04, 0x0D, 0x0E, 0x00, 6, 3, 5, 2, 4, 1, 7, 2, 3, 8, 9, 9, 0x0D,
        ] {
            bus.dma_write_a_bus(0x00_2801, nibble);
        }
        assert_eq!(bus.dma_read_a_bus(0x00_2800, 0xA0) & 0x0F, 15);
        assert_eq!(bus.dma_read_a_bus(0x00_2800, 0xA0) & 0x0F, 6);
        assert_eq!(
            bus.read(0x00_2800) & 0x0F,
            3,
            "the DMA reads moved the index"
        );
    }

    #[test]
    fn srtc_ports_are_open_bus_on_other_cartridges() {
        let mut bus = SnesSystemBus::new(obc1_test_cart());
        bus.write(0x00_2801, 0x0E);
        bus.mdr.set(0x5A);
        assert_eq!(bus.read(0x00_2800), 0x5A);
    }

    #[test]
    fn srtc_debugger_read_does_not_advance_the_read_index() {
        let mut bus = SnesSystemBus::new(srtc_test_cart());
        srtc_set_time(&mut bus, 0);
        assert_eq!(bus.read_for_debugger(0x00_2800) & 0x0F, 15);
        assert_eq!(bus.read_for_debugger(0x00_2800) & 0x0F, 15);
        assert_eq!(bus.read(0x00_2800) & 0x0F, 15);
        assert_eq!(bus.read(0x00_2800) & 0x0F, 6);
    }

    #[test]
    fn srtc_runs_on_the_bus_master_clock() {
        let mut bus = SnesSystemBus::new(srtc_test_cart());
        let before = bus.capture_state().srtc;
        assert!(before.is_some());
        for _ in 0..10 {
            bus.tick();
        }
        assert_ne!(bus.capture_state().srtc, before);
    }

    #[test]
    fn srtc_time_survives_a_save_state() {
        let mut bus = SnesSystemBus::new(srtc_test_cart());
        srtc_set_time(&mut bus, 0);
        bus.read(0x00_2800);
        let saved = bus.capture_state();
        let mut restored = SnesSystemBus::new(srtc_test_cart());
        restored.restore_state(&saved).expect("restore");
        assert_eq!(restored.read(0x00_2800) & 0x0F, 6);
        assert!(restored.capture_state().srtc.is_some());
    }

    /// A 3 MiB SPC7110 cartridge as Momotaro Dentetsu Happy is built (HiROM map mode `$3A`,
    /// chipset `$F5`, or `$F9` with the RTC, 8 KiB SRAM): a 1 MiB program ROM whose byte is
    /// `i ^ (i >> 16)` and a 2 MiB data ROM carrying the fullsnes example streams.
    fn spc7110_test_cart(chipset: u8) -> Cartridge {
        use crate::snes::spc7110::fullsnes_streams::rom_with_streams;
        let mut rom = rom_with_streams(0x20_0000);
        for (i, byte) in rom[..0x10_0000].iter_mut().enumerate() {
            *byte = (i ^ (i >> 16)) as u8;
        }
        let base = 0xFFC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base - 1] = 0x00; // custom chip subtype: SPC7110
        rom[base + 0x15] = 0x3A;
        rom[base + 0x16] = chipset;
        rom[base + 0x17] = 0x0C;
        rom[base + 0x18] = 0x03;
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        Cartridge::from_bytes(&rom).expect("valid SPC7110 test cartridge")
    }

    #[test]
    fn spc7110_cart_maps_program_and_data_rom_and_leaves_the_rest_open() {
        let bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        let program = |i: usize| (i ^ (i >> 16)) as u8;
        assert_eq!(bus.read(0xC1_2345), program(0x1_2345));
        assert_eq!(bus.read(0x00_8123), program(0x0123 + 0x8000));
        assert_eq!(bus.read(0x02_8123), program(0x2_8123));
        assert_eq!(bus.read(0x82_8123), program(0x2_8123));
        // The data windows start on the data ROM's directory, bank 0 of it.
        assert_eq!(bus.read(0xD0_0000), 0x00);
        assert_eq!(bus.read(0xD0_0003), 0x00);
        bus.read(0x00_8000);
        assert_eq!(bus.read(0x40_8000), bus.mdr.get(), "$40-$4F is not mapped");
        assert_eq!(bus.read(0x70_0000), bus.mdr.get());
        assert_eq!(bus.read(0x00_4843), bus.mdr.get(), "no such port");
    }

    #[test]
    fn spc7110_data_banks_are_chosen_through_the_bank_registers() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        // Data ROM MiB 0 holds the mode-0 stream's first byte ($68) at $100; MiB 1 is empty.
        assert_eq!(bus.read(0xD0_0100), 0x68, "window D starts on MiB 0");
        assert_eq!(bus.read(0xE0_0100), 0x00, "window E starts on MiB 1");
        // With 2 MiB of data ROM, register value 2 wraps back to MiB 0.
        assert_eq!(bus.read(0xF0_0100), 0x68);
        bus.write(0x00_4831, 0x01);
        bus.write(0x80_4832, 0x00);
        assert_eq!(bus.read(0xD0_0100), 0x00);
        assert_eq!(bus.read(0xE0_0100), 0x68);
        assert_eq!(bus.read(0x00_4832), 0x00);
    }

    #[test]
    fn spc7110_decompresses_through_the_bus_and_the_50_window() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        for (port, value) in [
            (0x4801, 0x00),
            (0x4802, 0x00),
            (0x4803, 0x00),
            (0x4804, 0x00), // directory entry 0: mode 0
            (0x4805, 0x00),
            (0x4806, 0x00), // starts the decompression
        ] {
            bus.write(port, value);
        }
        assert_eq!(bus.read(0x00_480C) & 0x80, 0x80);
        assert_eq!(bus.read(0x00_4800), b'T');
        assert_eq!(bus.read(0x50_0000), b'e', "$50 reads as $4800");
        assert_eq!(bus.read(0x50_FFFF), b's');
        assert_eq!(bus.read(0x80_4800), b't');
        bus.write(0x50_0000, 0xAA); // ignored
        assert_eq!(bus.read(0x00_4800), b'1');
        assert_eq!(bus.read(0x58_1234), 0, "$58 reads as $4808");
    }

    #[test]
    fn spc7110_debugger_reads_do_not_consume_the_stream() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        for (port, value) in [(0x4804, 0), (0x4805, 0), (0x4806, 0)] {
            bus.write(port, value);
        }
        let before = bus.capture_state().spc7110;
        bus.read_for_debugger(0x00_4800);
        bus.read_for_debugger(0x50_0000);
        bus.read_for_debugger(0x00_4810);
        assert_eq!(bus.capture_state().spc7110, before);
        assert_eq!(bus.read(0x00_4800), b'T');
    }

    #[test]
    fn spc7110_multiplies_through_the_bus() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        bus.write(0x00_4820, 0x34);
        bus.write(0x00_4821, 0x12);
        bus.write(0x00_4824, 0x02);
        bus.write(0x00_4825, 0x00);
        assert_eq!(bus.read(0x00_4828), 0x68);
        assert_eq!(bus.read(0x00_4829), 0x24);
    }

    #[test]
    fn spc7110_sram_is_8_kib_at_6000_and_mirrored_across_the_system_banks() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        bus.write(0x00_6000, 0x5A);
        bus.write(0x3F_7FFF, 0xA5);
        assert_eq!(bus.read(0x80_6000), 0x5A);
        assert_eq!(bus.read(0x20_7FFF), 0xA5);
        assert_eq!(bus.sram.borrow()[0], 0x5A);
        assert_eq!(bus.sram.borrow().len(), 0x2000);
    }

    #[test]
    fn spc7110_rtc_answers_only_on_the_rtc_board_and_ticks_with_the_clock() {
        let mut plain = SnesSystemBus::new(spc7110_test_cart(0xF5));
        plain.write(0x00_4840, 1);
        assert_eq!(
            plain.read(0x00_4842),
            plain.mdr.get(),
            "no clock on the F5 board"
        );

        let mut bus = SnesSystemBus::new_with_options(
            spc7110_test_cart(0xF9),
            &SnesBusOptions {
                rtc_start: SrtcTime::default(),
                ..SnesBusOptions::default()
            },
        );
        assert_eq!(bus.read(0x00_4842), 0x80, "ready");
        bus.write(0x00_4840, 1);
        bus.write(0x00_4841, 0x0C);
        bus.write(0x00_4841, 0x00);
        assert_eq!(bus.read(0x00_4841), 0, "seconds, low");
        bus.write(0x00_4840, 0);
        for _ in 0..21_477_272u32 {
            bus.tick_one_master_clock();
        }
        bus.write(0x00_4840, 1);
        bus.write(0x00_4841, 0x0C);
        bus.write(0x00_4841, 0x00);
        assert_eq!(bus.read(0x00_4841), 1, "one second later");
    }

    #[test]
    fn spc7110_state_is_captured_restored_and_reset() {
        let mut bus = SnesSystemBus::new(spc7110_test_cart(0xF5));
        bus.write(0x00_4831, 0x01);
        bus.write(0x00_4801, 0x40);
        let saved = bus.capture_state();
        assert!(saved.spc7110.is_some());

        let mut restored = SnesSystemBus::new(spc7110_test_cart(0xF5));
        restored.restore_state(&saved).expect("restore");
        assert_eq!(restored.capture_state().spc7110, saved.spc7110);
        assert_eq!(restored.read(0x00_4831), 0x01);

        restored.reset_spc7110();
        assert_eq!(restored.read(0x00_4831), 0x00);
        assert_eq!(restored.read(0x00_4801), 0x00);
    }

    #[test]
    fn other_cartridges_have_no_spc7110_state() {
        let bus = SnesSystemBus::new(srtc_test_cart());
        assert!(bus.capture_state().spc7110.is_none());
    }

    /// A 2 MiB S-DD1 cartridge (map mode $32) whose ROM byte at offset `i` is `i ^ (i >> 16)`,
    /// with a raw-mode compressed stream at offset $1000 (`$CA` then zeros, which Mesen2's
    /// decoder turns into `51 04 51 04 ...`).
    fn sdd1_test_cart(chipset: u8, ram_size_field: u8) -> (Cartridge, Vec<u8>) {
        let mut rom: Vec<u8> = (0..0x20_0000)
            .map(|i: usize| (i ^ (i >> 16)) as u8)
            .collect();
        rom[0x1000..0x1010].fill(0x00);
        rom[0x1000] = 0xCA;
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x32;
        rom[base + 0x16] = chipset;
        rom[base + 0x17] = 0x0B; // 2 MiB
        rom[base + 0x18] = ram_size_field;
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        let cart = Cartridge::from_bytes(&rom).expect("valid S-DD1 test cartridge");
        (cart, rom)
    }

    #[test]
    fn sdd1_cart_maps_rom_through_its_bank_registers() {
        let (cart, rom) = sdd1_test_cart(0x43, 0x00);
        let mut bus = SnesSystemBus::new(cart);
        assert_eq!(bus.read(0x00_8123), rom[0x0123]);
        assert_eq!(bus.read(0x81_8123), rom[0x8123]);
        assert_eq!(bus.read(0xC1_2345), rom[0x1_2345]);
        assert_eq!(bus.read(0xD1_2345), rom[0x11_2345]);
        bus.write(0x00_4804, 0x01);
        assert_eq!(bus.read(0x80_4804), 0x01, "ports are in every system bank");
        assert_eq!(bus.read(0xC1_2345), rom[0x11_2345]);
        assert_eq!(bus.read_for_debugger(0xC1_2345), rom[0x11_2345]);
        bus.read(0x00_8000);
        assert_eq!(bus.read(0x40_8000), bus.mdr.get(), "$40-$6F is not mapped");
        assert_eq!(bus.read(0x00_4802), bus.mdr.get(), "$4802 is open bus");
    }

    /// Arms DMA channel 2 for `len` bytes from `addr` through the CPU's own register writes,
    /// which is what the S-DD1 watches.
    fn arm_sdd1_channel_2(bus: &mut SnesSystemBus, addr: u32, len: u16) {
        for (port, value) in [
            (0x4320, 0x08), // A->B, fixed A-bus address
            (0x4321, 0x80),
            (0x4322, addr as u8),
            (0x4323, (addr >> 8) as u8),
            (0x4324, (addr >> 16) as u8),
            (0x4325, len as u8),
            (0x4326, (len >> 8) as u8),
            (0x4800, 0x04),
            (0x4801, 0x04),
        ] {
            bus.write(port, value);
        }
    }

    #[test]
    fn sdd1_decompresses_dma_reads_at_the_snooped_address() {
        let (cart, _) = sdd1_test_cart(0x43, 0x00);
        let mut bus = SnesSystemBus::new(cart);
        arm_sdd1_channel_2(&mut bus, 0xC0_1000, 4);
        assert_eq!(
            bus.read_for_debugger(0xC0_1000),
            0xCA,
            "a peek does not decompress"
        );
        let data: Vec<u8> = (0..4).map(|_| bus.dma_read_a_bus(0xC0_1000, 0)).collect();
        assert_eq!(data, [0x51, 0x04, 0x51, 0x04]);
        assert_eq!(bus.read(0x00_4801), 0x00, "the channel's $4801 bit clears");
        assert_eq!(bus.dma_read_a_bus(0xC0_1000, 0), 0xCA);
        // The DMA controller still got the writes.
        assert_eq!(bus.read(0x00_4322), 0x00);
        assert_eq!(bus.read(0x00_4324), 0xC0);
    }

    #[test]
    fn sdd1_sram_is_at_70_73_and_6000_7fff() {
        let (cart, _) = sdd1_test_cart(0x45, 0x03); // ROM + RAM + battery, 8 KiB
        let mut bus = SnesSystemBus::new(cart);
        bus.write(0x70_0005, 0x42);
        assert_eq!(bus.read(0x00_6005), 0x42);
        assert_eq!(bus.read(0xBF_6005), 0x42);
        assert_eq!(bus.read(0x73_2005), 0x42, "8 KiB mirrors through $70-$73");
        bus.dma_write_a_bus(0x80_7FFF, 0x24);
        assert_eq!(bus.dma_read_a_bus(0x70_1FFF, 0), 0x24);
    }

    #[test]
    fn sdd1_state_round_trips_and_reset_restores_the_banks() {
        let (cart, rom) = sdd1_test_cart(0x43, 0x00);
        let mut bus = SnesSystemBus::new(cart);
        bus.write(0x00_4804, 0x01);
        arm_sdd1_channel_2(&mut bus, 0xC0_1000, 4);
        bus.dma_read_a_bus(0xC0_1000, 0);
        let saved = bus.capture_state();
        assert!(saved.sdd1.is_some());

        let (cart, _) = sdd1_test_cart(0x43, 0x00);
        let mut restored = SnesSystemBus::new(cart);
        restored.restore_state(&saved).expect("restore");
        assert_eq!(restored.capture_state().sdd1, saved.sdd1);
        assert_eq!(restored.read(0x00_4804), 0x01);

        restored.reset_sdd1();
        assert_eq!(restored.read(0x00_4804), 0x00);
        assert_eq!(restored.read(0xC1_2345), rom[0x1_2345]);
        assert!(
            SnesSystemBus::new(lorom_test_cart())
                .capture_state()
                .sdd1
                .is_none()
        );
    }

    /// The path players use: a mid-stream decompression saved as JSON bytes and loaded into a
    /// fresh console resumes with the same next byte.
    #[test]
    fn sdd1_mid_stream_state_survives_serialization() {
        let (cart, _) = sdd1_test_cart(0x43, 0x00);
        let mut bus = SnesSystemBus::new(cart);
        arm_sdd1_channel_2(&mut bus, 0xC0_1000, 4);
        bus.dma_read_a_bus(0xC0_1000, 0);
        let json = serde_json::to_vec(&bus.capture_state()).expect("serialize");

        let (cart, _) = sdd1_test_cart(0x43, 0x00);
        let mut restored = SnesSystemBus::new(cart);
        let state: SnesBusState = serde_json::from_slice(&json).expect("deserialize");
        restored.restore_state(&state).expect("restore");
        let rest: Vec<u8> = (0..3)
            .map(|_| restored.dma_read_a_bus(0xC0_1000, 0))
            .collect();
        assert_eq!(rest, [0x04, 0x51, 0x04]);
        assert_eq!(restored.read(0x00_4801), 0x00);
    }

    fn lorom_cart_with_battery_sram() -> Cartridge {
        let mut rom = vec![0u8; 0x20000];
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x02; // Battery-backed RAM chipset
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x05; // 32 KB SRAM
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
        Cartridge::from_bytes(&rom).expect("valid test cartridge")
    }

    /// 8 MiB ExHiROM image (header at `0x40FFC0`) with 32 KB SRAM, for the
    /// ExHiROM SRAM-window tests.
    fn exhirom_cart_with_sram() -> Cartridge {
        let mut rom = vec![0u8; 0x800000];
        build_cart(&mut rom, 0x40FFC0, 0x35, 0x05)
    }

    fn write_dma_channel(
        bus: &mut SnesSystemBus,
        channel: u8,
        dmap: u8,
        bbad: u8,
        a_addr: u32,
        count: u16,
    ) {
        let base = 0x004300u32 + (channel as u32) * 0x10;
        bus.write(base, dmap);
        bus.write(base + 0x1, bbad);
        bus.write(base + 0x2, (a_addr & 0xFF) as u8);
        bus.write(base + 0x3, ((a_addr >> 8) & 0xFF) as u8);
        bus.write(base + 0x4, ((a_addr >> 16) & 0xFF) as u8);
        bus.write(base + 0x5, (count & 0xFF) as u8);
        bus.write(base + 0x6, (count >> 8) as u8);
    }

    fn write_hdma_channel(bus: &mut SnesSystemBus, channel: u8, dmap: u8, bbad: u8, a_addr: u32) {
        let base = 0x004300u32 + (channel as u32) * 0x10;
        bus.write(base, dmap);
        bus.write(base + 0x1, bbad);
        bus.write(base + 0x2, (a_addr & 0xFF) as u8);
        bus.write(base + 0x3, ((a_addr >> 8) & 0xFF) as u8);
        bus.write(base + 0x4, ((a_addr >> 16) & 0xFF) as u8);
    }

    fn tick_one_ppu_frame(bus: &mut SnesSystemBus) {
        let ticks =
            DOTS_PER_SCANLINE as u32 * NTSC_SCANLINES_PER_FRAME as u32 * MASTER_CYCLES_PER_DOT;
        for _ in 0..ticks {
            bus.ppu.borrow_mut().tick();
        }
    }

    fn read_joyb_pair_words(bus: &mut SnesSystemBus) -> (u16, u16) {
        bus.write(0x004016, 0x01);
        bus.write(0x004016, 0x00);

        let mut joy2 = 0u16;
        let mut joy4 = 0u16;
        for _ in 0..16 {
            let value = bus.read(0x004017);
            joy2 = (joy2 << 1) | (value & 0x01) as u16;
            joy4 = (joy4 << 1) | ((value >> 1) & 0x01) as u16;
        }
        (joy2, joy4)
    }

    #[test]
    fn wram_direct_region_round_trips() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E0000, 0x5A);
        assert_eq!(bus.read(0x7E0000), 0x5A);
    }

    /// fullsnes ("SNES I/O Map", CPU DMA ports): `$43x0-$43xB` and `$43xF` hold `FFh` at
    /// power-up (A1Bx is listed "xxh"; Mesen2 writes `$FF` there too). nr-ve3: Mega Man X2
    /// enables HDMA channels 5-7 mid-frame without ever writing `$43x8`/`$43xA`, so they run
    /// on these power-up values; with `$00` NESER read the table from `$0000` instead of
    /// `$FFFF`, one byte ahead of the console, and the fade-in's first frame scrolled wrong.
    #[test]
    fn dma_channel_registers_power_up_as_ff() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        for channel in 0..8u32 {
            for reg in (0x0..=0xBu32).chain([0xF]) {
                let addr = 0x4300 | (channel << 4) | reg;
                assert_eq!(bus.read(addr), 0xFF, "${addr:04X} at power-up");
            }
        }
    }

    #[test]
    fn read_for_debugger_on_mmio_returns_mdr_without_side_effects() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x00);
        bus.write(0x002183, 0x00);
        bus.write(0x7E0000, 0x42);
        bus.mdr.set(0xA5);

        assert_eq!(bus.read_for_debugger(0x002180), 0xA5);
        assert_eq!(bus.wmadd.get(), 0);
        assert_eq!(bus.mdr.get(), 0xA5);
    }

    #[test]
    fn low_ram_mirror_region_maps_to_wram_base() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x000123, 0x3C);
        assert_eq!(bus.read(0x7E0123), 0x3C);
        assert_eq!(bus.read(0x800123), 0x3C);
    }

    #[test]
    fn unmapped_reads_return_mdr_from_last_successful_read() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E0010, 0xA7);
        assert_eq!(bus.read(0x7E0010), 0xA7);
        assert_eq!(bus.read(0x002100), 0xA7);
    }

    #[test]
    fn lorom_reads_from_upper_32k_windows() {
        let mut rom = vec![0u8; 0x40000];
        rom[0x000000] = 0x11; // bank 00, addr 8000
        rom[0x008000] = 0x22; // bank 01, addr 8000
        let cart = build_cart(&mut rom, 0x7FC0, 0x20, 0x00);
        let bus = SnesSystemBus::new(cart);

        assert_eq!(bus.read(0x008000), 0x11);
        assert_eq!(bus.read(0x018000), 0x22);
    }

    #[test]
    fn hirom_reads_from_full_64k_windows() {
        let mut rom = vec![0u8; 0x30000];
        rom[0x000000] = 0x33; // C0:0000
        rom[0x010000] = 0x44; // C1:0000
        let cart = build_cart(&mut rom, 0xFFC0, 0x21, 0x00);
        let bus = SnesSystemBus::new(cart);

        assert_eq!(bus.read(0xC00000), 0x33);
        assert_eq!(bus.read(0xC10000), 0x44);
    }

    #[test]
    fn exhirom_maps_c0_ff_to_lower_4mb_and_40_7d_to_upper_4mb() {
        let mut rom = vec![0u8; 0x800000];
        rom[0x000000] = 0x55; // C0:0000
        rom[0x400000] = 0x66; // 40:0000
        let cart = build_cart(&mut rom, 0x40FFC0, 0x35, 0x00);
        let bus = SnesSystemBus::new(cart);

        assert_eq!(bus.read(0xC00000), 0x55);
        assert_eq!(bus.read(0x400000), 0x66);
    }

    #[test]
    fn lorom_sram_window_round_trips() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        bus.write(0x700123, 0x7D);
        assert_eq!(bus.read(0x700123), 0x7D);
    }

    #[test]
    fn hirom_reads_from_40_7d_window() {
        let mut rom = vec![0u8; 0x20000];
        rom[0x000000] = 0x77; // 40:0000
        let cart = build_cart(&mut rom, 0xFFC0, 0x21, 0x00);
        let bus = SnesSystemBus::new(cart);
        assert_eq!(bus.read(0x400000), 0x77);
    }

    #[test]
    fn exhirom_00_3f_system_window_maps_to_second_half() {
        // Was `exhirom_reads_from_low_bank_upper_window`, which asserted
        // $00:8000 read rom[0x8000] -- it passed only because it matched the
        // #3076 decode bug. ExHiROM inverts A22: $80-BF:8000 mirrors the FIRST
        // 4 MiB half, but $00-3F:8000 mirrors the SECOND half (0x400000+).
        let mut rom = vec![0u8; 0x800000];
        rom[0x008000] = 0x77; // first half, reached via $80:8000
        rom[0x408000] = 0x88; // second half, reached via $00:8000
        let cart = build_cart(&mut rom, 0x40FFC0, 0x35, 0x00);
        let bus = SnesSystemBus::new(cart);
        assert_eq!(bus.read(0x808000), 0x77, "$80:8000 -> first half");
        assert_eq!(bus.read(0x008000), 0x88, "$00:8000 -> second half");
    }

    #[test]
    fn exhirom_reset_vector_reads_from_upper_half() {
        // ExHiROM reads its emulation vectors from $00:FFxx, which -- like the
        // rest of the $00-3F:8000-FFFF system window -- must resolve to the
        // second 4 MiB half (0x40FFxx), not 0xFFxx. The decoy bytes at the
        // first-half 0xFFFC/D location must NOT be returned.
        let mut rom = vec![0u8; 0x800000];
        rom[0xFFFC] = 0x34; // decoy at the first-half $xx:FFFC
        rom[0xFFFD] = 0x12;
        // build_cart writes the real reset vector ($8000) at header+0x3C/0x3D
        // == 0x40FFFC/0x40FFFD.
        let cart = build_cart(&mut rom, 0x40FFC0, 0x35, 0x00);
        let bus = SnesSystemBus::new(cart);
        assert_eq!(bus.read(0x00FFFC), 0x00, "reset vector low <- 0x40FFFC");
        assert_eq!(bus.read(0x00FFFD), 0x80, "reset vector high <- 0x40FFFD");
    }

    #[test]
    fn exhirom_maps_80_bf_6000_window_to_sram() {
        // Canonical ExHiROM SRAM window $80-BF:6000-7FFF (#3076). Two distinct
        // cells guard against both aliasing and open-bus false passes: before
        // the fix $80/$81 are unmapped, so the writes are dropped and reading
        // $80:6000 back returns open bus (0x00), not the stored 0x5A.
        let mut bus = SnesSystemBus::new(exhirom_cart_with_sram());
        bus.write(0x806000, 0x5A); // $80:6000 -> SRAM cell 0
        bus.write(0x816000, 0xA5); // $81:6000 -> SRAM cell 0x2000
        assert_eq!(bus.read(0x806000), 0x5A);
        assert_eq!(bus.read(0x816000), 0xA5);
        // $A0:6000 aliases the same SRAM cell as $80:6000 (bank & 0x1F).
        assert_eq!(bus.read(0xA06000), 0x5A);
    }

    #[test]
    fn exhirom_keeps_20_3f_6000_romhack_sram_window() {
        // The $20-3F:6000-7FFF romhack-compat window is retained by the fix.
        let mut bus = SnesSystemBus::new(exhirom_cart_with_sram());
        bus.write(0x206000, 0x3C); // $20:6000 -> SRAM cell 0
        bus.write(0x216000, 0xC3); // $21:6000 -> SRAM cell 0x2000
        assert_eq!(bus.read(0x206000), 0x3C);
        assert_eq!(bus.read(0x216000), 0xC3);
    }

    #[test]
    fn hirom_sram_window_mirrors_to_a0_bf_banks() {
        let mut rom = vec![0u8; 0x40000];
        let cart = build_cart(&mut rom, 0xFFC0, 0x21, 0x05);
        let mut bus = SnesSystemBus::new(cart);
        bus.write(0x206123, 0x91);
        assert_eq!(bus.read(0xA06123), 0x91);
    }

    #[test]
    fn sram_window_wraps_for_small_sram_sizes() {
        let mut rom = vec![0u8; 0x20000];
        let cart = build_cart(&mut rom, 0x7FC0, 0x20, 0x01); // 2 KiB SRAM
        let mut bus = SnesSystemBus::new(cart);
        bus.write(0x700000, 0xA1);
        bus.write(0x700800, 0xB2); // +2 KiB -> wraps to same byte
        assert_eq!(bus.read(0x700000), 0xB2);
    }

    #[test]
    fn wram_ports_auto_increment_and_write_through() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // WMADD = 0x000123
        bus.write(0x002181, 0x23);
        bus.write(0x002182, 0x01);
        bus.write(0x002183, 0x00);
        bus.write(0x002180, 0xAA); // write at 0x0123, increment
        bus.write(0x002180, 0xBB); // write at 0x0124

        assert_eq!(bus.read(0x7E0123), 0xAA);
        assert_eq!(bus.read(0x7E0124), 0xBB);
    }

    #[test]
    fn multiply_registers_update_rdmpy() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004202, 6);
        bus.write(0x004203, 7);

        assert_eq!(bus.read(0x004216), 42);
        assert_eq!(bus.read(0x004217), 0);
    }

    #[test]
    fn divide_registers_update_rddiv_and_remainder() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004204, 0x34);
        bus.write(0x004205, 0x12);
        bus.write(0x004206, 0x10);

        assert_eq!(bus.read(0x004214), 0x23);
        assert_eq!(bus.read(0x004215), 0x01);
        assert_eq!(bus.read(0x004216), 0x04);
        assert_eq!(bus.read(0x004217), 0x00);
    }

    #[test]
    fn memsel_register_reads_back_last_written_value() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x00420D, 0x01);
        assert_eq!(bus.read(0x00420D), 0x01);
        bus.write(0x80420D, 0x00);
        assert_eq!(bus.read(0x00420D), 0x00);
    }

    #[test]
    fn dma_register_file_latches_and_mirrors_across_system_banks() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004300, 0xAB);
        bus.write(0x00430A, 0x55);

        assert_eq!(bus.read(0x004300), 0xAB);
        assert_eq!(bus.read(0x804300), 0xAB);
        assert_eq!(bus.read(0x00430A), 0x55);
    }

    #[test]
    fn dma_channel_register_blocks_do_not_alias() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        for channel in 0u32..8 {
            for reg in 0u32..=0x0B {
                let addr = 0x004300 + channel * 0x10 + reg;
                let value = (channel as u8).wrapping_mul(0x10).wrapping_add(reg as u8);
                bus.write(addr, value);
            }
        }

        for channel in 0u32..8 {
            for reg in 0u32..=0x0B {
                let addr = 0x004300 + channel * 0x10 + reg;
                let expected = (channel as u8).wrapping_mul(0x10).wrapping_add(reg as u8);
                assert_eq!(bus.read(addr), expected);
            }
        }
    }

    #[test]
    fn wram_port_reads_auto_increment_address() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x02);
        bus.write(0x002183, 0x00);
        bus.write(0x002180, 0xC1);
        bus.write(0x002180, 0xD2);
        // Reset WMADD to the first byte and verify consecutive reads advance.
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x02);
        bus.write(0x002183, 0x00);
        assert_eq!(bus.read(0x002180), 0xC1);
        assert_eq!(bus.read(0x002180), 0xD2);
    }

    #[test]
    fn wrdiv_writes_do_not_change_rddiv_until_divide_trigger() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        assert_eq!(bus.read(0x004214), 0x00);
        assert_eq!(bus.read(0x004215), 0x00);
        bus.write(0x004204, 0x34);
        bus.write(0x004205, 0x12);
        assert_eq!(bus.read(0x004214), 0x00);
        assert_eq!(bus.read(0x004215), 0x00);
        bus.write(0x004206, 0x10);
        assert_eq!(bus.read(0x004214), 0x23);
        assert_eq!(bus.read(0x004215), 0x01);
    }

    #[test]
    fn apu_port_writes_are_visible_through_the_main_cpu_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        bus.write(0x002140, 0xA5);
        assert_eq!(bus.apu_read_spc_port_for_test(0), 0xA5);

        bus.apu_write_spc_port_for_test(1, 0x5A);
        assert_eq!(bus.read(0x002141), 0x5A);
    }

    /// Puts the bus in byuu's `test_irqb.smc` sub-test 5 position: the ROM
    /// uploads an SPC program so all four comm ports read `$18`, leaves `$21`
    /// on the bus (the high byte of its own `jmp $217F` operand), and then
    /// *executes* from `$217F`. The fetched opcode decides the whole sub-test:
    /// `$18` is `CLC`, an implied 2-cycle instruction whose `IdleOrRead` dummy
    /// read plus the interrupt sequence's own dummy re-read of PC both land on
    /// `$2180` (WMDATA) and so skip two log slots; `$21` is `AND (dp,X)`, six
    /// cycles that touch `$2180` once. Returning open bus here does not just
    /// hand back a wrong byte -- it runs a different instruction, which is what
    /// shifted the ROM's log by one slot and its IRQ handler by 28 clocks
    /// (#3147).
    ///
    /// `$2144-$217F` are APU port mirrors, not open bus: fullsnes "Unused
    /// Addresses in the System Region" says so twice ("2144h..217Fh - APU Ports
    /// 2140-2143h mirrored to 2144h..217Fh" and "Ports 2144h..217Fh are APU
    /// mirrors, NOT open bus"), and Mesen2 `RegisterHandlerB::Read`/`Write`
    /// decode the whole `0x2140..=0x217F` span as `addr & 0x03`.
    #[test]
    fn opcode_fetched_from_the_217f_apu_mirror_is_the_port_value_not_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        for port in 0..4 {
            bus.apu_write_spc_port_for_test(port, 0x18);
        }

        // Leave $21 on the bus exactly as the ROM's `jmp $217F` operand fetch
        // does, so "port value" and "open bus" are distinguishable answers.
        bus.write(0x7E_0000, 0x21);
        assert_eq!(bus.read(0x7E_0000), 0x21);
        assert_eq!(
            bus.read(0x00_2184),
            0x21,
            "control: $2184 IS open bus, so the mirror below must beat this value"
        );

        assert_eq!(
            bus.read(0x00_217F),
            0x18,
            "$217F mirrors APU port 3; open bus ($21) would decode as AND (dp,X) \
             instead of the CLC the ROM relies on"
        );
    }

    /// Every address in `$2140-$217F` selects port `addr & 3`, on both the read
    /// and the write side, with the neighbouring WRAM-port and open-bus regions
    /// pinned as controls so the range cannot silently grow or shrink.
    #[test]
    fn apu_ports_mirror_every_four_bytes_across_2140_to_217f() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        for port in 0..4 {
            bus.apu_write_spc_port_for_test(port, 0xD0 | port as u8);
        }
        for addr in 0x2140..=0x217Fu32 {
            assert_eq!(
                bus.read(addr),
                0xD0 | (addr & 3) as u8,
                "${addr:04X} must mirror APU port {}",
                addr & 3
            );
        }

        // The upper boundary is deliberately NOT asserted here. `$2180` is an
        // earlier arm of the same `match`, so it wins whatever this range says
        // and any check on it would be vacuous. What actually pins the top of
        // the mirror is `cpu_read_of_wmadd_returns_open_bus` and
        // `gpdma_b_to_a_reads_wmadd_as_open_bus` (#3113): widening this arm to
        // `0x2140..=0x2183` fails exactly those two and nothing else, verified
        // by mutation while writing this test.

        for (addr, port) in [(0x00_2144u32, 0usize), (0x00_217Fu32, 3usize)] {
            bus.write(addr, 0xA0 | port as u8);
            assert_eq!(
                bus.apu_read_spc_port_for_test(port),
                0xA0 | port as u8,
                "a write to ${addr:06X} must reach APU port {port}"
            );
        }
    }

    /// The DMA B-bus path decodes the port range independently of the CPU one
    /// (`dma_write_b_bus` matches on the bare B-bus address), so it needs its
    /// own vector -- a fix applied only to `read_mmio`/`write_mmio` would leave
    /// a DMA to `$217F` writing nowhere.
    #[test]
    fn dma_b_bus_reaches_the_apu_port_mirrors_too() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        bus.dma_write_b_bus(0x7F, 0x3C);
        assert_eq!(bus.apu_read_spc_port_for_test(3), 0x3C);

        bus.apu_write_spc_port_for_test(2, 0xC3);
        assert_eq!(bus.dma_read_b_bus(0x7E, 0x21), 0xC3);
    }

    #[test]
    fn custom_spc_ipl_path_overrides_embedded_ipl() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("ipl.bin");
        std::fs::write(&path, [0xEAu8; 64]).expect("write custom ipl");

        let mut bus = SnesSystemBus::new_with_options(
            lorom_test_cart(),
            &SnesBusOptions {
                spc_ipl_path: Some(path.to_str().expect("utf8 path").to_string()),
                ..SnesBusOptions::default()
            },
        );
        assert_eq!(bus.apu_read_spc_memory_for_test(0xFFC0), 0xEA);
    }

    #[test]
    fn mdmaen_runs_dma_synchronously_and_updates_channel_registers() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E0100, 0x3A);
        write_dma_channel(&mut bus, 0, 0x00, 0x00, 0x7E0100, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(bus.take_b_bus_writes(), vec![(0x00, 0x3A)]);

        // DAS reaches zero and A1T advances by the transfer byte count, from
        // $0100 to $0101. (The old $0201 expectation belonged to a second,
        // B->A readback transfer that stood in for a B-bus write log; B->A
        // register bookkeeping is now asserted by
        // `gpdma_b_to_a_reads_wmdata_live_and_advances_wmadd`.)
        assert_eq!(bus.read(0x004305), 0x00);
        assert_eq!(bus.read(0x004306), 0x00);
        assert_eq!(bus.read(0x004302), 0x01);
        assert_eq!(bus.read(0x004303), 0x01);
    }

    /// A DMA into WMDATA goes through the same auto-incrementing WRAM port a
    /// direct CPU store does.
    ///
    /// The A-bus source is cartridge SRAM, not WRAM: WRAM on both sides is a
    /// transfer hardware refuses (#3111, see
    /// `dma::tests::gpdma_wram_to_wmdata_transfers_nothing_but_pays_the_full_slot`).
    /// This vector used to source from `$7E0100` and so asserted that an
    /// impossible transfer worked; only the source address changed, the port
    /// behaviour it pins is the same.
    #[test]
    fn dma_a_to_b_wmdata_writes_wram_and_advances_wmadd() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        // Point WMDATA's auto-increment pointer at $000123.
        bus.write(0x002181, 0x23);
        bus.write(0x002182, 0x01);
        bus.write(0x002183, 0x00);
        // A sentinel at $000124, the position WMADD must land on after the
        // transfer advances it by one. Read back through $2180 below --
        // WMADDL/M ($2181/$2182) are write-only on hardware (#3113), so
        // asserting on them would lean on a NESER-specific readback, the
        // same reasoning as `gpdma_b_to_a_reads_wmdata_live_and_advances_wmadd`.
        bus.write(0x7E0124, 0x99);

        bus.write(0x700100, 0x42);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x700100, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        // The byte must land at $000123 (via WRAM, not silently dropped).
        assert_eq!(bus.read(0x7E0123), 0x42);
        // wmadd must have advanced by 1, just like a direct CPU write to $2180
        // would: the next WMDATA read returns the sentinel seeded at $000124.
        assert_eq!(
            bus.read(0x002180),
            0x99,
            "the DMA write advanced WMADD by one, just like a direct CPU write to $2180 would"
        );
    }

    /// WMADDL/M/H ($2181/$2182/$2183) are write-only on hardware (fullsnes
    /// "SNES Memory Work RAM Access": all three carry the "(W)" marking) --
    /// a CPU read must return open bus (MDR), not the stored pointer.
    /// Confirmed against Mesen2 (`RegisterHandlerB::Read` has no case for
    /// these addresses, falling through to `SnesPpu::Read`'s default ->
    /// `GetOpenBus()`) and ares (`CPU::readCPU` has no case either,
    /// returning its `data` open-bus parameter unchanged). See issue #3113.
    #[test]
    fn cpu_read_of_wmadd_returns_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // Point WMADD somewhere so a buggy readback would be observably wrong.
        bus.write(0x002181, 0x23);
        bus.write(0x002182, 0x01);
        bus.write(0x002183, 0x00);

        for (addr, mdr_value, name) in [
            (0x002181, 0x9A, "WMADDL"),
            (0x002182, 0x9B, "WMADDM"),
            (0x002183, 0x9C, "WMADDH"),
        ] {
            prime_mdr(&mut bus, mdr_value);
            assert_eq!(
                bus.read(addr),
                mdr_value,
                "{} is write-only; a CPU read must return open bus",
                name
            );
        }
    }

    #[test]
    fn dma_a_to_b_to_cgram_updates_backdrop_color_visible_output() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x002100, 0x0F); // visible output
        bus.write(0x002121, 0x00); // CGADD = color 0
        bus.write(0x7E0190, 0x1F); // BGR555 low byte (red)
        bus.write(0x7E0191, 0x00); // high byte
        write_dma_channel(&mut bus, 0, 0x00, 0x22, 0x7E0190, 2);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        tick_one_ppu_frame(&mut bus);

        let rgb = bus.ppu_screen_snapshot();
        assert_eq!(&rgb[0..3], &[255, 0, 0]);
    }

    #[test]
    fn mdmaen_executes_channels_in_priority_order_and_accounts_cycles() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E0100, 0x11);
        bus.write(0x7E0200, 0x22);
        write_dma_channel(&mut bus, 0, 0x00, 0x10, 0x7E0100, 1);
        write_dma_channel(&mut bus, 1, 0x00, 0x10, 0x7E0200, 1);

        let ticks_before = bus.ticks.get();
        bus.write(0x00420B, 0x03);
        run_pending_gpdma(&mut bus);
        let ticks_after = bus.ticks.get();

        // Channel 1 must run after channel 0.
        assert_eq!(
            bus.take_b_bus_writes(),
            vec![(0x10, 0x11), (0x10, 0x22)],
            "channels drive the B-bus in ascending order"
        );

        // Hardware envelope (#3021): 8 start pad (clock 8-aligned) + 8 overhead
        // + per channel (8 + 8/byte) + 8 end pad (counter 8-aligned).
        assert_eq!(ticks_after - ticks_before, 8 + 8 + 2 * 8 + 2 * 8 + 8);
    }

    #[test]
    fn general_purpose_dma_advances_the_ppu_during_the_transfer() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // 1024 bytes at 8 master clocks each (plus 16 + 8 overhead) is 8216 clocks,
        // about 6 scanlines: the PPU must keep running while DMA owns the bus, so
        // that writes land at the scan position they really occur at (hardware
        // keeps rendering during DMA; Mesen2 `SnesDmaController` advances the
        // master clock per transferred byte). See #2944.
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x7E0100, 1024);
        let scanline_before = bus.ppu.borrow().position().scanline;
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        let scanline_after = bus.ppu.borrow().position().scanline;

        assert_eq!(scanline_before, 0);
        assert!(
            (5..=7).contains(&scanline_after),
            "PPU should advance ~6 scanlines during a 1KB DMA, got scanline {scanline_after}"
        );
    }

    #[test]
    fn dma_modes_5_6_7_alias_modes_1_2_3() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // mode 5 should alias mode 1 (p, p+1)
        bus.write(0x7E1000, 0xA1);
        bus.write(0x7E1001, 0xB2);
        write_dma_channel(&mut bus, 0, 0x05, 0x20, 0x7E1000, 2);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        assert_eq!(bus.take_b_bus_writes(), vec![(0x20, 0xA1), (0x21, 0xB2)]);

        // mode 6 should alias mode 2 (p, p)
        bus.write(0x7E1200, 0xC3);
        bus.write(0x7E1201, 0xD4);
        write_dma_channel(&mut bus, 0, 0x06, 0x24, 0x7E1200, 2);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        assert_eq!(bus.take_b_bus_writes(), vec![(0x24, 0xC3), (0x24, 0xD4)]);

        // mode 7 should alias mode 3 (p, p, p+1, p+1)
        bus.write(0x7E1400, 0x10);
        bus.write(0x7E1401, 0x20);
        bus.write(0x7E1402, 0x30);
        bus.write(0x7E1403, 0x40);
        write_dma_channel(&mut bus, 0, 0x07, 0x28, 0x7E1400, 4);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        assert_eq!(
            bus.take_b_bus_writes(),
            vec![(0x28, 0x10), (0x28, 0x20), (0x29, 0x30), (0x29, 0x40)]
        );
    }

    #[test]
    fn slhv_read_returns_open_bus_instead_of_a_fixed_zero() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // Prime MDR with a nonzero value; SLHV ($2137) doesn't drive the data bus, so reading
        // it must retain this value rather than clobbering it with a fixed 0.
        bus.write(0x7E1500, 0x9A);
        assert_eq!(bus.read(0x7E1500), 0x9A);

        assert_eq!(bus.read(0x002137), 0x9A);
        // The retained open-bus value carries over to the next open-bus-style read too.
        assert_eq!(bus.read(0x002137), 0x9A);
    }

    /// Primes the CPU open bus (MDR) with `value` via a WRAM write + read-back.
    fn prime_mdr(bus: &mut SnesSystemBus, value: u8) {
        bus.write(0x7E1500, value);
        assert_eq!(bus.read(0x7E1500), value);
    }

    // Per fullsnes "Unused bits (in Ports with less than 8 used bits)":
    //   4210h 70h RDNMI  Bit6-4 are open bus
    //   4211h 7Fh TIMEUP Bit6-0 are open bus
    //   4212h 3Eh HVBJOY Bit5-1 are open bus
    // PeterLemon's WaitNMI macro (`bit.w $4210` / `bpl`) depends on this: the
    // operand high byte $42 is the last fetch before the data read, so bit 6
    // reads 1 and BIT leaves V=1 (exercised by CPUPHL.sfc, issue #2975).

    #[test]
    fn rdnmi_bits_6_to_4_read_cpu_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        prime_mdr(&mut bus, 0xFF);
        assert_eq!(
            bus.read(0x004210) & 0x7F,
            0x70 | crate::snes::ppu::CPU_VERSION
        );

        prime_mdr(&mut bus, 0x00);
        assert_eq!(bus.read(0x004210) & 0x7F, crate::snes::ppu::CPU_VERSION);
    }

    #[test]
    fn timeup_bits_6_to_0_read_cpu_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        prime_mdr(&mut bus, 0xFF);
        assert_eq!(bus.read(0x004211) & 0x7F, 0x7F);

        prime_mdr(&mut bus, 0x00);
        assert_eq!(bus.read(0x004211) & 0x7F, 0x00);
    }

    #[test]
    fn hvbjoy_bits_5_to_1_read_cpu_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        prime_mdr(&mut bus, 0xFF);
        assert_eq!(bus.read(0x004212) & 0x3E, 0x3E);

        prime_mdr(&mut bus, 0x00);
        assert_eq!(bus.read(0x004212) & 0x3E, 0x00);
    }

    /// #3061: a B->A transfer reads the live B-bus register, so `$2180` returns
    /// the WRAM byte WMADD points at and advances WMADD -- exactly as a CPU load
    /// from `$2180` would.
    ///
    /// The destination is cartridge SRAM, not WRAM: fullsnes "DMA Notes" says
    /// WRAM-to-WRAM DMA isn't possible in either direction, so `$2180` -> WRAM
    /// is not a transfer hardware performs. NESER models that since #3111
    /// (`dma::tests::gpdma_wmdata_to_wram_writes_the_invalid_byte_without_reading_the_b_bus`),
    /// so this vector stays on the legal side deliberately -- a WRAM
    /// destination here would assert a refused transfer instead of the live
    /// B-bus read it exists to pin.
    #[test]
    fn gpdma_b_to_a_reads_wmdata_live_and_advances_wmadd() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        for (i, byte) in [0x11u8, 0x22, 0x33, 0x44].iter().enumerate() {
            bus.write(0x7E0500 + i as u32, *byte);
        }
        // A fifth byte, read back through $2180 afterwards to prove where
        // WMADD ended up. (Reading $2181/$2182 would be simpler but those are
        // write-only on hardware, so asserting on them would lean on a
        // NESER-specific readback.)
        bus.write(0x7E0504, 0x99);
        // WMADD -> $000500, so WMDATA reads walk the seeded region.
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x05);
        bus.write(0x002183, 0x00);

        // DMAP $80: B->A, increment, mode 0. Destination is the LoROM SRAM window.
        write_dma_channel(&mut bus, 0, 0x80, 0x80, 0x70_0000, 4);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(
            [
                bus.read(0x70_0000),
                bus.read(0x70_0001),
                bus.read(0x70_0002),
                bus.read(0x70_0003),
            ],
            [0x11, 0x22, 0x33, 0x44],
            "the live WMDATA port drives the transfer"
        );
        // Four reads advanced WMADD from $000500 to $000504, so the next
        // WMDATA read returns the byte seeded there.
        assert_eq!(
            bus.read(0x002180),
            0x99,
            "each B->A read advanced WMADD by one"
        );
        // A B->A channel keeps the same register bookkeeping as A->B: DAS
        // drains to zero and A1T advances by the byte count.
        assert_eq!(bus.read(0x004305), 0x00);
        assert_eq!(bus.read(0x004306), 0x00);
        assert_eq!(bus.read(0x004302), 0x04);
        assert_eq!(bus.read(0x004303), 0x00);
    }

    /// A write-only PPU register has no read driver, so a B->A transfer of it
    /// copies open bus -- the byte the DMA itself last drove -- not the value a
    /// previous A->B transfer sent to that port. ares reads
    /// `bus.read(0x2100 | address, cpu.r.mdr)`; Mesen2's `SnesPpu::Read`
    /// returns `GetOpenBus()` for the same registers.
    #[test]
    fn gpdma_b_to_a_reads_a_write_only_port_as_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // Send a byte A->B to $2130 (CGWSEL, write-only) first: a controller
        // serving B->A from a shadow of past A->B writes would return this.
        bus.write(0x7E0100, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x30, 0x7E0100, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        let _ = bus.take_b_bus_writes();

        // MDR seeds the transfer's open bus (writes don't drive it, so this
        // read is the last thing on the bus before $420B arms the channel).
        prime_mdr(&mut bus, 0x9A);
        write_dma_channel(&mut bus, 0, 0x80, 0x30, 0x7E0200, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(
            bus.read(0x7E0200),
            0x9A,
            "an unreadable B-bus port drives open bus, not the last A->B byte"
        );
    }

    /// WMADDL/M/H ($2181/$2182/$2183) are write-only on hardware (fullsnes
    /// "SNES Memory Work RAM Access": all three carry the "(W)" marking), so
    /// a B->A transfer of any of them must copy open bus -- the byte the DMA
    /// itself last drove -- not the stored WMADD pointer. Confirmed against
    /// Mesen2 (`RegisterHandlerB::Read` has no case for these addresses,
    /// falling through to `SnesPpu::Read`'s default -> `GetOpenBus()`) and
    /// ares (`CPU::readCPU` has no case either, returning its `data`
    /// open-bus parameter unchanged). See issue #3113.
    #[test]
    fn gpdma_b_to_a_reads_wmadd_as_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // Point WMADD somewhere so a buggy readback would be observably wrong.
        bus.write(0x002181, 0x23);
        bus.write(0x002182, 0x01);
        bus.write(0x002183, 0x00);

        // Each register is transferred separately: unlike WMDATA's mode-4
        // sibling in `gpdma_b_to_a_threads_its_own_open_bus_through_the_burst`,
        // WMADDL/M/H don't need to be adjacent for this vector.
        let mut results = [0u8; 3];
        for (i, (mdr_value, b_addr, a_addr)) in [
            (0x9A, 0x81, 0x7E0300),
            (0x9B, 0x82, 0x7E0301),
            (0x9C, 0x83, 0x7E0302),
        ]
        .iter()
        .enumerate()
        {
            prime_mdr(&mut bus, *mdr_value);
            write_dma_channel(&mut bus, 0, 0x80, *b_addr, *a_addr, 1);
            bus.write(0x00420B, 0x01);
            run_pending_gpdma(&mut bus);
            results[i] = bus.read(*a_addr);
        }

        assert_eq!(
            results,
            [0x9A, 0x9B, 0x9C],
            "WMADDL/M/H are write-only; a B->A read must copy open bus, not the stored pointer"
        );
    }

    /// The DMA's open bus is threaded *through* the burst: each byte read
    /// updates it, so a port that returns open bus yields the byte the DMA
    /// itself drove one slot earlier -- not whatever the CPU left in MDR
    /// before the transfer. ares does the same by assigning `cpu.r.mdr` on
    /// every B-bus read and passing it back in as the next read's fallback.
    ///
    /// `$2137` (SLHV) is the discriminating port: it latches H/V and returns
    /// open bus rather than a value of its own. A mode-4 transfer from `$34`
    /// reads MPYL/MPYM/MPYH and then SLHV, so the fourth byte must equal the
    /// third (MPYH) rather than the primed MDR.
    #[test]
    fn gpdma_b_to_a_threads_its_own_open_bus_through_the_burst() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // M7A = $1234, M7B high byte = $56 -> product $1234 * $56 = $061D78,
        // so MPYL/MPYM/MPYH ($2134/$2135/$2136) read $78/$1D/$06.
        bus.write(0x00211B, 0x34);
        bus.write(0x00211B, 0x12);
        bus.write(0x00211C, 0x00);
        bus.write(0x00211C, 0x56);

        // A value the DMA must NOT still be carrying by its fourth byte.
        prime_mdr(&mut bus, 0xA5);

        // DMAP $84: B->A, increment, mode 4 (four registers) -> $34/$35/$36/$37.
        write_dma_channel(&mut bus, 0, 0x84, 0x34, 0x7E0400, 4);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(
            [
                bus.read(0x7E0400),
                bus.read(0x7E0401),
                bus.read(0x7E0402),
                bus.read(0x7E0403),
            ],
            [0x78, 0x1D, 0x06, 0x06],
            "SLHV returns the byte the DMA drove one slot earlier, not the primed MDR"
        );
    }

    /// The read side effects come with the read: under VMAIN bit 7 (increment
    /// after the high byte) `$2139` returns the prefetch latch's low byte,
    /// while `$213A` returns the high byte, reloads the latch from the
    /// *pre-increment* address and only then advances VMADD. fullsnes
    /// "Increment/Prefetch in detail" -- so the first word after setting
    /// `$2116`/`$2117` is received twice, and a mode-1 B->A transfer of 6
    /// bytes yields word0, word0, word1.
    ///
    /// That doubled word is the discriminating detail: no shadow of past A->B
    /// writes can produce it.
    #[test]
    fn gpdma_b_to_a_reads_vram_through_the_read_port_with_prefetch_side_effects() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x002100, 0x80); // forced blank: CPU VRAM access allowed
        bus.write(0x002115, 0x80); // VMAIN: increment after the high byte
        bus.write(0x002116, 0x00);
        bus.write(0x002117, 0x00);
        for (i, byte) in [0x11u8, 0x22, 0x33, 0x44].iter().enumerate() {
            bus.write(0x002118 + u32::from(i as u8 & 1), *byte);
        }
        // Rewind VMADD; writing $2117 reloads the prefetch latch from it.
        bus.write(0x002116, 0x00);
        bus.write(0x002117, 0x00);

        // DMAP $81: B->A, increment, mode 1 -> reads $2139 then $213A per word.
        write_dma_channel(&mut bus, 0, 0x81, 0x39, 0x7E0300, 6);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(
            [
                bus.read(0x7E0300),
                bus.read(0x7E0301),
                bus.read(0x7E0302),
                bus.read(0x7E0303),
                bus.read(0x7E0304),
                bus.read(0x7E0305),
            ],
            [0x11, 0x22, 0x11, 0x22, 0x33, 0x44],
            "the VRAM read port's prefetch/increment side effects drive the transfer"
        );
    }

    #[test]
    fn dma_a_bus_mmio_regions_are_treated_as_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // Prime MDR with a value that differs from DMA register file contents.
        bus.write(0x7E0010, 0x9A);
        assert_eq!(bus.read(0x7E0010), 0x9A);
        bus.write(0x004300, 0x55);

        // A-bus source points to excluded MMIO space ($4300); DMA must read open bus (MDR=0x9A).
        write_dma_channel(&mut bus, 0, 0x00, 0x30, 0x004300, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(bus.take_b_bus_writes(), vec![(0x30, 0x9A)]);
    }

    #[test]
    fn dma_byte_count_zero_means_65536_bytes() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E1700, 0x6E);
        write_dma_channel(&mut bus, 0, 0x08, 0x38, 0x7E1700, 0x0000); // fixed A-bus step
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(bus.read(0x004305), 0x00);
        assert_eq!(bus.read(0x004306), 0x00);
        // Fixed addressing keeps A1T unchanged after a 65536-byte transfer.
        assert_eq!(bus.read(0x004302), 0x00);
        assert_eq!(bus.read(0x004303), 0x17);
    }

    #[test]
    fn dma_updates_mdr_with_last_transferred_byte() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x7E1800, 0x5C);
        write_dma_channel(&mut bus, 0, 0x00, 0x40, 0x7E1800, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        // Unmapped read returns MDR; after DMA it should be the last transferred byte.
        assert_eq!(bus.read(0x002200), 0x5C);
    }

    #[test]
    fn hdmaen_register_latches_written_value() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x00420C, 0x81);
        assert_eq!(bus.read(0x00420C), 0x81);
    }

    #[test]
    fn hdma_init_loads_a2a_and_line_counter_from_table() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x20, 0x7E2100);
        bus.write(0x7E2100, 0x02); // line descriptor (repeat clear, 2 lines)
        bus.write(0x7E2101, 0xAA); // first direct data byte
        bus.write(0x00420C, 0x01);

        bus.hdma_init();

        assert_eq!(bus.read(0x004308), 0x01); // table current ptr low advanced past descriptor
        assert_eq!(bus.read(0x004309), 0x21);
        assert_eq!(bus.read(0x00430A), 0x02);
    }

    #[test]
    fn tick_automatically_runs_hdma_init_and_transfer_without_manual_calls() {
        // Regression test for #2947: hdma_init/hdma_do_line were fully implemented
        // and unit-tested, but nothing in the real per-master-clock tick loop ever
        // called them, so HDMA never actually ran during emulation. This drives
        // the system purely through `tick()` (as real emulation does) and expects
        // the transfer to land without any manual hdma_init()/hdma_do_line() call.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        // Point WMDATA's auto-increment pointer at $000200.
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x02);
        bus.write(0x002183, 0x00);

        // HDMA channel 0: direct mode, A->B, targets WMDATA ($2180, B-bus offset 0x80).
        // The table lives in cartridge SRAM because a WRAM table feeding WMDATA
        // is a transfer hardware refuses (#3111).
        write_hdma_channel(&mut bus, 0, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0xFF); // repeat mode, plenty of lines
        bus.write(0x703001, 0x7A); // data byte
        bus.write(0x00420C, 0x01); // enable HDMA channel 0

        // Advance one full scanline purely via tick() -- past both the once-per-frame
        // HDMA init point and the once-per-scanline HDMA transfer point.
        let ticks_per_line = u32::from(DOTS_PER_SCANLINE) * MASTER_CYCLES_PER_DOT;
        for _ in 0..ticks_per_line {
            bus.tick();
        }

        assert_eq!(
            bus.read(0x7E0200),
            0x7A,
            "HDMA transfer should have run automatically via tick(), with no manual \
             hdma_init()/hdma_do_line() call"
        );
    }

    /// Tick the bus until the PPU's cumulative master clock reaches `target`.
    /// (One `tick()` normally advances 1 clock; the DRAM-refresh tick advances 41.)
    fn tick_until_master_clock(bus: &mut SnesSystemBus, target: u64) {
        while bus.ppu.borrow().total_master_clocks() < target {
            bus.tick();
        }
    }

    /// Run a just-armed general-purpose DMA immediately by simulating the two
    /// CPU cycle entries of the hardware start delay (unit tests drive the bus
    /// without a CPU, so the cycle hook never fires on its own).
    fn run_pending_gpdma(bus: &mut SnesSystemBus) {
        bus.gpdma_cycle_hook();
        bus.gpdma_cycle_hook();
    }

    #[test]
    fn gpdma_starts_one_cpu_cycle_after_the_mdmaen_write() {
        // Mesen2 _dmaStartDelay: the $420B write arms the transfer; it runs at
        // the start of the SECOND CPU cycle after the write (or, without a CPU
        // driving cycle hooks, at the +8-clock fallback).
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        // Source in cartridge SRAM: WRAM -> WMDATA is refused (#3111).
        bus.write(0x704000, 0x5A);
        bus.write(0x004300, 0x00);
        bus.write(0x004301, 0x80);
        bus.write(0x004302, 0x00);
        bus.write(0x004303, 0x40);
        bus.write(0x004304, 0x70);
        bus.write(0x004305, 0x01);
        bus.write(0x004306, 0x00);

        bus.write(0x00420B, 0x01);
        assert_eq!(bus.read(0x7E0200), 0x00, "nothing runs at the write");
        bus.gpdma_cycle_hook();
        assert_eq!(
            bus.read(0x7E0200),
            0x00,
            "first cycle entry only consumes the delay"
        );
        bus.gpdma_cycle_hook();
        assert_eq!(bus.read(0x7E0200), 0x5A, "runs at the second cycle entry");
    }

    #[test]
    fn hdma_line_between_the_mdmaen_write_and_the_burst_skips_the_sync_pads() {
        // nr-4cl: Mesen2 arms a channel's `DmaActive` on the `$420B` write itself, so an HDMA
        // line that falls due in the start-delay window sees `needSync = !HasActiveDmaChannel()`
        // false and pays neither SyncStartDma nor SyncEndDma -- only its 8-clock overhead
        // (`ProcessHdmaChannels`). TMNT Tournament Fighters writes `$420B` on the very clock
        // of the dot-276 trigger; the four extra pad clocks put its H-counter poll one
        // iteration off Mesen2 and the attract demo's RNG diverged from there.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        // HDMA channel 1 whose table ends at once: every line then charges only the
        // envelope, which is what this test measures.
        write_hdma_channel(&mut bus, 1, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x00);
        bus.write(0x00420C, 0x02);
        tick_until_master_clock(&mut bus, 1000); // frame init runs via the bus fallback
        bus.gpdma_cycle_hook(); // a CPU now owns the cycle boundaries

        tick_until_master_clock(&mut bus, 1104); // the scanline-0 line trigger arms
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        bus.gpdma_cycle_hook(); // consumes the start delay of both
        let before = bus.ppu.borrow().total_master_clocks();
        bus.gpdma_cycle_hook(); // HDMA has priority and runs first
        assert_eq!(
            bus.ppu.borrow().total_master_clocks() - before,
            8,
            "an HDMA line in front of an armed GPDMA charges only its overhead"
        );
        assert_eq!(bus.read(0x7E0200), 0x00, "the burst has not started yet");
        bus.gpdma_cycle_hook();
        assert_eq!(bus.read(0x7E0200), 0x5A, "the burst runs at the next cycle");
    }

    #[test]
    fn hdma_frame_init_between_the_mdmaen_write_and_the_burst_skips_the_sync_pads() {
        // nr-4cl, the frame-init half: Mesen2's `InitHdmaChannels` takes the same
        // `needSync = !HasActiveDmaChannel()` decision as the line transfer.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        // One enabled channel whose table ends at once: the init reads one byte.
        write_hdma_channel(&mut bus, 1, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x00);
        bus.write(0x00420C, 0x02);
        bus.gpdma_cycle_hook(); // a CPU owns the cycle boundaries; nothing is pending yet
        while bus.pending_hdma.is_none() {
            bus.tick(); // up to the scanline-0 frame-init trigger
        }
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        bus.gpdma_cycle_hook(); // consumes the start delay of both
        let before = bus.ppu.borrow().total_master_clocks();
        bus.gpdma_cycle_hook(); // the frame init runs first
        assert_eq!(
            bus.ppu.borrow().total_master_clocks() - before,
            8 + 8,
            "overhead plus one table read, and no sync pads, in front of an armed GPDMA"
        );
        assert_eq!(bus.read(0x7E0200), 0x00, "the burst has not started yet");
        bus.gpdma_cycle_hook();
        assert_eq!(bus.read(0x7E0200), 0x5A, "the burst runs at the next cycle");
    }

    /// Master clocks Mesen2 charges a GPDMA burst in which no channel is still armed:
    /// `SyncStartDma`'s pad to a multiple of 8, the 8-clock start overhead, and
    /// `SyncEndDma`'s pad, which rounds the alignment counter (pad + 8) up to a whole CPU
    /// cycle at `cpu_speed`. No per-channel overhead: `RunDma` returns at once for a channel
    /// whose `DmaActive` is clear.
    fn bare_gpdma_envelope(start_clock: u64, cpu_speed: u64) -> u64 {
        let pad_start = 8 - (start_clock & 7);
        let align = pad_start + 8;
        align + (cpu_speed - align % cpu_speed)
    }

    #[test]
    fn hdma_line_in_the_mdmaen_start_delay_cancels_its_own_channels_gpdma() {
        // nr-3qn: Mesen2's `$420B` write arms `DmaActive`, and `ProcessHdmaChannels` clears it
        // on every still-active HDMA channel. A channel set in both `$420C` and `$420B` whose
        // HDMA line runs in the start-delay window therefore transfers nothing when the burst
        // starts -- though the burst still pays its start/end envelope.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        // HDMA channel 0, live for one line: it writes 0x7A to WMDATA, then its table ends.
        write_hdma_channel(&mut bus, 0, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x01);
        bus.write(0x703001, 0x7A);
        bus.write(0x703002, 0x00);
        bus.write(0x00420C, 0x01);
        tick_until_master_clock(&mut bus, 1000); // frame init runs via the bus fallback
        bus.gpdma_cycle_hook(); // a CPU now owns the cycle boundaries

        tick_until_master_clock(&mut bus, 1104); // the scanline-0 line trigger arms
        // The SAME channel as a one-byte GPDMA of 0x5A to WMDATA. It shares BBAD with the
        // HDMA; A1T/DAS are not read by a direct HDMA line (its table pointer is $43x8/9).
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        bus.gpdma_cycle_hook(); // consumes the start delay of both
        bus.gpdma_cycle_hook(); // the HDMA line runs first, disarming channel 0
        assert_eq!(bus.read(0x7E0200), 0x7A, "the HDMA line ran");
        let before = bus.ppu.borrow().total_master_clocks();
        bus.gpdma_cycle_hook(); // the burst
        assert_eq!(
            bus.read(0x7E0201),
            0x00,
            "a channel disarmed by its own HDMA in the start delay must transfer nothing"
        );
        assert_eq!(bus.read(0x004305), 0x01, "its byte count is untouched");
        assert_eq!(
            bus.ppu.borrow().total_master_clocks() - before,
            bare_gpdma_envelope(before, u64::from(bus.cpu_speed)),
            "a burst with every channel cancelled still pays Mesen2's start/end envelope"
        );
    }

    #[test]
    fn hdma_line_in_the_mdmaen_start_delay_spares_a_channel_whose_table_has_ended() {
        // nr-3qn review: `ProcessHdmaChannels` skips a stopped channel (`IsHdmaChannelActive`)
        // BEFORE `ch.DmaActive = false`, so only a still-live HDMA channel cancels its GPDMA.
        // Channel 1 keeps the line running (Mesen2 arms no line with every channel stopped);
        // channel 0 is enabled in `$420C` but its table ended at the frame init.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 0, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x00);
        // Channel 1 targets $2100 (INIDISP), out of the way of the WMDATA assertion.
        write_hdma_channel(&mut bus, 1, 0x00, 0x00, 0x703100);
        bus.write(0x703100, 0x81); // repeat mode, one line
        bus.write(0x703101, 0x0F);
        bus.write(0x703102, 0x00);
        bus.write(0x00420C, 0x03);
        tick_until_master_clock(&mut bus, 1000);
        bus.gpdma_cycle_hook();

        tick_until_master_clock(&mut bus, 1104);
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        bus.gpdma_cycle_hook(); // the start delay
        bus.gpdma_cycle_hook(); // the HDMA line
        bus.gpdma_cycle_hook(); // the burst
        assert_eq!(
            bus.read(0x7E0200),
            0x5A,
            "a stopped HDMA channel's line must not cancel the GPDMA on that channel"
        );
    }

    #[test]
    fn hdma_frame_init_in_the_mdmaen_start_delay_cancels_its_own_channels_gpdma() {
        // nr-3qn, the frame-init half: `InitHdmaChannels` clears `DmaActive` on every
        // HDMA-enabled channel too.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 0, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x00);
        bus.write(0x00420C, 0x01);
        bus.gpdma_cycle_hook(); // a CPU owns the cycle boundaries; nothing is pending yet
        while bus.pending_hdma.is_none() {
            bus.tick(); // up to the scanline-0 frame-init trigger
        }
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        bus.gpdma_cycle_hook(); // consumes the start delay of both
        bus.gpdma_cycle_hook(); // the frame init runs first, disarming channel 0
        let before = bus.ppu.borrow().total_master_clocks();
        bus.gpdma_cycle_hook(); // the burst
        assert_eq!(
            bus.read(0x7E0200),
            0x00,
            "the cancelled channel transfers nothing"
        );
        assert_eq!(bus.read(0x004305), 0x01, "its byte count is untouched");
        assert_eq!(
            bus.ppu.borrow().total_master_clocks() - before,
            bare_gpdma_envelope(before, u64::from(bus.cpu_speed)),
            "a burst with every channel cancelled still pays Mesen2's start/end envelope"
        );
    }

    #[test]
    fn a_save_state_taken_in_the_mdmaen_start_delay_keeps_the_channel_armed() {
        // nr-3qn: the channels are armed at the `$420B` write, so a state saved between the
        // write and the burst must carry that, or the restored burst would transfer nothing.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        arm_one_byte_gpdma(&mut bus);
        bus.gpdma_cycle_hook(); // the start delay
        let saved = bus.capture_state();

        let mut restored = SnesSystemBus::new(lorom_cart_with_sram());
        restored.restore_state(&saved).expect("restore");
        restored.gpdma_cycle_hook();
        assert_eq!(
            restored.read(0x7E0200),
            0x5A,
            "the restored burst still runs"
        );
    }

    #[test]
    fn a_save_state_from_before_the_armed_mask_was_saved_keeps_a_pending_burst_armed() {
        // States written before nr-3qn carry `pending_gpdma` but no armed mask; the pending
        // burst's MDMAEN is the mask it was armed with.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        arm_one_byte_gpdma(&mut bus);
        bus.gpdma_cycle_hook(); // the start delay
        let mut saved = bus.capture_state();
        saved.dma.dma_active_mask = None;

        let mut restored = SnesSystemBus::new(lorom_cart_with_sram());
        restored.restore_state(&saved).expect("restore");
        restored.gpdma_cycle_hook();
        assert_eq!(
            restored.read(0x7E0200),
            0x5A,
            "the restored burst still runs"
        );
    }

    /// Arms a one-byte GPDMA from cartridge SRAM `$704000` to WMDATA;
    /// `bus.read(0x7E0200)` becomes `0x5A` once it has actually run. Callers
    /// must build the bus with [`lorom_cart_with_sram`] -- a WRAM source would
    /// make this a transfer hardware refuses (#3111).
    fn arm_one_byte_gpdma(bus: &mut SnesSystemBus) {
        set_wmadd_200(bus);
        bus.write(0x704000, 0x5A);
        write_dma_channel(bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);
    }

    /// `gpdma_cycle_hook`'s HDMA branch had no unit coverage at all: deleting it left every
    /// bus test green, and only integration goldens caught it. Pin it here.
    ///
    /// The tick below stops SHORT of the clock fallback's own trigger+16 deadline, so the
    /// transfer can only have come from the hook. Ticking past it instead makes the fallback
    /// run the transfer and the test passes regardless of what the hook does -- which is how
    /// the first version of this test managed to be vacuous.
    ///
    /// #3074: the hook now also REPORTS the transfer, which the CPU turns into Mesen2's
    /// one-cycle `IrqLock`; that contract is pinned by
    /// `the_cycle_hook_reports_a_transfer_for_both_dma_kinds`.
    #[test]
    fn an_armed_hdma_transfer_runs_from_the_cycle_hook() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        // One direct mode-0 channel writing a single byte per line through WMDATA ($2180),
        // so the transfer's effect is readable back out of WRAM. The table sits
        // in cartridge SRAM: a WRAM table into WMDATA is refused (#3111).
        bus.write(0x705000, 0x01); // one line, no repeat
        bus.write(0x705001, 0x3C); // the transferred byte
        bus.write(0x705002, 0x00); // terminator
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x705000, 0);
        bus.write(0x00420C, 0x01); // HDMAEN
        bus.hdma_init();

        assert_eq!(bus.read(0x7E0200), 0x00, "nothing transferred yet");

        tick_until_master_clock(&mut bus, u64::from(HDMA_TRANSFER_POSITION) + 4);
        assert_eq!(
            bus.read(0x7E0200),
            0x00,
            "the trigger only ARMS the transfer"
        );

        bus.gpdma_cycle_hook();
        bus.gpdma_cycle_hook();
        assert_eq!(
            bus.read(0x7E0200),
            0x3C,
            "the cycle hook's HDMA branch is what actually performs the transfer"
        );
    }

    /// #3074: the cycle hook reports whether it ran a transfer, which the CPU turns into
    /// Mesen2's one-cycle `IrqLock`. Both DMA kinds must report it -- `ProcessHdmaChannels`
    /// and `InitHdmaChannels` return true just as the general-purpose branch does, so an HDMA
    /// burst locks interrupt recognition for its cycle too. NESER previously reported nothing
    /// for HDMA at all, so HDMA suppressed no interrupts.
    #[test]
    fn the_cycle_hook_reports_a_transfer_for_both_dma_kinds() {
        // General-purpose.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        arm_one_byte_gpdma(&mut bus);
        assert!(
            !bus.gpdma_cycle_hook(),
            "the start-delay cycle runs no transfer, so it must not lock"
        );
        assert!(
            bus.gpdma_cycle_hook(),
            "the cycle that runs the general-purpose transfer locks"
        );
        assert!(
            !bus.gpdma_cycle_hook(),
            "with nothing left armed the lock is not asserted again"
        );

        // HDMA: same contract, and the reason NESER's model was previously half of Mesen2's.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        bus.write(0x705000, 0x01);
        bus.write(0x705001, 0x3C);
        bus.write(0x705002, 0x00);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x705000, 0);
        bus.write(0x00420C, 0x01);
        bus.hdma_init();
        bus.gpdma_cycle_hook(); // latch CPU ownership so the clock fallback stands down
        tick_until_master_clock(&mut bus, u64::from(HDMA_TRANSFER_POSITION) + 4);
        assert!(
            !bus.gpdma_cycle_hook(),
            "the armed HDMA's delay cycle runs no transfer"
        );
        assert!(
            bus.gpdma_cycle_hook(),
            "the cycle that runs the HDMA transfer locks, as in Mesen2"
        );
        assert_eq!(bus.read(0x7E0200), 0x3C, "and the transfer really happened");
    }

    /// #3074/#3080 review: the frame-init HDMA slot is armed unconditionally (matching
    /// Mesen2's `BeginHdmaInit`), but a run with HDMAEN == 0 does no work at all --
    /// `DmaController::hdma_init` returns immediately. Mesen2 reports that as NO lock:
    /// `InitHdmaChannels` and `ProcessHdmaChannels` both `return false` when
    /// `!_state.HdmaChannels`. Reporting a lock there gives every ROM one spurious
    /// interrupt-lock cycle per frame, including ROMs that never touch HDMA.
    #[test]
    fn an_hdma_run_with_no_channels_enabled_reports_no_lock() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        assert_eq!(bus.read(0x00420C), 0x00, "HDMAEN starts clear");

        // Drive to the once-per-frame init trigger with a CPU owning the cycle boundaries,
        // then run the armed slot from the hook.
        bus.gpdma_cycle_hook();
        let mut locked_with_no_channels = false;
        for _ in 0..2_000 {
            bus.tick();
            if bus.pending_hdma.is_some() {
                // Consume the two-cycle arming delay, then the run itself.
                bus.gpdma_cycle_hook();
                locked_with_no_channels |= bus.gpdma_cycle_hook();
                break;
            }
        }
        assert!(
            !locked_with_no_channels,
            "an HDMA slot that transfers nothing must not lock interrupt recognition"
        );
    }

    /// #3074: the clock fallback exists only for callers that never drive `gpdma_cycle_hook`.
    /// It must not preempt a CPU that does.
    ///
    /// Its deadline is `arming + 8` and it is evaluated after every master clock, so with a
    /// real CPU it used to run the transfer on the last tick of the start-delay cycle whenever
    /// that cycle was 8 or 12 clocks -- the common case, since `STA $420B` is normally followed
    /// by a SlowROM opcode fetch. Mesen2 has no such path at all: `ProcessPendingTransfers`
    /// runs only from `ProcessCpuCycle`. Running a cycle early puts the transfer in the wrong
    /// CPU cycle, which is what the interrupt lock keys off.
    #[test]
    fn an_armed_gpdma_waits_for_the_cycle_hook_when_a_cpu_is_driving() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        arm_one_byte_gpdma(&mut bus);

        // A CPU is driving: this is the start-delay cycle's hook entry.
        bus.gpdma_cycle_hook();
        assert_eq!(bus.read(0x7E0200), 0x00, "the delay cycle must not run it");

        // Burn well past the +8 fallback deadline, as an 8- or 12-clock access would.
        for _ in 0..16 {
            bus.tick();
        }
        assert_eq!(
            bus.read(0x7E0200),
            0x00,
            "the fallback must not preempt a CPU-driven hook, however long the cycle is"
        );

        bus.gpdma_cycle_hook();
        assert_eq!(bus.read(0x7E0200), 0x5A, "it runs at the next hook entry");
    }

    /// The converse: the fallback still has to run a transfer for a caller that never drives
    /// the hook, or bus-only harnesses would leave transfers armed forever.
    #[test]
    fn an_armed_gpdma_still_runs_from_the_fallback_without_a_cpu() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        arm_one_byte_gpdma(&mut bus);

        for _ in 0..16 {
            bus.tick();
        }
        assert_eq!(
            bus.read(0x7E0200),
            0x5A,
            "with nothing driving the hook the fallback must still run it"
        );
    }

    #[test]
    fn gpdma_start_pad_aligns_to_eight_master_clocks() {
        // SyncStartDma: the envelope pads 1-8 clocks so the transfer starts on
        // a multiple of 8 master clocks since reset -- the charged total varies
        // with the start alignment.
        let mut totals = Vec::new();
        for skew in [0u64, 3] {
            let mut bus = SnesSystemBus::new(lorom_test_cart());
            set_wmadd_200(&mut bus);
            bus.write(0x7E4000, 0x5A);
            bus.write(0x004300, 0x00);
            bus.write(0x004301, 0x80);
            bus.write(0x004302, 0x00);
            bus.write(0x004303, 0x40);
            bus.write(0x004304, 0x7E);
            bus.write(0x004305, 0x01);
            bus.write(0x004306, 0x00);
            tick_until_master_clock(&mut bus, skew);
            let before = bus.ppu.borrow().total_master_clocks();
            bus.write(0x00420B, 0x01);
            run_pending_gpdma(&mut bus);
            totals.push(bus.ppu.borrow().total_master_clocks() - before);
        }
        // Aligned start (clock 0): pad 8 + 8 + 8 + 8 + pad_end 8 = 40.
        // Skewed start (clock 3): pad 5 + 8 + 8 + 8 + pad_end (8 - 29 % 8) = 32.
        assert_eq!(
            totals,
            vec![40, 32],
            "charged total tracks the start alignment"
        );
    }

    #[test]
    fn general_purpose_dma_pays_the_dram_refresh_stall() {
        // Mesen2 clocks DMA through SnesMemoryManager::Exec(), which processes the
        // DRAM-refresh event mid-transfer: a transfer crossing the once-per-line
        // refresh trigger takes 40 extra master clocks (#2985). With the #3021
        // hardware start envelope, a 100-byte DMA started at master clock 0
        // costs: 8 (SyncStartDma pad, clock already 8-aligned) + 8 (overhead) +
        // 8 (channel) + 100*8 (bytes) + 8 (SyncEndDma pad, counter 8-aligned) +
        // 40 (refresh) = 872.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        for i in 0..100u32 {
            bus.write(0x704000 + i, (i & 0xFF) as u8);
        }
        bus.write(0x004300, 0x00); // A->B, mode 0
        bus.write(0x004301, 0x80); // -> WMDATA $2180
        bus.write(0x004302, 0x00); // A addr $704000 (cartridge SRAM: WRAM -> WMDATA is refused, #3111)
        bus.write(0x004303, 0x40);
        bus.write(0x004304, 0x70);
        bus.write(0x004305, 100); // count
        bus.write(0x004306, 0x00);

        let before = bus.ppu.borrow().total_master_clocks();
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);
        let consumed = bus.ppu.borrow().total_master_clocks() - before;

        assert_eq!(
            consumed, 872,
            "a 100-byte DMA crossing one refresh trigger pays the 40-clock stall"
        );
        assert_eq!(bus.read(0x7E0200), 0x00, "transferred bytes landed");
        assert_eq!(bus.read(0x7E0263), 0x63, "all 100 bytes landed");
    }

    /// Point WMDATA's auto-increment pointer at $000200.
    fn set_wmadd_200(bus: &mut SnesSystemBus) {
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x02);
        bus.write(0x002183, 0x00);
    }

    #[test]
    fn hdma_b_bus_write_is_not_applied_at_the_trigger_clock() {
        // Hardware/Mesen2: the PPU trigger at clock 1104 only ARMS the line
        // transfer (BeginHdmaTransfer also sets the one-cycle start delay); it
        // runs at the start of the SECOND CPU cycle after the trigger
        // (bus-only tests rely on the +16-clock fallback, so at clock 1120)
        // and the first B-bus write lands mid-burst at clock 1144
        // (SyncStartDma pad 8 + overhead 8 + 8-clock byte slot with the write
        // at its end).
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 0, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x01); // 1 line
        bus.write(0x703001, 0x7A); // data byte
        bus.write(0x703002, 0x00); // terminator
        bus.write(0x00420C, 0x01);

        tick_until_master_clock(&mut bus, 1105);
        assert_eq!(
            bus.read(0x7E0200),
            0x00,
            "the write must not land at the trigger clock"
        );
        tick_until_master_clock(&mut bus, 1119);
        assert_eq!(bus.read(0x7E0200), 0x00, "still armed one clock early");
        tick_until_master_clock(&mut bus, 1120);
        assert_eq!(
            bus.read(0x7E0200),
            0x7A,
            "the burst runs two CPU cycles after the trigger"
        );
    }

    #[test]
    fn hdma_line_burst_cost_matches_the_hardware_envelope() {
        // Two mode-2 channels (2 bytes each): the whole line burst runs at the
        // armed clock 1120 and costs pad_start 8 + overhead 8 + 4 byte slots
        // (32) + 2 speculative descriptor reads (16) + pad_end 8 = 72 clocks
        // (per-byte write clocks are pinned in dma.rs's unit tests).
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 0, 0x02, 0x80, 0x703000);
        bus.write(0x703000, 0xFF); // repeat, plenty of lines
        bus.write(0x703001, 0xA1);
        bus.write(0x703002, 0xA2);
        write_hdma_channel(&mut bus, 1, 0x02, 0x80, 0x703100);
        bus.write(0x703100, 0xFF);
        bus.write(0x703101, 0xB1);
        bus.write(0x703102, 0xB2);
        bus.write(0x00420C, 0x03);

        tick_until_master_clock(&mut bus, 1119);
        for offset in 0..4u32 {
            assert_eq!(bus.read(0x7E0200 + offset), 0x00, "nothing before the run");
        }
        tick_until_master_clock(&mut bus, 1120);
        assert_eq!(
            bus.ppu.borrow().total_master_clocks(),
            1120 + 72,
            "the burst charges the full hardware envelope"
        );
        for (offset, value) in [0xA1u8, 0xA2, 0xB1, 0xB2].iter().enumerate() {
            assert_eq!(
                bus.read(0x7E0200 + offset as u32),
                *value,
                "channels transfer in ascending order within the burst"
            );
        }
    }

    /// Fill `count` bytes of cartridge SRAM at `$704000` with `value` and arm a GPDMA of them
    /// on channel 0 to WMDATA. The write to `$420B` only arms it; with no CPU driving the
    /// cycle hook, the bus-only fallback starts the burst eight clocks later.
    fn arm_gpdma_to_wmdata(bus: &mut SnesSystemBus, value: u8, count: u16) {
        for i in 0..u32::from(count) {
            bus.write(0x704000 + i, value);
        }
        write_dma_channel(bus, 0, 0x00, 0x80, 0x704000, count);
        bus.write(0x00420B, 0x01);
    }

    /// Indices in a B-bus write log of every write carrying `value`.
    fn positions_of(log: &[(u8, u8)], value: u8) -> Vec<usize> {
        log.iter()
            .enumerate()
            .filter(|&(_, &(_, v))| v == value)
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn gpdma_spanning_the_hdma_line_trigger_runs_that_lines_hdma_inside_the_burst() {
        // gh-3139: a GPDMA burst that sweeps past line_clock 1104 used to swallow that
        // scanline's HDMA outright -- never armed, so the line counter and table pointer did
        // not advance and the rest of the frame read the wrong descriptors. Mesen2 re-enters
        // `ProcessPendingTransfers` from `RunDma` after every byte, so the line runs inside
        // the burst and the next scanline reads the next descriptor.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 1, 0x00, 0x80, 0x703000);
        for (i, byte) in [0x01u8, 0x7A, 0x01, 0x7B, 0x00].iter().enumerate() {
            bus.write(0x703000 + i as u32, *byte);
        }
        bus.write(0x00420C, 0x02);

        // Past the frame init, well before the scanline-0 line trigger.
        tick_until_master_clock(&mut bus, 1000);
        assert!(bus.take_b_bus_writes().is_empty(), "no HDMA line yet");

        // 100 bytes at 8 clocks each: the burst runs from ~1008 to past 1800.
        arm_gpdma_to_wmdata(&mut bus, 0x11, 100);
        tick_until_master_clock(&mut bus, 1010);
        assert!(
            bus.ppu.borrow().total_master_clocks() > 1104 + 16,
            "the burst must span the line trigger and its start delay"
        );
        let burst = bus.take_b_bus_writes();
        let gpdma = positions_of(&burst, 0x11);
        assert_eq!(gpdma.len(), 100, "every GPDMA byte is still delivered");
        let hdma = positions_of(&burst, 0x7A);
        assert_eq!(hdma.len(), 1, "scanline 0's HDMA line ran during the burst");
        assert!(
            gpdma[0] < hdma[0] && hdma[0] < gpdma[99],
            "the HDMA line runs inside the burst, not after it: {burst:02X?}"
        );
        // Exact slot (Mesen2 `ProcessPendingTransfers` order): the burst starts at 1008, pays
        // SyncStartDma 8 + overhead 8 + channel overhead 8, so byte k occupies clocks
        // 1033+8k..=1040+8k and the trigger clock 1104 is the last clock of byte 8. The poll
        // after byte 8 only consumes `_dmaStartDelay`; byte 9 transfers; the poll after it
        // runs the line. Ten GPDMA bytes precede the HDMA write -- nine would mean the start
        // delay was skipped.
        assert_eq!(
            hdma[0], 10,
            "the line runs one byte slot after the trigger's slot: {burst:02X?}"
        );

        // Scanline 1 reads the NEXT descriptor; a swallowed line would replay 0x7A here.
        tick_until_master_clock(&mut bus, 3000);
        assert_eq!(bus.take_b_bus_writes(), vec![(0x80, 0x7B)]);
    }

    #[test]
    fn gpdma_spanning_the_hdma_init_trigger_does_not_lose_the_frame_init() {
        // The frame reload (scanline 0, ~clock 12-19) must be armed while a burst sweeps past
        // its trigger (Mesen2's `_hdmaInitPending`; NESER shares the one `pending_hdma` slot
        // with the line transfer), or the channel never loads its table and
        // the first line transfer has nothing to send. Whether it then runs inside the burst
        // or after it is not observable here -- both finish long before the line trigger --
        // so the in-burst placement is pinned by the line-trigger test above.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 1, 0x00, 0x80, 0x703000);
        for (i, byte) in [0x01u8, 0x7A, 0x00].iter().enumerate() {
            bus.write(0x703000 + i as u32, *byte);
        }
        bus.write(0x00420C, 0x02);

        // Armed at clock 0; the burst starts at ~8 and runs well past the init position.
        arm_gpdma_to_wmdata(&mut bus, 0x11, 20);
        tick_until_master_clock(&mut bus, 10);
        assert!(
            bus.ppu.borrow().total_master_clocks() > 100,
            "the burst must span the init trigger"
        );
        assert_eq!(positions_of(&bus.take_b_bus_writes(), 0x11).len(), 20);

        tick_until_master_clock(&mut bus, 1300);
        assert_eq!(
            bus.take_b_bus_writes(),
            vec![(0x80, 0x7A)],
            "the init that fell inside the burst loaded the table for scanline 0"
        );
    }

    #[test]
    fn a_gpdma_cannot_start_a_second_gpdma_from_inside_its_burst() {
        // Mesen2 clears `_dmaPending` before `RunDma`, and nothing inside a burst can set it
        // again: the only way would be a B->A transfer landing on `$420B`, and A-bus MMIO is
        // not writable by DMA. So the nested hook claims HDMA only, and nothing runs after the
        // burst.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        // Channel 1 is set up so that starting it would be visible in the B-bus log.
        bus.write(0x704100, 0x5A);
        write_dma_channel(&mut bus, 1, 0x00, 0x80, 0x704100, 1);
        // Channel 0: B->A from WMDATA (reading WRAM $000300.., all $02) to the fixed A-bus
        // address $00:420B, i.e. MDMAEN := $02 (channel 1) if the write were not dropped.
        for i in 0..4u32 {
            bus.write(0x7E0300 + i, 0x02);
        }
        bus.write(0x002181, 0x00);
        bus.write(0x002182, 0x03);
        bus.write(0x002183, 0x00);
        write_dma_channel(&mut bus, 0, 0x88, 0x80, 0x00420B, 4);
        bus.write(0x00420B, 0x01);
        // The bus-only fallback starts the burst inside the tick that reaches clock 8, and
        // the whole burst runs within that one tick. Stop right after it, before a further
        // tick's fallback could run (and so clear) anything the burst had re-armed.
        tick_until_master_clock(&mut bus, 9);
        assert!(
            bus.ppu.borrow().total_master_clocks() > 40,
            "the burst has run"
        );
        assert_eq!(bus.pending_gpdma, None, "the burst did not re-arm MDMAEN");
        tick_until_master_clock(&mut bus, 2000);
        assert!(
            bus.take_b_bus_writes().is_empty(),
            "no second transfer ran from inside or after the burst"
        );
    }

    #[test]
    fn hdma_pixel_at_x255_sees_pre_write_register_state() {
        // The last visible pixel (x=255, dot 277, clock 1108) renders BEFORE the
        // deferred HDMA writes land, so a per-line CGRAM gradient must not leak the
        // next line's color into the rightmost column (the #3020/#3038 signature).
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x002100, 0x0F); // full brightness
        bus.write(0x002121, 0x00); // CGADD = 0
        bus.write(0x002122, 0x1F); // backdrop = red (0x001F)
        bus.write(0x002122, 0x00);

        // HDMA ch0 mode 3 (write-twice pair) -> $2121: per line CGADD=0, CGADD=0,
        // then a full CGDATA word. 10 red lines, then 1 green line.
        write_hdma_channel(&mut bus, 0, 0x03, 0x21, 0x7E3000);
        for (i, byte) in [
            0x0Au8, 0x00, 0x00, 0x1F, 0x00, // 10 lines: backdrop red
            0x01, 0x00, 0x00, 0xE0, 0x03, // 1 line: backdrop green (0x03E0)
            0x00, // terminator
        ]
        .iter()
        .enumerate()
        {
            bus.write(0x7E3000 + i as u32, *byte);
        }
        bus.write(0x00420C, 0x01);

        // Render past scanline 11.
        let ticks_per_line = u64::from(DOTS_PER_SCANLINE) * u64::from(MASTER_CYCLES_PER_DOT);
        tick_until_master_clock(&mut bus, 13 * ticks_per_line);

        let rgb = bus.ppu_screen_snapshot();
        let px = |x: usize, y: usize| {
            let i = (y * 256 + x) * 3;
            [rgb[i], rgb[i + 1], rgb[i + 2]]
        };
        // Scanline 10 (framebuffer row 9) is the last red line: the green word for
        // scanline 10's HDMA slot lands at clock T10+58, after dot 277 renders.
        assert_eq!(px(254, 9), [255, 0, 0], "row 9 x=254 is red");
        assert_eq!(
            px(255, 9),
            [255, 0, 0],
            "row 9 x=255 must not leak the next line's green"
        );
        assert_eq!(px(0, 10), [0, 255, 0], "row 10 x=0 is green");
        assert_eq!(px(255, 10), [0, 255, 0], "row 10 x=255 is green");
    }

    #[test]
    fn hdma_b_bus_writes_crossing_the_line_wrap_still_land() {
        // 7 mode-4 channels (4 bytes each) push the burst past the 1364-clock
        // line wrap: run at 1120, pad 8 + overhead 8 + 7*32 Phase A slots put
        // ch7's write at clock 1368 -- past the wrap -- and the Phase B
        // bookkeeping (8 speculative reads = 64) plus pad_end 8 carries the
        // burst to 1440; the envelope must keep ticking the PPU cleanly
        // across the scanline boundary.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        for ch in 0..7u8 {
            // mode 4 -> $2101-$2104 (OBSEL/OAM addr/data): harmless junk writes.
            write_hdma_channel(&mut bus, ch, 0x04, 0x01, 0x7E3200 + u32::from(ch) * 0x10);
            let base = 0x7E3200 + u32::from(ch) * 0x10;
            bus.write(base, 0xFF); // repeat descriptor
            for j in 1..=4u32 {
                bus.write(base + j, 0x00);
            }
        }
        // Only ch7 targets WMDATA, so only its table has to leave WRAM (#3111);
        // ch0-6 keep their WRAM tables, which stay legal against B-bus $01.
        write_hdma_channel(&mut bus, 7, 0x00, 0x80, 0x703000);
        bus.write(0x703000, 0x01);
        bus.write(0x703001, 0x7A);
        bus.write(0x703002, 0x00);
        bus.write(0x00420C, 0xFF);

        tick_until_master_clock(&mut bus, 1119);
        assert_eq!(bus.read(0x7E0200), 0x00, "still armed before the run");
        tick_until_master_clock(&mut bus, 1120);
        assert_eq!(
            bus.ppu.borrow().total_master_clocks(),
            1120 + 320,
            "the burst crossed the line wrap while charging the envelope"
        );
        assert_eq!(bus.read(0x7E0200), 0x7A, "ch7's byte landed");
    }

    #[test]
    fn pending_hdma_survives_save_state_round_trip() {
        // Capture inside the armed window (trigger 1104, run 1120): the
        // restored bus must still run the line burst at the original clock.
        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        write_hdma_channel(&mut bus, 0, 0x02, 0x80, 0x703000);
        bus.write(0x703000, 0xFF);
        bus.write(0x703001, 0xA1);
        bus.write(0x703002, 0xA2);
        bus.write(0x00420C, 0x01);

        tick_until_master_clock(&mut bus, 1108); // armed at 1104, not yet run
        assert_eq!(bus.read(0x7E0200), 0x00, "nothing ran before the capture");
        let bus_state = bus.capture_state();
        let ppu_state = bus.ppu_capture_state();

        let mut restored = SnesSystemBus::new(lorom_cart_with_sram());
        restored.restore_state(&bus_state).expect("restore bus");
        restored.ppu_restore_state(&ppu_state).expect("restore ppu");

        tick_until_master_clock(&mut restored, 1119);
        assert_eq!(
            restored.read(0x7E0200),
            0x00,
            "restored arming keeps the run clock"
        );
        tick_until_master_clock(&mut restored, 1120);
        assert_eq!(
            restored.read(0x7E0200),
            0xA1,
            "the restored bus runs the burst at the original clock"
        );
        assert_eq!(restored.read(0x7E0201), 0xA2);
    }

    #[test]
    fn pending_gpdma_survives_save_state_round_trip() {
        // Capture between the $420B write (arms only) and the transfer start:
        // the restored bus must still start the transfer via the fallback.

        let mut bus = SnesSystemBus::new(lorom_cart_with_sram());
        set_wmadd_200(&mut bus);
        bus.write(0x704000, 0x5A);
        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x704000, 1);
        bus.write(0x00420B, 0x01);

        let bus_state = bus.capture_state();
        let ppu_state = bus.ppu_capture_state();

        let mut restored = SnesSystemBus::new(lorom_cart_with_sram());
        restored.restore_state(&bus_state).expect("restore bus");
        restored.ppu_restore_state(&ppu_state).expect("restore ppu");

        assert_eq!(restored.read(0x7E0200), 0x00, "still armed after restore");
        tick_until_master_clock(&mut restored, 8);
        assert_eq!(
            restored.read(0x7E0200),
            0x5A,
            "the restored bus starts the transfer via the fallback clock"
        );
    }

    #[test]
    fn hdma_b_to_a_transfers_apply_within_the_line_burst() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        // MPYL ($2134, B-bus $34) is a genuinely readable port with a value we
        // control: the Mode 7 general-purpose multiply M7A * M7B. Each M7
        // register takes two writes through the shared low-byte latch, so
        // M7A = $0007 and M7B's high byte = $03 give a product of 21 ($15).
        bus.write(0x00211B, 0x07);
        bus.write(0x00211B, 0x00);
        bus.write(0x00211C, 0x00);
        bus.write(0x00211C, 0x03);

        // A single B->A channel reading MPYL into its own table's data slot.
        write_hdma_channel(&mut bus, 0, 0x80, 0x34, 0x7E3000);
        bus.write(0x7E3000, 0x01); // 1 line
        bus.write(0x7E3001, 0x00); // data slot (written by the B->A transfer)
        bus.write(0x7E3002, 0x00); // terminator
        bus.write(0x00420C, 0x01);

        tick_until_master_clock(&mut bus, 1119);
        assert_eq!(bus.read(0x7E3001), 0x00, "nothing before the burst runs");
        tick_until_master_clock(&mut bus, 1120);
        assert_eq!(
            bus.read(0x7E3001),
            0x15,
            "the B->A read of the live MPYL port lands within the line burst"
        );
    }

    #[test]
    fn hdma_do_line_direct_mode_transfers_then_pauses_when_repeat_clear() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x30, 0x7E2200); // mode0 direct, A->B
        bus.write(0x7E2200, 0x02); // transfer once, then pause one line
        bus.write(0x7E2201, 0x5A); // data for first line
        bus.write(0x7E2202, 0x01); // next descriptor
        bus.write(0x7E2203, 0xC3); // second transfer data
        bus.write(0x7E2204, 0x00); // terminator
        bus.write(0x00420C, 0x01);

        bus.hdma_init();
        bus.hdma_do_line(); // transfer 0x5A
        bus.hdma_do_line(); // pause
        bus.hdma_do_line(); // transfer 0xC3

        assert_eq!(
            bus.take_b_bus_writes(),
            vec![(0x30, 0x5A), (0x30, 0xC3)],
            "the paused line drives nothing between the two transfers"
        );
    }

    #[test]
    fn hdma_do_line_indirect_mode_loads_pointer_and_advances_das() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x40, 0x34, 0x7E2300); // indirect mode, mode0
        bus.write(0x004307, 0x7E); // DASB
        bus.write(0x7E2300, 0x82); // repeat set, 2 lines (no expiry after line 1)
        bus.write(0x7E2301, 0x20); // indirect low
        bus.write(0x7E2302, 0x23); // indirect high -> 7E2320
        bus.write(0x7E2320, 0x9B); // indirect data byte
        bus.write(0x7E2303, 0x00); // next descriptor terminator
        bus.write(0x00420C, 0x01);

        bus.hdma_init();
        bus.hdma_do_line();

        assert_eq!(bus.read(0x004305), 0x21); // DAS advanced after one byte transfer
        assert_eq!(bus.read(0x004306), 0x23);
    }

    #[test]
    fn hdma_do_line_without_explicit_init_does_not_transfer() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x50, 0x7E2400);
        bus.write(0x7E2400, 0x01);
        bus.write(0x7E2401, 0x99);
        bus.write(0x00420C, 0x01);

        bus.hdma_do_line();

        assert!(
            bus.take_b_bus_writes().is_empty(),
            "an uninitialized channel drives nothing"
        );
    }

    #[test]
    fn hdma_channels_execute_in_ascending_order_each_line() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x60, 0x7E2500);
        write_hdma_channel(&mut bus, 1, 0x00, 0x60, 0x7E2600);
        bus.write(0x7E2500, 0x01);
        bus.write(0x7E2501, 0x11);
        bus.write(0x7E2502, 0x00);
        bus.write(0x7E2600, 0x01);
        bus.write(0x7E2601, 0x22);
        bus.write(0x7E2602, 0x00);
        bus.write(0x00420C, 0x03);

        bus.hdma_init();
        bus.hdma_do_line();

        assert_eq!(bus.take_b_bus_writes(), vec![(0x60, 0x11), (0x60, 0x22)]);
    }

    #[test]
    fn hdma_mode5_transfers_all_four_bytes_and_advances_table_pointer_correctly() {
        // Regression test for #2952: HDMA transfer mode 5 ("2 registers, written
        // twice each": B, B+1, B, B+1 -- 4 bytes per line) was reusing the
        // general-purpose DMA controller's `canonical_mode` simplification
        // (5 -> 1), which is only valid for GPDMA's cyclic multi-byte transfers
        // (mode 1's [0,1] pattern cycled over many bytes is byte-identical to
        // mode 5's [0,1,0,1] pattern cycled the same way). HDMA instead performs
        // exactly one full pattern per scanline with no cycling, so collapsing
        // mode 5 to mode 1's 2-byte pattern silently drops 2 of every 4 table
        // bytes -- both the wrong data reaching the B-bus *and* the per-channel
        // table pointer under-advancing, so the next reload misreads a leftover
        // data byte as the following entry's descriptor. This exact shape (a
        // one-line, non-repeat, mode-5 entry followed immediately by another
        // entry) is what the vendored `hvdma.sfc` test ROM's 5 VMDATA HDMA
        // channels use, and the pointer corruption made every one of them
        // mistake a leftover zero data byte for the table terminator right
        // after their first line, silently dropping the ROM's entire mid-frame
        // VRAM tile update (see the 93143-hblank-dma-vram README).
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x05, 0x60, 0x7E2B00); // mode5, direct, A->B
        bus.write(0x7E2B00, 0x01); // entry1: repeat clear, 1 line
        bus.write(0x7E2B01, 0x11);
        bus.write(0x7E2B02, 0x22);
        bus.write(0x7E2B03, 0x33);
        bus.write(0x7E2B04, 0x44);
        bus.write(0x7E2B05, 0x01); // entry2: repeat clear, 1 line
        bus.write(0x7E2B06, 0x55);
        bus.write(0x7E2B07, 0x66);
        bus.write(0x7E2B08, 0x77);
        bus.write(0x7E2B09, 0x88);
        bus.write(0x7E2B0A, 0x00); // terminator
        bus.write(0x00420C, 0x01);

        bus.hdma_init();
        bus.hdma_do_line(); // transfers entry1's 4 bytes; reloads entry2 at the end
        bus.hdma_do_line(); // transfers entry2's 4 bytes

        // Both lines must drive all four bytes in the B, B+1, B, B+1 order --
        // not entry1's bytes twice, and not a misread descriptor, which is what
        // the truncated-pattern bug produces.
        assert_eq!(
            bus.take_b_bus_writes(),
            vec![
                (0x60, 0x11),
                (0x61, 0x22),
                (0x60, 0x33),
                (0x61, 0x44),
                (0x60, 0x55),
                (0x61, 0x66),
                (0x60, 0x77),
                (0x61, 0x88),
            ]
        );
    }

    #[test]
    fn hdma_descriptor_80_transfers_once_then_pauses() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x70, 0x7E2700);
        bus.write(0x7E2700, 0x80);
        bus.write(0x7E2701, 0x55);
        bus.write(0x7E2702, 0x01);
        bus.write(0x7E2703, 0x77);
        bus.write(0x7E2704, 0x00);
        bus.write(0x00420C, 0x01);

        bus.hdma_init();
        bus.hdma_do_line(); // transfer 0x55
        bus.hdma_do_line(); // should pause, not transfer 0x77

        assert_eq!(bus.take_b_bus_writes(), vec![(0x70, 0x55)]);
    }

    #[test]
    fn hdma_init_cycle_accounting_matches_direct_and_indirect_costs() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x00, 0x20, 0x7E2800);
        bus.write(0x7E2800, 0x01);
        bus.write(0x7E2801, 0xAA);
        bus.write(0x7E2802, 0x00);

        write_hdma_channel(&mut bus, 1, 0x40, 0x24, 0x7E2900);
        bus.write(0x004317, 0x7E);
        bus.write(0x7E2900, 0x01);
        bus.write(0x7E2901, 0x40);
        bus.write(0x7E2902, 0x29);
        bus.write(0x7E2940, 0xBB);
        bus.write(0x7E2903, 0x00);

        bus.write(0x00420C, 0x03);
        let ticks_before = bus.ticks.get();
        bus.hdma_init();
        let ticks_after = bus.ticks.get();

        // pad_start 8 (clock 8-aligned) + overhead 8 + ch0 descriptor slot 8 +
        // ch1 descriptor slot 8 + ch1 indirect pointer load 16 + pad_end 8.
        assert_eq!(ticks_after - ticks_before, 8 + 8 + 8 + 8 + 16 + 8);
    }

    #[test]
    fn hdma_init_indirect_channel_with_terminator_charges_one_pointer_load_slot() {
        // Mesen2's InitHdmaChannels still performs (and charges) the indirect
        // LSB read on a channel whose very first descriptor is the terminator;
        // the byte lands in the pointer's HIGH byte with a zero low byte.
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        write_hdma_channel(&mut bus, 0, 0x40, 0x20, 0x7E2A00);
        bus.write(0x004307, 0x7E);
        bus.write(0x7E2A00, 0x00);
        bus.write(0x00420C, 0x01);

        let ticks_before = bus.ticks.get();
        bus.hdma_init();
        let ticks_after = bus.ticks.get();

        // pad_start 8 + overhead 8 + descriptor slot 8 + one-byte pointer
        // load 8 + pad_end 8.
        assert_eq!(ticks_after - ticks_before, 8 + 8 + 8 + 8 + 8);
    }

    #[test]
    fn sram_size_returns_zero_for_cartridge_without_sram() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        assert_eq!(bus.sram_size(), 0);
    }

    #[test]
    fn sram_size_returns_correct_size_for_cartridge_with_sram() {
        let bus = SnesSystemBus::new(lorom_cart_with_sram());
        // ram_size_field = 0x05 → 32 KB
        assert_eq!(bus.sram_size(), 32 * 1024);
    }

    #[test]
    fn has_battery_returns_false_for_cartridge_without_battery() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        assert!(!bus.has_battery());
    }

    #[test]
    fn has_battery_returns_true_for_cartridge_with_battery() {
        let bus = SnesSystemBus::new(lorom_cart_with_battery_sram());
        assert!(bus.has_battery());
    }

    #[test]
    fn sram_snapshot_returns_empty_for_cartridge_without_sram() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        assert!(bus.sram_snapshot().is_empty());
    }

    #[test]
    fn sram_snapshot_returns_current_sram_contents() {
        let bus = SnesSystemBus::new(lorom_cart_with_battery_sram());
        // Write some values to SRAM directly
        if bus.sram_size() > 0 {
            let mut sram = bus.sram.borrow_mut();
            sram[0] = 0xAA;
            sram[1] = 0xBB;
            sram[2] = 0xCC;
        }

        let snapshot = bus.sram_snapshot();
        assert_eq!(snapshot.len(), 32 * 1024);
        assert_eq!(snapshot[0], 0xAA);
        assert_eq!(snapshot[1], 0xBB);
        assert_eq!(snapshot[2], 0xCC);
    }

    #[test]
    fn restore_sram_overwrites_sram_contents() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_battery_sram());
        let mut data = vec![0u8; 32 * 1024];
        data[0] = 0x11;
        data[1] = 0x22;
        data[2] = 0x33;

        bus.restore_sram(&data);

        let snapshot = bus.sram_snapshot();
        assert_eq!(snapshot[0], 0x11);
        assert_eq!(snapshot[1], 0x22);
        assert_eq!(snapshot[2], 0x33);
    }

    #[test]
    fn restore_sram_handles_partial_data() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_battery_sram());
        let data = vec![0x55u8; 100]; // Only 100 bytes

        bus.restore_sram(&data);

        let snapshot = bus.sram_snapshot();
        // First 100 bytes should match
        assert_eq!(&snapshot[..100], &data[..100]);
        // Rest should be zeros
        assert_eq!(snapshot[100], 0x00);
    }

    #[test]
    fn restore_sram_ignores_oversized_data() {
        let mut bus = SnesSystemBus::new(lorom_cart_with_battery_sram());
        let mut data = vec![0u8; 64 * 1024]; // 64 KB, larger than SRAM
        data[0] = 0x77;
        data[32 * 1024 - 1] = 0x88;

        bus.restore_sram(&data);

        let snapshot = bus.sram_snapshot();
        assert_eq!(snapshot.len(), 32 * 1024);
        assert_eq!(snapshot[0], 0x77);
        assert_eq!(snapshot[32 * 1024 - 1], 0x88);
    }

    #[test]
    fn ppu_cgram_round_trips_through_the_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // CGADD = color 0x10, then write low/high CGRAM bytes via CGDATA.
        bus.write(0x002121, 0x10);
        bus.write(0x002122, 0x34);
        bus.write(0x002122, 0x12);

        // Re-point CGADD and read back via RDCGRAM.
        bus.write(0x002121, 0x10);
        assert_eq!(bus.read(0x00213B), 0x34);
        assert_eq!(bus.read(0x00213B), 0x12);
    }

    #[test]
    fn ppu_vram_round_trips_through_the_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // VMAIN: increment after high byte, step 1.
        bus.write(0x002115, 0x80);
        // VMADD = word $1000.
        bus.write(0x002116, 0x00);
        bus.write(0x002117, 0x10);
        // VMDATA low/high.
        bus.write(0x002118, 0xAA);
        bus.write(0x002119, 0xBB);

        // Re-point VMADD and read back (first read returns the prefetched word).
        bus.write(0x002116, 0x00);
        bus.write(0x002117, 0x10);
        assert_eq!(bus.read(0x002139), 0xAA);
        assert_eq!(bus.read(0x00213A), 0xBB);
    }

    #[test]
    fn ppu_register_access_is_mirrored_into_the_high_system_banks() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // Write CGRAM via bank $80 mirror, read back via bank $00.
        bus.write(0x802121, 0x20);
        bus.write(0x802122, 0x5A);
        bus.write(0x802122, 0x3C);

        bus.write(0x002121, 0x20);
        assert_eq!(bus.read(0x00213B), 0x5A);
        assert_eq!(bus.read(0x00213B), 0x3C);
    }

    #[test]
    fn bus_tick_advances_the_ppu_counters() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // 10 dots = 40 master clocks.
        for _ in 0..40 {
            bus.tick();
        }

        // SLHV strobe latches H/V; OPHCT low byte should read the dot counter.
        let _ = bus.read(0x002137);
        assert_eq!(bus.read(0x00213C), 10);
    }

    #[test]
    fn bus_poll_nmi_fires_at_vblank_when_enabled() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x80); // enable VBlank NMI

        // Advance to VBlank entry: 225 scanlines * 341 dots * 4 master clocks.
        for _ in 0..(225 * 341 * 4) {
            bus.tick();
        }

        assert_eq!(
            bus.poll_nmi(),
            1,
            "NMI edge delivered through the bus at VBlank with the normal 1-cycle arm"
        );
        assert_eq!(bus.poll_nmi(), 0, "edge consumed once");
    }

    #[test]
    fn bus_timeup_is_readable_the_tick_it_sets_before_the_cpu_line_rises() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004207, 0x01);
        bus.write(0x004208, 0x00);
        bus.write(0x004200, 0x10); // H-IRQ mode

        // Cross the power-on-artifact fire on scanline 0 (the IRQ circuit's H
        // counter hits HTIME=1 on its very first clock-2 increment; see
        // `ppu::irq`) and acknowledge it. Loop on the scan position rather
        // than counting ticks: one `bus.tick()` call spans 41 master clocks
        // when it crosses the DRAM-refresh steal.
        while bus.ppu.borrow().position().scanline != 1 {
            bus.tick();
        }
        bus.read(0x004211);

        // HTIME=1 sets TIMEUP at intra-scanline clock 1*4 + 14 = 18.
        for _ in 0..18 {
            bus.tick(); // one master clock each
        }
        assert_ne!(
            bus.read(0x004211) & 0x80,
            0,
            "TIMEUP reflects the flag the tick it sets, one tick before poll_irq()"
        );
    }

    #[test]
    fn bus_poll_irq_rises_one_circuit_tick_after_timeup_then_read_ack_clears_it() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004207, 0x01);
        bus.write(0x004208, 0x00);
        bus.write(0x004200, 0x10); // H-IRQ mode

        assert!(!bus.poll_irq(), "IRQ line starts deasserted");
        // Cross the power-on-artifact fire on scanline 0 (see
        // `bus_timeup_is_readable_the_tick_it_sets_before_the_cpu_line_rises`)
        // and acknowledge it.
        while bus.ppu.borrow().position().scanline != 1 {
            bus.tick();
        }
        bus.read(0x004211);
        assert!(!bus.poll_irq(), "acknowledging also deasserts the line");

        // HTIME=1 sets TIMEUP at intra-scanline clock 18; the IRQ circuit's
        // `need_irq` countdown only propagates the flag to the CPU-facing
        // line on its *next* 4-clock tick (Mesen2 `ProcessIrqCounters`) -- the
        // one-dot pipeline delay between a $4211 read seeing the flag and the
        // CPU being able to dispatch on it.
        for _ in 0..18 {
            bus.tick(); // one master clock each
        }
        assert!(
            !bus.poll_irq(),
            "poll_irq() is not yet visible the tick TIMEUP sets"
        );
        for _ in 0..4 {
            bus.tick();
        }
        assert!(
            bus.poll_irq(),
            "poll_irq() becomes visible one circuit tick (4 master clocks) after TIMEUP"
        );

        assert_ne!(bus.read(0x004211) & 0x80, 0, "TIMEUP read sees pending IRQ");
        assert!(
            !bus.poll_irq(),
            "TIMEUP read acknowledges and deasserts IRQ line"
        );
    }

    /// Master cycles in one NTSC frame (341 dots * 262 lines * 4 cycles/dot).
    const FRAME_MASTER_CYCLES: u32 = 341 * 262 * 4;

    #[test]
    fn auto_joypad_reads_buttons_into_joy1_over_a_frame() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01); // enable auto-joypad
        bus.input_ports_mut().set_button(0, SnesButton::B, true);
        bus.input_ports_mut().set_button(0, SnesButton::A, true);

        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            bus.tick();
        }

        let joy1 = (bus.read(0x004219) as u16) << 8 | bus.read(0x004218) as u16;
        // B = serial bit 15, A = serial bit 7.
        assert_eq!(joy1, 0x8080);
    }

    #[test]
    fn auto_joypad_maps_port2_into_joy2() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01);
        bus.input_ports_mut().set_button(1, SnesButton::Start, true);

        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            bus.tick();
        }

        let joy2 = (bus.read(0x00421B) as u16) << 8 | bus.read(0x00421A) as u16;
        // Start = serial bit 12.
        assert_eq!(joy2, 0x1000);
        let joy1 = (bus.read(0x004219) as u16) << 8 | bus.read(0x004218) as u16;
        assert_eq!(joy1, 0x0000, "port 1 untouched");
    }

    #[test]
    fn hvbjoy_reports_auto_joypad_busy_then_clears() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01);

        let mut saw_busy = false;
        for _ in 0..FRAME_MASTER_CYCLES {
            bus.tick();
            if bus.read(0x004212) & 0x01 != 0 {
                saw_busy = true;
                break;
            }
        }
        assert!(saw_busy, "HVBJOY bit 0 set during the auto-joypad window");

        // Run out the busy window and confirm it clears.
        for _ in 0..4224 {
            bus.tick();
        }
        assert_eq!(bus.read(0x004212) & 0x01, 0, "busy clears after the window");
    }

    /// fullsnes ("Auto Joypad Read"): the read "begins between H=32.5 and H=95.5 of the first
    /// V-Blank scanline, and ends 4224 master cycles later [...] thereafter some multiple of 256
    /// cycles after the start of the previous read". Mesen2 (`SetAutoJoypadReadClock`) puts the
    /// busy flag's rise on the first multiple of 256 absolute master clocks at or after hclock
    /// 130 of that line, so where in the line it rises moves from frame to frame (an NTSC frame
    /// is 248 clocks short of a multiple of 256). Three frames cover three different phases.
    #[test]
    fn hvbjoy_busy_rises_on_the_256_clock_grid_and_lasts_4224_clocks() {
        const VBLANK_START_LINE: u16 = 225;
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01);

        // The absolute master clock of the first vblank line's clock 0 (Mesen2 computes the
        // start from `_masterClock` at `ProcessEndOfScanline`, as for DRAM refresh).
        let line_start_clock = |bus: &mut SnesSystemBus| loop {
            bus.tick();
            let ppu = bus.ppu.borrow();
            if ppu.position().scanline == VBLANK_START_LINE && ppu.line_clock_for_tests() == 0 {
                return ppu.total_master_clocks();
            }
        };
        let busy = |bus: &mut SnesSystemBus| bus.read(0x004212) & 0x01 != 0;

        let mut phases = Vec::new();
        for frame in 0..3 {
            let line_start = line_start_clock(&mut bus);
            while !busy(&mut bus) {
                bus.tick();
            }
            let rise = bus.ppu.borrow().total_master_clocks();
            let expected_rise = (line_start + 130).next_multiple_of(256);
            assert_eq!(
                rise - line_start,
                expected_rise - line_start,
                "frame {frame}: busy must rise at the first multiple of 256 master clocks at or \
                 after hclock 130 of the first vblank line"
            );
            phases.push(rise - line_start);

            while busy(&mut bus) {
                bus.tick();
            }
            let fall = bus.ppu.borrow().total_master_clocks();
            assert_eq!(
                fall - rise,
                4224,
                "frame {frame}: busy lasts 4224 master clocks"
            );
        }
        phases.dedup();
        assert!(
            phases.len() > 1,
            "the rise moves within the line: {phases:?}"
        );
    }

    #[test]
    fn manual_serial_read_matches_auto_joypad_over_the_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01);
        bus.input_ports_mut().set_button(0, SnesButton::Y, true);
        bus.input_ports_mut().set_button(0, SnesButton::Left, true);
        bus.input_ports_mut().set_button(0, SnesButton::L, true);

        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            bus.tick();
        }
        let auto = (bus.read(0x004219) as u16) << 8 | bus.read(0x004218) as u16;

        // Manual strobe + 16 serial reads of $4016 bit 0.
        bus.write(0x004016, 0x01);
        bus.write(0x004016, 0x00);
        let mut manual = 0u16;
        for _ in 0..16 {
            manual = (manual << 1) | (bus.read(0x004016) & 0x01) as u16;
        }
        assert_eq!(manual, auto);
    }

    #[test]
    fn multitap_pair_select_switches_between_the_two_controller_pairs() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.input_ports_mut()
            .configure(SnesControllerType::Standard, SnesControllerType::Multitap);

        // Given four controllers plugged into the multitap on port 2.
        bus.input_ports_mut().set_button(1, SnesButton::B, true);
        bus.input_ports_mut().set_button(2, SnesButton::A, true);
        bus.input_ports_mut().set_button(3, SnesButton::Start, true);
        bus.input_ports_mut().set_button(4, SnesButton::L, true);

        // When the select line is high, the first pair should be visible.
        bus.write(0x004201, 0x80);
        let high = read_joyb_pair_words(&mut bus);
        assert_eq!(high, (0x8000, 0x0080), "selected pair 2/3 should read back");

        // When the select line is low, the second pair should be visible instead.
        bus.write(0x004201, 0x00);
        let low = read_joyb_pair_words(&mut bus);
        assert_eq!(low, (0x1000, 0x0020), "selected pair 4/5 should read back");
    }

    #[test]
    fn input_ports_mut_reaches_the_ports_the_joypad_registers_read() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());

        // Given a multitap plugged into port 2 and a button pressed, both through the one accessor.
        bus.input_ports_mut()
            .configure(SnesControllerType::Standard, SnesControllerType::Multitap);
        bus.input_ports_mut().set_button(1, SnesButton::B, true);

        // Then the same ports answer the query accessor…
        assert!(bus.input_ports().is_multitap_on_port(1));
        assert_eq!(
            bus.input_ports().joypad_button_states(1) & 0x02,
            0x02,
            "B held"
        );

        // …and the joypad registers the game reads.
        bus.write(0x004201, 0x80);
        let (pad2, _) = read_joyb_pair_words(&mut bus);
        assert_eq!(pad2, 0x8000, "B is the first bit shifted out");
    }

    #[test]
    fn multitap_on_port1_is_rejected_and_falls_back_to_standard() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.input_ports_mut()
            .configure(SnesControllerType::Multitap, SnesControllerType::Standard);

        let state = bus.capture_state();
        assert_eq!(state.input.port1_type, SnesControllerType::Standard);
        assert_eq!(state.input.port2_type, SnesControllerType::Standard);
    }

    #[test]
    fn multitap_save_state_round_trips_all_subcontrollers() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.input_ports_mut()
            .configure(SnesControllerType::Standard, SnesControllerType::Multitap);
        bus.write(0x004201, 0x80);
        bus.input_ports_mut().set_button(1, SnesButton::B, true);
        bus.input_ports_mut().set_button(2, SnesButton::A, true);
        bus.input_ports_mut().set_button(3, SnesButton::Start, true);
        bus.input_ports_mut().set_button(4, SnesButton::L, true);

        let state = bus.capture_state();

        let mut restored = SnesSystemBus::new(lorom_test_cart());
        restored.restore_state(&state).expect("restore");
        restored.write(0x004201, 0x80);
        assert_eq!(read_joyb_pair_words(&mut restored), (0x8000, 0x0080));

        restored.write(0x004201, 0x00);
        assert_eq!(read_joyb_pair_words(&mut restored), (0x1000, 0x0020));
    }

    #[test]
    fn multitap_auto_read_uses_the_selected_pair() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.input_ports_mut()
            .configure(SnesControllerType::Standard, SnesControllerType::Multitap);
        bus.write(0x004200, 0x01); // enable auto-joypad

        bus.input_ports_mut().set_button(1, SnesButton::B, true);
        bus.input_ports_mut().set_button(2, SnesButton::A, true);
        bus.write(0x004201, 0x80);

        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            bus.tick();
        }

        let joy2 = (bus.read(0x00421B) as u16) << 8 | bus.read(0x00421A) as u16;
        let joy4 = (bus.read(0x00421F) as u16) << 8 | bus.read(0x00421E) as u16;
        assert_eq!(joy2, 0x8000, "player 2 should be latched into JOY2");
        assert_eq!(joy4, 0x0080, "player 3 should be latched into JOY4");

        bus.write(0x004201, 0x00);
        bus.input_ports_mut().set_button(3, SnesButton::Start, true);
        bus.input_ports_mut().set_button(4, SnesButton::L, true);

        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            bus.tick();
        }

        let joy2 = (bus.read(0x00421B) as u16) << 8 | bus.read(0x00421A) as u16;
        let joy4 = (bus.read(0x00421F) as u16) << 8 | bus.read(0x00421E) as u16;
        assert_eq!(joy2, 0x1000, "player 4 should be latched into JOY2");
        assert_eq!(joy4, 0x0020, "player 5 should be latched into JOY4");
    }

    #[test]
    fn joyb_grounded_bits_read_one_over_the_bus() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        assert_eq!(bus.read(0x004017) & 0x1C, 0x1C, "$4017 bits 2-4 read 1");
    }

    #[test]
    fn save_state_round_trips_input() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x004200, 0x01); // auto-joypad enabled
        bus.input_ports_mut().set_button(0, SnesButton::X, true);
        bus.input_ports_mut().set_button(1, SnesButton::Down, true);
        let state = bus.capture_state();

        let mut restored = SnesSystemBus::new(lorom_test_cart());
        restored.restore_state(&state).expect("restore");
        assert_eq!(
            restored.input_ports().joypad_button_states(1),
            bus.input_ports().joypad_button_states(1)
        );
        // X (serial bit 9) survives a full auto-read after restore.
        for _ in 0..(FRAME_MASTER_CYCLES + 4224) {
            restored.tick();
        }
        let joy1 = (restored.read(0x004219) as u16) << 8 | restored.read(0x004218) as u16;
        assert_ne!(joy1 & (1 << 6), 0, "X preserved across save-state");
    }

    #[test]
    fn sa1_iram_mirror_write_is_blocked_until_siwp_enables_its_chunk() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write(0x00_3000, 0x42); // SIWP is $00 at reset: write must be dropped.
        assert_eq!(bus.read(0x00_3000), 0x00);

        bus.write(0x00_2229, 0x01); // enable chunk 0 ($3000-$30FF)
        bus.write(0x00_3000, 0x42);
        assert_eq!(bus.read(0x00_3000), 0x42);
    }

    #[test]
    fn sa1_iram_mirror_is_visible_through_the_debugger_read_path() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write(0x00_2229, 0xFF);
        bus.write(0x80_31FF, 0x7A); // banks $80-$BF mirror the same window
        assert_eq!(bus.read_for_debugger(0x00_31FF), 0x7A);
    }

    #[test]
    fn sa1_iram_mirror_is_reachable_as_a_general_dma_a_bus_source() {
        // Modeled directly on `dma_a_to_b_wmdata_writes_wram_and_advances_wmadd` above, with the
        // A-bus source moved from plain WRAM to the SA-1 I-RAM mirror.
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write(0x00_2229, 0xFF); // write-enable all I-RAM chunks from the SNES side
        bus.write(0x00_3000, 0x55); // I-RAM source byte, via the mirror window

        // Point WMDATA's auto-increment pointer at $000010.
        bus.write(0x002181, 0x10);
        bus.write(0x002182, 0x00);
        bus.write(0x002183, 0x00);

        write_dma_channel(&mut bus, 0, 0x00, 0x80, 0x00_3000, 1);
        bus.write(0x00420B, 0x01);
        run_pending_gpdma(&mut bus);

        assert_eq!(bus.read(0x7E0010), 0x55);
    }

    #[test]
    fn non_sa1_cartridge_iram_mirror_addresses_are_open_bus() {
        let mut bus = SnesSystemBus::new(lorom_test_cart());
        bus.write(0x00_3000, 0x42); // no SA-1 I-RAM backing this cartridge: must be a no-op
        assert_eq!(bus.read(0x00_3000), 0x00);
    }

    #[test]
    fn save_state_round_trips_sa1_registers_iram_and_cpu() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        // I-RAM: write-enable only chunks 0-1 ($3000-$31FF) and store distinct marker bytes,
        // leaving chunk 7 ($3700-$37FF) protected so the protection state itself is exercised.
        bus.write(0x00_2229, 0x03);
        bus.write(0x00_3000, 0x11);
        bus.write(0x00_3100, 0x22);
        // Boot SA-1: point its reset vector at a real (if trivial) idle loop and release it.
        bus.write(0x00_2203, 0x00);
        bus.write(0x00_2204, 0x80); // SA-1 reset vector = $8000 (ROM is zeroed: JMP $0000 loop)
        bus.write(0x00_2200, 0x00);
        for _ in 0..300 {
            bus.tick();
        }
        let pc_before = bus.sa1_cpu_pc_for_tests();
        let a_before = bus.sa1_cpu_a_for_tests();

        let state = bus.capture_state();

        let mut restored = SnesSystemBus::new(sa1_test_cart());
        restored.restore_state(&state).expect("restore");

        assert_eq!(restored.read_for_debugger(0x00_3000), 0x11);
        assert_eq!(restored.read_for_debugger(0x00_3100), 0x22);
        assert_eq!(restored.sa1_cpu_pc_for_tests(), pc_before);
        assert_eq!(restored.sa1_cpu_a_for_tests(), a_before);

        // The restored I-RAM protection state must survive too: a chunk that was never
        // enabled stays protected.
        restored.write(0x00_3700, 0x99);
        assert_eq!(restored.read(0x00_3700), 0x00);
    }

    #[test]
    fn save_state_round_trip_is_a_no_op_for_non_sa1_cartridges() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        let state = bus.capture_state();
        assert_eq!(state.sa1, None);

        let mut restored = SnesSystemBus::new(lorom_test_cart());
        restored.restore_state(&state).expect("restore");
        assert_eq!(restored.sa1_cpu_pc_for_tests(), None);
    }

    #[test]
    fn sa1_bwram_windowed_write_succeeds_once_either_side_enables_writes() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_6000, 0x42); // BWPA defaults to $FF (protect everything); write dropped.
        assert_eq!(bus.read(0x00_6000), 0x00);

        // Confirmed against bsnes (KDL3 quirk comment in SA1::BWRAM::writeLinear): BWPA only
        // protects when *both* SBWE and CBWE are disabled -- enabling just one side already
        // lifts protection entirely, it isn't independent per-side gating like I-RAM's.
        bus.write(0x00_2226, 0x80); // SNES side enables writes; SA-1 side (CBWE) stays disabled.
        bus.write(0x00_6000, 0x42);
        assert_eq!(bus.read(0x00_6000), 0x42);
    }

    #[test]
    fn sa1_bwram_windowed_write_succeeds_once_bwpa_shrinks_below_the_target_offset() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_2228, 0x00); // protect only the first 256 bytes
        bus.write(0x00_6100, 0x42); // offset $100, outside the protected region
        assert_eq!(bus.read(0x00_6100), 0x42);
    }

    /// The SA-1 waits when the S-CPU's last access was on the memory it wants (Mesen2
    /// `Sa1Cpu::IsAccessConflict` over `SnesMemoryManager::GetMemoryTypeBusA`), and waits
    /// longer on I-RAM during a 6-clock S-CPU cycle, so every S-CPU access must report which
    /// cartridge memory it touched and every cycle its speed.
    #[test]
    fn snes_cpu_accesses_tell_the_sa1_which_cartridge_memory_is_busy() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        let activity = bus.sa1_snes_access.clone().expect("SA-1 cartridge");
        let cases = [
            (0x00_8000, SnesCartAccess::Rom),
            (0x00_3000, SnesCartAccess::IRam),
            (0x00_6000, SnesCartAccess::BwRam),
            (0x40_0000, SnesCartAccess::BwRam),
            (0x7E_0000, SnesCartAccess::Other),
            (0x00_2300, SnesCartAccess::Other),
            (0x00_4210, SnesCartAccess::Other),
        ];
        for (addr, access) in cases {
            bus.read(addr);
            assert_eq!(activity.get().access, access, "S-CPU read of ${addr:06X}");
        }
        bus.write(0x00_3000, 0x00);
        assert_eq!(
            activity.get().access,
            SnesCartAccess::IRam,
            "S-CPU write to I-RAM"
        );
        bus.dma_read_a_bus(0x40_7C40, 0);
        assert_eq!(
            activity.get().access,
            SnesCartAccess::BwRam,
            "DMA read of BW-RAM"
        );
        bus.dma_write_a_bus(0x00_8000, 0);
        assert_eq!(
            activity.get().access,
            SnesCartAccess::Rom,
            "DMA write toward ROM"
        );
        // Mesen2 `ReadDma`/`WriteDma` update `_memTypeBusA` outside the register branches only.
        bus.dma_read_a_bus(0x00_2118, 0);
        bus.dma_write_a_bus(0x00_4300, 0);
        assert_eq!(
            activity.get().access,
            SnesCartAccess::Rom,
            "DMA to MMIO keeps it"
        );
        bus.write(0x00_3000, 0x00);

        bus.set_cpu_speed(6);
        assert!(activity.get().fast_cycle, "a 6-clock cycle");
        bus.set_cpu_speed(8);
        assert!(!activity.get().fast_cycle, "an 8-clock cycle");
        assert_eq!(
            activity.get().access,
            SnesCartAccess::IRam,
            "speed leaves the memory alone"
        );
    }

    /// Mesen2 serializes both sides of the SA-1's bus-conflict state (`Sa1::Serialize`
    /// `_lastAccessMemType`, `SnesMemoryManager::Serialize` `_memTypeBusA`), so a restored
    /// console times its next SA-1 instruction as the saved one would have.
    #[test]
    fn save_state_round_trips_the_sa1_bus_conflict_state() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.set_cpu_speed(6);
        bus.read(0x00_3000); // S-CPU on I-RAM, in a 6-clock cycle
        bus.sa1_core
            .as_mut()
            .expect("SA-1 cartridge")
            .bus_mut_for_tests()
            .access_clocks(0x00_6000, false); // SA-1 last on BW-RAM
        let state = bus.capture_state();

        let mut restored = SnesSystemBus::new(sa1_test_cart_with_bwram());
        restored.restore_state(&state).expect("restore");

        let activity = restored
            .sa1_snes_access
            .clone()
            .expect("SA-1 cartridge")
            .get();
        assert_eq!(activity.access, SnesCartAccess::IRam);
        assert!(activity.fast_cycle);
        let sa1_bus = restored
            .sa1_core
            .as_mut()
            .expect("SA-1 cartridge")
            .bus_mut_for_tests();
        assert_eq!(
            sa1_bus.access_clocks(0x00_8000, false),
            4,
            "charged the saved BW-RAM access"
        );
    }

    #[test]
    fn sa1_bwram_windowed_access_honors_bmaps_block_select() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_2228, 0x00); // shrink protection so the write below succeeds
        bus.write(0x00_2224, 0x01); // BMAPS: block 1 ($2000-$3FFF of BW-RAM)
        bus.write(0x00_6000, 0x77);
        // The same byte must be visible directly at BW-RAM offset $2000 (bank $40).
        assert_eq!(bus.read(0x40_2000), 0x77);
    }

    #[test]
    fn sa1_bwram_write_protection_is_checked_against_the_linear_bus_offset_before_wrapping() {
        // BWPA's comparator sits on the address bus (fullsnes: protected bytes are "originated
        // at 400000h"), so it sees the *linear* BW-RAM offset; wrapping onto the smaller
        // physical chip happens afterward, at the RAM's own address pins. A mirrored write
        // beyond the protected linear range therefore SUCCEEDS -- and physically lands on a
        // protected byte via wraparound. This is real, conformance-tested hardware behavior:
        // absindx `SA1RamProtectionTest` TEST ID 50 sets BWPA=$09 (protects $400000-$41FFFF,
        // exactly its cart's full 128KB) and requires the probe write at $420000 to stick
        // (readable back through the wrap) for the reported protection area to come out as $09.
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_2228, 0x00); // protect only the first 256 bytes ($400000-$4000FF)
        bus.write(0x00_2224, 0x04); // BMAPS: block 4 (linear $8000; wraps to physical 0 in 32KB)
        bus.write(0x00_6000, 0x42);
        assert_eq!(
            bus.read(0x00_6000),
            0x42,
            "linear offset $8000 is outside BWPA's range, so the write lands (wrapped)"
        );
        // The direct view of the wrapped physical byte sees the same value...
        assert_eq!(bus.read(0x40_0000), 0x42);
        // ...but a write addressed *inside* the protected linear range is still blocked.
        bus.write(0x40_0000, 0x99);
        assert_eq!(bus.read(0x40_0000), 0x42);
    }

    #[test]
    fn sa1_reset_release_clears_ciwp_but_not_snes_side_protection_registers() {
        // bsnes `SA1::writeIOCPU` case $2200: on the reset-RELEASE edge (resb held, then a CCNT
        // write with bit 5 clear), "CIWP is set to 0 at reset" -- and only CIWP; the SNES-side
        // SIWP survives. absindx `SA1RamProtectionTest` TEST ID 221 (`* reset? CIWP = $00`)
        // sets CIWP=$33 before rebooting SA-1 and expects the post-reboot SA-1-side probe to
        // find nothing writable, while TEST 219 expects the pre-reboot SIWP=$AA still in force.
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.sa1_iram
            .as_ref()
            .unwrap()
            .borrow_mut()
            .set_sa1_write_protect(0x33);
        bus.write(0x00_2229, 0xAA); // SIWP (SNES-side)

        bus.write(0x00_2200, 0x20); // re-assert reset (power-on default is also held)
        bus.write(0x00_2200, 0x00); // release: the edge that clears CIWP

        let iram = bus.sa1_iram.as_ref().unwrap().borrow();
        assert_eq!(iram.sa1_write_protect_raw(), 0x00, "CIWP cleared by reset");
        assert_eq!(iram.snes_write_protect_raw(), 0xAA, "SIWP survives");
    }

    #[test]
    fn sa1_ccnt_write_without_a_reset_release_edge_leaves_ciwp_alone() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write(0x00_2200, 0x00); // release reset (power-on default is held)
        bus.sa1_iram
            .as_ref()
            .unwrap()
            .borrow_mut()
            .set_sa1_write_protect(0x33);

        bus.write(0x00_2200, 0x05); // message-only write while already released
        assert_eq!(
            bus.sa1_iram
                .as_ref()
                .unwrap()
                .borrow()
                .sa1_write_protect_raw(),
            0x33,
            "no reset-release edge, CIWP untouched"
        );
    }

    #[test]
    fn sa1_bwram_direct_banks_cover_the_full_range() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_2228, 0x00); // shrink protection
        bus.write(0x00_2226, 0x80); // and enable writes outright
        bus.write(0x41_0000, 0x99); // bank $41 = BW-RAM offset $10000
        assert_eq!(bus.read(0x41_0000), 0x99);
    }

    #[test]
    fn sa1_rom_banking_hirom_quarter_always_honors_the_bank_select_field() {
        let mut rom = vec![0u8; 0x20_0000]; // 2MB: room for ROM slots 0 and 1
        write_sa1_header(&mut rom);
        rom[0x10_0000..0x10_0003].copy_from_slice(&[0x11, 0x22, 0x33]); // ROM slot 1
        let cartridge = Cartridge::from_bytes(&rom).expect("valid SA-1 ROM");
        let mut bus = SnesSystemBus::new(cartridge);

        bus.write(0x00_2220, 0x01); // CXB: slot 1 (bit 7 clear)
        assert_eq!(bus.read(0xC0_0000), 0x11);
        assert_eq!(bus.read(0xC0_0001), 0x22);
    }

    #[test]
    fn sa1_rom_banking_lorom_quarter_remaps_once_bit7_is_set() {
        let mut rom = vec![0u8; 0x20_0000]; // 2MB: room for ROM slots 0 and 1
        write_sa1_header(&mut rom);
        rom[0x10_0000] = 0xAB; // ROM slot 1, byte 0
        let cartridge = Cartridge::from_bytes(&rom).expect("valid SA-1 ROM");
        let mut bus = SnesSystemBus::new(cartridge);

        bus.write(0x00_2220, 0x81); // CXB: slot 1, bit 7 set (remap LoROM too)
        assert_eq!(bus.read(0x00_8000), 0xAB);
    }

    #[test]
    fn sa1_irq_vector_override_redirects_00ffee_ffef_to_siv() {
        let bus = SnesSystemBus::new(sa1_test_cart());
        // Before the override switch (SCNT bit 6) is set, $00FFEE/FFEF read real ROM (zeroed).
        assert_eq!(bus.read(0x00_FFEE), 0x00);

        bus.write_sa1_side_register_for_tests(0x220E, 0x34); // SIV low
        bus.write_sa1_side_register_for_tests(0x220F, 0x12); // SIV high
        bus.write_sa1_side_register_for_tests(0x2209, 0x40); // SCNT bit 6: enable IRQ vector override
        assert_eq!(bus.read(0x00_FFEE), 0x34);
        assert_eq!(bus.read(0x00_FFEF), 0x12);
        assert_eq!(
            bus.read_for_debugger(0x00_FFEE),
            0x34,
            "debugger path sees the same override"
        );
    }

    #[test]
    fn sa1_nmi_vector_override_redirects_00ffea_ffeb_to_snv() {
        let bus = SnesSystemBus::new(sa1_test_cart());
        bus.write_sa1_side_register_for_tests(0x220C, 0x78); // SNV low
        bus.write_sa1_side_register_for_tests(0x220D, 0x56); // SNV high
        bus.write_sa1_side_register_for_tests(0x2209, 0x10); // SCNT bit 4: enable NMI vector override
        assert_eq!(bus.read(0x00_FFEA), 0x78);
        assert_eq!(bus.read(0x00_FFEB), 0x56);
    }

    #[test]
    fn sa1_vector_override_does_not_affect_non_sa1_cartridges() {
        let bus = SnesSystemBus::new(lorom_test_cart());
        assert_eq!(bus.read(0x00_FFEE), 0x00);
    }

    #[test]
    fn sa1_irq_from_sa1_asserts_main_bus_poll_irq_once_enabled() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write_sa1_side_register_for_tests(0x2209, 0x80); // SCNT: SA-1 raises IRQ
        assert!(!bus.poll_irq(), "SIE not yet enabled");

        bus.write(0x00_2201, 0x80); // SIE: SNES side enables IRQ-from-SA-1
        assert!(bus.poll_irq());

        bus.write(0x00_2202, 0x80); // SIC: acknowledge
        assert!(!bus.poll_irq());
    }

    #[test]
    fn sa1_sfr_reflects_message_and_pending_from_scnt() {
        let bus = SnesSystemBus::new(sa1_test_cart());
        bus.write_sa1_side_register_for_tests(0x2209, 0x87); // message=7, IRQ trigger
        assert_eq!(bus.read(0x00_2300), 0x87);
    }

    #[test]
    fn sa1_230e_version_code_register_always_reads_open_bus() {
        // Confirmed by bsnes's `SA1::readIOCPU` ("does not actually exist on real hardware ...
        // always returns open bus") and fullsnes ("Existing value(s) are unknown") -- unlike
        // every other SA-1 register, there is deliberately no read arm for $230E at all.
        let bus = SnesSystemBus::new(sa1_test_cart());
        bus.mdr.set(0xA5);
        assert_eq!(bus.read(0x00_230E), 0xA5);
    }

    /// Writes a minimal valid SA-1 LoROM header into `rom` (64 KiB+, chipset `$35`), matching
    /// the pattern in [`sa1_test_cart`] but as a free function so ROM-banking tests can build a
    /// larger backing buffer (needed to address ROM slot 1 at file offset `$100000`).
    fn write_sa1_header(rom: &mut [u8]) {
        let base = 0x7FC0;
        rom[base..base + 21].copy_from_slice(b"SYSTEM BUS TEST      ");
        rom[base + 0x3C] = 0x00;
        rom[base + 0x3D] = 0x80;
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = 0x35;
        rom[base + 0x17] = 0x07;
        rom[base + 0x18] = 0x00;
        rom[base + 0x1C] = 0x34;
        rom[base + 0x1D] = 0x12;
        rom[base + 0x1E] = 0xCB;
        rom[base + 0x1F] = 0xED;
    }

    #[test]
    fn save_state_round_trips_sa1_memory_control_and_bwram() {
        let mut bus = SnesSystemBus::new(sa1_test_cart_with_bwram());
        bus.write(0x00_2228, 0x00); // shrink BWPA protection
        bus.write(0x00_2226, 0x80); // SBWE
        bus.write(0x00_2224, 0x03); // BMAPS
        bus.write(0x00_2220, 0x81); // CXB: slot 1, LoROM remap enabled
        bus.write(0x00_6000, 0x5A); // BW-RAM byte via the (now block-3) window

        let state = bus.capture_state();
        let mut restored = SnesSystemBus::new(sa1_test_cart_with_bwram());
        restored.restore_state(&state).expect("restore");

        assert_eq!(restored.read(0x00_6000), 0x5A);
        // Protection state must survive: still shrunk to 256 bytes, still write-enabled.
        restored.write(0x00_6100, 0x11);
        assert_eq!(restored.read(0x00_6100), 0x11);
    }

    #[test]
    fn save_state_round_trips_sa1_cross_cpu_interrupt_pending_flags() {
        let mut bus = SnesSystemBus::new(sa1_test_cart());
        bus.write(0x00_2200, 0x90); // CCNT: latch sa1_irq_pending and sa1_nmi_pending
        bus.write_sa1_side_register_for_tests(0x2209, 0x80); // SCNT: latch snes_irq_pending

        let state = bus.capture_state();
        let mut restored = SnesSystemBus::new(sa1_test_cart());
        restored.restore_state(&state).expect("restore");

        let registers = restored
            .sa1_registers
            .as_ref()
            .expect("SA-1 cart should have control registers")
            .borrow();
        assert!(registers.sa1_irq_pending());
        assert!(registers.sa1_nmi_pending());
        assert!(registers.snes_irq_pending());
    }
}
