//! SNES APU (Audio Processing Unit) bootstrap path.
//!
//! This slice wires the 64 KB ARAM, clean-room IPL boot ROM overlay, SPC700 CPU,
//! and the four communication ports (`$2140-$2143` <-> `$F4-$F7`).

use crate::trace_apu;

pub mod debug;
pub mod dsp;
pub mod ipl;
pub mod spc700;
pub mod timers;

use crate::platform::config::RamInitMode;
use crate::snes::apu::dsp::Sdsp;
use crate::snes::ppu::SnesVideoRegion;
use serde::{Deserialize, Serialize};
use spc700::{Spc700, Spc700Bus};
use std::collections::VecDeque;
use timers::SpcTimers;

const ARAM_SIZE: usize = 0x1_0000;
const MAX_PENDING_SAMPLES: usize = 16_384;
const NATIVE_AUDIO_SAMPLE_RATE_HZ: f32 = 32_000.0;
// SPC clock ratio vs the 21.477 MHz master clock. Real consoles run the
// APU slightly fast: ~32040 Hz DSP sample rate = 1,025,280 SPC cycles/s
// (Mesen2's default via SpcClockSpeedAdjustment = 40), not the nominal
// 1.024 MHz. blargg's measurement ROMs and spc_dsp6 (#2914) are sensitive
// to the exact host<->SPC phase relationship and match Mesen's reference
// runs only at this exact ratio, including the denominator: the NTSC
// master clock rate is 21,477,270 Hz (Mesen2
// SnesConsole::GetMasterClockRate), not the often-quoted 21,477,272.
// The 2-count difference drifts the SPC grid by ~1 half-cycle per 100M
// master clocks and flips handshake-latch verdicts at knife-edge writes
// (#2914 round 13).
const SPC_PER_MASTER_NUM: i64 = 1_025_280;
const SPC_PER_MASTER_DEN_NTSC: i64 = 21_477_270;
// PAL consoles clock the 65816 side from a slower crystal (Mesen2
// `SnesConsole::UpdateRegion`: 21,281,370 Hz), while the APU keeps its own
// 24.576 MHz crystal. The SPC700 therefore runs ~0.92% fast relative to the
// CPU on PAL hardware -- only the denominator moves, never the numerator.
const SPC_PER_MASTER_DEN_PAL: i64 = 21_281_370;

const fn spc_per_master_den(region: SnesVideoRegion) -> i64 {
    match region {
        SnesVideoRegion::Ntsc => SPC_PER_MASTER_DEN_NTSC,
        SnesVideoRegion::Pal => SPC_PER_MASTER_DEN_PAL,
    }
}

fn default_test_reg() -> u8 {
    0x0A
}

/// fullsnes TEST $F0:
///   bit 0 = Timer-Enable  (0=Normal/timers work, 1=Timers don't work)
///   bit 3 = Timer-Disable (0=Timers don't work,  1=Normal/timers work)
/// Both must be in the "Normal" state for timers to count.
fn test_reg_allows_timers(test: u8) -> bool {
    (test & 0x01 == 0) && (test & 0x08 != 0)
}

fn default_pending_samples() -> Vec<(f32, f32)> {
    Vec::new()
}

fn sanitize_non_negative_f32(value: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        0.0
    }
}

