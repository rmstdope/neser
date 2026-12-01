//! SNES debugger controller: pause and continue, step into and over,
//! breakpoints and the run-to buttons, driving a [`Snes`] one CPU step at a
//! time while any of them is armed. The desktop twin of
//! [`crate::gba::debugging::controller`], with the same behaviour.
//!
//! One `Snes::run_tick` is one CPU step: an instruction, an interrupt entry,
//! one idle cycle of a WAI or one tick of a stopped (STP) processor. A PC
//! breakpoint stops *before* its instruction runs; Cycle (master clocks),
//! Frame and Write breakpoints, and every run-to, are judged after each step.
//! With nothing armed, [`SnesDebuggerController::run_frame`] runs the plain
//! emulation loop, so a closed debugger costs nothing.

use super::disasm::line_at;
use super::trace::{CpuTrace, TraceEntry};
use crate::gba::debugging::persist;
use crate::gba::debugging::snapshot::Watch;
use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList, EvalContext};
use crate::platform::emulator::Emulator;
use crate::snes::console::{Snes, SnesDebugProbe};

/// What the debugger asked for from its window this frame. View-only
/// requests (memory view, watches, transparency, the PPU viewer) are the frontend's and
/// [`SnesDebuggerController::apply_ui_action`] ignores them.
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
    /// The PPU Viewer button: open or close the SNES PPU Viewer.
    pub toggle_ppu_viewer: bool,
    pub increase_opacity: bool,
    pub decrease_opacity: bool,
    pub add_breakpoint: Option<BreakpointKind<u32>>,
    pub remove_breakpoint: Option<usize>,
    pub enable_breakpoint: Option<usize>,
    pub disable_breakpoint: Option<usize>,
}

/// A one-shot stop armed by a run-to button. It lives here, not in the
/// breakpoint list, so it never shows there or in the `.debug` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunTo {
    /// Stop once the frame counter reaches this value.
    Frame(u64),
    /// Stop once the scanline differs from this one.
    Scanline(u16),
    /// Stop as VBlank begins.
    VBlank,
    /// Stop as HBlank begins.
    HBlank,
    /// Stop as TIMEUP rises: the H/V timer IRQ fired.
    Irq,
}

