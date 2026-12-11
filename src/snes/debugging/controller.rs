//! SNES debugger controller: pause and continue, step into and over,
//! breakpoints and the run-to buttons, driving a [`Snes`] one CPU step at a
//! time while any of them is armed. The desktop twin of
//! [`crate::gba::debugging::controller`], with the same behaviour, for both
//! of the console's processors: the 65816 (nr-hhfy.1) and the SPC700 audio
//! processor (nr-hhfy.5). The console pauses and runs as one.
//!
//! One `Snes::run_tick` is one CPU step: an instruction, an interrupt entry,
//! one idle cycle of a WAI or one tick of a stopped (STP) processor. A PC
//! breakpoint stops *before* its instruction runs; Cycle (master clocks),
//! Frame and Write breakpoints, and every run-to, are judged after each step.
//! With nothing armed, [`SnesDebuggerController::run_frame`] runs the plain
//! emulation loop, so a closed debugger costs nothing.
//!
//! The SPC700's breakpoints and steps are armed in the APU
//! ([`crate::snes::apu::debug`]), which holds the SPC700 at an instruction
//! boundary; the 65816 finishes its step, and the console pauses after it.
//! Every other pause settles the SPC700 at its next boundary, so both windows
//! always show an instruction boundary of each processor.

use super::disasm::line_at;
use super::persist::{self, SnesDebugFile};
use super::spc_disasm::spc_line_at;
use super::trace::{CpuTrace, TraceEntry};
use crate::gba::debugging::snapshot::Watch;
use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList, EvalContext};
use crate::platform::debugging::run_to::{RunTo, RunToTarget};
use crate::platform::emulator::Emulator;
use crate::snes::apu::debug::{SpcDebugHooks, SpcStop};
use crate::snes::console::{Snes, SnesDebugProbe};

/// What the debugger asked for from its window this frame. View-only
/// requests (memory view, watches, transparency, the SPC700 and PPU Viewer buttons)
/// are the frontend's and [`SnesDebuggerController::apply_ui_action`] ignores them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SnesDebuggerUiAction {
    pub step_over: bool,
    pub step_into: bool,
    pub continue_run: bool,
    pub run_to_next_frame: bool,
    pub run_to_next_scanline: bool,
    pub run_to_vblank: bool,
    pub run_to_hblank: bool,
    /// Run to the next H/V timer interrupt.
    pub run_to_irq: bool,
    /// The `SPC700` button: open or close the SPC700 window.
    pub toggle_spc700: bool,
    /// The PPU Viewer button: open or close the SNES PPU Viewer.
    pub toggle_ppu_viewer: bool,
    pub increase_opacity: bool,
    pub decrease_opacity: bool,
    pub add_breakpoint: Option<BreakpointKind<u32>>,
    pub remove_breakpoint: Option<usize>,
    pub enable_breakpoint: Option<usize>,
    pub disable_breakpoint: Option<usize>,
}

/// What the SPC700 window asked for this frame: its steps step the SPC700,
/// its run-tos are the console's, its breakpoints are the SPC700's.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpcDebuggerUiAction {
    pub step_over: bool,
    pub step_into: bool,
    pub continue_run: bool,
    pub run_to_next_frame: bool,
    pub run_to_next_scanline: bool,
    pub run_to_vblank: bool,
    pub run_to_hblank: bool,
    pub increase_opacity: bool,
    pub decrease_opacity: bool,
    pub add_breakpoint: Option<BreakpointKind<u16>>,
    pub remove_breakpoint: Option<usize>,
    pub enable_breakpoint: Option<usize>,
    pub disable_breakpoint: Option<usize>,
}

/// Both processors' memory watches, as the `.debug` file keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnesDebugWatches {
    pub cpu: Vec<Watch>,
    pub spc: Vec<Watch>,
}

/// What a SNES run-to button waits for; armed through the platform's `RunTo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnesRunToTarget {
    /// Stop once the frame counter reaches this value.
    Frame(u64),
    /// Stop once the scanline differs from this one.
    Scanline(u16),
    /// Stop as VBlank begins.
    VBlank,
    /// Stop as HBlank begins.
    HBlank,
    /// Stop at the next H/V timer match: once the match count differs from this one.
    Irq(u64),
}

/// What a SNES run-to is judged against: the latest probe, and the level an edge-triggered
/// target (VBlank, HBlank) last saw.
struct SnesRunToCore {
    probe: SnesDebugProbe,
    level: bool,
}

impl SnesRunToTarget {
    /// The level whose rise ends an edge-triggered run-to.
    fn level(self, probe: &SnesDebugProbe) -> bool {
        match self {
            Self::VBlank => probe.in_vblank,
            Self::HBlank => probe.in_hblank,
            Self::Frame(_) | Self::Scanline(_) | Self::Irq(_) => false,
        }
    }
}

impl RunToTarget for SnesRunToTarget {
    type Core = SnesRunToCore;

    fn has_happened(&self, core: &mut SnesRunToCore) -> bool {
        match *self {
            Self::Frame(target) => core.probe.frame >= target,
            Self::Scanline(from) => core.probe.scanline != from,
            Self::Irq(from) => core.probe.timer_irq_matches != from,
            Self::VBlank | Self::HBlank => {
                let level = self.level(&core.probe);
                let rose = level && !core.level;
                core.level = level;
                rose
            }
        }
    }
}

/// Debugger state for one SNES game, owned by the desktop event loop.
pub struct SnesDebuggerController {
    paused: bool,
    debugger_open: bool,
    breakpoints: BreakpointList<u32>,
    /// Return address (PB:PC) a step over is running to.
    step_over_target: Option<u32>,
    /// PC whose breakpoint is skipped on the first check after continuing.
    ignore_once_at_pc: Option<u32>,
    run_to: RunTo<SnesRunToTarget>,
    /// The level an edge-triggered run-to last saw.
    run_to_level: bool,
    /// The breakpoint that stopped the game, until it steps or runs on.
    hit: Option<BreakpointKind<u32>>,
    trace: CpuTrace,
    last_cycles: u64,
    last_frame: u64,
    spc_breakpoints: BreakpointList<u16>,
    /// Return address an SPC700 step over is running to.
    spc_step_over_target: Option<u16>,
    /// The SPC700 breakpoint that stopped the game, until it steps or runs on.
    spc_hit: Option<BreakpointKind<u16>>,
    /// An SPC700 breakpoint stopped the game since the frontend last asked.
    spc_breakpoint_stop: bool,
    /// The SPC700's executed instructions; recorded whenever `trace` is.
    spc_trace: CpuTrace,
}