fn sanitize_positive_f32(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SnesApuState {
    #[serde(default)]
    pub aram: Vec<u8>,
    #[serde(default)]
    pub main_to_spc_ports: [u8; 4],
    #[serde(default)]
    pub main_to_spc_latch: [u8; 4],
    #[serde(default)]
    pub pending_main_port_update: bool,
    /// $F8/$F9 register values (None in save-states predating them; the
    /// RAM bytes underneath are the faithful legacy fallback).
    #[serde(default)]
    pub aux_regs: Option<[u8; 2]>,
    #[serde(default)]
    pub spc_to_main_ports: [u8; 4],
    #[serde(default)]
    pub control: u8,
    #[serde(default = "default_test_reg")]
    pub test: u8,
    #[serde(default)]
    pub spc_cycle_budget: i64,
    #[serde(default)]
    pub timers: SpcTimers,
    #[serde(default)]
    pub dsp: Sdsp,
    #[serde(default)]
    pub dsp_addr: u8,
    #[serde(default)]
    pub spc700: spc700::Spc700State,
    #[serde(default)]
    pub sample_acc: f32,
    #[serde(default)]
    pub cycles_per_sample: f32,
    #[serde(default)]
    pub native_sample_acc: f32,
    #[serde(default)]
    pub native_cycles_per_sample: f32,
    #[serde(default)]
    pub resample_phase: f32,
    #[serde(default = "default_pending_samples")]
    pub pending_samples: Vec<(f32, f32)>,
    /// Whether the SPC700 has deadlocked on the glitchy internal-speed divider.
    /// Absent from older states, which were all saved running.
    #[serde(default)]
    pub spc_frozen: bool,
}

/// SNES APU bootstrap model: SPC700 + ARAM + IPL overlay + communication ports.
#[derive(Debug, Clone)]
pub struct SnesApu {
    spc700: Spc700,
    aram: [u8; ARAM_SIZE],
    ipl: [u8; 64],
    main_to_spc_ports: [u8; 4],
    /// Latest 65816-written port values (Mesen `NewCpuRegs`). CPU writes
    /// always land here first; they become SPC-visible in
    /// `main_to_spc_ports` either immediately (write in the first half of
    /// the current SPC cycle) or at the end of the next executed SPC cycle
    /// (write in the second half). See [`Self::write_main_port`].
    main_to_spc_latch: [u8; 4],
    /// `true` while a second-half CPU port write is waiting for the next
    /// SPC cycle boundary to become SPC-visible.
    pending_main_port_update: bool,
    /// $F8/$F9: dedicated registers (Mesen `Spc RamReg`). SPC writes also
    /// reach the RAM underneath; DSP echo writes only touch the RAM.
    aux_regs: [u8; 2],
    spc_to_main_ports: [u8; 4],
    /// Mirrors `$F1` control bits. Bit 7 toggles IPL overlay at `$FFC0-$FFFF`.
    control: u8,
    /// Mirrors `$F0` test bits.
    test: u8,
    /// `true` once the SPC700 has deadlocked after selecting the glitchy
    /// internal-speed divider (value 2). See [`SpcBusView::internal_speed_freeze`].
    spc_frozen: bool,
    timers: SpcTimers,
    /// Signed budget in numerator units for fractional SPC catch-up.
    spc_cycle_budget: i64,
    /// Master clocks per second on the console this APU is wired into: the
    /// denominator of the SPC-cycles-per-master-clock ratio and the divisor
    /// for audio sample pacing. Region-dependent, see [`spc_per_master_den`].
    spc_per_master_den: i64,
    /// SPC cycles executed since power-on: the debugger's `Cycles`, and what
    /// tests observe the clock ratio by. Not saved: a restored state counts afresh.
    spc_cycles_executed: u64,
    /// The debugger's SPC700 stops (nr-hhfy.5); `None` unless it arms them.
    debug: Option<Box<debug::SpcDebug>>,
    dsp: Sdsp,
    dsp_addr: u8,
    sample_acc: f32,
    cycles_per_sample: f32,
    native_sample_acc: f32,
    native_cycles_per_sample: f32,
    native_samples: VecDeque<(f32, f32)>,
    resample_phase: f32,
    pending_samples: VecDeque<(f32, f32)>,
}

impl SnesApu {
    pub fn new(ipl: Option<[u8; 64]>) -> Self {
        Self::new_with_region(ipl, SnesVideoRegion::Ntsc)
    }

    pub fn new_with_region(ipl: Option<[u8; 64]>, video_region: SnesVideoRegion) -> Self {
        let den = spc_per_master_den(video_region);
        let mut apu = Self {
            spc700: Spc700::new(),
            aram: [0; ARAM_SIZE],
            ipl: ipl.unwrap_or(ipl::EMBEDDED_IPL),
            main_to_spc_ports: [0; 4],
            main_to_spc_latch: [0; 4],
            pending_main_port_update: false,
            aux_regs: [0; 2],
            spc_to_main_ports: [0; 4],
            control: 0xB0,
            test: default_test_reg(),
            spc_frozen: false,
            timers: SpcTimers::default(),
            spc_cycle_budget: 0,
            spc_per_master_den: den,
            spc_cycles_executed: 0,
            debug: None,
            dsp: Sdsp::new(),
            dsp_addr: 0,
            sample_acc: 0.0,
            cycles_per_sample: 0.0,
            native_sample_acc: 0.0,
            native_cycles_per_sample: den as f32 / NATIVE_AUDIO_SAMPLE_RATE_HZ,
            native_samples: VecDeque::with_capacity(MAX_PENDING_SAMPLES),
            resample_phase: 0.0,
            pending_samples: VecDeque::with_capacity(MAX_PENDING_SAMPLES),
        };
        apu.aram[0x00F8] = 0x00;
        apu.aram[0x00F9] = 0x00;
        apu.reset_spc700();
        apu
    }

    /// Retunes the SPC-to-master clock ratio and the audio sample pacing for
    /// `video_region`. Called on save-state restore, where the console's
    /// stored region is the authority: a state captured on PAL must resume at
    /// the PAL ratio even if the emulator happened to be constructed for NTSC.
    pub fn set_video_region(&mut self, video_region: SnesVideoRegion) {
        let den = spc_per_master_den(video_region);
        if den == self.spc_per_master_den {
            return;
        }
        // The output sample rate is a frontend setting expressed in Hz, so it
        // has to be re-derived against the new master clock rather than kept.
        let output_rate = (self.cycles_per_sample > 0.0)
            .then(|| self.spc_per_master_den as f32 / self.cycles_per_sample);
        self.spc_per_master_den = den;
        self.native_cycles_per_sample = den as f32 / NATIVE_AUDIO_SAMPLE_RATE_HZ;
        if let Some(rate) = output_rate {
            self.set_sample_rate(rate);
        }
    }

    pub fn read_main_port(&self, port: usize) -> u8 {
        self.spc_to_main_ports[port]
    }

    pub fn write_main_port(&mut self, port: usize, value: u8) {
        trace_apu!(3; "CPU->SPC port[{}] <= ${:02X}", port, value);
        if self.main_to_spc_latch[port] == value {
            return;
        }
        self.main_to_spc_latch[port] = value;
        // CPU writes are latched at the SPC's 2.048 MHz input clock (2 latch
        // ticks per SPC cycle): a write landing in the first half of the
        // current SPC cycle is SPC-visible immediately, otherwise only at
        // the end of the next executed SPC cycle. `budget/DEN` is the
        // fractional position of the master clock inside the current SPC
        // cycle, so "first half" is `2*budget <= DEN`.
        if 2 * self.spc_cycle_budget <= self.spc_per_master_den {
            self.main_to_spc_ports[port] = value;
        } else {
            self.pending_main_port_update = true;
        }
    }

    pub fn read_spc_port(&self, port: usize) -> u8 {
        self.main_to_spc_ports[port]
    }

    pub fn write_spc_port(&mut self, port: usize, value: u8) {
        self.spc_to_main_ports[port] = value;
    }

    pub fn tick(&mut self) {
        self.spc_cycle_budget += SPC_PER_MASTER_NUM;

        while self.spc_cycle_budget >= self.spc_per_master_den {
            // The SPC700 deadlocks permanently once the glitchy internal-speed
            // divider (value 2) has been engaged during an internal access
            // (blargg `speed_2_freezes`). Keep draining the budget so the rest
            // of the system advances, but never execute the halted core.
            if self.spc_frozen {
                self.spc_cycle_budget -= self.spc_per_master_den;
                continue;
            }
            // Held at a debugger stop: the budget is kept, so the SPC700 catches
            // up the cycles it missed once it is released.
            if self.debug.is_some() && self.debug_holds_here() {
                break;
            }
            self.run_spc_cycle();
        }

        self.step_audio_clock();
    }

    /// Run one SPC700 cycle and charge it to the budget.
    ///
    /// Universal per-cycle stepping (#2938): every SPC700 opcode has a cycle
    /// script, so the core executes exactly one bus access per call on the true
    /// master-clock grid. The atomic `Spc700::step` path remains only as the
    /// reference for the script equivalence tests.
    #[inline]
    fn run_spc_cycle(&mut self) {
        let (consumed_cycles, wrote) = {
            let mut bus_view = SpcBusView {
                consumed_cycles: 0,
                aram: &mut self.aram,
                ipl: &self.ipl,
                main_to_spc_ports: &mut self.main_to_spc_ports,
                main_to_spc_latch: &mut self.main_to_spc_latch,
                aux_regs: &mut self.aux_regs,
                spc_to_main_ports: &mut self.spc_to_main_ports,
                control: &mut self.control,
                test: &mut self.test,
                timers: &mut self.timers,
                dsp: &mut self.dsp,
                dsp_addr: &mut self.dsp_addr,
                frozen: &mut self.spc_frozen,
                tick_timers: true,
                last_write: None,
            };
            self.spc700.step_one_cycle(&mut bus_view);
            // One micro-op = one bus access, stretched by the TEST
            // wait states (see SpcBusView::consumed_cycles).
            (
                i64::from(bus_view.consumed_cycles.max(1)),
                bus_view.last_write,
            )
        };
        self.spc_cycle_budget -= consumed_cycles * self.spc_per_master_den;
        self.spc_cycles_executed += consumed_cycles as u64;

        // A second-half CPU port write becomes SPC-visible at the end of
        // the next executed SPC cycle (see `write_main_port`).
        if self.pending_main_port_update {
            self.main_to_spc_ports = self.main_to_spc_latch;
            self.pending_main_port_update = false;
        }
        if let (Some(debug), Some(addr)) = (self.debug.as_deref_mut(), wrote) {
            debug.note_write(addr);
        }
    }

    /// SPC700 cycles executed since power-on. Lets a test observe the
    /// SPC-to-master clock ratio directly rather than inferring it.
    #[cfg(test)]
    pub(crate) fn spc_cycles_executed_for_test(&self) -> u64 {
        self.spc_cycles_executed
    }

    /// Number of 32 kHz DSP samples produced since power-on (the raw native
    /// stream, before any frontend resampling).
    #[cfg(test)]
    pub(crate) fn native_sample_count_for_test(&self) -> usize {
        self.native_samples.len()
    }

    /// Queued resampled output samples awaiting the frontend.
    #[cfg(test)]
    pub(crate) fn pending_sample_count_for_test(&self) -> usize {
        self.pending_samples.len()
    }

    /// The configured output sample rate in Hz, recovered from the
    /// master-clocks-per-sample pacing value. 0 when output resampling has
    /// not been configured.
    #[cfg(test)]
    pub(crate) fn output_sample_rate_for_test(&self) -> f32 {
        if self.cycles_per_sample <= 0.0 {
            return 0.0;
        }
        self.spc_per_master_den as f32 / self.cycles_per_sample
    }

    /// Applies the configured power-on pattern to ARAM.
    ///
    /// ARAM is the only hardware RAM the APU owns. The IPL boot ROM is a
    /// constant overlay, and the ports, control/test registers and timers have
    /// defined power-on values that the boot handshake depends on, so none of
    /// them are touched here. Mesen2 does the same: `Spc::Spc` calls
    /// `InitializeRam(_ram, SpcRamSize)` and nothing else.
    pub fn initialize_power_on_ram(&mut self, mode: RamInitMode) {
        crate::platform::ram_init::initialize_ram(&mut self.aram, mode);
    }

    /// Read the byte at `addr` from the SPC700 address space without ticking
    /// timers or moving any other state (no read side effects).
    fn peek_opcode_at(&self, addr: u16) -> u8 {
        match addr {
            0x00F4..=0x00F7 => self.main_to_spc_ports[(addr - 0x00F4) as usize],
            0x00F8..=0x00F9 => self.aux_regs[(addr - 0x00F8) as usize],
            0xFFC0..=0xFFFF if self.control & 0x80 != 0 => self.ipl[(addr - 0xFFC0) as usize],
            _ => self.aram[addr as usize],
        }
    }

    #[cfg(test)]
    pub(crate) fn peek_spc_memory_for_debug(&self, addr: u16) -> u8 {
        self.peek_opcode_at(addr)
    }

    pub fn capture_state(&self) -> SnesApuState {
        // Every field is named, so a new one fails to build until it is saved or marked transient.
        let &Self {
            ref spc700,
            ref aram,
            ipl: _, // transient: IPL ROM image, not machine state
            main_to_spc_ports,
            main_to_spc_latch,
            pending_main_port_update,
            aux_regs,
            spc_to_main_ports,
            control,
            test,
            spc_frozen,
            ref timers,
            spc_cycle_budget,
            spc_per_master_den: _, // derived: retuned from the saved video region before restore
            spc_cycles_executed: _, // transient: the debugger's cycle count, restarted on restore
            debug: _,              // transient: the debugger's SPC700 stops, disarmed on restore
            ref dsp,
            dsp_addr,
            sample_acc,
            cycles_per_sample,
            native_sample_acc,
            native_cycles_per_sample,
            native_samples: _, // transient: resampler input, cleared on restore
            resample_phase,
            ref pending_samples,
        } = self;
        SnesApuState {
            aram: aram.to_vec(),
            main_to_spc_ports,
            main_to_spc_latch,
            pending_main_port_update,
            aux_regs: Some(aux_regs),
            spc_to_main_ports,
            control,
            test,
            spc_cycle_budget,
            timers: timers.clone(),
            dsp: dsp.clone(),
            dsp_addr,
            spc700: spc700.capture_state(),
            sample_acc,
            cycles_per_sample,
            native_sample_acc,
            native_cycles_per_sample,
            resample_phase,
            pending_samples: pending_samples.iter().copied().collect(),
            spc_frozen,
        }
    }

    pub fn restore_state(&mut self, state: &SnesApuState) -> Result<(), String> {
        // Every saved field is named; one never restored is an unused binding the gate rejects.
        let &SnesApuState {
            ref aram,
            main_to_spc_ports,
            main_to_spc_latch,
            pending_main_port_update,
            aux_regs,
            spc_to_main_ports,
            control,
            test,
            spc_cycle_budget,
            ref timers,
            ref dsp,
            dsp_addr,
            ref spc700,
            sample_acc,
            cycles_per_sample,
            native_sample_acc,
            native_cycles_per_sample,
            resample_phase,
            ref pending_samples,
            spc_frozen,
        } = state;
        if !aram.is_empty() && aram.len() != ARAM_SIZE {
            return Err(format!(
                "APU ARAM size mismatch (expected {ARAM_SIZE}, found {})",
                aram.len()
            ));
        }
        // The debugger's cycle count and stops are not saved: a restored machine counts
        // afresh, and the debugger arms its stops again before it runs.
        self.spc_cycles_executed = 0;
        self.debug = None;
        if aram.is_empty() {
            // Backward-compat: older save-states didn't include APU ARAM/control.
            self.aram = [0; ARAM_SIZE];
            self.aram[0x00F8] = 0x00;
            self.aram[0x00F9] = 0x00;
            self.main_to_spc_ports = [0; 4];
            self.main_to_spc_latch = [0; 4];
            self.pending_main_port_update = false;
            self.spc_to_main_ports = [0; 4];
            self.control = 0xB0;
            self.test = default_test_reg();
            self.spc_cycle_budget = 0;
            self.timers = SpcTimers::default();
            self.dsp = Sdsp::new();
            self.dsp_addr = 0;
            self.sample_acc = 0.0;
            self.cycles_per_sample = 0.0;
            self.native_sample_acc = 0.0;
            self.native_cycles_per_sample =
                self.spc_per_master_den as f32 / NATIVE_AUDIO_SAMPLE_RATE_HZ;
            self.native_samples.clear();
            self.resample_phase = 0.0;
            self.pending_samples.clear();
            self.reset_spc700();
            return Ok(());
        }

        if aram.len() == ARAM_SIZE {
            self.aram.copy_from_slice(aram);
        }
        let mut normalized_dsp = dsp.clone();
        normalized_dsp.normalize_after_restore()?;
        let restored_dsp_addr = dsp_addr;

        self.main_to_spc_ports = main_to_spc_ports;
        // Backward-compat: save-states predating the CPU write latch default
        // it to zeros. In the current format a zero latch alongside nonzero
        // visible ports can only occur with an update pending, so a
        // no-pending mismatch identifies a legacy state; seed the latch from
        // the visible values.
        self.main_to_spc_latch = if !pending_main_port_update
            && main_to_spc_latch == [0; 4]
            && main_to_spc_ports != [0; 4]
        {
            main_to_spc_ports
        } else {
            main_to_spc_latch
        };
        self.pending_main_port_update = pending_main_port_update;
        self.aux_regs = aux_regs.unwrap_or([self.aram[0x00F8], self.aram[0x00F9]]);
        self.spc_to_main_ports = spc_to_main_ports;
        self.control = control;
        self.test = test;
        self.spc_cycle_budget = spc_cycle_budget;
        self.timers = timers.clone();
        // Older save-states predate the serialized timer global gate; always
        // re-derive it from the restored TEST value (without running the
        // edge detector, so no tick is injected by the restore itself).
        self.timers
            .restore_global_enabled(test_reg_allows_timers(self.test));
        self.dsp = normalized_dsp;
        self.dsp_addr = restored_dsp_addr;
        self.sample_acc = sanitize_non_negative_f32(sample_acc);
        self.cycles_per_sample = sanitize_non_negative_f32(cycles_per_sample);
        self.native_sample_acc = sanitize_non_negative_f32(native_sample_acc);
        self.native_cycles_per_sample = sanitize_positive_f32(
            native_cycles_per_sample,
            self.spc_per_master_den as f32 / NATIVE_AUDIO_SAMPLE_RATE_HZ,
        );
        self.resample_phase = sanitize_non_negative_f32(resample_phase);
        self.native_samples.clear();
        self.pending_samples = pending_samples
            .iter()
            .copied()
            .take(MAX_PENDING_SAMPLES)
            .collect();
        self.spc700.restore_state(spc700);
        self.spc_frozen = spc_frozen;
        Ok(())
    }

    /// Console reset: the /RES line resets the S-SMP alongside the 65816
    /// (Mesen `Spc::Reset`). Ports clear in both directions (including the
    /// CPU write latch), timers restart, the DSP restarts its pipeline with
    /// FLG acting as $E0 (registers otherwise preserved), the SPC clock
    /// re-anchors to the reset instant, and the SPC700 re-runs its reset
    /// vector fetch. ARAM contents survive, as on hardware. The debugger's
    /// stops are disarmed, and a held SPC700 released: they belong to the run
    /// before, and the debugger arms them again before it runs.
    pub fn reset(&mut self) {
        self.debug = None;
        self.main_to_spc_ports = [0; 4];
        self.main_to_spc_latch = [0; 4];
        self.pending_main_port_update = false;
        self.spc_to_main_ports = [0; 4];
        self.control = 0xB0;
        self.timers = SpcTimers::default();
        self.timers
            .restore_global_enabled(test_reg_allows_timers(self.test));
        self.dsp.reset();
        self.spc_cycle_budget = 0;
        self.reset_spc700();
    }

    fn reset_spc700(&mut self) {
        self.spc_frozen = false;
        let mut bus_view = SpcBusView {
            consumed_cycles: 0,
            aram: &mut self.aram,
            ipl: &self.ipl,
            main_to_spc_ports: &mut self.main_to_spc_ports,
            main_to_spc_latch: &mut self.main_to_spc_latch,
            aux_regs: &mut self.aux_regs,
            spc_to_main_ports: &mut self.spc_to_main_ports,
            control: &mut self.control,
            test: &mut self.test,
            timers: &mut self.timers,
            dsp: &mut self.dsp,
            dsp_addr: &mut self.dsp_addr,
            frozen: &mut self.spc_frozen,
            tick_timers: true,
            last_write: None,
        };
        self.spc700.reset(&mut bus_view);
        // The reset vector fetch at $FFFE/$FFFF occupies the first 2 SPC
        // cycles: the two bus reads above step the DSP and the timer
        // prescalers, and the budget charge delays the first instruction
        // accordingly (#2914/#2938, Mesen-verified).
        self.spc_cycle_budget -= 2 * self.spc_per_master_den;
    }

    fn step_audio_clock(&mut self) {
        self.step_native_audio_clock();
        self.step_output_audio_clock();
    }

    fn render_stereo_sample_internal(&mut self) -> (f32, f32) {
        self.dsp.current_stereo_sample()
    }

    fn step_native_audio_clock(&mut self) {
        if self.native_cycles_per_sample <= 0.0 {
            return;
        }
        self.native_sample_acc += 1.0;
        while self.native_sample_acc >= self.native_cycles_per_sample {
            self.native_sample_acc -= self.native_cycles_per_sample;
            if self.native_samples.len() < MAX_PENDING_SAMPLES {
                let sample = self.render_stereo_sample_internal();
                self.native_samples.push_back(sample);
            } else {
                break;
            }
        }
    }

    fn step_output_audio_clock(&mut self) {
        if self.cycles_per_sample <= 0.0 {
            return;
        }
        self.sample_acc += 1.0;
        while self.sample_acc >= self.cycles_per_sample {
            self.sample_acc -= self.cycles_per_sample;
            let Some(sample) = self.resample_native_audio() else {
                break;
            };
            if self.pending_samples.len() < MAX_PENDING_SAMPLES {
                self.pending_samples.push_back(sample);
            } else {
                break;
            }
        }
    }

    fn resample_native_audio(&mut self) -> Option<(f32, f32)> {
        let first = *self.native_samples.front()?;
        let second = if self.native_samples.len() > 1 {
            self.native_samples[1]
        } else {
            first
        };
        let t = self.resample_phase.clamp(0.0, 1.0);
        let left = first.0 + (second.0 - first.0) * t;
        let right = first.1 + (second.1 - first.1) * t;

        self.resample_phase += NATIVE_AUDIO_SAMPLE_RATE_HZ / self.cycles_per_sample_rate_hz();
        while self.resample_phase >= 1.0 && self.native_samples.len() > 1 {
            self.resample_phase -= 1.0;
            self.native_samples.pop_front();
        }
        Some((left, right))
    }

    fn cycles_per_sample_rate_hz(&self) -> f32 {
        if self.cycles_per_sample <= 0.0 {
            return NATIVE_AUDIO_SAMPLE_RATE_HZ;
        }
        self.spc_per_master_den as f32 / self.cycles_per_sample
    }

    pub fn sample_ready(&self) -> bool {
        !self.pending_samples.is_empty()
    }

    pub fn take_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.pending_samples.pop_front()
    }

    pub fn take_sample(&mut self) -> Option<f32> {
        self.take_stereo_sample()
            .map(|(left, right)| (left + right) * 0.5)
    }

    pub fn set_sample_rate(&mut self, rate: f32) {
        if !rate.is_finite() || rate <= 0.0 {
            return;
        }
        self.cycles_per_sample = self.spc_per_master_den as f32 / rate;
        self.sample_acc = 0.0;
        self.resample_phase = 0.0;
        self.pending_samples.clear();
    }

    #[cfg(test)]
    pub(crate) fn read_spc_memory_for_test(&mut self, addr: u16) -> u8 {
        let mut bus_view = SpcBusView {
            consumed_cycles: 0,
            aram: &mut self.aram,
            ipl: &self.ipl,
            main_to_spc_ports: &mut self.main_to_spc_ports,
            main_to_spc_latch: &mut self.main_to_spc_latch,
            aux_regs: &mut self.aux_regs,
            spc_to_main_ports: &mut self.spc_to_main_ports,
            control: &mut self.control,
            test: &mut self.test,
            timers: &mut self.timers,
            dsp: &mut self.dsp,
            dsp_addr: &mut self.dsp_addr,
            frozen: &mut self.spc_frozen,
            tick_timers: true,
            last_write: None,
        };
        bus_view.read(addr)
    }

    #[cfg(test)]
    pub(crate) fn write_spc_memory_for_test(&mut self, addr: u16, value: u8) {
        let mut bus_view = SpcBusView {
            consumed_cycles: 0,
            aram: &mut self.aram,
            ipl: &self.ipl,
            main_to_spc_ports: &mut self.main_to_spc_ports,
            main_to_spc_latch: &mut self.main_to_spc_latch,
            aux_regs: &mut self.aux_regs,
            spc_to_main_ports: &mut self.spc_to_main_ports,
            control: &mut self.control,
            test: &mut self.test,
            timers: &mut self.timers,
            dsp: &mut self.dsp,
            dsp_addr: &mut self.dsp_addr,
            frozen: &mut self.spc_frozen,
            tick_timers: true,
            last_write: None,
        };
        bus_view.write(addr, value);
    }

    #[cfg(test)]
    pub(crate) fn advance_spc_bus_cycles_for_test(&mut self, cycles: usize) {
        let mut bus_view = SpcBusView {
            consumed_cycles: 0,
            aram: &mut self.aram,
            ipl: &self.ipl,
            main_to_spc_ports: &mut self.main_to_spc_ports,
            main_to_spc_latch: &mut self.main_to_spc_latch,
            aux_regs: &mut self.aux_regs,
            spc_to_main_ports: &mut self.spc_to_main_ports,
            control: &mut self.control,
            test: &mut self.test,
            timers: &mut self.timers,
            dsp: &mut self.dsp,
            dsp_addr: &mut self.dsp_addr,
            frozen: &mut self.spc_frozen,
            tick_timers: true,
            last_write: None,
        };
        for _ in 0..cycles {
            bus_view.idle();
        }
    }

    #[cfg(test)]
    pub(crate) fn write_spc_control_for_test(&mut self, value: u8) {
        let mut bus_view = SpcBusView {
            consumed_cycles: 0,
            aram: &mut self.aram,
            ipl: &self.ipl,
            main_to_spc_ports: &mut self.main_to_spc_ports,
            main_to_spc_latch: &mut self.main_to_spc_latch,
            aux_regs: &mut self.aux_regs,
            spc_to_main_ports: &mut self.spc_to_main_ports,
            control: &mut self.control,
            test: &mut self.test,
            timers: &mut self.timers,
            dsp: &mut self.dsp,
            dsp_addr: &mut self.dsp_addr,
            frozen: &mut self.spc_frozen,
            tick_timers: true,
            last_write: None,
        };
        bus_view.write(0x00F1, value);
    }

    #[cfg(test)]
    pub(crate) fn dsp_phase_for_test(&self) -> u8 {
        self.dsp.phase()
    }

    /// Put `code` in audio RAM at `addr` and start the SPC700 there, between instructions.
    #[cfg(test)]
    pub(crate) fn load_spc_program_for_test(&mut self, addr: u16, code: &[u8]) {
        for (i, &byte) in code.iter().enumerate() {
            self.aram[usize::from(addr.wrapping_add(i as u16))] = byte;
        }
        self.spc700
            .load_state_for_processor_test(0, 0, 0, 0xEF, addr, 0);
    }

    #[cfg(test)]
    pub(crate) fn spc700_in_flight_for_test(&self) -> bool {
        self.spc700.has_in_progress_op()
    }

    #[cfg(test)]
    pub(crate) fn spc_frozen_for_test(&self) -> bool {
        self.spc_frozen
    }
}