impl RunTo {
    /// The level whose rise ends an edge-triggered run-to.
    fn level(self, probe: &SnesDebugProbe) -> bool {
        match self {
            RunTo::VBlank => probe.in_vblank,
            RunTo::HBlank => probe.in_hblank,
            RunTo::Irq => probe.timeup,
            RunTo::Frame(_) | RunTo::Scanline(_) => false,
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
    run_to: Option<RunTo>,
    /// The level an edge-triggered run-to last saw.
    run_to_level: bool,
    /// The breakpoint that stopped the game, until it steps or runs on.
    hit: Option<BreakpointKind<u32>>,
    trace: CpuTrace,
    last_cycles: u64,
    last_frame: u64,
}

impl SnesDebuggerController {
    /// A controller with no breakpoints; open and paused when
    /// `debugger_enabled` (the `debugger=true` start-up option).
    pub fn new(debugger_enabled: bool) -> Self {
        let mut trace = CpuTrace::default();
        trace.set_enabled(debugger_enabled);
        Self {
            paused: debugger_enabled,
            debugger_open: debugger_enabled,
            breakpoints: BreakpointList::new(),
            step_over_target: None,
            ignore_once_at_pc: None,
            run_to: None,
            run_to_level: false,
            hit: None,
            trace,
            last_cycles: 0,
            last_frame: 0,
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

    /// The breakpoint the game is stopped at; `None` once it steps, runs on
    /// or was stopped by anything else (F5, a step, a run-to).
    pub fn hit_breakpoint(&self) -> Option<BreakpointKind<u32>> {
        self.hit
    }

    /// Instructions executed since the debugger last opened.
    pub fn trace(&self) -> &CpuTrace {
        &self.trace
    }

    // ── The game's .debug file ─────────────────────────────────────────

    /// Read the breakpoints from the `.debug` file beside the game and
    /// return its watches (none when there is no file).
    pub fn load_debug_state(&mut self, snes: &Snes) -> Vec<Watch> {
        let Some((breakpoints, watches)) = snes.debug_path().and_then(|p| persist::load(&p)) else {
            return Vec::new();
        };
        self.breakpoints = breakpoints;
        watches
    }

    /// Write the breakpoints and `watches` to the `.debug` file beside the
    /// game, or remove it when both are empty.
    pub fn save_debug_state(&self, snes: &Snes, watches: &[Watch]) {
        if let Some(path) = snes.debug_path() {
            persist::save(&path, &self.breakpoints, watches);
        }
    }

    // ── Open and close ─────────────────────────────────────────────────

    /// Open the debugger and pause (F5, or a breakpoint reached). Any step
    /// over or run-to in flight ends, and the trace starts recording afresh.
    pub fn enter_debugger(&mut self, _snes: &Snes) {
        self.stop(false, None);
    }

    fn stop(&mut self, keep_trace: bool, hit: Option<BreakpointKind<u32>>) {
        self.hit = hit;
        self.step_over_target = None;
        self.run_to = None;
        if !keep_trace {
            self.trace.clear();
        }
        self.trace.set_enabled(true);
        self.paused = true;
        self.debugger_open = true;
    }

    /// Whether a step over or run-to is on its way: the game runs, heading for its stop.
    fn heading_for_stop(&self) -> bool {
        !self.paused && (self.step_over_target.is_some() || self.run_to.is_some())
    }

    /// A step, run-to or Continue asked for while a step over or run-to is on its way takes
    /// over: the game stops where it is, keeping the trace stepped so far.
    fn take_over(&mut self) {
        if self.heading_for_stop() {
            self.stop(true, None);
        }
    }

    /// The game was reset. An open debugger, or one with a step over or
    /// run-to on its way, holds the restarted game on its first instruction:
    /// the stop headed for, the breakpoint hit and the trace belong to the run
    /// before and are dropped. A closed debugger lets the game run.
    pub fn game_reset(&mut self) {
        if self.debugger_open || self.heading_for_stop() {
            self.stop(false, None);
        }
    }

    /// Close the debugger and let the game run on. A breakpoint under the PC
    /// is skipped once, so Continue leaves the instruction it stopped at.
    pub fn continue_from_debugger(&mut self, snes: &Snes) {
        if let Some(probe) = snes.debug_probe() {
            let pc = probe.pc24();
            if self.breakpoints.has_enabled_pc_breakpoint_at(pc) {
                self.ignore_once_at_pc = Some(pc);
            }
            self.last_cycles = probe.master_clock;
            self.last_frame = probe.frame;
        }
        self.trace.set_enabled(false);
        self.hit = None;
        self.paused = false;
        self.debugger_open = false;
    }

    /// F5: open and pause when closed, continue when open.
    pub fn toggle_debugger(&mut self, snes: &Snes) {
        if self.debugger_open {
            self.continue_from_debugger(snes);
        } else {
            self.enter_debugger(snes);
        }
    }

    // ── Stepping ───────────────────────────────────────────────────────

    /// Execute one instruction and stay paused. A processor waiting after WAI
    /// runs until it wakes and executes again; one stopped by STP runs on.
    /// Either way, at most for one frame.
    pub fn step_into(&mut self, snes: &mut Snes) {
        self.take_over();
        if !self.paused {
            return;
        }
        self.hit = None;
        let Some(start) = snes.debug_probe() else {
            return;
        };
        loop {
            if self.run_one_step(snes) {
                return;
            }
            if snes.debug_probe().is_none_or(|p| p.frame > start.frame) {
                return;
            }
        }
    }

    /// Step past a call: for `JSR`, `JSL`, `BRK` and `COP`, run until the
    /// instruction after it; anything else is a step into.
    pub fn step_over(&mut self, snes: &mut Snes) {
        self.take_over();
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

    fn run_to(&mut self, snes: &Snes, target: RunTo) {
        self.continue_from_debugger(snes);
        self.run_to_level = snes.debug_probe().is_some_and(|p| target.level(&p));
        self.run_to = Some(target);
    }

    /// Apply what the debugger window asked for this frame.
    pub fn apply_ui_action(&mut self, snes: &mut Snes, action: SnesDebuggerUiAction) {
        if action.continue_run
            || action.step_over
            || action.step_into
            || action.run_to_next_frame
            || action.run_to_next_scanline
            || action.run_to_vblank
            || action.run_to_hblank
            || action.run_to_irq
        {
            self.take_over();
        }
        if !self.debugger_open {
            return;
        }
        let probe = snes.debug_probe();
        if action.step_over {
            self.step_over(snes);
        } else if action.step_into {
            self.step_into(snes);
        } else if action.run_to_next_frame {
            let next = probe.map_or(1, |p| p.frame + 1);
            self.run_to(snes, RunTo::Frame(next));
        } else if action.run_to_next_scanline {
            let line = probe.map_or(0, |p| p.scanline);
            self.run_to(snes, RunTo::Scanline(line));
        } else if action.run_to_vblank {
            self.run_to(snes, RunTo::VBlank);
        } else if action.run_to_hblank {
            self.run_to(snes, RunTo::HBlank);
        } else if action.run_to_irq {
            self.run_to(snes, RunTo::Irq);
        } else if action.continue_run {
            self.continue_from_debugger(snes);
        }

        if let Some(kind) = action.add_breakpoint {
            self.breakpoints.add(kind);
        }
        if let Some(index) = action.remove_breakpoint {
            self.breakpoints.remove(index);
        }
        if let Some(index) = action.enable_breakpoint {
            self.breakpoints.enable(index);
        }
        if let Some(index) = action.disable_breakpoint {
            self.breakpoints.disable(index);
        }
    }

    // ── Running ────────────────────────────────────────────────────────

    /// Run until the frame is ready or something stops the game. With no
    /// breakpoint and nothing armed, this is the plain emulation loop.
    pub fn run_frame<F: FnMut(&mut Snes)>(&mut self, snes: &mut Snes, audio_drain: &mut F) {
        if self.paused {
            return;
        }
        let armed = self.is_armed();
        // While a step over or run-to is in flight, whatever stops it keeps
        // the trace stepped so far; any other stop opens the debugger afresh.
        let keep_trace = self.step_over_target.is_some() || self.run_to.is_some();
        while !snes.is_ready_to_render() {
            if armed && let Some(stop) = self.stops_before_step(snes) {
                self.stop(keep_trace, stop.hit);
                return;
            }
            if armed {
                self.run_one_step(snes);
            } else {
                let _ = snes.run_tick();
            }
            audio_drain(snes);
            if armed && let Some(stop) = self.stops_after_step(snes) {
                self.stop(keep_trace, stop.hit);
                return;
            }
        }
    }

    /// Whether anything can stop the game, so frames run the checked path.
    pub fn is_armed(&self) -> bool {
        self.breakpoints.iter().any(|bp| bp.enabled)
            || self.step_over_target.is_some()
            || self.run_to.is_some()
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
        (hit.is_some() || step_over_done).then_some(Stop { hit })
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
        let run_to_hit = match self.run_to {
            Some(RunTo::Frame(target)) => probe.frame >= target,
            Some(RunTo::Scanline(from)) => probe.scanline != from,
            Some(target) => {
                let level = target.level(&probe);
                let rose = level && !self.run_to_level;
                self.run_to_level = level;
                rose
            }
            None => false,
        };
        (hit.is_some() || run_to_hit).then_some(Stop { hit })
    }
}

/// Why the game stops here: `hit` names the breakpoint, if one did it.
struct Stop {
    hit: Option<BreakpointKind<u32>>,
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
    fn new_controller_is_open_and_paused_only_when_asked() {
        let closed = SnesDebuggerController::new(false);
        assert!(!closed.is_paused() && !closed.is_debugger_open());
        let open = SnesDebuggerController::new(true);
        assert!(open.is_paused() && open.is_debugger_open());
    }

    #[test]
    fn toggle_opens_paused_then_continues_closed() {
        let snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.toggle_debugger(&snes);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        dbg.toggle_debugger(&snes);
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn opening_starts_an_empty_trace_and_a_step_fills_it() {
        let mut snes = snes_running(&[0xA9, 0x05, NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
        assert!(dbg.trace().is_empty());
        dbg.step_into(&mut snes);
        assert_eq!(pc(&snes), CODE + 2);
        assert_eq!(probe(&snes).a & 0xFF, 0x05);
        let entry = dbg.trace().last().expect("one traced instruction");
        assert_eq!(entry.pc, CODE);
        assert_eq!(entry.bytes, vec![0xA9, 0x05]);
        assert_eq!(entry.text, "lda #$05");
        dbg.continue_from_debugger(&snes);
        dbg.enter_debugger(&snes);
        assert!(dbg.trace().is_empty(), "reopening starts the trace afresh");
    }

    #[test]
    fn game_reset_holds_an_open_debugger_and_starts_the_trace_afresh() {
        let mut snes = snes_running(&[NOP, NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(1_000));
        dbg.enter_debugger(&snes);
        dbg.step_into(&mut snes);
        assert!(!dbg.trace().is_empty());

        snes.reset(true);
        dbg.game_reset();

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
        dbg.game_reset();
        assert_eq!(dbg.hit_breakpoint(), None);
        assert!(dbg.is_paused());
    }

    #[test]
    fn game_reset_gives_up_a_run_to_on_its_way() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
        dbg.apply_ui_action(&mut snes, action(|a| a.run_to_irq = true));
        assert!(!dbg.is_paused());
        snes.reset(true);
        dbg.game_reset();
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(!dbg.is_armed());
    }

    #[test]
    fn game_reset_gives_up_a_step_over_on_its_way() {
        // jsr $8003 ; (never returns) bra *
        let mut snes = snes_running(&[0x20, 0x03, 0x80, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
        dbg.step_over(&mut snes);
        assert!(!dbg.is_paused());
        snes.reset(true);
        dbg.game_reset();
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert!(!dbg.is_armed());
    }

    #[test]
    fn game_reset_leaves_a_closed_debugger_running() {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        snes.reset(true);
        dbg.game_reset();
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn game_reset_names_no_breakpoint_on_the_first_instruction_and_continue_leaves_it() {
        // 8000: nop ; bra $8000
        let mut snes = snes_running(&[NOP, 0x80, 0xFD]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        snes.reset(true);
        dbg.game_reset();
        dbg.run_frame(&mut snes, &mut |_| {});
        assert_eq!(dbg.hit_breakpoint(), None);
        assert_eq!(pc(&snes), CODE);
        dbg.continue_from_debugger(&snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(CODE)));
        assert!(probe(&snes).instructions >= 2, "it ran on and came back");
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
        dbg.continue_from_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
        dbg.step_over(&mut snes);
        run_until_paused(&mut dbg, &mut snes, 2);
        assert_eq!(pc(&snes), CODE + 4);
        assert_eq!(probe(&snes).x, 2);
    }

    #[test]
    fn step_over_a_plain_instruction_is_a_step_into() {
        let mut snes = snes_running(&[NOP, 0x80, 0xFE]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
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
        dbg.toggle_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.continue_from_debugger(&snes);
        dbg.run_frame(&mut snes, &mut |_| {});
        assert_eq!(probe(&snes).a & 0xFF, 0x01, "Continue runs it");
    }

    #[test]
    fn step_into_after_stp_runs_one_frame_and_changes_nothing() {
        let mut snes = snes_running(&[0xDB]);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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
        dbg.enter_debugger(&snes);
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

    /// A game whose timer interrupt is never turned on, on its way to a Run to IRQ.
    fn waiting_for_an_irq() -> (SnesDebuggerController, Snes) {
        let mut snes = snes_running(&LOOP);
        let mut dbg = SnesDebuggerController::new(false);
        dbg.enter_debugger(&snes);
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
}