impl SnesDebuggerController {
    /// A controller with no breakpoints; open and paused when
    /// `debugger_enabled` (the `debugger=true` start-up option).
    pub fn new(debugger_enabled: bool) -> Self {
        let mut trace = CpuTrace::default();
        trace.set_enabled(debugger_enabled);
        let mut spc_trace = CpuTrace::default();
        spc_trace.set_enabled(debugger_enabled);
        Self {
            paused: debugger_enabled,
            debugger_open: debugger_enabled,
            breakpoints: BreakpointList::new(),
            step_over_target: None,
            ignore_once_at_pc: None,
            run_to: RunTo::default(),
            run_to_level: false,
            hit: None,
            trace,
            last_cycles: 0,
            last_frame: 0,
            spc_breakpoints: BreakpointList::new(),
            spc_step_over_target: None,
            spc_hit: None,
            spc_breakpoint_stop: false,
            spc_trace,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn is_debugger_open(&self) -> bool {
        self.debugger_open
    }

    pub fn breakpoints(&self) -> &BreakpointList<u32> {
        &self.breakpoints
    }

    pub fn breakpoints_mut(&mut self) -> &mut BreakpointList<u32> {
        &mut self.breakpoints
    }

    pub fn spc_breakpoints(&self) -> &BreakpointList<u16> {
        &self.spc_breakpoints
    }

    pub fn spc_breakpoints_mut(&mut self) -> &mut BreakpointList<u16> {
        &mut self.spc_breakpoints
    }

    /// The 65816 breakpoint the game is stopped at; `None` once it steps,
    /// runs on or was stopped by anything else (F5, a step, a run-to).
    pub fn hit_breakpoint(&self) -> Option<BreakpointKind<u32>> {
        self.hit
    }

    /// The SPC700 breakpoint the game is stopped at, as [`Self::hit_breakpoint`].
    pub fn spc_hit_breakpoint(&self) -> Option<BreakpointKind<u16>> {
        self.spc_hit
    }

    /// Whether an SPC700 breakpoint stopped the game since the last call:
    /// the frontend then opens the SPC700 window and puts focus on it.
    pub fn take_spc_breakpoint_stop(&mut self) -> bool {
        std::mem::take(&mut self.spc_breakpoint_stop)
    }

    /// 65816 instructions executed since the debugger last opened.
    pub fn trace(&self) -> &CpuTrace {
        &self.trace
    }

    /// SPC700 instructions executed since the debugger last opened.
    pub fn spc_trace(&self) -> &CpuTrace {
        &self.spc_trace
    }

    // ── The game's .debug file ─────────────────────────────────────────

    /// Read both processors' breakpoints from the `.debug` file beside the
    /// game and return their watches (none when there is no file).
    pub fn load_debug_state(&mut self, snes: &Snes) -> SnesDebugWatches {
        let Some(file) = snes.debug_path().and_then(|p| persist::load(&p)) else {
            return SnesDebugWatches::default();
        };
        self.breakpoints = file.cpu_breakpoints;
        self.spc_breakpoints = file.spc_breakpoints;
        SnesDebugWatches {
            cpu: file.cpu_watches,
            spc: file.spc_watches,
        }
    }

    /// Write both processors' breakpoints and `watches` to the `.debug` file
    /// beside the game, or remove it when there is nothing to keep.
    pub fn save_debug_state(&self, snes: &Snes, watches: &SnesDebugWatches) {
        if let Some(path) = snes.debug_path() {
            persist::save(
                &path,
                &SnesDebugFile {
                    cpu_breakpoints: self.breakpoints.clone(),
                    cpu_watches: watches.cpu.clone(),
                    spc_breakpoints: self.spc_breakpoints.clone(),
                    spc_watches: watches.spc.clone(),
                },
            );
        }
    }

    // ── Open and close ─────────────────────────────────────────────────

    /// Open the debugger and pause (F5, or a breakpoint reached). Any step
    /// over or run-to in flight ends, and the traces start recording afresh.
    pub fn enter_debugger(&mut self, snes: &mut Snes) {
        self.stop(snes, false, Stop::default());
    }

    fn stop(&mut self, snes: &mut Snes, keep_trace: bool, stop: Stop) {
        self.hit = stop.hit;
        self.spc_hit = stop.spc_hit;
        self.spc_breakpoint_stop |= stop.spc_hit.is_some();
        self.step_over_target = None;
        self.spc_step_over_target = None;
        self.run_to.clear();
        if !keep_trace {
            self.trace.clear();
            self.spc_trace.clear();
        }
        self.trace.set_enabled(true);
        self.spc_trace.set_enabled(true);
        self.paused = true;
        self.debugger_open = true;
        self.settle_spc(snes);
    }

    /// Leave the SPC700 at an instruction boundary, its trace taken and its
    /// stops armed for the next run (stepping off).
    fn settle_spc(&mut self, snes: &mut Snes) {
        snes.spc_settle();
        // Settling onto an SPC700 breakpoint holds it there: this pause reached it.
        if self.spc_hit.is_none()
            && let Some(hit) = snes.spc_stop().and_then(spc_breakpoint)
        {
            self.spc_hit = Some(hit);
            self.spc_breakpoint_stop = true;
        }
        self.take_spc_trace(snes);
        self.arm_spc(snes, false);
    }

    /// Whether a step over or run-to is on its way: the game runs, heading for its stop.
    fn heading_for_stop(&self) -> bool {
        !self.paused
            && (self.step_over_target.is_some()
                || self.spc_step_over_target.is_some()
                || self.run_to.is_armed())
    }

    /// A step, run-to or Continue asked for while a step over or run-to is on its way takes
    /// over: the game stops where it is, keeping the trace stepped so far.
    fn take_over(&mut self, snes: &mut Snes) {
        if self.heading_for_stop() {
            self.stop(snes, true, Stop::default());
        }
    }

    /// The game was reset. An open debugger, or one with a step over or
    /// run-to on its way, holds the restarted game on its first instruction:
    /// the stop headed for, the breakpoint hit and the traces belong to the run
    /// before and are dropped. A closed debugger lets the game run.
    ///
    /// The APU's own debugger stops and the hold on the SPC700 are cleared by the console's
    /// reset (`SnesSystemBus::reset`); this clears only the controller's view of the run.
    pub fn game_reset(&mut self, snes: &mut Snes) {
        if self.debugger_open || self.heading_for_stop() {
            self.stop(snes, false, Stop::default());
        }
    }

    /// Close the debugger and let the game run on. A breakpoint under either
    /// processor's PC is skipped once, so Continue leaves the instruction it
    /// stopped at.
    pub fn continue_from_debugger(&mut self, snes: &mut Snes) {
        if let Some(probe) = snes.debug_probe() {
            let pc = probe.pc24();
            if self.breakpoints.has_enabled_pc_breakpoint_at(pc) {
                self.ignore_once_at_pc = Some(pc);
            }
            self.last_cycles = probe.master_clock;
            self.last_frame = probe.frame;
        }
        self.trace.set_enabled(false);
        self.spc_trace.set_enabled(false);
        self.hit = None;
        self.spc_hit = None;
        self.paused = false;
        self.debugger_open = false;
        self.arm_spc(snes, false);
        snes.spc_resume();
    }

    /// F5: open and pause when closed, continue when open.
    pub fn toggle_debugger(&mut self, snes: &mut Snes) {
        if self.debugger_open {
            self.continue_from_debugger(snes);
        } else {
            self.enter_debugger(snes);
        }
    }

    // ── Stepping ───────────────────────────────────────────────────────

    /// Execute one 65816 instruction and stay paused. A processor waiting
    /// after WAI runs until it wakes and executes again; one stopped by STP
    /// runs on. Either way, at most for one frame. The SPC700 runs alongside.
    pub fn step_into(&mut self, snes: &mut Snes) {
        self.take_over(snes);
        if !self.paused {
            return;
        }
        self.hit = None;
        self.spc_hit = None;
        let Some(start) = snes.debug_probe() else {
            return;
        };
        self.arm_spc(snes, false);
        snes.spc_resume();
        loop {
            let executed = self.run_one_step(snes);
            // An SPC700 breakpoint reached during the step ends it, as one reached running.
            if let Some(stop) = snes.spc_stop() {
                self.spc_hit = spc_breakpoint(stop);
                self.spc_breakpoint_stop |= self.spc_hit.is_some();
                break;
            }
            if executed || snes.debug_probe().is_none_or(|p| p.frame > start.frame) {
                break;
            }
        }
        self.settle_spc(snes);
    }

    /// Step past a call: for `JSR`, `JSL`, `BRK` and `COP`, run until the
    /// instruction after it; anything else is a step into.
    pub fn step_over(&mut self, snes: &mut Snes) {
        self.take_over(snes);
        if !self.paused {
            return;
        }
        match call_return_address(snes) {
            Some(return_addr) => {
                self.continue_from_debugger(snes);
                self.ignore_once_at_pc = snes.debug_probe().map(|p| p.pc24());
                self.step_over_target = Some(return_addr);
            }
            None => self.step_into(snes),
        }
    }

    /// Execute one SPC700 instruction and stay paused; the rest of the
    /// console runs alongside, a 65816 step at a time. An SPC700 halted by
    /// SLEEP or STOP runs until it executes again, at most for one frame.
    pub fn spc_step_into(&mut self, snes: &mut Snes) {
        self.take_over(snes);
        if !self.paused {
            return;
        }
        self.hit = None;
        self.spc_hit = None;
        let Some(start) = snes.debug_probe() else {
            return;
        };
        self.arm_spc(snes, true);
        snes.spc_resume();
        loop {
            self.run_one_step(snes);
            if let Some(stop) = snes.spc_stop() {
                self.spc_hit = spc_breakpoint(stop);
                self.spc_breakpoint_stop |= self.spc_hit.is_some();
                break;
            }
            if snes.debug_probe().is_none_or(|p| p.frame > start.frame) {
                break;
            }
        }
        self.settle_spc(snes);
    }

    /// Step past an SPC700 call: for `call`, `pcall` and `tcall`, run until
    /// the instruction after it; anything else is an SPC700 step into.
    pub fn spc_step_over(&mut self, snes: &mut Snes) {
        self.take_over(snes);
        if !self.paused {
            return;
        }
        match spc_call_return_address(snes) {
            Some(return_addr) => {
                self.spc_step_over_target = Some(return_addr);
                self.continue_from_debugger(snes);
            }
            None => self.spc_step_into(snes),
        }
    }

    fn run_to(&mut self, snes: &mut Snes, target: SnesRunToTarget) {
        self.continue_from_debugger(snes);
        self.run_to_level = snes.debug_probe().is_some_and(|p| target.level(&p));
        self.run_to.arm(target);
    }

    /// Apply what the CPU window asked for this frame.
    pub fn apply_ui_action(&mut self, snes: &mut Snes, action: SnesDebuggerUiAction) {
        let moves = Moves {
            step_over: action.step_over,
            step_into: action.step_into,
            continue_run: action.continue_run,
            run_to_next_frame: action.run_to_next_frame,
            run_to_next_scanline: action.run_to_next_scanline,
            run_to_vblank: action.run_to_vblank,
            run_to_hblank: action.run_to_hblank,
            run_to_irq: action.run_to_irq,
        };
        if self.apply_moves(snes, moves, Self::step_over, Self::step_into) {
            apply_edits(
                &mut self.breakpoints,
                action.add_breakpoint,
                action.remove_breakpoint,
                action.enable_breakpoint,
                action.disable_breakpoint,
            );
        }
    }

    /// Apply what the SPC700 window asked for this frame.
    pub fn apply_spc_ui_action(&mut self, snes: &mut Snes, action: SpcDebuggerUiAction) {
        let moves = Moves {
            step_over: action.step_over,
            step_into: action.step_into,
            continue_run: action.continue_run,
            run_to_next_frame: action.run_to_next_frame,
            run_to_next_scanline: action.run_to_next_scanline,
            run_to_vblank: action.run_to_vblank,
            run_to_hblank: action.run_to_hblank,
            run_to_irq: false,
        };
        if self.apply_moves(snes, moves, Self::spc_step_over, Self::spc_step_into) {
            apply_edits(
                &mut self.spc_breakpoints,
                action.add_breakpoint,
                action.remove_breakpoint,
                action.enable_breakpoint,
                action.disable_breakpoint,
            );
        }
    }

    /// Carry out a window's step, run-to or Continue, stepping with `over`
    /// and `into`. Returns whether the debugger was open for it, so the
    /// window's breakpoint edits apply.
    fn apply_moves(
        &mut self,
        snes: &mut Snes,
        moves: Moves,
        over: fn(&mut Self, &mut Snes),
        into: fn(&mut Self, &mut Snes),
    ) -> bool {
        if moves.any() {
            self.take_over(snes);
        }
        if !self.debugger_open {
            return false;
        }
        let probe = snes.debug_probe();
        if moves.step_over {
            over(self, snes);
        } else if moves.step_into {
            into(self, snes);
        } else if moves.run_to_next_frame {
            let next = probe.map_or(1, |p| p.frame + 1);
            self.run_to(snes, SnesRunToTarget::Frame(next));
        } else if moves.run_to_next_scanline {
            let line = probe.map_or(0, |p| p.scanline);
            self.run_to(snes, SnesRunToTarget::Scanline(line));
        } else if moves.run_to_vblank {
            self.run_to(snes, SnesRunToTarget::VBlank);
        } else if moves.run_to_hblank {
            self.run_to(snes, SnesRunToTarget::HBlank);
        } else if moves.run_to_irq {
            let matches = probe.map_or(0, |p| p.timer_irq_matches);
            self.run_to(snes, SnesRunToTarget::Irq(matches));
        } else if moves.continue_run {
            self.continue_from_debugger(snes);
        }
        true
    }

    // ── Running ────────────────────────────────────────────────────────

    /// Run until the frame is ready or something stops the game. With no
    /// breakpoint and nothing armed, this is the console's own frame loop, in
    /// one call, and the sound is drained once after it (nr-99pa.7); armed, the
    /// frame is stepped an instruction at a time.
    pub fn run_frame<F: FnMut(&mut Snes)>(&mut self, snes: &mut Snes, audio_drain: &mut F) {
        if self.paused {
            return;
        }
        let armed = self.is_armed();
        self.arm_spc(snes, false);
        if !armed {
            snes.run_until_frame();
            audio_drain(snes);
            return;
        }
        // While a step over or run-to is in flight, whatever stops it keeps
        // the trace stepped so far; any other stop opens the debugger afresh.
        let keep_trace = self.step_over_target.is_some()
            || self.spc_step_over_target.is_some()
            || self.run_to.is_armed();
        while !snes.is_ready_to_render() {
            if let Some(stop) = self.stops_before_step(snes) {
                self.stop(snes, keep_trace, stop);
                return;
            }
            self.run_one_step(snes);
            audio_drain(snes);
            if let Some(stop) = self.stops_after_step(snes) {
                self.stop(snes, keep_trace, stop);
                return;
            }
        }
    }

    /// Whether anything can stop the game, so frames run the checked path.
    pub fn is_armed(&self) -> bool {
        self.breakpoints.iter().any(|bp| bp.enabled)
            || self.spc_breakpoints.iter().any(|bp| bp.enabled)
            || self.step_over_target.is_some()
            || self.spc_step_over_target.is_some()
            || self.run_to.is_armed()
    }

    /// Arm the APU with the SPC700's enabled breakpoints, its step over and,
    /// while stepping, a one-instruction step; disarm it when none applies.
    fn arm_spc(&self, snes: &mut Snes, step: bool) {
        let mut hooks = SpcDebugHooks {
            step_over_target: self.spc_step_over_target,
            step,
            trace: self.spc_trace.is_enabled(),
            ..Default::default()
        };
        for bp in self.spc_breakpoints.iter().filter(|bp| bp.enabled) {
            match bp.kind {
                BreakpointKind::Pc(addr) => hooks.pc_breakpoints.push(addr),
                BreakpointKind::WriteAddress(addr) => hooks.write_breakpoints.push(addr),
                BreakpointKind::Cycle(n) => hooks.cycle_breakpoints.push(n),
                // Frame breakpoints are the console's, judged after each step.
                BreakpointKind::Frame(_) => {}
            }
        }
        let idle = hooks == SpcDebugHooks::default();
        snes.spc_arm((!idle).then_some(hooks));
    }

    /// One CPU step, traced while the debugger is open. Returns whether an
    /// instruction executed or an interrupt was entered (not an idle WAI
    /// cycle or a stopped tick).
    fn run_one_step(&mut self, snes: &mut Snes) -> bool {
        let Some(before) = snes.debug_probe() else {
            return true;
        };
        let line = self.trace.is_enabled().then(|| decode_at_pc(snes, &before));
        let _ = snes.run_tick();
        self.take_spc_trace(snes);
        let Some(after) = snes.debug_probe() else {
            return true;
        };
        let executed = after.instructions != before.instructions;
        if executed && let Some(line) = line {
            self.trace.push(TraceEntry {
                pc: line.addr,
                bytes: line.bytes,
                text: line.text,
            });
        }
        // A step that executed nothing but moved the PC entered an interrupt.
        executed || after.pc24() != before.pc24()
    }

    /// Move the SPC700 instructions the APU traced into the SPC700 trace.
    fn take_spc_trace(&mut self, snes: &mut Snes) {
        for (pc, raw) in snes.spc_take_trace() {
            if !self.spc_trace.is_enabled() {
                continue;
            }
            let read = |addr: u16| raw[usize::from(addr.wrapping_sub(pc)).min(2)];
            let line = spc_line_at(&read, pc);
            self.spc_trace.push(TraceEntry {
                pc: line.addr,
                bytes: line.bytes,
                text: line.text,
            });
        }
    }

    fn stops_before_step(&mut self, snes: &Snes) -> Option<Stop> {
        let probe = snes.debug_probe()?;
        let pc = probe.pc24();
        // A CPU waiting after WAI is halted until the step that wakes it, which may run the
        // instruction at the PC (an IRQ masked by I): that step is checked like any other.
        let halted = probe.stopped || (probe.waiting && !probe.wakes);
        // The ignore-once covers only the first check after Continue.
        let ignored = self.ignore_once_at_pc.take() == Some(pc);
        let hit = (!ignored && !halted && self.breakpoints.has_enabled_pc_breakpoint_at(pc))
            .then_some(BreakpointKind::Pc(pc));
        let step_over_done = self.step_over_target == Some(pc) && !halted;
        (hit.is_some() || step_over_done).then_some(Stop { hit, spc_hit: None })
    }

    fn stops_after_step(&mut self, snes: &Snes) -> Option<Stop> {
        let probe = snes.debug_probe()?;
        let ctx = EvalContext::<u32> {
            pc: probe.pc24(),
            prev_cpu_cycles: self.last_cycles,
            cpu_cycles: probe.master_clock,
            prev_frame: self.last_frame,
            frame: probe.frame,
            ..Default::default()
        };
        let prev_frame = self.last_frame;
        self.last_cycles = probe.master_clock;
        self.last_frame = probe.frame;

        let writes = snes.cpu_writes();
        let hit = self
            .breakpoints
            .iter()
            .find(|bp| {
                bp.enabled
                    && match bp.kind {
                        BreakpointKind::Pc(_) => false,
                        BreakpointKind::WriteAddress(addr) => {
                            let addr = canonical(addr);
                            writes.iter().any(|&w| canonical(w) == addr)
                        }
                        _ => bp.is_hit(&ctx),
                    }
            })
            .map(|bp| bp.kind);
        let spc_held = snes.spc_stop();
        let spc_frame = self
            .spc_breakpoints
            .iter()
            .find(|bp| {
                bp.enabled
                    && matches!(bp.kind, BreakpointKind::Frame(target)
                        if prev_frame < target && probe.frame >= target)
            })
            .map(|bp| bp.kind);
        let spc_hit = spc_held.and_then(spc_breakpoint).or(spc_frame);
        let mut run_to_core = SnesRunToCore {
            probe,
            level: self.run_to_level,
        };
        let run_to_hit = self.run_to.has_happened(&mut run_to_core);
        self.run_to_level = run_to_core.level;
        (hit.is_some() || spc_held.is_some() || spc_hit.is_some() || run_to_hit)
            .then_some(Stop { hit, spc_hit })
    }
}

/// Why the game stops here: `hit` and `spc_hit` name the breakpoint, if one did it.
#[derive(Default)]
struct Stop {
    hit: Option<BreakpointKind<u32>>,
    spc_hit: Option<BreakpointKind<u16>>,
}

/// A window's step, run-to and Continue requests, whichever window sent them.
#[derive(Clone, Copy)]
struct Moves {
    step_over: bool,
    step_into: bool,
    continue_run: bool,
    run_to_next_frame: bool,
    run_to_next_scanline: bool,
    run_to_vblank: bool,
    run_to_hblank: bool,
    run_to_irq: bool,
}

impl Moves {
    fn any(&self) -> bool {
        self.step_over
            || self.step_into
            || self.continue_run
            || self.run_to_next_frame
            || self.run_to_next_scanline
            || self.run_to_vblank
            || self.run_to_hblank
            || self.run_to_irq
    }
}

/// A window's breakpoint edits, applied to its processor's list.
fn apply_edits<A: crate::platform::debugging::breakpoints::BreakpointAddr>(
    list: &mut BreakpointList<A>,
    add: Option<BreakpointKind<A>>,
    remove: Option<usize>,
    enable: Option<usize>,
    disable: Option<usize>,
) {
    if let Some(kind) = add {
        list.add(kind);
    }
    if let Some(index) = remove {
        list.remove(index);
    }
    if let Some(index) = enable {
        list.enable(index);
    }
    if let Some(index) = disable {
        list.disable(index);
    }
}

/// The SPC700 breakpoint a hold names; a step's hold names none.
fn spc_breakpoint(stop: SpcStop) -> Option<BreakpointKind<u16>> {
    match stop {
        SpcStop::Pc(addr) => Some(BreakpointKind::Pc(addr)),
        SpcStop::Write(addr) => Some(BreakpointKind::WriteAddress(addr)),
        SpcStop::Cycle(n) => Some(BreakpointKind::Cycle(n)),
        SpcStop::StepOver | SpcStop::Step => None,
    }
}

/// Where an SPC700 step over the instruction at its PC stops, if it is a
/// call: `call` (three bytes), `pcall` (two), `tcall` (one).
fn spc_call_return_address(snes: &Snes) -> Option<u16> {
    let pc = snes.spc_debug_view()?.pc;
    let len = match snes.spc_peek_code(pc)? {
        0x3F => 3,
        0x4F => 2,
        op if op & 0x0F == 0x01 => 1,
        _ => return None,
    };
    Some(pc.wrapping_add(len))
}

/// An address with the WRAM's low mirror (`00-3F/80-BF:0000-1FFF`) folded onto
/// `7E0000-7E1FFF`, so a Write breakpoint on either form matches both.
fn canonical(addr: u32) -> u32 {
    let addr = addr & 0xFF_FFFF;
    let bank = addr >> 16;
    let offset = addr & 0xFFFF;
    if matches!(bank, 0x00..=0x3F | 0x80..=0xBF) && offset < 0x2000 {
        0x7E_0000 | offset
    } else {
        addr
    }
}

/// Whether the game has the H/V timer interrupt turned off (NMITIMEN bits 4–5
/// both clear), so a Run to IRQ has nothing to stop at.
pub fn irq_timer_off(snes: &Snes) -> bool {
    snes.debug_probe().is_some_and(|p| p.irq_mode == 0)
}

/// The 8-bit accumulator and index widths `probe` runs with.
pub fn widths(probe: &SnesDebugProbe) -> (bool, bool) {
    let m8 = probe.emulation || probe.p & 0x20 != 0;
    let x8 = probe.emulation || probe.p & 0x10 != 0;
    (m8, x8)
}

/// The instruction at the PC, decoded with the widths it runs with.
fn decode_at_pc(snes: &Snes, probe: &SnesDebugProbe) -> super::disasm::CodeLine {
    let (m8, x8) = widths(probe);
    line_at(
        &|addr| snes.debug_peek(addr).unwrap_or(0),
        probe.pc24(),
        m8,
        x8,
    )
}

/// Where a step over the instruction at the PC stops, if it is a call:
/// `JSR` and `JSR (a,x)` (three bytes), `JSL` (four), `BRK` and `COP` (two:
/// they return past their signature byte).
fn call_return_address(snes: &Snes) -> Option<u32> {
    let probe = snes.debug_probe()?;
    let pc = probe.pc24();
    let len = match snes.debug_peek(pc)? {
        0x20 | 0xFC => 3,
        0x22 => 4,
        0x00 | 0x02 => 2,
        _ => return None,
    };
    Some((pc & 0xFF_0000) | u32::from(probe.pc.wrapping_add(len)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::emulator::Emulator;
    use crate::snes::debugging::snapshot::SnesDebuggerViewState;
    use crate::snes::debugging::test_support::{
        CODE, lorom_with_code, snes_running, snes_with_rom,
    };

    fn probe(snes: &Snes) -> SnesDebugProbe {
        snes.debug_probe().expect("a game is loaded")
    }

    fn pc(snes: &Snes) -> u32 {
        probe(snes).pc24()
    }

    /// Run frames until the debugger pauses, up to `max_frames`.
    fn run_until_paused(dbg: &mut SnesDebuggerController, snes: &mut Snes, max_frames: u32) {
        for _ in 0..max_frames {
            dbg.run_frame(snes, &mut |_| {});
            snes.clear_ready_to_render();
            if dbg.is_paused() {
                return;
            }
        }
    }

    fn action(set: fn(&mut SnesDebuggerUiAction)) -> SnesDebuggerUiAction {
        let mut action = SnesDebuggerUiAction::default();
        set(&mut action);
        action
    }

    const NOP: u8 = 0xEA;
    /// `bra *`
    const LOOP: [u8; 2] = [0x80, 0xFE];

    #[test]
    fn an_unarmed_frame_runs_in_one_call_and_drains_its_sound_once() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        let mut drains = 0;
        dbg.run_frame(&mut snes, &mut |_| drains += 1);
        assert!(snes.is_ready_to_render(), "the frame ran");
        assert_eq!(drains, 1);
    }

    #[test]
    fn an_armed_frame_drains_its_sound_after_every_instruction() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        // Never reached: it only arms the checked path.
        dbg.breakpoints_mut().add(BreakpointKind::Pc(0x7E_F000));
        let mut drains = 0;
        dbg.run_frame(&mut snes, &mut |_| drains += 1);
        assert!(snes.is_ready_to_render(), "the frame ran");
        assert!(drains > 1_000, "{drains} drains");
    }

    #[test]
    fn new_controller_is_open_and_paused_only_when_asked() {
        let closed = SnesDebuggerController::new(false);
        assert!(!closed.is_paused() && !closed.is_debugger_open());
        let open = SnesDebuggerController::new(true);
        assert!(open.is_paused() && open.is_debugger_open());
    }

    #[test]
    fn toggle_opens_paused_then_continues_closed() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.toggle_debugger(&mut snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        dbg.toggle_debugger(&mut snes);
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn opening_starts_an_empty_trace_and_a_step_fills_it() {
        let mut snes = snes_running(&[0xA9, 0x05, NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        assert!(dbg.trace().is_empty());
        dbg.step_into(&mut snes);
        assert_eq!(pc(&snes), CODE + 2);
        assert_eq!(probe(&snes).a & 0xFF, 0x05);
        let entry = dbg.trace().last().expect("one traced instruction");
        assert_eq!(entry.pc, CODE);
        assert_eq!(entry.bytes, vec![0xA9, 0x05]);
        assert_eq!(entry.text, "lda #$05");
        dbg.continue_from_debugger(&mut snes);
        dbg.enter_debugger(&mut snes);
        assert!(dbg.trace().is_empty(), "reopening starts the trace afresh");
    }

    #[test]
    fn game_reset_holds_an_open_debugger_and_starts_the_trace_afresh() {
        let mut snes = snes_running(&[NOP, NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(1_000));
        dbg.enter_debugger(&mut snes);
        dbg.step_into(&mut snes);
        assert!(!dbg.trace().is_empty());

        snes.reset(true);
        dbg.game_reset(&mut snes);

        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(dbg.trace().is_empty());
        assert_eq!(dbg.breakpoints().iter().count(), 1);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert_eq!(pc(&snes), CODE, "the restarted game is held");
        dbg.step_into(&mut snes);
        assert_eq!(dbg.trace().len(), 1, "the new run is traced");
    }

    #[test]
    fn game_reset_drops_a_breakpoint_hit() {
        let mut snes = snes_running(&[NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 1));
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.hit_breakpoint().is_some());
        snes.reset(false);
        dbg.game_reset(&mut snes);
        assert_eq!(dbg.hit_breakpoint(), None);
        assert!(dbg.is_paused());
    }

    #[test]
    fn game_reset_gives_up_a_run_to_on_its_way() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_irq = true));
        assert!(!dbg.is_paused());
        snes.reset(true);
        dbg.game_reset(&mut snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(!dbg.is_armed());
    }

    #[test]
    fn game_reset_gives_up_a_step_over_on_its_way() {
        // jsr $8003 ; (never returns) bra *
        let mut snes = snes_running(&[0x20, 0x03, 0x80, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.step_over(&mut snes);
        assert!(!dbg.is_paused());
        snes.reset(true);
        dbg.game_reset(&mut snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(!dbg.is_armed());
    }

    #[test]
    fn game_reset_leaves_a_closed_debugger_running() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        snes.reset(true);
        dbg.game_reset(&mut snes);
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn game_reset_names_no_breakpoint_on_the_first_instruction_and_continue_leaves_it() {
        // 8000: nop ; bra $8000
        let mut snes = snes_running(&[NOP, 0x80, 0xFD]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        snes.reset(true);
        dbg.game_reset(&mut snes);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert_eq!(dbg.hit_breakpoint(), None);
        assert_eq!(pc(&snes), CODE);
        dbg.continue_from_debugger(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(CODE)));
        assert!(probe(&snes).instructions >= 2, "it ran on and came back");
    }

    /// nr-vzvj: one reset returns every component to its reset value: the 65816's registers
    /// (fullsnes 65XX exceptions table), WRIO ($FF), the APU debugger's stops, and the debugger's
    /// own view of the run before.
    #[test]
    fn a_reset_returns_cpu_wrio_apu_stops_and_debugger_view_to_their_reset_values() {
        use crate::snes::bus::SnesBus;
        // clc ; xce ; rep #$30 ; ldx #$1234 ; ldy #$5678 ; lda #$0100 ; tcd ; bra *
        let code = [
            0x18, 0xFB, 0xC2, 0x30, 0xA2, 0x34, 0x12, 0xA0, 0x78, 0x56, 0xA9, 0x00, 0x01, 0x5B,
            0x80, 0xFE,
        ];
        for soft in [true, false] {
            let mut snes = snes_running(&code);
            let mut dbg = SnesDebuggerController::new(false);
            for _ in 0..3 {
                dbg.run_frame(&mut snes, &mut |_| {});
                snes.clear_ready_to_render();
            }
            let before = probe(&snes);
            assert_eq!((before.x, before.y, before.d), (0x1234, 0x5678, 0x0100));
            snes.bus_mut_for_tests().unwrap().write(0x00_4201, 0x00);
            dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
            snes.reset(true); // the boot ROM runs again, into the armed breakpoint
            run_until_paused(&mut dbg, &mut snes, 5);
            assert!(dbg.spc_hit_breakpoint().is_some(), "the SPC700 is held");
            assert_ne!(snes.spc_stop(), None);
            snes.bus_mut_for_tests().unwrap().write(0x00_4201, 0x00);

            snes.reset(soft);
            dbg.game_reset(&mut snes);

            let after = probe(&snes);
            assert_eq!(
                (after.x, after.y, after.d),
                (0x34, 0x78, 0), // X=1 clears the high bytes, the low ones stay; D is cleared
                "CPU registers (soft={soft})"
            );
            let bus = snes.bus_mut_for_tests().unwrap();
            assert_eq!(bus.read(0x00_4213) & 0x80, 0x80, "WRIO (soft={soft})");
            assert_eq!(snes.spc_stop(), None, "APU hold (soft={soft})");
            assert_eq!(dbg.spc_hit_breakpoint(), None, "SPC hit (soft={soft})");
            assert!(dbg.trace().is_empty(), "trace (soft={soft})");
            assert!(dbg.is_paused() && dbg.is_debugger_open());
            assert_eq!(
                pc(&snes),
                CODE,
                "restarted game held at its first instruction"
            );
        }
    }

    #[test]
    fn game_reset_releases_a_held_spc700_and_drops_its_breakpoint_hit() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
        run_until_paused(&mut dbg, &mut snes, 5);
        assert!(dbg.spc_hit_breakpoint().is_some());

        snes.reset(true);
        dbg.game_reset(&mut snes);

        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(dbg.spc_hit_breakpoint(), None);
        assert_eq!(snes.spc_stop(), None, "no hold from the run before");
        let restarted = spc(&snes).pc;
        assert_ne!(restarted, BOOT_WAIT);
        dbg.continue_from_debugger(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 5);
        assert_eq!(
            dbg.spc_hit_breakpoint(),
            Some(BreakpointKind::Pc(BOOT_WAIT)),
            "the restarted game reaches it again"
        );
    }

    #[test]
    fn game_reset_gives_up_an_spc_step_over_on_its_way() {
        // nop ; call $0201 : a call that never returns
        let mut snes = spc_running(&[0x00, 0x3F, 0x01, 0x02]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.spc_step_into(&mut snes);
        dbg.spc_step_over(&mut snes);
        assert!(!dbg.is_paused());
        assert!(!dbg.spc_trace().is_empty());
        snes.reset(true);
        dbg.game_reset(&mut snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(!dbg.is_armed());
        assert!(dbg.spc_trace().is_empty(), "the run before is not traced");
    }

    #[test]
    fn pc_breakpoint_stops_before_the_instruction_runs() {
        // nop ; lda #$01 ; bra *
        let mut snes = snes_running(&[NOP, 0xA9, 0x01, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 1));
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(pc(&snes), CODE + 1);
        assert_eq!(probe(&snes).a, 0, "lda #$01 has not run yet");
        assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(CODE + 1)));
    }

    #[test]
    fn continue_ignores_the_breakpoint_under_the_pc_once() {
        // 8000: nop ; bra $8000
        let mut snes = snes_running(&[NOP, 0x80, 0xFD]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        run_until_paused(&mut dbg, &mut snes, 1);
        assert_eq!(pc(&snes), CODE);
        let clock = probe(&snes).master_clock;
        dbg.continue_from_debugger(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 1);
        assert!(dbg.is_paused());
        assert_eq!(pc(&snes), CODE, "the loop came back and stopped again");
        assert!(probe(&snes).master_clock > clock);
    }

    #[test]
    fn disabled_breakpoints_do_not_stop_and_leave_the_plain_loop() {
        let mut snes = snes_running(&[NOP, 0x80, 0xFD]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        dbg.breakpoints_mut().disable(0);
        assert!(!dbg.is_armed());
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(!dbg.is_paused());
        dbg.breakpoints_mut().enable(0);
        assert!(dbg.is_armed());
    }

    /// lda #$07 ; sta $0010 ; nop ; bra *
    const STORE_TO_0010: [u8; 8] = [0xA9, 0x07, 0x8D, 0x10, 0x00, NOP, 0x80, 0xFE];

    #[test]
    fn write_breakpoint_on_7e0010_stops_after_a_store_through_its_low_mirror() {
        let mut snes = snes_running(&STORE_TO_0010);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(1_000));
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x7E_0010));
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused());
        assert_eq!(pc(&snes), CODE + 5, "stopped after the store");
        assert_eq!(
            dbg.hit_breakpoint(),
            Some(BreakpointKind::WriteAddress(0x7E_0010))
        );
    }

    #[test]
    fn write_breakpoint_elsewhere_does_not_stop() {
        let mut snes = snes_running(&STORE_TO_0010);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x7E_0011));
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(!dbg.is_paused());
    }

    #[test]
    fn stepping_continuing_and_opening_forget_the_hit() {
        let forget: [fn(&mut SnesDebuggerController, &mut Snes); 3] = [
            |dbg, snes| dbg.step_into(snes),
            |dbg, snes| dbg.continue_from_debugger(snes),
            |dbg, snes| {
                dbg.continue_from_debugger(snes);
                dbg.enter_debugger(snes);
            },
        ];
        for act in forget {
            let mut snes = snes_running(&[NOP, 0xA9, 0x01, 0x80, 0xFE]);
            let mut dbg = SnesDebuggerController::new(false);
            dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 1));
            run_until_paused(&mut dbg, &mut snes, 2);
            assert!(dbg.hit_breakpoint().is_some());
            act(&mut dbg, &mut snes);
            assert_eq!(dbg.hit_breakpoint(), None);
        }
    }

    /// 8000: jsr $8010 ; lda #$01 ; bra *   ...   8010: ldx #$02 ; rts
    fn calls(call: &[u8]) -> Vec<u8> {
        let mut code = call.to_vec();
        code.extend_from_slice(&[0xA9, 0x01, 0x80, 0xFE]);
        code.resize(0x10, NOP);
        code.extend_from_slice(&[0xA2, 0x02]);
        code
    }

    #[test]
    fn step_over_a_jsr_stops_at_the_return_address() {
        let mut code = calls(&[0x20, 0x10, 0x80]);
        code.push(0x60); // rts
        let mut snes = snes_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.step_over(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(pc(&snes), CODE + 3);
        assert_eq!(probe(&snes).x, 2, "the subroutine ran");
        assert_eq!(probe(&snes).a, 0, "the instruction after the call has not");
    }

    #[test]
    fn step_over_a_jsl_stops_at_the_return_address() {
        let mut code = calls(&[0x22, 0x10, 0x80, 0x00]);
        code.push(0x6B); // rtl
        let mut snes = snes_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.step_over(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert_eq!(pc(&snes), CODE + 4);
        assert_eq!(probe(&snes).x, 2);
    }

    #[test]
    fn step_over_a_plain_instruction_is_a_step_into() {
        let mut snes = snes_running(&[NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.step_over(&mut snes);
        assert!(dbg.is_paused());
        assert_eq!(pc(&snes), CODE + 1);
    }

    #[test]
    fn a_step_over_keeps_the_trace_built_by_stepping() {
        let mut code = vec![NOP];
        code.extend_from_slice(&calls(&[0x20, 0x11, 0x80])[..]);
        code.push(0x60);
        let mut snes = snes_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.toggle_debugger(&mut snes);
        dbg.step_into(&mut snes);
        dbg.step_over(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert_eq!(pc(&snes), CODE + 4);
        assert_eq!(
            dbg.trace().len(),
            1,
            "the line stepped before the step over stays"
        );
    }

    #[test]
    fn cycle_breakpoint_stops_once_the_master_clock_reaches_it() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        let target = probe(&snes).master_clock + 10_000;
        dbg.breakpoints_mut().add(BreakpointKind::Cycle(target));
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused());
        let clock = probe(&snes).master_clock;
        assert!((target..target + 100).contains(&clock), "{clock}");
    }

    #[test]
    fn frame_breakpoint_stops_when_that_frame_is_reached() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(2));
        run_until_paused(&mut dbg, &mut snes, 4);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).frame, 2);
    }

    /// Turn on the V timer IRQ at line 0 (I stays set, so it is never taken), then `tail`.
    fn v_irq_then(tail: &[u8]) -> Vec<u8> {
        // lda #$20 ; sta $4200 ; stz $4209 ; stz $420A
        let mut code = vec![
            0xA9, 0x20, 0x8D, 0x00, 0x42, 0x9C, 0x09, 0x42, 0x9C, 0x0A, 0x42,
        ];
        code.extend_from_slice(tail);
        code
    }

    #[test]
    fn step_into_across_wai_runs_until_it_wakes_and_executes() {
        // ... wai ; lda #$01 ; bra *
        let mut snes = snes_running(&v_irq_then(&[0xCB, 0xA9, 0x01, 0x80, 0xFE]));
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        for _ in 0..5 {
            dbg.step_into(&mut snes);
        }
        assert!(probe(&snes).waiting, "the wai has run");
        assert_eq!(dbg.trace().last().unwrap().text, "wai");
        dbg.step_into(&mut snes);
        assert!(!probe(&snes).waiting);
        assert_eq!(probe(&snes).a & 0xFF, 0x01, "lda #$01 ran after the wake");
        assert_eq!(pc(&snes), CODE + 14);
        assert_eq!(dbg.trace().last().unwrap().text, "lda #$01");
        assert_eq!(
            dbg.trace().len(),
            6,
            "only executed instructions are traced"
        );
    }

    #[test]
    fn a_pc_breakpoint_after_wai_stops_before_a_masked_irq_wake_runs_it() {
        // I is set, so the V timer IRQ wakes the WAI without being taken and the same step
        // runs the instruction after it: the breakpoint must stop before that step.
        let code = v_irq_then(&[0xCB, 0xA9, 0x01, 0x80, 0xFE]);
        let lda = CODE + 12;
        let mut snes = snes_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(lda));
        run_until_paused(&mut dbg, &mut snes, 3);
        assert!(dbg.is_paused(), "the breakpoint stopped the game");
        assert_eq!(pc(&snes), lda);
        assert_eq!(probe(&snes).a & 0xFF, 0x20, "lda #$01 has not run yet");
        assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(lda)));
        dbg.continue_from_debugger(&mut snes);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert_eq!(probe(&snes).a & 0xFF, 0x01, "Continue runs it");
    }

    #[test]
    fn step_into_after_stp_runs_one_frame_and_changes_nothing() {
        let mut snes = snes_running(&[0xDB]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.step_into(&mut snes);
        assert!(probe(&snes).stopped);
        let before = probe(&snes);
        dbg.step_into(&mut snes);
        let after = probe(&snes);
        assert!(dbg.is_paused());
        assert_eq!(after.frame, before.frame + 1, "one frame ran");
        assert_eq!(
            (after.pc24(), after.a, after.instructions),
            (before.pc24(), before.a, before.instructions)
        );
        assert_eq!(dbg.trace().len(), 1, "nothing more was executed");
    }

    #[test]
    fn run_to_next_scanline_stops_when_the_line_changes() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        let before = probe(&snes).scanline;
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_next_scanline = true));
        assert!(!dbg.is_debugger_open());
        run_until_paused(&mut dbg, &mut snes, 1);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).scanline, before + 1);
        assert_eq!(
            dbg.hit_breakpoint(),
            None,
            "a run-to stop is no breakpoint hit"
        );
        assert!(dbg.breakpoints().is_empty(), "run-to leaves the list alone");
    }

    #[test]
    fn run_to_next_frame_stops_when_the_frame_count_advances() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        let before = probe(&snes).frame;
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_next_frame = true));
        run_until_paused(&mut dbg, &mut snes, 3);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).frame, before + 1);
    }

    #[test]
    fn run_to_vblank_stops_as_vblank_begins() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_vblank = true));
        run_until_paused(&mut dbg, &mut snes, 3);
        let p = probe(&snes);
        assert!(dbg.is_paused() && p.in_vblank);
        assert_eq!(p.scanline, 225);
    }

    #[test]
    fn run_to_hblank_stops_as_hblank_begins() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_hblank = true));
        run_until_paused(&mut dbg, &mut snes, 2);
        let p = probe(&snes);
        assert!(dbg.is_paused() && p.in_hblank);
        assert!(p.dot >= 274, "dot {}", p.dot);
    }

    #[test]
    fn run_to_irq_stops_when_the_h_v_timer_fires() {
        let mut snes = snes_running(&v_irq_then(&LOOP));
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        for _ in 0..4 {
            dbg.step_into(&mut snes);
        }
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_irq = true));
        run_until_paused(&mut dbg, &mut snes, 3);
        let p = probe(&snes);
        assert!(dbg.is_paused(), "stopped");
        assert!(p.timeup);
        assert_eq!(p.scanline, 0, "the V timer fires at line 0");
    }

    /// Press Run to IRQ and run until it stops.
    fn press_run_to_irq(dbg: &mut SnesDebuggerController, snes: &mut Snes) {
        dbg.apply_ui_action(snes, action(|a| a.run_to_irq = true));
        run_until_paused(dbg, snes, 3);
    }

    #[test]
    fn run_to_irq_stops_at_every_match_while_timeup_stays_raised() {
        let mut snes = snes_running(&v_irq_then(&LOOP));
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        press_run_to_irq(&mut dbg, &mut snes);
        let first = probe(&snes);
        assert!(dbg.is_paused() && first.timeup, "the first match");
        press_run_to_irq(&mut dbg, &mut snes);
        let second = probe(&snes);
        assert!(dbg.is_paused(), "the next match, with TIMEUP still raised");
        assert_eq!(second.frame, first.frame + 1, "once a frame, none skipped");
        assert_eq!(second.scanline, 0);
        assert!(second.timeup);
    }

    #[test]
    fn run_to_irq_stops_in_a_game_that_never_reads_timeup() {
        let rom = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/roms/snes/automated_tests/snes_test_roms/KungFuFurby-test-ROMs/demo_irqtest.smc"
        ))
        .expect("the test ROM is checked out");
        let mut snes = snes_with_rom(&rom);
        let mut dbg = SnesDebuggerController::new(false);
        // Run until the game has left a match unacknowledged.
        for _ in 0..120 {
            dbg.run_frame(&mut snes, &mut |_| {});
            snes.clear_ready_to_render();
        }
        let before = probe(&snes);
        assert!(before.timeup && before.irq_mode != 0, "{before:?}");
        dbg.enter_debugger(&mut snes);
        press_run_to_irq(&mut dbg, &mut snes);
        assert!(dbg.is_paused(), "stopped at a match");
        let first = probe(&snes).master_clock;
        let panel = SnesDebuggerViewState::default()
            .snapshot(&snes, dbg.trace())
            .expect("a game is loaded")
            .register_lines();
        assert!(
            panel[9].contains("IRQ: H+V  TIMEUP: raised  State:"),
            "{}",
            panel[9]
        );
        let again = SnesDebuggerViewState::default()
            .snapshot(&snes, dbg.trace())
            .expect("a game is loaded")
            .register_lines();
        assert_eq!(panel[9], again[9], "looking never lowers the flag");
        press_run_to_irq(&mut dbg, &mut snes);
        assert!(dbg.is_paused(), "and at the next");
        assert!(probe(&snes).master_clock > first);
    }

    #[test]
    fn run_to_irq_stops_once_the_game_turns_the_timer_on() {
        // A long countdown, then the V timer IRQ at line 0.
        // ldx #$00 ; ldy #$00 ; dey ; bne -3 ; dex ; bne -6
        let mut code = vec![0xA2, 0x00, 0xA0, 0x00, 0x88, 0xD0, 0xFD, 0xCA, 0xD0, 0xFA];
        code.extend_from_slice(&v_irq_then(&LOOP));
        let mut snes = snes_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        assert!(irq_timer_off(&snes));
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_irq = true));
        run_until_paused(&mut dbg, &mut snes, 120);
        assert!(dbg.is_paused(), "stopped");
        assert!(!irq_timer_off(&snes));
        assert!(probe(&snes).timeup);
    }

    /// A game whose timer interrupt is never turned on, on its way to a Run to IRQ.
    fn waiting_for_an_irq() -> (SnesDebuggerController, Snes) {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_irq = true));
        run_until_paused(&mut dbg, &mut snes, 3);
        assert!(!dbg.is_debugger_open(), "still on its way");
        (dbg, snes)
    }

    #[test]
    fn step_into_during_a_run_to_stops_there_and_steps() {
        let (mut dbg, mut snes) = waiting_for_an_irq();
        let before = probe(&snes).instructions;
        dbg.step_into(&mut snes);
        assert!(
            dbg.is_debugger_open() && dbg.is_paused(),
            "the step took over"
        );
        assert_eq!(probe(&snes).instructions, before + 1);
        assert!(!dbg.is_armed(), "the run to IRQ is dropped");
    }

    #[test]
    fn a_run_to_during_a_run_to_replaces_it() {
        let (mut dbg, mut snes) = waiting_for_an_irq();
        let before = probe(&snes).frame;
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_next_frame = true));
        assert!(!dbg.is_debugger_open());
        run_until_paused(&mut dbg, &mut snes, 3);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).frame, before + 1);
    }

    #[test]
    fn continue_during_a_run_to_runs_freely() {
        let (mut dbg, mut snes) = waiting_for_an_irq();
        dbg.apply_ui_action(&mut snes, action(|a| a.continue_run = true));
        assert!(!dbg.is_debugger_open());
        assert!(!dbg.is_armed(), "nothing is left to stop the game");
    }

    #[test]
    fn a_step_while_the_game_runs_freely_does_nothing() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        let before = probe(&snes).instructions;
        dbg.step_into(&mut snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_next_frame = true));
        assert!(!dbg.is_debugger_open() && !dbg.is_armed());
        assert_eq!(probe(&snes).instructions, before);
    }

    #[test]
    fn ui_actions_add_toggle_and_remove_breakpoints() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(true);
        let add = |kind| SnesDebuggerUiAction {
            add_breakpoint: Some(kind),
            ..Default::default()
        };
        dbg.apply_ui_action(&mut snes, add(BreakpointKind::Pc(0x00_8124)));
        dbg.apply_ui_action(&mut snes, add(BreakpointKind::WriteAddress(0x7E_0010)));
        assert_eq!(dbg.breakpoints().len(), 2);
        dbg.apply_ui_action(
            &mut snes,
            SnesDebuggerUiAction {
                disable_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert!(!dbg.breakpoints().iter().next().unwrap().enabled);
        dbg.apply_ui_action(
            &mut snes,
            SnesDebuggerUiAction {
                enable_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert!(dbg.breakpoints().iter().next().unwrap().enabled);
        dbg.apply_ui_action(
            &mut snes,
            SnesDebuggerUiAction {
                remove_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert_eq!(dbg.breakpoints().len(), 1);
    }

    #[test]
    fn breakpoints_and_watches_come_back_when_the_game_is_opened_again() {
        use crate::gba::debugging::snapshot::{Watch, WatchSize};
        let dir = tempfile::tempdir().unwrap();
        let rom_path = dir.path().join("game.sfc");
        let watches = vec![Watch {
            address: 0x7E_0010,
            size: WatchSize::Half,
        }];
        let mut snes = snes_with_rom(&lorom_with_code(&LOOP, false));
        snes.load_rom(&lorom_with_code(&LOOP, false), rom_path.to_str().unwrap())
            .unwrap();
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(0x00_8124));
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x7E_0010));
        dbg.breakpoints_mut().disable(1);
        let watches = SnesDebugWatches {
            cpu: watches,
            spc: Vec::new(),
        };
        dbg.save_debug_state(&snes, &watches);
        assert!(dir.path().join("game.debug").exists());

        let mut reopened = SnesDebuggerController::new(false);
        assert_eq!(reopened.load_debug_state(&snes), watches);
        assert_eq!(reopened.breakpoints(), dbg.breakpoints());
    }

    #[test]
    fn closed_debugger_with_nothing_armed_runs_a_whole_frame() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert!(snes.is_ready_to_render());
        assert!(!dbg.is_paused());
    }

    // ── The SPC700 ─────────────────────────────────────────────────────

    fn spc(snes: &Snes) -> crate::snes::apu::debug::SpcDebugView {
        snes.spc_debug_view().expect("a game is loaded")
    }

    /// A console whose SPC700 runs `code` from `$0200` and whose 65816 loops.
    fn spc_running(code: &[u8]) -> Snes {
        let mut snes = snes_running(&LOOP);
        snes.load_spc_program_for_test(0x0200, code);
        snes
    }

    fn spc_action(set: fn(&mut SpcDebuggerUiAction)) -> SpcDebuggerUiAction {
        let mut action = SpcDebuggerUiAction::default();
        set(&mut action);
        action
    }

    #[test]
    fn an_spc_write_breakpoint_stops_the_console_as_the_boot_rom_answers() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x00F4));
        assert!(dbg.is_armed());
        run_until_paused(&mut dbg, &mut snes, 5);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(
            dbg.spc_hit_breakpoint(),
            Some(BreakpointKind::WriteAddress(0x00F4))
        );
        assert_eq!(dbg.hit_breakpoint(), None, "no 65816 breakpoint");
        assert!(
            dbg.take_spc_breakpoint_stop(),
            "the SPC700 window is to open"
        );
        assert!(!dbg.take_spc_breakpoint_stop(), "once");
        assert_eq!(spc(&snes).pc, 0xFFCC);
        assert_eq!(spc(&snes).ports_out, [0xAA, 0, 0, 0]);
    }

    /// The boot ROM's wait for the 65816: `cmp $f4,#$cc ; bne $ffcf`.
    const BOOT_WAIT: u16 = 0xFFCF;

    #[test]
    fn an_spc_pc_breakpoint_stops_before_it_and_continue_leaves_it_once() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
        run_until_paused(&mut dbg, &mut snes, 5);
        assert_eq!(spc(&snes).pc, BOOT_WAIT);
        assert_eq!(
            dbg.spc_hit_breakpoint(),
            Some(BreakpointKind::Pc(BOOT_WAIT))
        );
        let cycles = spc(&snes).cycles;
        dbg.continue_from_debugger(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused(), "the wait loop came round again");
        assert_eq!(spc(&snes).pc, BOOT_WAIT);
        assert!(spc(&snes).cycles > cycles);
    }

    #[test]
    fn a_65816_step_that_reaches_an_spc_breakpoint_reports_it() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
        for _ in 0..200_000 {
            dbg.step_into(&mut snes);
            // The step that brings the SPC700 to the breakpoint is the one that reports it.
            assert_eq!(
                dbg.spc_hit_breakpoint().is_some(),
                spc(&snes).pc == BOOT_WAIT,
                "SPC700 at {:04X}",
                spc(&snes).pc
            );
            if dbg.spc_hit_breakpoint().is_some() {
                break;
            }
        }
        assert_eq!(
            dbg.spc_hit_breakpoint(),
            Some(BreakpointKind::Pc(BOOT_WAIT))
        );
        assert!(
            dbg.take_spc_breakpoint_stop(),
            "the SPC700 window is to open"
        );
        assert_eq!(spc(&snes).pc, BOOT_WAIT);
    }

    #[test]
    fn an_f5_pause_that_settles_onto_an_spc_breakpoint_reports_it() {
        // 0200: nop ; 0201: bra $0200, with a breakpoint on the bra.
        let mut snes = spc_running(&[0x00, 0x2F, 0xFD]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(0x0201));
        dbg.enter_debugger(&mut snes);
        dbg.continue_from_debugger(&mut snes);
        // The nop is fetched; the boundary before the bra has not been reached yet.
        while !snes.spc_in_flight_for_test() {
            snes.run_tick();
        }
        assert_eq!(spc(&snes).pc, 0x0201);
        dbg.enter_debugger(&mut snes); // F5
        assert_eq!(dbg.spc_hit_breakpoint(), Some(BreakpointKind::Pc(0x0201)));
        assert!(dbg.take_spc_breakpoint_stop(), "the SPC700 window opens");
        dbg.spc_step_into(&mut snes);
        assert_eq!(spc(&snes).pc, 0x0200, "a step leaves it");
    }

    #[test]
    fn an_spc_step_leaves_a_breakpoint_the_spc700_was_settled_at() {
        // nop ×4 ; bra *: F5 pauses, and a breakpoint is then put where the SPC700 sits.
        for over in [false, true] {
            let mut snes = spc_running(&[0x00, 0x00, 0x00, 0x00, 0x2F, 0xFE]);
            let mut dbg = SnesDebuggerController::new(false);
            dbg.enter_debugger(&mut snes);
            let at = spc(&snes).pc;
            dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(at));
            if over {
                dbg.spc_step_over(&mut snes);
            } else {
                dbg.spc_step_into(&mut snes);
            }
            assert_eq!(spc(&snes).pc, at + 1, "the step moved on (over: {over})");
            assert_eq!(dbg.spc_hit_breakpoint(), None);
        }
    }

    #[test]
    fn spc_continue_leaves_a_breakpoint_the_spc700_was_settled_at() {
        let mut snes = spc_running(&[0x00, 0x00, 0x00, 0x00, 0x2F, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        let at = spc(&snes).pc;
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(at));
        dbg.continue_from_debugger(&mut snes);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert!(!dbg.is_paused(), "it ran on");
        assert!(spc(&snes).pc != at);
    }

    // Every SPC700 stop kind, through every path that advances the SPC700:
    // the 65816's step, the SPC700's own step, Continue and the pause.

    /// `mul ya`: one byte and nine cycles, long enough to be caught in flight.
    const MUL: u8 = 0xCF;

    /// `mul ya` ×4 ; bra *
    const MULS: [u8; 6] = [MUL, MUL, MUL, MUL, 0x2F, 0xFE];

    /// `mov $f5,#$bb ; mul ya ; bra *`
    const WRITES: [u8; 6] = [0x8F, 0xBB, 0xF5, MUL, 0x2F, 0xFE];

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Path {
        HostStep,
        OwnStep,
        Continue,
        Pause,
    }

    const PATHS: [Path; 4] = [Path::HostStep, Path::OwnStep, Path::Continue, Path::Pause];

    /// A paused debugger over an SPC700 about to run `code` from `$0200`.
    fn paused_on(code: &[u8]) -> (SnesDebuggerController, Snes) {
        let mut snes = spc_running(code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        assert_eq!(spc(&snes).pc, 0x0200);
        (dbg, snes)
    }

    /// Run freely until the instruction that leaves the PC at `pc` is in flight.
    fn run_into_flight(snes: &mut Snes, pc: u16) {
        for _ in 0..10_000 {
            if snes.spc_in_flight_for_test() && spc(snes).pc == pc {
                return;
            }
            snes.run_tick();
        }
        panic!("no instruction in flight at {pc:04X}");
    }

    /// Advance along `path` until an SPC700 breakpoint is reported. For the
    /// pause, `flight` is the PC of the instruction in flight when F5 arrives.
    fn advance_to_hit(path: Path, dbg: &mut SnesDebuggerController, snes: &mut Snes, flight: u16) {
        match path {
            Path::HostStep | Path::OwnStep => {
                for _ in 0..200 {
                    if path == Path::HostStep {
                        dbg.step_into(snes);
                    } else {
                        dbg.spc_step_into(snes);
                    }
                    if dbg.spc_hit_breakpoint().is_some() {
                        return;
                    }
                }
            }
            Path::Continue => {
                dbg.continue_from_debugger(snes);
                run_until_paused(dbg, snes, 2);
            }
            Path::Pause => {
                dbg.continue_from_debugger(snes);
                run_into_flight(snes, flight);
                dbg.enter_debugger(snes);
            }
        }
    }

    #[test]
    fn every_path_stops_at_each_spc_breakpoint_kind() {
        // (code, breakpoint, PC in flight just before, PC held at)
        let cases = [
            (MULS, BreakpointKind::Pc(0x0202), 0x0202, 0x0202),
            (WRITES, BreakpointKind::WriteAddress(0x00F5), 0x0203, 0x0203),
            // Two `mul ya` are 18 cycles.
            (MULS, BreakpointKind::Cycle(18), 0x0202, 0x0202),
        ];
        for (code, kind, flight, at) in cases {
            for path in PATHS {
                let (mut dbg, mut snes) = paused_on(&code);
                dbg.spc_breakpoints_mut().add(kind);
                advance_to_hit(path, &mut dbg, &mut snes, flight);
                assert_eq!(dbg.spc_hit_breakpoint(), Some(kind), "{path:?}");
                assert_eq!(spc(&snes).pc, at, "{kind:?} by {path:?}");
                assert!(dbg.is_paused(), "{kind:?} by {path:?}");
            }
        }
    }

    #[test]
    fn every_path_leaves_the_spc_breakpoint_it_was_released_on_once() {
        // bra * : the breakpoint is under the PC, and comes round again at once.
        for path in PATHS {
            let (mut dbg, mut snes) = paused_on(&[0x2F, 0xFE]);
            dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(0x0200));
            let cycles = spc(&snes).cycles;
            match path {
                Path::HostStep => dbg.step_into(&mut snes),
                Path::OwnStep => dbg.spc_step_into(&mut snes),
                Path::Continue => dbg.continue_from_debugger(&mut snes),
                Path::Pause => {
                    // F5 before the SPC700 has run at all names nothing.
                    dbg.continue_from_debugger(&mut snes);
                    dbg.enter_debugger(&mut snes);
                    assert_eq!(dbg.spc_hit_breakpoint(), None);
                    assert_eq!(spc(&snes).cycles, cycles);
                    dbg.continue_from_debugger(&mut snes);
                }
            }
            if !dbg.is_paused() {
                run_until_paused(&mut dbg, &mut snes, 2);
            }
            for _ in 0..200 {
                if dbg.spc_hit_breakpoint().is_some() {
                    break;
                }
                dbg.step_into(&mut snes);
            }
            assert_eq!(
                dbg.spc_hit_breakpoint(),
                Some(BreakpointKind::Pc(0x0200)),
                "{path:?}"
            );
            // One `bra` is four cycles: it ran once, and only once.
            assert_eq!(spc(&snes).cycles, cycles + 4, "{path:?}");
        }
    }

    #[test]
    fn an_spc_step_stops_no_path_after_it() {
        for path in PATHS {
            let (mut dbg, mut snes) = paused_on(&MULS);
            dbg.spc_step_into(&mut snes);
            assert_eq!(spc(&snes).pc, 0x0201, "one instruction");
            assert_eq!(snes.spc_stop(), Some(SpcStop::Step));
            match path {
                Path::HostStep => {
                    for _ in 0..40 {
                        dbg.step_into(&mut snes);
                    }
                }
                Path::OwnStep => {
                    dbg.spc_step_into(&mut snes);
                    assert_eq!(spc(&snes).pc, 0x0202, "one more");
                    continue;
                }
                Path::Continue => {
                    dbg.continue_from_debugger(&mut snes);
                    dbg.run_frame(&mut snes, &mut |_| {});
                    assert!(!dbg.is_paused());
                }
                Path::Pause => {
                    dbg.continue_from_debugger(&mut snes);
                    run_into_flight(&mut snes, 0x0202);
                    dbg.enter_debugger(&mut snes);
                }
            }
            assert_eq!(snes.spc_stop(), None, "{path:?}");
            assert!(spc(&snes).pc > 0x0201, "{path:?}");
        }
    }

    #[test]
    fn every_path_treats_an_spc_step_over_in_flight() {
        // 0200: call $0300 ; mul ya ; bra *     0300: ret
        let mut code = vec![0x3F, 0x00, 0x03, MUL, 0x2F, 0xFE];
        code.resize(0x100, 0x00);
        code.push(0x6F);
        for path in PATHS {
            let (mut dbg, mut snes) = paused_on(&code);
            dbg.spc_step_over(&mut snes);
            // `ret` is in flight: the next boundary is where the call returns.
            run_into_flight(&mut snes, 0x0301);
            match path {
                Path::Continue => run_until_paused(&mut dbg, &mut snes, 2),
                Path::Pause => dbg.enter_debugger(&mut snes),
                // A step gives up the step over, pausing first, and then steps.
                Path::HostStep => dbg.step_into(&mut snes),
                Path::OwnStep => dbg.spc_step_into(&mut snes),
            }
            assert!(dbg.is_paused(), "{path:?}");
            assert_eq!(dbg.spc_hit_breakpoint(), None, "{path:?}");
            match path {
                Path::Continue | Path::Pause => {
                    assert_eq!(snes.spc_stop(), Some(SpcStop::StepOver), "{path:?}");
                    assert_eq!(spc(&snes).pc, 0x0203, "{path:?}");
                }
                Path::HostStep => {
                    assert_eq!(snes.spc_stop(), None);
                    assert_eq!(spc(&snes).pc, 0x0203, "given up at the return, not past it");
                }
                Path::OwnStep => {
                    assert_eq!(snes.spc_stop(), Some(SpcStop::Step));
                    assert_eq!(spc(&snes).pc, 0x0204, "the mul after the return");
                }
            }
        }
    }

    #[test]
    fn spc_step_into_runs_one_spc_instruction_and_the_console_alongside() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(BOOT_WAIT));
        run_until_paused(&mut dbg, &mut snes, 5);
        let clock = probe(&snes).master_clock;
        dbg.spc_step_into(&mut snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(spc(&snes).pc, BOOT_WAIT + 3, "cmp ran; bne is next");
        assert_eq!(dbg.spc_trace().last().unwrap().text, "cmp $f4,#$cc");
        assert!(probe(&snes).master_clock > clock, "the 65816 ran too");
        assert_eq!(dbg.spc_hit_breakpoint(), None);
        dbg.spc_step_into(&mut snes);
        assert_eq!(spc(&snes).pc, BOOT_WAIT, "bne went back");
    }

    #[test]
    fn spc_step_into_while_sleeping_or_stopped_runs_one_frame_and_changes_nothing() {
        for halt in [0xEF, 0xFF] {
            let mut snes = spc_running(&[halt]);
            let mut dbg = SnesDebuggerController::new(false);
            dbg.enter_debugger(&mut snes);
            dbg.spc_step_into(&mut snes);
            assert_ne!(
                spc(&snes).state,
                crate::snes::apu::debug::SpcRunState::Running
            );
            let before = (spc(&snes), probe(&snes).frame);
            dbg.spc_step_into(&mut snes);
            let after = spc(&snes);
            assert!(dbg.is_paused());
            assert_eq!(probe(&snes).frame, before.1 + 1, "one frame ran");
            assert_eq!(
                (after.pc, after.a, after.state),
                (before.0.pc, before.0.a, before.0.state)
            );
        }
    }

    #[test]
    fn spc_step_over_a_call_stops_where_it_returns() {
        // 0200: call $0300 ; mov a,#$01 ; bra *     0300: mov x,#$02 ; ret
        let mut code = vec![0x3F, 0x00, 0x03, 0xE8, 0x01, 0x2F, 0xFE];
        code.resize(0x100, 0x00);
        code.extend_from_slice(&[0xCD, 0x02, 0x6F]);
        let mut snes = spc_running(&code);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.spc_step_over(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        let v = spc(&snes);
        assert_eq!((v.pc, v.x, v.a), (0x0203, 0x02, 0x00));
    }

    #[test]
    fn spc_step_over_a_plain_instruction_is_a_step_into() {
        let mut snes = spc_running(&[0x00, 0x2F, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&mut snes);
        dbg.spc_step_over(&mut snes);
        assert!(dbg.is_paused());
        assert_eq!(spc(&snes).pc, 0x0201);
    }

    #[test]
    fn every_pause_leaves_the_spc700_between_instructions() {
        let mut snes = snes_running(&[NOP, NOP, NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        let apu_in_flight = |snes: &Snes| snes.spc_in_flight_for_test();
        dbg.enter_debugger(&mut snes);
        for _ in 0..3 {
            dbg.step_into(&mut snes);
            assert!(!apu_in_flight(&snes));
        }
    }

    #[test]
    fn an_spc_frame_breakpoint_stops_when_that_frame_is_reached() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.spc_breakpoints_mut().add(BreakpointKind::Frame(2));
        run_until_paused(&mut dbg, &mut snes, 4);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).frame, 2);
        assert_eq!(dbg.spc_hit_breakpoint(), Some(BreakpointKind::Frame(2)));
    }

    #[test]
    fn continue_from_the_spc_window_closes_the_debugger_and_runs_on() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(true);
        dbg.apply_spc_ui_action(&mut snes, spc_action(|a| a.continue_run = true));
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn a_run_to_from_the_spc_window_is_the_consoles() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(true);
        let before = probe(&snes).frame;
        dbg.apply_spc_ui_action(&mut snes, spc_action(|a| a.run_to_next_frame = true));
        run_until_paused(&mut dbg, &mut snes, 3);
        assert!(dbg.is_paused());
        assert_eq!(probe(&snes).frame, before + 1);
    }

    #[test]
    fn spc_ui_actions_add_toggle_and_remove_spc_breakpoints() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(true);
        let add = |kind| SpcDebuggerUiAction {
            add_breakpoint: Some(kind),
            ..Default::default()
        };
        dbg.apply_spc_ui_action(&mut snes, add(BreakpointKind::Pc(0x0813)));
        dbg.apply_spc_ui_action(&mut snes, add(BreakpointKind::WriteAddress(0x00F5)));
        assert_eq!(dbg.spc_breakpoints().len(), 2);
        assert!(
            dbg.breakpoints().is_empty(),
            "the 65816's list is untouched"
        );
        dbg.apply_spc_ui_action(
            &mut snes,
            SpcDebuggerUiAction {
                disable_breakpoint: Some(1),
                ..Default::default()
            },
        );
        assert!(!dbg.spc_breakpoints().iter().nth(1).unwrap().enabled);
        dbg.apply_spc_ui_action(
            &mut snes,
            SpcDebuggerUiAction {
                remove_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert_eq!(dbg.spc_breakpoints().len(), 1);
    }

    #[test]
    fn both_processors_breakpoints_and_watches_come_back_from_the_debug_file() {
        use crate::gba::debugging::snapshot::{Watch, WatchSize};
        let dir = tempfile::tempdir().unwrap();
        let rom_path = dir.path().join("game.sfc");
        let mut snes = snes_with_rom(&lorom_with_code(&LOOP, false));
        snes.load_rom(&lorom_with_code(&LOOP, false), rom_path.to_str().unwrap())
            .unwrap();
        let watches = SnesDebugWatches {
            cpu: vec![Watch {
                address: 0x7E_0010,
                size: WatchSize::Half,
            }],
            spc: vec![Watch {
                address: 0x00F5,
                size: WatchSize::Byte,
            }],
        };
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(0x00_8124));
        dbg.spc_breakpoints_mut().add(BreakpointKind::Pc(0x0813));
        dbg.spc_breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x00F5));
        dbg.spc_breakpoints_mut().disable(1);
        dbg.save_debug_state(&snes, &watches);

        let mut reopened = SnesDebuggerController::new(false);
        assert_eq!(reopened.load_debug_state(&snes), watches);
        assert_eq!(reopened.breakpoints(), dbg.breakpoints());
        assert_eq!(reopened.spc_breakpoints(), dbg.spc_breakpoints());
    }
}