struct SpcBusView<'a> {
    /// SMP core cycles consumed by bus accesses during the current
    /// `step_one_cycle` call (TEST wait states stretch each access to
    /// 1/2/5/10 cycles). The tick loop charges the budget with this so the
    /// per-cycle stepper honors wait states exactly like the atomic path.
    consumed_cycles: u8,
    aram: &'a mut [u8; ARAM_SIZE],
    ipl: &'a [u8; 64],
    main_to_spc_ports: &'a mut [u8; 4],
    main_to_spc_latch: &'a mut [u8; 4],
    aux_regs: &'a mut [u8; 2],
    spc_to_main_ports: &'a mut [u8; 4],
    control: &'a mut u8,
    test: &'a mut u8,
    timers: &'a mut SpcTimers,
    dsp: &'a mut Sdsp,
    dsp_addr: &'a mut u8,
    frozen: &'a mut bool,
    tick_timers: bool,
    /// The address the SPC700 wrote in this cycle, for the debugger's Write breakpoints.
    last_write: Option<u16>,
}

impl SpcBusView<'_> {
    fn ipl_enabled(&self) -> bool {
        *self.control & 0x80 != 0
    }

    fn test_reg(&self) -> u8 {
        *self.test
    }

    fn ram_write_enabled(&self) -> bool {
        // Per bsnes smp/memory.cpp `writeRAM`: a write only lands when
        // RAM-Writable (bit 1) is set AND RAM-Disable (bit 2) is clear.
        self.test_reg() & 0x02 != 0 && self.test_reg() & 0x04 == 0
    }

    fn ram_disabled(&self) -> bool {
        // Per bsnes smp/memory.cpp `readRAM`: when bit 2 is set, ARAM reads
        // return 0x5A (0xFF on mini-SNES). IPL ROM reads and I/O reads are
        // unaffected (the I/O range is handled by an explicit override path).
        self.test_reg() & 0x04 != 0
    }

    fn is_internal_wait_address(&self, addr: u16) -> bool {
        matches!(addr, 0x00F0..=0x00FF) || (0xFFC0..=0xFFFF).contains(&addr) && self.ipl_enabled()
    }

    /// `true` when this access must deadlock the SPC700 due to the glitchy
    /// internal-speed divider.
    ///
    /// Hardware quirk exercised by blargg's `speed_2_freezes` test: selecting
    /// internal-speed field value 2 (`$F0` bits 6-7 = `10`, clock divider 8) is
    /// glitchy and deterministically deadlocks the SPC700 as soon as it performs
    /// an internal-timed access (an idle cycle, an I/O register `$F0-$FF`, or an
    /// IPLROM fetch). Divider value 3 runs slow (~20 clocks/cycle) but keeps
    /// executing, and the external-speed field (bits 4-5) never triggers the
    /// freeze, so ordinary slow-speed tests are unaffected.
    fn internal_speed_freeze(&self, addr: Option<u16>) -> bool {
        let is_internal = addr.is_none_or(|address| self.is_internal_wait_address(address));
        is_internal && (self.test_reg() >> 6) & 0x03 == 2
    }

    fn get_wait_bits(&self, addr: Option<u16>) -> u8 {
        match addr {
            None => (self.test_reg() >> 6) & 0x03,
            Some(address) if self.is_internal_wait_address(address) => {
                (self.test_reg() >> 6) & 0x03
            }
            Some(_) => (self.test_reg() >> 4) & 0x03,
        }
    }

    fn wait_cycles_for_addr(&self, addr: Option<u16>) -> u8 {
        let wait_bits = self.get_wait_bits(addr);
        match wait_bits {
            0 => 1,
            1 => 2,
            2 => 5,
            _ => 10,
        }
    }

    fn timer_wait_cycles_for_addr(&self, addr: Option<u16>) -> u8 {
        let wait_bits = self.get_wait_bits(addr);
        // Timers use non-glitchy wait-state divisors (2,4,8,16) while SMP core
        // cycles use (2,4,10,20). This scale is normalized by /2 in this core.
        match wait_bits {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => 8,
        }
    }

    fn write_control(&mut self, value: u8) {
        let old_control = *self.control;
        *self.control = value;
        trace_apu!(
            4;
            "SPC write $F1 control ${:02X} -> ${:02X}",
            old_control,
            value
        );
        self.timers.write_control(old_control, value);
        // Clearing an input port pair resets both the SPC-visible values and
        // the CPU write latch (hardware clears CpuRegs and NewCpuRegs alike).
        if value & 0x10 != 0 {
            self.main_to_spc_ports[0] = 0;
            self.main_to_spc_ports[1] = 0;
            self.main_to_spc_latch[0] = 0;
            self.main_to_spc_latch[1] = 0;
        }
        if value & 0x20 != 0 {
            self.main_to_spc_ports[2] = 0;
            self.main_to_spc_ports[3] = 0;
            self.main_to_spc_latch[2] = 0;
            self.main_to_spc_latch[3] = 0;
        }
    }

    fn write_test(&mut self, value: u8) {
        *self.test = value;
        // Every TEST write re-evaluates the global timer gate and runs the
        // stage-1 edge detector: a stop while stage 1 is high injects one
        // target-counter clock (blargg test_timer_stop2). TnOUT is preserved.
        self.timers
            .set_global_enabled(test_reg_allows_timers(value));
    }

    fn tick_apu_cycles(&mut self, timer_cycles: u8) {
        if !self.tick_timers {
            return;
        }
        self.dsp.step_phase_with_memory(&mut self.aram[..]);
        // The timer prescalers always run; a TEST-register stop only gates
        // the edge detector inside SpcTimers (the stage-1 square wave keeps
        // toggling, as on hardware).
        for _ in 0..timer_cycles {
            self.timers.tick_cycle();
        }
    }

    fn tick_access_cycles_for_addr(&mut self, addr: Option<u16>) {
        self.consumed_cycles = self
            .consumed_cycles
            .saturating_add(self.wait_cycles_for_addr(addr));
        self.tick_apu_cycles(self.timer_wait_cycles_for_addr(addr));
    }
}

impl Spc700Bus for SpcBusView<'_> {
    fn read_cycles(&self, addr: u16) -> u8 {
        self.wait_cycles_for_addr(Some(addr))
    }

    fn read(&mut self, addr: u16) -> u8 {
        if self.internal_speed_freeze(Some(addr)) {
            *self.frozen = true;
        }
        self.tick_access_cycles_for_addr(Some(addr));
        let value = match addr {
            // I/O register reads ($F0-$FF) always return I/O values, not the RAM-disable
            // sentinel. Per bsnes smp/memory.cpp: readRAM is called first (returns $5A when
            // RAM-disabled), but readIO overrides for the entire $F0-$FF range.
            // $F0 TEST and $F1 CONTROL are write-only; reads return $00.
            0x00F0..=0x00F1 => 0x00,
            0x00F2 => *self.dsp_addr,
            0x00F3 => {
                let value = self.dsp.read_reg(*self.dsp_addr);
                // Level 4: DSP register polls are extremely frequent.
                trace_apu!(
                    4;
                    "SPC reads DSP[${:02X}] -> ${:02X} phase={}",
                    *self.dsp_addr,
                    value,
                    self.dsp.phase()
                );
                value
            }
            0x00F4..=0x00F7 => self.main_to_spc_ports[(addr - 0x00F4) as usize],
            // $F8-$F9 = AUXIO4/AUXIO5: dedicated registers (Mesen RamReg);
            // the RAM underneath is only reachable by the DSP.
            0x00F8..=0x00F9 => self.aux_regs[(addr - 0x00F8) as usize],
            // $FA-$FC = T0/T1/T2 targets (write-only; reads return 0x00)
            0x00FA..=0x00FC => 0x00,
            0x00FD..=0x00FF => self.timers.read_counter((addr - 0x00FD) as usize),
            0xFFC0..=0xFFFF if self.ipl_enabled() => self.ipl[(addr - 0xFFC0) as usize],
            _ if self.ram_disabled() => 0x5A,
            _ => self.aram[addr as usize],
        };
        if addr <= 0x0001 {
            trace_apu!(4; "SPC reads ARAM[${:04X}] -> ${:02X}", addr, value);
        }
        if (0x00F4..=0x00F7).contains(&addr) {
            trace_apu!(3; "SPC reads port[{}] -> ${:02X}", addr - 0x00F4, value);
        }
        value
    }

    fn write_cycles(&self, addr: u16) -> u8 {
        self.wait_cycles_for_addr(Some(addr))
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.last_write = Some(addr);
        if self.internal_speed_freeze(Some(addr)) {
            *self.frozen = true;
        }
        self.tick_access_cycles_for_addr(Some(addr));
        let write_enabled = self.ram_write_enabled();
        if write_enabled {
            self.aram[addr as usize] = value;
            if addr <= 0x0001 {
                trace_apu!(4; "SPC writes ARAM[${:04X}] = ${:02X}", addr, value);
            }
        } else if addr < 0x0100 {
            trace_apu!(
                4;
                "SPC RAM write blocked addr=${:04X} value=${:02X} test=${:02X}",
                addr,
                value,
                self.test_reg()
            );
        }
        match addr {
            0x00F0 => {
                self.write_test(value);
            }
            0x00F1 => self.write_control(value),
            0x00F2 => *self.dsp_addr = value,
            0x00F3 => {
                // Level 4: DSP register writes are extremely frequent.
                trace_apu!(
                    4;
                    "SPC writes DSP[${:02X}] = ${:02X} phase={}",
                    *self.dsp_addr,
                    value,
                    self.dsp.phase()
                );
                self.dsp.write_reg(*self.dsp_addr, value)
            }
            0x00F4..=0x00F7 => {
                let port_idx = (addr - 0x00F4) as usize;
                trace_apu!(2; "SPC writes port[{}] = ${:02X}", port_idx, value);
                self.spc_to_main_ports[port_idx] = value;
            }
            0x00F8..=0x00F9 => {
                self.aux_regs[(addr - 0x00F8) as usize] = value;
            }
            0x00FA..=0x00FC => {
                trace_apu!(4; "SPC write timer target ${:04X} = ${:02X}", addr, value);
                self.timers.write_target((addr - 0x00FA) as usize, value);
            }
            _ => {}
        }
    }

    fn idle_cycles(&self) -> u8 {
        self.wait_cycles_for_addr(None)
    }

    fn idle(&mut self) {
        if self.internal_speed_freeze(None) {
            *self.frozen = true;
        }
        self.tick_access_cycles_for_addr(None);
    }

    fn dummy_read(&mut self, addr: u16) {
        if self.internal_speed_freeze(None) {
            *self.frozen = true;
        }
        self.tick_access_cycles_for_addr(Some(addr));
    }
}

#[cfg(test)]
mod tests {
    use super::{RamInitMode, SnesApu, SnesApuState};
    use crate::snes::ppu::SnesVideoRegion;

    #[test]
    fn power_on_zero_mode_clears_aram() {
        let mut apu = SnesApu::new(None);
        apu.initialize_power_on_ram(RamInitMode::SeededRandom(7));

        apu.initialize_power_on_ram(RamInitMode::Zero);

        assert!(
            apu.aram.iter().all(|&byte| byte == 0x00),
            "ARAM should be all zero after a Zero power-on fill"
        );
    }

    #[test]
    fn power_on_seeded_mode_fills_aram_deterministically() {
        let mut first = SnesApu::new(None);
        let mut same_seed = SnesApu::new(None);
        let mut other_seed = SnesApu::new(None);
        first.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        same_seed.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        other_seed.initialize_power_on_ram(RamInitMode::SeededRandom(43));

        assert!(
            first.aram.iter().any(|&byte| byte != 0x00),
            "ARAM was left zeroed -- it is not wired into the power-on fill"
        );
        assert_eq!(
            first.aram, same_seed.aram,
            "ARAM must be reproducible for the same seed"
        );
        assert_ne!(
            first.aram, other_seed.aram,
            "ARAM must differ for a different seed"
        );
    }

    #[test]
    fn power_on_fill_preserves_the_boot_handshake_state() {
        // Only ARAM is hardware RAM here. The IPL overlay, the four ports and
        // the control/test registers have defined power-on values the boot
        // handshake depends on, so the fill must leave them alone.
        let reference = SnesApu::new(None);
        let mut apu = SnesApu::new(None);

        apu.initialize_power_on_ram(RamInitMode::SeededRandom(42));

        assert_eq!(apu.ipl, reference.ipl, "the IPL boot ROM is not RAM");
        assert_eq!(apu.control, reference.control, "$F1 CONTROL must survive");
        assert_eq!(apu.test, reference.test, "$F0 TEST must survive");
        assert_eq!(apu.main_to_spc_ports, reference.main_to_spc_ports);
        assert_eq!(apu.spc_to_main_ports, reference.spc_to_main_ports);
        assert_eq!(apu.aux_regs, reference.aux_regs, "$F8/$F9 must survive");
    }

    /// Master clocks in one tenth of an NTSC second -- long enough for the
    /// ~0.9% NTSC/PAL master-clock difference to be many samples wide.
    const TENTH_SECOND_MASTER_CLOCKS: u32 = 2_147_727;

    fn tick_master_clocks(apu: &mut SnesApu, clocks: u32) {
        for _ in 0..clocks {
            apu.tick();
        }
    }

    /// The SPC700 has its own 24.576 MHz crystal, so it runs at the same
    /// ~1.02 MHz on both console revisions while the 65816's master clock
    /// drops from 21,477,270 Hz (NTSC) to 21,281,370 Hz (PAL). A PAL console
    /// therefore executes ~0.92% *more* SPC cycles per master clock. Rates
    /// from Mesen2 `SnesConsole::UpdateRegion`.
    #[test]
    fn pal_executes_more_spc_cycles_per_master_clock_than_ntsc() {
        let mut ntsc = SnesApu::new_with_region(None, SnesVideoRegion::Ntsc);
        let mut pal = SnesApu::new_with_region(None, SnesVideoRegion::Pal);

        tick_master_clocks(&mut ntsc, TENTH_SECOND_MASTER_CLOCKS);
        tick_master_clocks(&mut pal, TENTH_SECOND_MASTER_CLOCKS);

        let ntsc_cycles = ntsc.spc_cycles_executed_for_test();
        let pal_cycles = pal.spc_cycles_executed_for_test();
        let expected = ntsc_cycles as f64 * (21_477_270.0 / 21_281_370.0);
        assert!(
            (pal_cycles as f64 - expected).abs() <= 2.0,
            "PAL should execute ~{expected:.0} SPC cycles where NTSC executes \
             {ntsc_cycles}, got {pal_cycles}"
        );
    }

    /// The DSP emits its 32 kHz stream on the same SPC clock, so a PAL frame's
    /// worth of master clocks carries proportionally more native samples.
    #[test]
    fn pal_paces_native_audio_samples_off_the_pal_master_clock() {
        let mut ntsc = SnesApu::new_with_region(None, SnesVideoRegion::Ntsc);
        let mut pal = SnesApu::new_with_region(None, SnesVideoRegion::Pal);

        tick_master_clocks(&mut ntsc, TENTH_SECOND_MASTER_CLOCKS);
        tick_master_clocks(&mut pal, TENTH_SECOND_MASTER_CLOCKS);

        assert_eq!(ntsc.native_sample_count_for_test(), 3200);
        assert_eq!(pal.native_sample_count_for_test(), 3229);
    }

    /// The audio pacing fields in a save state (`cycles_per_sample`,
    /// `native_cycles_per_sample`, the accumulators and the queued samples)
    /// were all derived from the *saving* console's master clock, so they are
    /// only self-consistent alongside that console's denominator.
    ///
    /// The console therefore retunes the region **before** handing the APU its
    /// state, so the restored values are the ones that survive. Retuning
    /// afterwards would both clobber the restored resampler state and
    /// reverse-compute the output rate against a denominator the restored
    /// `cycles_per_sample` never belonged to.
    #[test]
    fn a_cross_region_restore_keeps_the_saved_audio_pacing() {
        let mut saver = SnesApu::new_with_region(None, SnesVideoRegion::Ntsc);
        saver.set_sample_rate(48_000.0);
        tick_master_clocks(&mut saver, 100_000);
        let state = saver.capture_state();
        assert!(
            !state.pending_samples.is_empty(),
            "the saved state should carry queued output samples"
        );

        // A console built for PAL loading an NTSC state: region first, state second.
        let mut loader = SnesApu::new_with_region(None, SnesVideoRegion::Pal);
        loader.set_video_region(SnesVideoRegion::Ntsc);
        loader.restore_state(&state).expect("restore");

        assert_eq!(
            loader.pending_sample_count_for_test(),
            state.pending_samples.len(),
            "restored output samples must not be discarded by the retune"
        );
        assert_eq!(
            loader.output_sample_rate_for_test(),
            48_000.0,
            "the output rate is a frontend setting in Hz and must survive the restore"
        );
        assert_eq!(
            loader.native_sample_count_for_test(),
            0,
            "restore_state clears the native queue"
        );
    }

    /// Restoring a state captured on one console into an emulator built for
    /// the other must re-derive the clock ratio, otherwise a PAL save state
    /// resumed after an `snes-hardware` change keeps running the SPC at the
    /// NTSC ratio.
    #[test]
    fn set_video_region_retunes_the_clock_ratio_after_a_state_restore() {
        let mut apu = SnesApu::new_with_region(None, SnesVideoRegion::Ntsc);
        apu.set_video_region(SnesVideoRegion::Pal);
        tick_master_clocks(&mut apu, TENTH_SECOND_MASTER_CLOCKS);

        let mut native_pal = SnesApu::new_with_region(None, SnesVideoRegion::Pal);
        tick_master_clocks(&mut native_pal, TENTH_SECOND_MASTER_CLOCKS);

        assert_eq!(
            apu.spc_cycles_executed_for_test(),
            native_pal.spc_cycles_executed_for_test()
        );
        assert_eq!(
            apu.native_sample_count_for_test(),
            native_pal.native_sample_count_for_test()
        );
    }

    #[test]
    fn ipl_rom_has_sixty_four_bytes() {
        assert_eq!(super::ipl::EMBEDDED_IPL.len(), 64);
    }

    #[test]
    fn boot_rom_is_visible_at_ffc0_on_power_up() {
        let mut apu = SnesApu::new(None);
        apu.aram[0xFFC0] = 0x99;
        assert_eq!(
            apu.read_spc_memory_for_test(0xFFC0),
            super::ipl::EMBEDDED_IPL[0]
        );
    }

    #[test]
    fn control_register_bit_7_disables_boot_rom_overlay() {
        let mut apu = SnesApu::new(None);
        apu.aram[0xFFC0] = 0x42;
        apu.write_spc_control_for_test(0x00);
        assert_eq!(apu.read_spc_memory_for_test(0xFFC0), 0x42);
    }

    #[test]
    fn main_cpu_and_spc700_ports_mirror_each_other() {
        let mut apu = SnesApu::new(None);

        apu.write_main_port(0, 0xAA);
        assert_eq!(apu.read_spc_port(0), 0xAA);

        apu.write_spc_port(1, 0x55);
        assert_eq!(apu.read_main_port(1), 0x55);
    }

    #[test]
    fn restore_state_with_legacy_empty_aram_keeps_power_on_boot_rom_mapping() {
        let mut apu = SnesApu::new(None);

        let legacy_state = SnesApuState::default();
        apu.restore_state(&legacy_state)
            .expect("restore legacy state");

        assert_eq!(
            apu.read_spc_memory_for_test(0xFFFE),
            super::ipl::EMBEDDED_IPL[0x3E]
        );
        assert_eq!(
            apu.read_spc_memory_for_test(0xFFFF),
            super::ipl::EMBEDDED_IPL[0x3F]
        );
    }

    #[test]
    fn timer0_counter_is_visible_via_fd_and_clears_on_read() {
        let mut apu = SnesApu::new(None);

        apu.write_spc_memory_for_test(0x00FA, 0x01);
        apu.write_spc_control_for_test(0x81);
        apu.advance_spc_bus_cycles_for_test(128);

        assert_eq!(apu.read_spc_memory_for_test(0x00FD), 0x01);
        assert_eq!(apu.read_spc_memory_for_test(0x00FD), 0x00);
    }

    #[test]
    fn restore_state_does_not_advance_timers_during_spc_reset_vector_reads() {
        let mut apu = SnesApu::new(None);
        // Power-on burned cycles 1-2 (reset vector fetch); stay just below
        // the 128-cycle timer-0 period so no tick is due before the capture.
        apu.write_spc_memory_for_test(0x00FA, 0x01);
        apu.write_spc_control_for_test(0x81);
        apu.advance_spc_bus_cycles_for_test(122);

        let state = apu.capture_state();
        apu.restore_state(&state).expect("restore should succeed");

        assert_eq!(apu.read_spc_memory_for_test(0x00FD), 0x00);
    }

    #[test]
    fn dsp_f2_f3_ports_store_values_per_selected_register() {
        let mut apu = SnesApu::new(None);

        apu.write_spc_memory_for_test(0x00F2, 0x10);
        apu.write_spc_memory_for_test(0x00F3, 0xAA);
        apu.write_spc_memory_for_test(0x00F2, 0x11);
        apu.write_spc_memory_for_test(0x00F3, 0xBB);

        apu.write_spc_memory_for_test(0x00F2, 0x10);
        assert_eq!(apu.read_spc_memory_for_test(0x00F3), 0xAA);
        apu.write_spc_memory_for_test(0x00F2, 0x11);
        assert_eq!(apu.read_spc_memory_for_test(0x00F3), 0xBB);
    }

    #[test]
    fn dsp_f2_preserves_full_readback_while_f3_masks_and_ignores_mirror_writes() {
        let mut apu = SnesApu::new(None);

        apu.write_spc_memory_for_test(0x00F2, 0x10);
        apu.write_spc_memory_for_test(0x00F3, 0x34);

        apu.write_spc_memory_for_test(0x00F2, 0x90);
        assert_eq!(apu.read_spc_memory_for_test(0x00F2), 0x90);
        assert_eq!(apu.read_spc_memory_for_test(0x00F3), 0x34);
        apu.write_spc_memory_for_test(0x00F3, 0x56);
        apu.write_spc_memory_for_test(0x00F2, 0x10);
        assert_eq!(
            apu.read_spc_memory_for_test(0x00F3),
            0x34,
            "DSP writes through read-only mirrors must be ignored"
        );
    }

    #[test]
    fn advancing_spc_bus_cycles_advances_dsp_phase_skeleton() {
        let mut apu = SnesApu::new(None);

        // Phase 2 at power-on: the reset vector fetch steps the DSP twice.
        assert_eq!(apu.dsp_phase_for_test(), 2);

        apu.advance_spc_bus_cycles_for_test(3);
        assert_eq!(apu.dsp_phase_for_test(), 5);
    }

    #[test]
    fn writing_test_register_uses_pre_write_waitstate_cycles() {
        let mut apu = SnesApu::new(None);

        let phase_at_power_on = apu.dsp_phase_for_test();
        apu.write_spc_memory_for_test(0x00F0, 0x3A);

        assert_eq!(apu.dsp_phase_for_test(), phase_at_power_on + 1);
    }

    #[test]
    fn dsp_phase_advances_while_test_register_disables_spc_timers() {
        let mut apu = SnesApu::new(None);

        apu.write_spc_memory_for_test(0x00F0, 0x0B); // default TEST with timer-enable bit set
        let phase_after_test_write = apu.dsp_phase_for_test();
        apu.advance_spc_bus_cycles_for_test(3);

        assert_eq!(
            apu.dsp_phase_for_test(),
            (phase_after_test_write + 3) & 0x1F,
            "S-DSP should keep clocking even when TEST disables SPC timers"
        );
    }

    #[test]
    fn dsp_phase_advances_once_per_spc_memory_operation_under_test_waitstates() {
        let mut apu = SnesApu::new(None);

        apu.write_spc_memory_for_test(0x00F0, 0x2A); // external RAM access time = 5 cycles
        let phase_after_test_write = apu.dsp_phase_for_test();
        apu.write_spc_memory_for_test(0x0200, 0x55);

        assert_eq!(
            apu.dsp_phase_for_test(),
            (phase_after_test_write + 1) & 0x1F,
            "Mesen advances the S-DSP pipeline once per SPC memory operation, not once per TEST waitstate"
        );
    }

    #[test]
    fn native_audio_rendering_uses_aram_backed_echo_path() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00F2, 0x2C); // EVOLL
        apu.write_spc_memory_for_test(0x00F3, 0x7F);
        apu.write_spc_memory_for_test(0x00F2, 0x3C); // EVOLR
        apu.write_spc_memory_for_test(0x00F3, 0x7F);
        apu.write_spc_memory_for_test(0x00F2, 0x7F); // FIR7
        apu.write_spc_memory_for_test(0x00F3, 0x7F);
        apu.write_spc_memory_for_test(0x00F2, 0x6D); // ESA
        apu.write_spc_memory_for_test(0x00F3, 0x10);
        apu.write_spc_memory_for_test(0x00F2, 0x7D); // EDL
        apu.write_spc_memory_for_test(0x00F3, 0x01);
        apu.write_spc_memory_for_test(0x00F2, 0x6C); // FLG
        apu.write_spc_memory_for_test(0x00F3, 0x00); // unmute + echo write enable

        let base = 0x1000usize;
        apu.aram[base] = 0xFE;
        apu.aram[base + 1] = 0x7F;
        apu.aram[base + 2] = 0xFE;
        apu.aram[base + 3] = 0x7F;

        apu.native_cycles_per_sample = 1.0;
        apu.advance_spc_bus_cycles_for_test(32);
        apu.step_native_audio_clock();

        let sample = apu
            .native_samples
            .back()
            .copied()
            .expect("native renderer should enqueue one sample");
        assert!(
            sample.0.abs() > 0.01 || sample.1.abs() > 0.01,
            "echo sample from ARAM should contribute to native output"
        );
    }

    #[test]
    fn restore_state_preserves_full_dsp_address_readback_byte() {
        let mut apu = SnesApu::new(None);
        let mut state = apu.capture_state();
        state.dsp_addr = 0xFF;

        apu.restore_state(&state).expect("restore should succeed");
        assert_eq!(apu.read_spc_memory_for_test(0x00F2), 0xFF);
    }

    #[test]
    fn restore_state_rejects_invalid_dsp_register_file_size() {
        let mut apu = SnesApu::new(None);
        apu.write_main_port(0, 0xCC);
        let mut state = apu.capture_state();
        state.main_to_spc_ports[0] = 0x12;
        state.dsp = serde_json::from_str(
            r#"{
                "phase":0,
                "regs":[1,2],
                "echo_state":{
                    "ring_index":0,
                    "ring_size":1,
                    "fir_pos":0,
                    "fir_left":[0,0,0,0,0,0,0,0],
                    "fir_right":[0,0,0,0,0,0,0,0],
                    "esa_latched":0,
                    "esa_initialized":false
                }
            }"#,
        )
        .expect("deserialize malformed DSP for test");

        let err = apu
            .restore_state(&state)
            .expect_err("restore should reject invalid DSP register length");
        assert!(err.contains("APU DSP register file size mismatch"));
        assert_eq!(
            apu.read_spc_port(0),
            0xCC,
            "failed restore must not partially mutate APU state"
        );
    }

    #[test]
    fn save_state_round_trips_spc700_register_state() {
        let mut apu = SnesApu::new(None);
        apu.spc700
            .load_state_for_processor_test(0x12, 0x34, 0x56, 0x78, 0x2468, 0xAF);

        let state = apu.capture_state();

        apu.spc700
            .load_state_for_processor_test(0xFF, 0xEE, 0xDD, 0xCC, 0x0000, 0x00);

        apu.restore_state(&state).expect("restore should succeed");

        assert_eq!(apu.spc700.a(), 0x12);
        assert_eq!(apu.spc700.x(), 0x34);
        assert_eq!(apu.spc700.y(), 0x56);
        assert_eq!(apu.spc700.sp(), 0x78);
        assert_eq!(apu.spc700.pc(), 0x2468);
        assert_eq!(apu.spc700.psw(), 0xAF);
    }

    // -----------------------------------------------------------------------
    // Spec: $F0 TEST register has a power-on default of 0Ah internally, while
    // SPC-visible $F0 TEST and $F1 CONTROL reads are write-only and return 0.
    // -----------------------------------------------------------------------

    #[test]
    fn test_register_at_f0_power_on_default_is_0a() {
        let apu = SnesApu::new(None);
        assert_eq!(
            apu.test, 0x0A,
            "power-on TEST register must be 0x0A per fullsnes spec"
        );
    }

    #[test]
    fn test_and_control_registers_are_write_only_when_read_back() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00F0, 0x3A);
        apu.write_spc_memory_for_test(0x00F1, 0x80);
        assert_eq!(
            apu.read_spc_memory_for_test(0x00F0),
            0x00,
            "$F0 TEST register is write-only and reads as zero"
        );
        assert_eq!(
            apu.read_spc_memory_for_test(0x00F1),
            0x00,
            "$F1 CONTROL register is write-only and reads as zero"
        );
    }

    #[test]
    fn timer_target_registers_are_write_only_when_read_back() {
        let mut apu = SnesApu::new(None);

        apu.aram[0x00FA] = 0x12;
        apu.aram[0x00FB] = 0x34;
        apu.aram[0x00FC] = 0x56;

        assert_eq!(apu.read_spc_memory_for_test(0x00FA), 0x00);
        assert_eq!(apu.read_spc_memory_for_test(0x00FB), 0x00);
        assert_eq!(apu.read_spc_memory_for_test(0x00FC), 0x00);
    }

    #[test]
    fn auxio_registers_power_on_as_zero_and_read_back_written_values() {
        let mut apu = SnesApu::new(None);

        assert_eq!(apu.read_spc_memory_for_test(0x00F8), 0x00);
        assert_eq!(apu.read_spc_memory_for_test(0x00F9), 0x00);

        apu.write_spc_memory_for_test(0x00F8, 0x12);
        apu.write_spc_memory_for_test(0x00F9, 0x34);

        assert_eq!(apu.read_spc_memory_for_test(0x00F8), 0x12);
        assert_eq!(apu.read_spc_memory_for_test(0x00F9), 0x34);
    }

    #[test]
    fn spc_io_writes_also_update_underlying_aram_when_ram_writable() {
        let mut apu = SnesApu::new(None);

        for (addr, value) in [
            (0x00F0, 0x2A),
            (0x00F1, 0x80),
            (0x00F2, 0x10),
            (0x00F3, 0x55),
            (0x00F4, 0x66),
            (0x00FA, 0x01),
            (0x00FD, 0x77),
            (0x00FE, 0x88),
            (0x00FF, 0x99),
        ] {
            apu.write_spc_memory_for_test(addr, value);
            assert_eq!(
                apu.aram[addr as usize], value,
                "write to ${addr:04X} should also land in underlying ARAM"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Reproducer for #2911. Per bsnes `smp/io.cpp` + `smp/memory.cpp`:
    //   $F0 bit 1 = RAM-Writable (1 = writes go to ARAM)
    //   $F0 bit 2 = RAM-Disable  (1 = reads return 0x5A, writes blocked)
    // Our previous code interpreted bit 2 as a "Crash/Halt SPC" sentinel, so
    // blargg's 4-test_ram_disable.smc hung after the micro-op trampoline
    // wrote $0E to $F0. After the fix, bit 2 simply gates ARAM reads/writes.
    // -----------------------------------------------------------------------

    #[test]
    fn ram_disable_bit_makes_aram_reads_return_5a() {
        let mut apu = SnesApu::new(None);
        // Seed an ARAM byte we can distinguish from the 0x5A sentinel.
        apu.aram[0x0200] = 0x37;
        // Default test = 0x0A (bit 1 = RAM-Writable, bit 3 = Timer-Normal).
        assert_eq!(apu.read_spc_memory_for_test(0x0200), 0x37);
        // Set bit 2 (RAM-Disable). Keep bit 1 and bit 3 as before.
        apu.write_spc_memory_for_test(0x00F0, 0x0E);
        assert_eq!(
            apu.read_spc_memory_for_test(0x0200),
            0x5A,
            "ARAM reads must return 0x5A while TEST bit 2 (RAM-Disable) is set",
        );
        // Clear bit 2 again: real ARAM data is visible.
        apu.write_spc_memory_for_test(0x00F0, 0x0A);
        assert_eq!(apu.read_spc_memory_for_test(0x0200), 0x37);
    }

    #[test]
    fn ram_disable_bit_blocks_aram_writes_even_when_ram_writable_is_set() {
        let mut apu = SnesApu::new(None);
        apu.aram[0x0200] = 0x11;
        // Set bit 1 (RAM-Writable) AND bit 2 (RAM-Disable). Writes must drop.
        apu.write_spc_memory_for_test(0x00F0, 0x0E);
        apu.write_spc_memory_for_test(0x0200, 0xAB);
        // Disable the disable bit so reads expose underlying ARAM.
        apu.write_spc_memory_for_test(0x00F0, 0x0A);
        assert_eq!(
            apu.read_spc_memory_for_test(0x0200),
            0x11,
            "writes must be blocked while RAM-Disable bit is set",
        );
    }

    #[test]
    fn setting_ram_disable_bit_does_not_halt_spc700() {
        let mut apu = SnesApu::new(None);
        // Halt-status hasn't changed before the write.
        assert!(!apu.spc700.is_halted());
        apu.write_spc_memory_for_test(0x00F0, 0x0E);
        assert!(
            !apu.spc700.is_halted(),
            "writing $F0 with bit 2 set must NOT halt the SPC700 (#2911)",
        );
    }

    // -----------------------------------------------------------------------
    // Hardware quirk (blargg `speed_2_freezes`): internal-speed field value 2
    // ($F0 bits 6-7 = 10, clock divider 8) is glitchy and deadlocks the SPC700
    // on the next internal-timed access. Value 3 runs slow but keeps executing,
    // and the external-speed field never triggers the freeze.
    // -----------------------------------------------------------------------

    #[test]
    fn internal_speed_2_freezes_spc_on_next_io_access() {
        let mut apu = SnesApu::new(None);
        // Select internal speed 2 (bit 7). The write itself runs at the old
        // internal speed (0), so it must not freeze yet.
        apu.write_spc_memory_for_test(0x00F0, 0x8A);
        assert!(
            !apu.spc_frozen_for_test(),
            "selecting internal speed 2 must not freeze until an internal access"
        );
        // The next access to an internal address ($F0-$FF) now happens at the
        // glitchy internal speed 2 and must deadlock the SPC700.
        apu.write_spc_memory_for_test(0x00F0, 0x0A);
        assert!(
            apu.spc_frozen_for_test(),
            "an internal access at internal speed 2 must freeze the SPC700"
        );
    }

    #[test]
    fn save_state_round_trips_the_spc_freeze() {
        let mut frozen = SnesApu::new(None);
        frozen.write_spc_memory_for_test(0x00F0, 0x8A);
        frozen.write_spc_memory_for_test(0x00F0, 0x0A);
        assert!(frozen.spc_frozen_for_test());
        let frozen_state = frozen.capture_state();
        let running_state = SnesApu::new(None).capture_state();

        let mut restored = SnesApu::new(None);
        restored
            .restore_state(&frozen_state)
            .expect("restore frozen state");
        assert!(
            restored.spc_frozen_for_test(),
            "a state saved after the speed-2 deadlock must restore frozen"
        );

        restored
            .restore_state(&running_state)
            .expect("restore running state");
        assert!(
            !restored.spc_frozen_for_test(),
            "a state saved before the deadlock must restore running"
        );
    }

    #[test]
    fn internal_speed_2_freeze_halts_spc_execution() {
        let mut apu = SnesApu::new(None);
        // Program at $0000: set internal speed 2, then write $F0 (freezes),
        // then write a marker to port 1 ($F5) that must never run.
        apu.aram[0x0000] = 0x8F; // MOV $F0,#$8A
        apu.aram[0x0001] = 0x8A;
        apu.aram[0x0002] = 0xF0;
        apu.aram[0x0003] = 0x8F; // MOV $F0,#$0A  (internal access -> freeze)
        apu.aram[0x0004] = 0x0A;
        apu.aram[0x0005] = 0xF0;
        apu.aram[0x0006] = 0x8F; // MOV $F5,#$AA  (must never execute)
        apu.aram[0x0007] = 0xAA;
        apu.aram[0x0008] = 0xF5;
        apu.aram[0x0009] = 0x2F; // BRA *
        apu.aram[0x000A] = 0xFE;
        apu.write_spc_control_for_test(0x00); // disable IPL overlay
        apu.spc700.set_pc_for_test(0x0000);

        for _ in 0..2_000_000 {
            apu.tick();
        }

        assert!(apu.spc_frozen_for_test(), "SPC must be frozen");
        assert_eq!(
            apu.spc_to_main_ports[1], 0x00,
            "instruction after the freezing write must never execute"
        );
    }

    #[test]
    fn internal_speed_2_freezes_spc_on_dummy_read_cycle() {
        let mut apu = SnesApu::new(None);
        // Program at $0000: set internal speed 2, execute NOP (dummy-read
        // internal cycle freezes), then write a marker that must never run.
        apu.aram[0x0000] = 0x8F; // MOV $F0,#$8A
        apu.aram[0x0001] = 0x8A;
        apu.aram[0x0002] = 0xF0;
        apu.aram[0x0003] = 0x00; // NOP dummy-read cycle freezes
        apu.aram[0x0004] = 0x8F; // MOV $F5,#$AA (must never execute)
        apu.aram[0x0005] = 0xAA;
        apu.aram[0x0006] = 0xF5;
        apu.write_spc_control_for_test(0x00); // disable IPL overlay
        apu.spc700.set_pc_for_test(0x0000);

        for _ in 0..2_000_000 {
            apu.tick();
        }

        assert!(
            apu.spc_frozen_for_test(),
            "SPC must freeze on NOP's internal dummy-read cycle"
        );
        assert_eq!(
            apu.spc_to_main_ports[1], 0x00,
            "instruction after the freezing dummy read must never execute"
        );
    }

    #[test]
    fn internal_speed_3_does_not_freeze_spc() {
        let mut apu = SnesApu::new(None);
        // Internal speed 3 (bits 6-7 = 11 -> $CA) runs slow but keeps executing.
        apu.write_spc_memory_for_test(0x00F0, 0xCA);
        apu.write_spc_memory_for_test(0x00F0, 0x0A);
        assert!(
            !apu.spc_frozen_for_test(),
            "internal speed 3 must not freeze the SPC700"
        );
    }

    #[test]
    fn external_speed_2_does_not_freeze_spc() {
        let mut apu = SnesApu::new(None);
        // External speed 2 (bits 4-5 = 10 -> $2A) plus RAM-Writable so the ARAM
        // write lands. External accesses never trigger the internal-speed glitch.
        apu.write_spc_memory_for_test(0x00F0, 0x2A);
        apu.write_spc_memory_for_test(0x0200, 0x55);
        assert!(
            !apu.spc_frozen_for_test(),
            "an external access at external speed 2 must not freeze the SPC700"
        );
    }

    // -----------------------------------------------------------------------
    // Spec: $F0 TEST bits 0 and 3 gate whether timers tick at all.
    //   bit 0 = Timer-Enable  (0=Normal, 1=Timers don't work)
    //   bit 3 = Timer-Disable (0=Timers don't work, 1=Normal)
    // Default TEST=0x0A keeps both in "Normal" state.
    // -----------------------------------------------------------------------

    #[test]
    fn timers_tick_normally_with_default_test_register() {
        let mut apu = SnesApu::new(None);
        // TEST = 0x0A by default; enable T2 with target=1
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1
        apu.write_spc_control_for_test(0x04); // enable T2 (bit 2)
        apu.advance_spc_bus_cycles_for_test(16);
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x01,
            "T2 should fire once after 16 cycles with default TEST=0x0A"
        );
    }

    #[test]
    fn setting_test_bit0_stops_timer_ticking() {
        let mut apu = SnesApu::new(None);
        // Enable T2 with target=1
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1
        apu.write_spc_control_for_test(0x04); // enable T2 (bit 2)
        // Set TEST bit 0 = 1 to stop timers (Timer-Enable = "don't work")
        apu.write_spc_memory_for_test(0x00F0, 0x0B); // 0x0A | 0x01
        // Run many cycles — timer should not tick
        apu.advance_spc_bus_cycles_for_test(100);
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x00,
            "Timer must not tick when TEST bit 0 = 1 (Timer-Enable = don't work)"
        );
    }

    #[test]
    fn clearing_test_bit3_stops_timer_ticking() {
        let mut apu = SnesApu::new(None);
        // Enable T2 with target=1
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1
        apu.write_spc_control_for_test(0x04); // enable T2 (bit 2)
        // Clear TEST bit 3 to stop timers (Timer-Disable = "don't work")
        apu.write_spc_memory_for_test(0x00F0, 0x02); // 0x0A & ~0x08
        // Run many cycles — timer should not tick
        apu.advance_spc_bus_cycles_for_test(100);
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x00,
            "Timer must not tick when TEST bit 3 = 0 (Timer-Disable = don't work)"
        );
    }

    #[test]
    fn timer_ticks_use_nonglitchy_waitstate_divider_under_test_wait_bits() {
        let mut apu = SnesApu::new(None);
        // Enable T2 with target=1 (one increment per 16 timer cycles).
        apu.write_spc_memory_for_test(0x00FC, 0x01);
        apu.write_spc_control_for_test(0x04);
        // Keep timers enabled (bit3=1, bit0=0), but set external wait bits=2.
        apu.write_spc_memory_for_test(0x00F0, 0x2A);
        // External RAM access should advance timers by 4 cycles each (not 5).
        // Three such writes plus the surrounding register access cycles put T2
        // exactly on its first tick when $FF is read below.
        for _ in 0..3 {
            apu.write_spc_memory_for_test(0x0200, 0x55);
        }
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x01,
            "T2 should tick once after 3 external writes at wait-bits=2"
        );
    }

    // -----------------------------------------------------------------------
    // Hardware model of the timer prescaler (verified against Mesen2's
    // SpcTimer and blargg's test_timer_stop2 ROM): stage 0 divides the SPC
    // clock into a square wave (stage 1) that toggles every half-period
    // (64 cycles for T0/T1, 8 for T2). The target counter clocks on stage-1
    // falling edges. A TEST-register global stop forces the edge-detector
    // input low WITHOUT clearing TnOUT — and if stage 1 was high at the stop,
    // that forced low is itself a falling edge, injecting one target-counter
    // clock. The prescaler keeps toggling while timers are stopped.
    // -----------------------------------------------------------------------

    #[test]
    fn writing_test_to_stop_timers_preserves_accumulated_tout() {
        let mut apu = SnesApu::new(None);
        // Enable T2 with target=1 (fires every 16 cycles)
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1 (cycle 1)
        apu.write_spc_control_for_test(0x04); // enable T2 (bit 2) (cycle 2)
        // Let T2 fire 4 times (falling edges at cycles 16/32/48/64).
        apu.advance_spc_bus_cycles_for_test(64); // cycles 3-66
        // Stop timers via TEST bit 0 = 1. Stage 1 is low here (it toggled low
        // at cycle 64), so the stop injects no extra tick.
        apu.write_spc_memory_for_test(0x00F0, 0x0B); // 0x0A | 0x01 (cycle 67)
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x04,
            "TnOUT must survive a TEST stop (hardware does not clear it)"
        );
    }

    #[test]
    fn test_stop_while_stage1_high_injects_one_target_clock() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1 (cycle 1)
        apu.write_spc_control_for_test(0x04); // enable T2 (cycle 2)
        // After 8 more cycles the T2 stage-1 square wave toggles high
        // (half-period = 8 cycles) at cycle 8.
        apu.advance_spc_bus_cycles_for_test(8); // cycles 3-10
        // Stopping the timers forces the edge-detector input low while
        // stage 1 is high — a falling edge, so the target counter clocks
        // once and (target=1) TnOUT increments.
        apu.write_spc_memory_for_test(0x00F0, 0x0B); // cycle 11
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x01,
            "a TEST stop while stage 1 is high must inject one timer tick"
        );
    }

    #[test]
    fn restore_state_syncs_timer_global_gate_from_test_register() {
        // Save-states written before the timer global gate was serialized
        // deserialize SpcTimers with global_enabled defaulting to true. If
        // the state was captured while TEST had timers stopped, the restore
        // must re-derive the gate from the restored TEST value.
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1
        apu.write_spc_control_for_test(0x04); // enable T2
        apu.write_spc_memory_for_test(0x00F0, 0x0B); // TEST stop
        let mut state = apu.capture_state();

        // Simulate the pre-gate save-state: strip global_enabled so it
        // deserializes to its default (true), contradicting TEST.
        let mut timers_json = serde_json::to_value(&state.timers).unwrap();
        timers_json
            .as_object_mut()
            .unwrap()
            .remove("global_enabled");
        state.timers = serde_json::from_value(timers_json).unwrap();

        let mut restored = SnesApu::new(None);
        restored.restore_state(&state).unwrap();
        restored.advance_spc_bus_cycles_for_test(64);
        assert_eq!(
            restored.read_spc_memory_for_test(0x00FF),
            0x00,
            "timers must stay stopped after restoring a state whose TEST register stops them"
        );
    }

    #[test]
    fn prescaler_keeps_toggling_while_timers_are_test_stopped() {
        let mut apu = SnesApu::new(None);
        // Power-on burned cycles 1-2 (reset vector fetch).
        apu.write_spc_memory_for_test(0x00FC, 0x01); // T2DIV = 1 (cycle 3)
        apu.write_spc_control_for_test(0x04); // enable T2 (cycle 4, stage 1 low)
        apu.write_spc_memory_for_test(0x00F0, 0x0B); // stop (cycle 5)
        // While stopped, stage 1 still toggles high at cycle 8 (edge detector
        // sees a forced low, so no tick is counted during the stop).
        apu.advance_spc_bus_cycles_for_test(8); // cycles 6-13
        apu.write_spc_memory_for_test(0x00F0, 0x0A); // restart (cycle 14)
        // Stage 1 (high since cycle 8) falls at cycle 16 → first tick, only
        // 2 cycles after the restart. A prescaler frozen during the stop
        // would need 16 more enabled cycles before its first tick.
        apu.advance_spc_bus_cycles_for_test(2); // cycles 15-16
        assert_eq!(
            apu.read_spc_memory_for_test(0x00FF),
            0x01,
            "the stage-1 square wave must keep toggling during a TEST stop"
        );
    }

    // Reproducer for #2908. Several blargg SPC test ROMs (4-test_ram_disable,
    // spc_smp, spc_timer, ...) skip the regular IPL upload and instead use the
    // "IPL-hack trampoline": after the standard $AA/$BB/$CC handshake, the
    // host loads $00F5 into the IPL entry-point ports, the IPL's
    // `jmp [$0000+x]` lands the SPC PC at $00F5 (= port-1 register itself),
    // and the SPC sits at $00F6 in a `BRA $FE` (-2) wait loop reading the BRA
    // operand from port-3.
    //
    // The host releases one micro-op at a time by:
    //   1. loading port-0 (opcode) and port-1 (operand)
    //   2. briefly writing port-3 = $FC (BRA operand $FC = -4 = branch to $00F4)
    //   3. writing port-3 = $FE again
    //
    // SPC must observe port-3 = $FC during the BRA's operand-fetch sub-cycle
    // (one SPC cycle after the opcode fetch), then branch to $00F4 and execute
    // the micro-op (port-0 = opcode, port-1 = operand).
    //
    // This is cycle-precise: the host's port-3 = $FC write window can be just
    // a few master cycles wide -- shorter than one SPC instruction. With
    // current atomic per-instruction SPC stepping, the SPC samples port-3 at
    // each instruction boundary -- which is mostly $FE because the host
    // restores it before the SPC's next boundary arrives. Result: SPC never
    // branches, micro-ops are not executed.
    //
    // EXPECTED with cycle-accurate per-SPC-cycle stepping:
    //   A receives the operand value from each release in turn.
    // CURRENT (atomic) behavior: A stays at the sentinel.
    #[test]
    fn port_polling_mov_observes_host_write_landing_mid_instruction() {
        // #2914: instructions reading $F4-$F7 are cycle-stepped so a 65816
        // port write landing between the operand fetch and the read cycle is
        // observed by THAT read, as on hardware. Atomic stepping samples the
        // port at the instruction's first budget cycle and would miss the
        // write for a whole poll iteration.
        let mut state = SnesApuState {
            aram: vec![0u8; super::ARAM_SIZE],
            control: 0x00,
            test: super::default_test_reg(),
            ..SnesApuState::default()
        };
        // $0200: E4 F4    MOV A,$F4
        // $0202: C4 10    MOV $10,A
        // $0204: 2F FA    BRA $0200
        state.aram[0x0200..0x0206].copy_from_slice(&[0xE4, 0xF4, 0xC4, 0x10, 0x2F, 0xFA]);
        state.spc700.pc = 0x0200;
        let mut apu = SnesApu::new(None);
        apu.restore_state(&state).expect("restore poll-loop state");

        // Advance until the MOV A,$F4 is mid-flight with its operand fetched
        // (PC just past the dp byte) but the port read cycle still pending.
        let mut guard = 0;
        while !(apu.spc700.pc() == 0x0202 && apu.spc700.has_in_progress_op()) {
            apu.tick();
            guard += 1;
            assert!(guard < 10_000, "MOV A,$F4 never became mid-flight");
        }

        // The host write lands between the operand fetch and the read cycle.
        apu.write_main_port(0, 0x42);

        // Enough master ticks for the pending read cycle plus the MOV $10,A
        // store (~5 SPC cycles), but well short of a second poll iteration.
        for _ in 0..120 {
            apu.tick();
        }
        assert_eq!(
            apu.peek_spc_memory_for_debug(0x0010),
            0x42,
            "the in-flight port read must observe the mid-instruction host write"
        );
    }

    // On hardware the console /RES line resets the S-SMP too: ports are
    // cleared in both directions, timers reset, the SPC re-runs its reset
    // vector fetch, and the SPC clock re-anchors to the reset instant
    // (Mesen `Spc::Reset`: OutputReg/CpuRegs/NewCpuRegs cleared, timer
    // Reset, Cycle=0, PC=ReadWord(ResetVector), Dsp::Reset).
    #[test]
    fn console_reset_clears_ports_and_reanchors_spc_clock() {
        let mut apu = SnesApu::new(None);
        for _ in 0..1000 {
            apu.tick();
        }
        apu.write_main_port(0, 0xCC);
        apu.write_spc_port(1, 0xAB);

        apu.reset();

        assert_eq!(apu.read_spc_port(0), 0, "CPU->SPC ports clear on reset");
        assert_eq!(apu.read_main_port(1), 0, "SPC->CPU ports clear on reset");
        assert_eq!(
            apu.spc_cycle_budget,
            -2 * super::SPC_PER_MASTER_DEN_NTSC,
            "SPC clock re-anchors to the reset instant plus the vector fetch"
        );
        assert_eq!(
            apu.dsp.phase(),
            2,
            "DSP restarts at the power-on phase (reset vector fetch included)"
        );
        // A write of the same value as before the reset must be latched
        // fresh (the latch was cleared alongside the visible ports).
        apu.write_main_port(0, 0xCC);
        assert_eq!(apu.read_spc_port(0), 0xCC);
    }

    // #2914: on hardware the SPC700 reset sequence fetches the reset vector
    // at $FFFE/$FFFF through the normal bus: 2 SPC cycles that step the DSP
    // and timers and delay the first instruction (Mesen: constructor/Reset
    // call ReadWord(ResetVector) through the cycle-counting Read). Without
    // them every DSP event runs 2 phases early relative to 65816 port
    // traffic, which blargg spc_dsp6's write-phase-sensitive checks detect.
    #[test]
    fn spc700_reset_vector_fetch_consumes_two_spc_cycles() {
        let apu = SnesApu::new(None);
        assert_eq!(
            apu.dsp.phase(),
            2,
            "reset vector fetch must step the DSP once per bus read"
        );
        assert_eq!(
            apu.spc_cycle_budget,
            -2 * super::SPC_PER_MASTER_DEN_NTSC,
            "reset vector fetch must delay the first instruction by 2 SPC cycles"
        );
    }

    // #2914: the SPC core must advance on the hardware-calibrated clock
    // grid Mesen uses (32040 Hz x 64 SPC clocks = 2,050,560 half-units
    // per 21,477,270 master clocks; SnesConsole::GetMasterClockRate).
    // blargg spc_dsp6's first diverging handshake writes $01 to $2140 at
    // master tick 31,574,540, which lands in the SECOND half of the
    // in-flight SPC cycle on that grid (write latched only after the next
    // executed cycle). A denominator of 21,477,272 places the same write
    // in the first half, the SPC's `E4 $F4` poll sees it one 7-cycle loop
    // iteration early, and every later handshake re-quantizes differently
    // (the #2914 KON eos-parity failure chain).
    #[test]
    fn spc_clock_grid_places_dsp6_race_write_in_second_half_of_cycle() {
        let mut apu = SnesApu::new(None);
        for _ in 0..31_574_540u32 {
            apu.tick();
        }
        assert!(
            2 * apu.spc_cycle_budget > super::SPC_PER_MASTER_DEN_NTSC,
            "master tick 31,574,540 must land in the second half of the \
             current SPC cycle; got budget {} of {}",
            apu.spc_cycle_budget,
            super::SPC_PER_MASTER_DEN_NTSC,
        );
    }

    // #2914: $F8/$F9 are dedicated registers on the S-SMP (Mesen
    // Spc::_state.RamReg): SPC reads return the register, SPC writes set
    // the register AND the RAM underneath, but DSP echo writes to
    // $00F8/$00F9 only touch the RAM. blargg dsp6's "Misc/$F0-$FF are not
    // ram" sweeps the echo buffer across the I/O page and verifies the
    // register readback is unaffected.
    #[test]
    fn f8_f9_read_as_registers_not_ram() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00F8, 0x12);
        apu.write_spc_memory_for_test(0x00F9, 0x34);
        assert_eq!(
            (apu.aram[0x00F8], apu.aram[0x00F9]),
            (0x12, 0x34),
            "SPC writes to $F8/$F9 must also reach the RAM underneath"
        );
        // A DSP echo write landing in the RAM under the registers must not
        // affect what the SPC reads back.
        apu.aram[0x00F8] = 0xFE;
        apu.aram[0x00F9] = 0xFF;
        assert_eq!(apu.read_spc_memory_for_test(0x00F8), 0x12);
        assert_eq!(apu.read_spc_memory_for_test(0x00F9), 0x34);
    }

    // #2938: the per-cycle stepper must charge TEST-register wait states
    // like the atomic path does (SMP core cycles stretch to 2/5/10 under
    // TEST bits). blargg test_speed measures exactly this through the
    // IPL-hack trampoline once its micro-ops are cycle-scripted.
    #[test]
    fn cycle_stepper_charges_test_register_wait_states() {
        let mut state = SnesApuState {
            aram: vec![0u8; super::ARAM_SIZE],
            control: 0x00,
            // External RAM access time = 5 SMP cycles per access.
            test: 0x2A,
            ..SnesApuState::default()
        };
        // $0200: E4 F4  MOV A,$F4 (cycle-scripted port read: 3 accesses).
        state.aram[0x0200..0x0202].copy_from_slice(&[0xE4, 0xF4]);
        state.spc700.pc = 0x0200;
        let mut apu = SnesApu::new(None);
        apu.restore_state(&state).expect("restore");

        let mut ticks = 0u32;
        while apu.spc700.pc() != 0x0202 || apu.spc700.has_in_progress_op() {
            apu.tick();
            ticks += 1;
            assert!(ticks < 10_000, "instruction never completed");
        }
        // Fetch+operand are external (5 cycles each); the $F4 read is an
        // I/O access using the internal speed (1 cycle at TEST=$2A upper
        // bits 0). Total 11 SMP cycles ~= 230 master ticks; the unfixed
        // stepper charges 3 cycles (~63 ticks).
        assert!(
            (170..300).contains(&ticks),
            "scripted MOV A,dp under TEST=$2A must consume ~11 SPC cycles of budget, took {ticks} ticks"
        );
    }

    // #2914: CPU->SPC port writes are latched at the SPC's 2.048 MHz input
    // clock (2 latch ticks per SPC cycle). A 65816 write landing in the
    // FIRST half of the current SPC cycle is visible to the SPC
    // immediately; one landing in the SECOND half only becomes visible at
    // the end of the next executed SPC cycle. This mirrors verified
    // hardware behavior (Mesen `NewCpuRegs`/`_pendingCpuRegUpdate`; both
    // Kishin Douji Zenki and Kawasaki Superbike Challenge depend on it).
    //
    // Budget arithmetic: reset pre-charges the budget by -2 SPC cycles (the
    // reset vector fetch), so after `n` master ticks the budget is
    // `n*NUM - 2*DEN`. With NUM=1_025_280, DEN=21_477_272 the first SPC
    // instruction cycle executes at tick 63; ticks 1-52 fall in its first
    // half (`2*budget <= DEN`, including the negative pre-charge), ticks
    // 53-62 in its second half.
    #[test]
    fn host_port_write_in_first_half_of_spc_cycle_is_visible_immediately() {
        let mut apu = SnesApu::new(None);
        for _ in 0..45 {
            apu.tick();
        }
        apu.write_main_port(0, 0xCC);
        assert_eq!(
            apu.read_spc_port(0),
            0xCC,
            "first-half write must be SPC-visible in the same SPC cycle"
        );
    }

    #[test]
    fn host_port_write_in_second_half_of_spc_cycle_is_visible_next_cycle() {
        let mut apu = SnesApu::new(None);
        for _ in 0..57 {
            apu.tick();
        }
        apu.write_main_port(0, 0xCC);
        assert_eq!(
            apu.read_spc_port(0),
            0x00,
            "second-half write must not be SPC-visible before the next SPC cycle"
        );
        // Tick past the next SPC cycle boundary (tick 63); the latch is
        // applied at the end of that cycle.
        for _ in 0..6 {
            apu.tick();
        }
        assert_eq!(
            apu.read_spc_port(0),
            0xCC,
            "second-half write must be SPC-visible after the next SPC cycle"
        );
    }

    fn ipl_hack_trampoline_state() -> SnesApuState {
        let mut state = SnesApuState {
            aram: vec![0u8; super::ARAM_SIZE],
            // control bit 7 (= 0x80) gates IPL overlay -- clear so PC=$00F5..
            // reads come from the I/O port region, not boot ROM.
            control: 0x00,
            // Default TEST: internal 1 cycle, external 1 cycle (no wait
            // states). This is what the failing ROMs use.
            test: super::default_test_reg(),
            ..SnesApuState::default()
        };
        // port-0/1 = opcode/operand (set per release).
        // port-2 = $2F = BRA opcode.
        // port-3 = $FE = -2 operand (loop forever at $00F6 without help).
        state.main_to_spc_ports = [0xE8, 0x00, 0x2F, 0xFE];
        // SPC PC at $00F6 (BRA opcode lives in port-2). Sentinel A=$CC so any
        // executed `MOV A,#imm` micro-op is detectable.
        state.spc700.pc = 0x00F6;
        state.spc700.a = 0xCC;
        state.spc700.sp = 0xEF;
        state
    }

    #[test]
    fn trampoline_idles_in_bra_wait_loop_when_port3_holds_fe() {
        // Smoke check: without any host release pulses, the SPC must NOT
        // execute any queued micro-op. A must remain at the sentinel.
        let mut apu = SnesApu::new(None);
        apu.restore_state(&ipl_hack_trampoline_state())
            .expect("restore trampoline state");

        for _ in 0..10_000 {
            apu.tick();
        }

        assert_eq!(
            apu.spc700.a(),
            0xCC,
            "SPC must idle in BRA $FE wait loop and not consume the queued micro-op"
        );
    }

    #[test]
    #[ignore = "Aspirational: brief (<1 SPC cycle) host pulses require full \
                cycle-stepping AND alignment helpers in the host. This is a \
                known architectural limitation (SPC stepped per instruction, \
                not per sub-cycle); accepted for now. Tracked under #3106."]
    fn trampoline_executes_one_micro_op_per_brief_port3_pulse() {
        // Discriminating reproducer for #3106 (originally filed as #2908).
        // Releases 10 distinct `MOV A,#imm` micro-ops via the blargg-style
        // brief port-3 pulse and asserts the final A == the last operand
        // released.
        //
        // The pulse window (4 master cycles, ≈ 20% of one SPC sub-cycle) is
        // intentionally narrow: the host writes port-3 = $FE again well before
        // the next atomic SPC instruction boundary, so atomic stepping samples
        // port-3 = $FE and never branches. Cycle-accurate stepping samples
        // port-3 at the BRA's operand-fetch sub-cycle, which falls inside the
        // pulse window with high probability across 10 pulses.
        let mut apu = SnesApu::new(None);
        apu.restore_state(&ipl_hack_trampoline_state())
            .expect("restore trampoline state");

        // Let the SPC settle in the BRA wait loop.
        for _ in 0..500 {
            apu.tick();
        }

        // 10 distinct micro-ops, each loading a unique value into A.
        let releases = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA];
        for &imm in &releases {
            // Stage the next micro-op while SPC is in the wait loop.
            apu.write_main_port(0, 0xE8); // MOV A,#imm
            apu.write_main_port(1, imm);
            // Brief release pulse: $FC for 4 master cycles, then $FE.
            apu.write_main_port(3, 0xFC);
            for _ in 0..4 {
                apu.tick();
            }
            apu.write_main_port(3, 0xFE);
            // Wait long enough for the SPC to execute the micro-op and return
            // to the BRA wait loop before the next release.
            for _ in 0..2_000 {
                apu.tick();
            }
        }

        assert_eq!(
            apu.spc700.a(),
            0xAA,
            "SPC must execute the queued MOV A,#imm micro-op at every release pulse; \
             final A should match the last operand"
        );
    }

    /// Cycle-precise variant of the trampoline reproducer: synchronizes the
    /// host's port-3 toggle with the SPC's BRA operand-fetch sub-cycle by
    /// observing [`crate::snes::apu::spc700::Spc700::has_in_progress_op`] and
    /// the in-progress [`crate::snes::apu::spc700::cpu::InProgressOp::cycle`]
    /// counter.
    ///
    /// This test discriminates: it can only pass if the SPC's port-3 read
    /// (BRA cycle 2) happens AFTER the host has written `$FC` AND BEFORE the
    /// host restores `$FE`. Under fully-atomic stepping the BRA's reads of
    /// both opcode ($00F6 = port-2) and operand ($00F7 = port-3) happen at
    /// the same master cycle, so writing `$FC` between the two reads is
    /// impossible. Under per-SPC-cycle stepping the reads are separated by
    /// one SPC cycle (~21 master cycles), opening exactly the window the
    /// blargg trampoline ROMs depend on.
    #[test]
    fn cycle_stepper_observes_port3_pulse_between_bra_opcode_and_operand_fetch() {
        let mut apu = SnesApu::new(None);
        apu.restore_state(&ipl_hack_trampoline_state())
            .expect("restore trampoline state");

        // Stage one micro-op: MOV A,#$5A.
        apu.write_main_port(0, 0xE8);
        apu.write_main_port(1, 0x5A);
        apu.write_main_port(3, 0xFE);

        // Walk the SPC forward until it has just finished cycle 1 (opcode
        // fetch) of a BRA at $00F6. At this point PC has been bumped to
        // $00F7 and the next cycle to run is the operand fetch which reads
        // port-3.
        let mut found = false;
        for _ in 0..10_000 {
            if let Some(ref op) = apu.spc700.in_progress
                && op.opcode == 0x2F
                && op.cycle == 1
                && apu.spc700.pc() == 0x00F7
            {
                found = true;
                break;
            }
            apu.tick();
        }
        assert!(
            found,
            "cycle stepper never reached BRA opcode-fetch boundary; \
             cycle-scripted dispatch may be broken"
        );

        // Open the release window: write $FC while SPC is between opcode-fetch
        // and operand-fetch cycles. The next cycle-stepper step will read $FC.
        apu.write_main_port(3, 0xFC);

        // Advance enough master cycles to retire the BRA (3 remaining cycles
        // ≈ 64 master cycles) and the queued MOV A,#imm (2 cycles ≈ 43 master
        // cycles), plus margin. Hold $FC for the BRA's operand fetch only.
        for _ in 0..32 {
            apu.tick();
        }
        apu.write_main_port(3, 0xFE);
        for _ in 0..500 {
            apu.tick();
        }

        assert_eq!(
            apu.spc700.a(),
            0x5A,
            "BRA operand fetch must observe port-3=$FC and branch to $00F4, \
             then MOV A,#$5A must execute"
        );
    }
}
