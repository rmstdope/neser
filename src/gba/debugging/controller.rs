//! GBA debugger controller: pause and continue, step into and over,
//! breakpoints and the run-to buttons, driving a [`Gba`] one instruction at
//! a time while any of them is armed.
//!
//! A breakpoint on the PC stops *before* the instruction runs (checked at the
//! instruction boundary); Cycle, Frame and Write breakpoints are judged after
//! each instruction. With nothing armed, [`GbaDebuggerController::run_frame`]
//! runs the plain emulation loop, so a closed debugger costs nothing.

use super::disasm::{disasm_arm, disasm_thumb_with_next};
use super::persist;
use super::snapshot::Watch;
use super::trace::{CpuTrace, TraceEntry};
use crate::gba::Gba;
use crate::gba::bus::interrupt::bits as irq_bits;
use crate::gba::cpu::registers::FLAG_I;
use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList, EvalContext};
use crate::platform::debugging::run_to::{RunTo, RunToTarget};
use crate::platform::emulator::Emulator;

/// What the debugger asked for from its window this frame. View-only
/// requests (memory view, watches, transparency, the PPU viewer) are the frontend's and
/// [`GbaDebuggerController::apply_ui_action`] ignores them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GbaDebuggerUiAction {
    pub step_over: bool,
    pub step_into: bool,
    pub continue_run: bool,
    pub run_to_next_frame: bool,
    pub run_to_next_scanline: bool,
    pub run_to_vblank: bool,
    pub run_to_hblank: bool,
    pub run_to_timer: bool,
    pub increase_opacity: bool,
    pub decrease_opacity: bool,
    /// The PPU Viewer button: open or close the GBA PPU Viewer.
    pub toggle_ppu_viewer: bool,
    pub add_breakpoint: Option<BreakpointKind<u32>>,
    pub remove_breakpoint: Option<usize>,
    pub enable_breakpoint: Option<usize>,
    pub disable_breakpoint: Option<usize>,
}

/// What a GBA run-to button waits for; armed through the platform's `RunTo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GbaRunToTarget {
    /// Stop once the PPU's frame count reaches this value.
    Frame(u64),
    /// Stop once VCOUNT differs from this value.
    Scanline(u16),
    /// Stop once the condition behind one of these IF bits occurs (enabled or not), or where
    /// an already-pending IRQ among them is about to be taken.
    Interrupt(u16),
}

impl RunToTarget for GbaRunToTarget {
    type Core = Gba;

    fn has_happened(&self, gba: &mut Gba) -> bool {
        match *self {
            Self::Frame(target) => gba.bus().ppu.frame_count() >= target,
            Self::Scanline(from) => gba.bus().ppu.read_vcount() != from,
            // GBATek (DISPSTAT, IF): a VBlank, HBlank or timer overflow reaches IF only when
            // its own IRQ enable is set, so the run-to stops on the condition itself.
            Self::Interrupt(mask) => gba.bus_mut().ic.take_events() & mask != 0,
        }
    }

    fn about_to_happen(&self, gba: &Gba) -> bool {
        match *self {
            Self::Interrupt(mask) => irq_about_to_be_taken(gba, mask),
            _ => false,
        }
    }
}

const TIMER_IRQS: u16 = irq_bits::TIMER0 | irq_bits::TIMER1 | irq_bits::TIMER2 | irq_bits::TIMER3;
/// Longest a halted CPU is stepped while waiting for it to execute: a frame.
const HALTED_STEP_LIMIT: u32 = 280_896;

/// Debugger state for one GBA game, owned by the desktop event loop.
pub struct GbaDebuggerController {
    paused: bool,
    debugger_open: bool,
    breakpoints: BreakpointList<u32>,
    /// Return address a step over is running to.
    step_over_target: Option<u32>,
    /// PC whose breakpoint is skipped on the first check after continuing.
    ignore_once_at_pc: Option<u32>,
    run_to: RunTo<GbaRunToTarget>,
    /// The breakpoint that stopped the game, until it steps or runs on.
    hit: Option<BreakpointKind<u32>>,
    trace: CpuTrace,
    last_cycles: u64,
    last_frame: u64,
}

impl GbaDebuggerController {
    /// A controller with no breakpoints; open and paused when
    /// `debugger_enabled` (the `--debugger` start-up option).
    pub fn new(debugger_enabled: bool) -> Self {
        let mut trace = CpuTrace::default();
        trace.set_enabled(debugger_enabled);
        Self {
            paused: debugger_enabled,
            debugger_open: debugger_enabled,
            breakpoints: BreakpointList::new(),
            step_over_target: None,
            ignore_once_at_pc: None,
            run_to: RunTo::default(),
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
    pub fn load_debug_state(&mut self, gba: &Gba) -> Vec<Watch> {
        let Some((breakpoints, watches)) = gba.debug_path().and_then(|p| persist::load(&p)) else {
            return Vec::new();
        };
        self.breakpoints = breakpoints;
        watches
    }

    /// Write the breakpoints and `watches` to the `.debug` file beside the
    /// game, or remove it when both are empty.
    pub fn save_debug_state(&self, gba: &Gba, watches: &[Watch]) {
        if let Some(path) = gba.debug_path() {
            persist::save(&path, &self.breakpoints, watches);
        }
    }

    // ── Open and close ─────────────────────────────────────────────────

    /// Open the debugger and pause (F5, or a breakpoint reached). Any step
    /// over or run-to in flight ends, and the trace starts recording afresh.
    pub fn enter_debugger(&mut self, _gba: &Gba) {
        self.stop(false, None);
    }

    fn stop(&mut self, keep_trace: bool, hit: Option<BreakpointKind<u32>>) {
        self.hit = hit;
        self.step_over_target = None;
        self.run_to.clear();
        if !keep_trace {
            self.trace.clear();
        }
        self.trace.set_enabled(true);
        self.paused = true;
        self.debugger_open = true;
    }

    /// Whether a step over or run-to is on its way: the game runs, heading for its stop.
    fn heading_for_stop(&self) -> bool {
        !self.paused && (self.step_over_target.is_some() || self.run_to.is_armed())
    }

    /// A step, run-to or Continue asked for while a step over or run-to is on its way takes
    /// over: the game stops where it is, keeping the trace stepped so far and dropping the stop
    /// it was heading for, and the new command starts there.
    fn take_over(&mut self) {
        if self.heading_for_stop() {
            self.stop(true, None);
        }
    }

    /// Close the debugger and let the game run on. A breakpoint under the PC
    /// is skipped once, so Continue leaves the instruction it stopped at.
    pub fn continue_from_debugger(&mut self, gba: &Gba) {
        let pc = gba.cpu().regs.r[15];
        if self.breakpoints.has_enabled_pc_breakpoint_at(pc) {
            self.ignore_once_at_pc = Some(pc);
        }
        self.last_cycles = gba.cpu().cycles;
        self.last_frame = gba.bus().ppu.frame_count();
        self.trace.set_enabled(false);
        self.hit = None;
        self.paused = false;
        self.debugger_open = false;
    }

    /// F5: open and pause when closed, continue when open.
    pub fn toggle_debugger(&mut self, gba: &Gba) {
        if self.debugger_open {
            self.continue_from_debugger(gba);
        } else {
            self.enter_debugger(gba);
        }
    }

    // ── Stepping ───────────────────────────────────────────────────────

    /// Execute one instruction and stay paused. A halted CPU is run until it
    /// executes again (an interrupt wakes it), at most for one frame.
    pub fn step_into(&mut self, gba: &mut Gba) {
        self.take_over();
        if !self.paused {
            return;
        }
        self.hit = None;
        for _ in 0..HALTED_STEP_LIMIT {
            if self.run_one_instruction(gba) {
                return;
            }
        }
    }

    /// Step past a call: for ARM `BL`/`SWI` and Thumb `BL` pair/`SWI`, run
    /// until the instruction after it; anything else is a step into.
    pub fn step_over(&mut self, gba: &mut Gba) {
        self.take_over();
        if !self.paused {
            return;
        }
        match call_return_address(gba) {
            Some(return_addr) => {
                self.continue_from_debugger(gba);
                self.ignore_once_at_pc = Some(gba.cpu().regs.r[15]);
                self.step_over_target = Some(return_addr);
            }
            None => self.step_into(gba),
        }
    }

    fn run_to(&mut self, gba: &mut Gba, target: GbaRunToTarget) {
        self.continue_from_debugger(gba);
        // Only an interrupt condition met from here on stops a run to it.
        gba.bus_mut().ic.take_events();
        self.run_to.arm(target);
    }

    /// Apply what the debugger window asked for this frame.
    pub fn apply_ui_action(&mut self, gba: &mut Gba, action: GbaDebuggerUiAction) {
        if action.continue_run
            || action.step_over
            || action.step_into
            || action.run_to_next_frame
            || action.run_to_next_scanline
            || action.run_to_vblank
            || action.run_to_hblank
            || action.run_to_timer
        {
            self.take_over();
        }
        if !self.debugger_open {
            return;
        }
        if action.step_over {
            self.step_over(gba);
        } else if action.step_into {
            self.step_into(gba);
        } else if action.run_to_next_frame {
            let next = gba.bus().ppu.frame_count() + 1;
            self.run_to(gba, GbaRunToTarget::Frame(next));
        } else if action.run_to_next_scanline {
            self.run_to(gba, GbaRunToTarget::Scanline(gba.bus().ppu.read_vcount()));
        } else if action.run_to_vblank {
            self.run_to(gba, GbaRunToTarget::Interrupt(irq_bits::VBLANK));
        } else if action.run_to_hblank {
            self.run_to(gba, GbaRunToTarget::Interrupt(irq_bits::HBLANK));
        } else if action.run_to_timer {
            self.run_to(gba, GbaRunToTarget::Interrupt(TIMER_IRQS));
        } else if action.continue_run {
            self.continue_from_debugger(gba);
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
    /// breakpoint and nothing armed, this is the console's own frame loop, in
    /// one call, and the sound is drained once after it (nr-99pa.7); armed, the
    /// frame is stepped an instruction at a time.
    pub fn run_frame<F: FnMut(&mut Gba)>(&mut self, gba: &mut Gba, audio_drain: &mut F) {
        if self.paused {
            return;
        }
        let armed = self.is_armed();
        if !armed {
            gba.run_until_frame();
            audio_drain(gba);
            return;
        }
        // While a step over or run-to is in flight, whatever stops it keeps
        // the trace stepped so far; any other stop opens the debugger afresh,
        // as F5 does.
        let keep_trace = self.step_over_target.is_some() || self.run_to.is_armed();
        while !gba.is_ready_to_render() {
            if let Some(stop) = self.stops_before_instruction(gba) {
                self.stop(keep_trace, stop.hit);
                return;
            }
            self.run_one_instruction(gba);
            audio_drain(gba);
            if let Some(stop) = self.stops_after_instruction(gba) {
                self.stop(keep_trace, stop.hit);
                return;
            }
        }
    }

    /// Whether anything can stop the game, so frames run the checked path.
    pub fn is_armed(&self) -> bool {
        self.breakpoints.iter().any(|bp| bp.enabled)
            || self.step_over_target.is_some()
            || self.run_to.is_armed()
    }

    /// One emulation tick, traced while the debugger is open. Returns whether
    /// an instruction executed (not an idle halted tick or an IRQ entry).
    fn run_one_instruction(&mut self, gba: &mut Gba) -> bool {
        // What `Gba::run_tick` will do: an IRQ is taken first; otherwise a
        // CPU that is halted, or halting on a HALTCNT write from the last
        // instruction, idles unless the halt-exit line wakes it, in which
        // case it runs the next instruction in this same tick.
        let irq_entry = irq_about_to_be_taken(gba, u16::MAX);
        let halting = gba.bus().halt_requested() || gba.cpu().is_halted();
        let idles = halting && !gba.bus().cpu_halt_exit_line();
        let executes = !irq_entry && !idles;
        let traced = (executes && self.trace.is_enabled()).then(|| decode_at_pc(gba));
        let _ = gba.run_tick();
        if let Some((pc, instr, thumb, disasm)) = traced {
            let cpu = gba.cpu();
            self.trace.push(TraceEntry {
                pc,
                instr,
                thumb,
                disasm,
                regs: cpu.regs.r,
                cpsr: cpu.regs.cpsr,
                cycles: cpu.cycles,
            });
        }
        executes || irq_entry
    }

    fn stops_before_instruction(&mut self, gba: &Gba) -> Option<Stop> {
        // The ignore-once covers only the first check after Continue. If an
        // IRQ is taken there instead, the same breakpoint stops again when
        // the handler returns: that instruction still has not run.
        let pc = gba.cpu().regs.r[15];
        let halted = gba.cpu().is_halted();
        let ignored = self.ignore_once_at_pc.take() == Some(pc);
        let hit = (!ignored && !halted && self.breakpoints.has_enabled_pc_breakpoint_at(pc))
            .then_some(BreakpointKind::Pc(pc));
        let step_over_done = self.step_over_target == Some(pc) && !halted;
        let run_to_done = self.run_to.is_about_to_happen(gba);
        (hit.is_some() || step_over_done || run_to_done).then_some(Stop { hit })
    }

    fn stops_after_instruction(&mut self, gba: &mut Gba) -> Option<Stop> {
        let cycles = gba.cpu().cycles;
        let frame = gba.bus().ppu.frame_count();
        let ctx = EvalContext::<u32> {
            pc: gba.cpu().regs.r[15],
            prev_cpu_cycles: self.last_cycles,
            cpu_cycles: cycles,
            prev_frame: self.last_frame,
            frame,
            ..Default::default()
        };
        self.last_cycles = cycles;
        self.last_frame = frame;

        let write = gba.bus().last_cpu_write();
        let hit = self
            .breakpoints
            .iter()
            .find(|bp| {
                bp.enabled
                    && match bp.kind {
                        BreakpointKind::Pc(_) => false,
                        BreakpointKind::WriteAddress(addr) => {
                            write.is_some_and(|(start, len)| addr.wrapping_sub(start) < len)
                        }
                        _ => bp.is_hit(&ctx),
                    }
            })
            .map(|bp| bp.kind);
        let run_to_hit = self.run_to.has_happened(gba);
        (hit.is_some() || run_to_hit).then_some(Stop { hit })
    }
}

/// Why the game stops here: `hit` names the breakpoint, if one did it.
struct Stop {
    hit: Option<BreakpointKind<u32>>,
}

/// Whether the next tick enters the IRQ handler for a source in `mask`.
fn irq_about_to_be_taken(gba: &Gba, mask: u16) -> bool {
    let bus = gba.bus();
    bus.cpu_irq_line()
        && gba.cpu().regs.cpsr & FLAG_I == 0
        && bus.ic.ie & bus.ic.if_flags & mask != 0
}

/// The instruction at the PC: (address, raw word, Thumb?, disassembly).
fn decode_at_pc(gba: &mut Gba) -> (u32, u32, bool, String) {
    let pc = gba.cpu().regs.r[15];
    let thumb = gba.cpu().thumb();
    let bus = gba.bus_mut();
    if thumb {
        let instr = bus.peek16(pc & !1);
        let next = bus.peek16((pc & !1).wrapping_add(2));
        (
            pc,
            u32::from(instr),
            true,
            disasm_thumb_with_next(instr, next, pc),
        )
    } else {
        let instr = bus.peek32(pc & !3);
        (pc, instr, false, disasm_arm(instr, pc))
    }
}

/// Where a step over the instruction at the PC stops, if it is a call:
/// ARM `BL` and `SWI`, a Thumb `BL` pair and Thumb `SWI`.
fn call_return_address(gba: &mut Gba) -> Option<u32> {
    let (pc, instr, thumb, _) = decode_at_pc(gba);
    if thumb {
        let next = gba.bus_mut().peek16((pc & !1).wrapping_add(2));
        let bl_pair = instr & 0xF800 == 0xF000 && next & 0xF800 == 0xF800;
        let swi = instr & 0xFF00 == 0xDF00;
        match (bl_pair, swi) {
            (true, _) => Some(pc.wrapping_add(4)),
            (_, true) => Some(pc.wrapping_add(2)),
            _ => None,
        }
    } else {
        let never = instr >> 28 == 0xF;
        let bl = instr & 0x0F00_0000 == 0x0B00_0000;
        let swi = instr & 0x0F00_0000 == 0x0F00_0000;
        (!never && (bl || swi)).then(|| pc.wrapping_add(4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::cpu::registers::FLAG_I;
    use crate::platform::emulator::Emulator;

    use crate::gba::debugging::test_support::{CODE, LOOP, MOV_R0_0, gba_running_thumb};

    fn pc(gba: &Gba) -> u32 {
        gba.cpu().regs.r[15]
    }

    /// Run frames until the debugger pauses, up to `max_frames`.
    fn run_until_paused(dbg: &mut GbaDebuggerController, gba: &mut Gba, max_frames: u32) {
        for _ in 0..max_frames {
            dbg.run_frame(gba, &mut |_| {});
            gba.clear_ready_to_render();
            if dbg.is_paused() {
                return;
            }
        }
    }

    fn enable_irq(gba: &mut Gba, ie: u16) {
        use crate::gba::cpu::Bus;
        gba.bus_mut().write16(0x0400_0200, ie);
        gba.bus_mut().write16(0x0400_0208, 1);
        gba.cpu_mut().regs.cpsr &= !FLAG_I;
    }

    #[test]
    fn an_unarmed_frame_runs_in_one_call_and_drains_its_sound_once() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        let mut drains = 0;
        dbg.run_frame(&mut gba, &mut |_| drains += 1);
        assert!(gba.is_ready_to_render(), "the frame ran");
        assert_eq!(drains, 1);
    }

    #[test]
    fn an_armed_frame_drains_its_sound_after_every_instruction() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        // Never reached: it only arms the checked path.
        dbg.breakpoints_mut().add(BreakpointKind::Pc(0x0800_F000));
        let mut drains = 0;
        dbg.run_frame(&mut gba, &mut |_| drains += 1);
        assert!(gba.is_ready_to_render(), "the frame ran");
        assert!(drains > 1_000, "{drains} drains");
    }

    #[test]
    fn new_controller_is_open_and_paused_only_when_asked() {
        let closed = GbaDebuggerController::new(false);
        assert!(!closed.is_paused() && !closed.is_debugger_open());
        let open = GbaDebuggerController::new(true);
        assert!(open.is_paused() && open.is_debugger_open());
    }

    #[test]
    fn toggle_opens_paused_then_continues_closed() {
        let gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.toggle_debugger(&gba);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        dbg.toggle_debugger(&gba);
        assert!(!dbg.is_paused() && !dbg.is_debugger_open());
    }

    #[test]
    fn opening_starts_an_empty_trace_and_a_step_fills_it() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        assert!(dbg.trace().is_empty());
        dbg.step_into(&mut gba);
        assert_eq!(pc(&gba), CODE + 2);
        let entry = dbg.trace().last().expect("one traced instruction");
        assert_eq!(entry.pc, CODE);
        assert!(entry.thumb);
        assert_eq!(entry.disasm, "MOV R0, #0");
        dbg.continue_from_debugger(&gba);
        dbg.enter_debugger(&gba);
        assert!(dbg.trace().is_empty(), "reopening starts the trace afresh");
    }

    #[test]
    fn pc_breakpoint_stops_before_the_instruction_runs() {
        // MOV R0,#0 ; MOV R1,#1 ; b .
        let mut gba = gba_running_thumb(&[MOV_R0_0, 0x2101, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 2));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(pc(&gba), CODE + 2);
        assert_eq!(gba.cpu().regs.r[1], 0, "MOV R1,#1 has not run yet");
    }

    #[test]
    fn a_pc_breakpoint_stop_names_its_breakpoint() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, 0x2101, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 2));
        assert_eq!(dbg.hit_breakpoint(), None);
        run_until_paused(&mut dbg, &mut gba, 2);
        assert_eq!(dbg.hit_breakpoint(), Some(BreakpointKind::Pc(CODE + 2)));
    }

    #[test]
    fn a_write_breakpoint_stop_names_its_breakpoint() {
        let mut gba = gba_running_thumb(&[0x2003, 0x0600, 0x2107, 0x6001, 0x2201, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(1_000));
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x0300_0002));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert_eq!(
            dbg.hit_breakpoint(),
            Some(BreakpointKind::WriteAddress(0x0300_0002))
        );
    }

    #[test]
    fn stepping_continuing_and_opening_forget_the_hit() {
        let forget: [fn(&mut GbaDebuggerController, &mut Gba); 4] = [
            |dbg, gba| dbg.step_into(gba),
            |dbg, gba| dbg.step_over(gba),
            |dbg, gba| dbg.continue_from_debugger(gba),
            |dbg, gba| {
                dbg.continue_from_debugger(gba);
                dbg.enter_debugger(gba);
            },
        ];
        for action in forget {
            let mut gba = gba_running_thumb(&[MOV_R0_0, 0x2101, LOOP]);
            let mut dbg = GbaDebuggerController::new(false);
            dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 2));
            run_until_paused(&mut dbg, &mut gba, 2);
            assert!(dbg.hit_breakpoint().is_some());
            action(&mut dbg, &mut gba);
            assert_eq!(dbg.hit_breakpoint(), None);
        }
    }

    #[test]
    fn a_run_to_stop_is_not_a_breakpoint_hit() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_next_scanline: true,
                ..Default::default()
            },
        );
        run_until_paused(&mut dbg, &mut gba, 1);
        assert!(dbg.is_paused());
        assert_eq!(dbg.hit_breakpoint(), None);
    }

    #[test]
    fn continue_ignores_the_breakpoint_under_the_pc_once() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 2));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert_eq!(pc(&gba), CODE + 2);
        dbg.continue_from_debugger(&gba);
        // The loop comes straight back to the same address and stops again.
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused());
        assert_eq!(pc(&gba), CODE + 2);
        assert!(gba.cpu().cycles > 0);
    }

    #[test]
    fn disabled_breakpoints_do_not_stop() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 2));
        dbg.breakpoints_mut().disable(0);
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(!dbg.is_paused());
    }

    #[test]
    fn pc_breakpoint_does_not_fire_while_the_cpu_is_halted_on_it() {
        let mut gba = gba_running_thumb(&[LOOP]);
        gba.cpu_mut().halt();
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        run_until_paused(&mut dbg, &mut gba, 1);
        assert!(!dbg.is_paused());
    }

    #[test]
    fn step_over_a_thumb_bl_stops_at_the_return_address() {
        // C0: BL C4+0x0C=D0 ; C4: MOV R1,#1 ; ... D0: MOV R2,#2 ; BX LR
        let mut code = vec![0xF000, 0xF806, 0x2101, LOOP, 0, 0, 0, 0];
        code.extend_from_slice(&[0x2202, 0x4770]);
        let mut gba = gba_running_thumb(&code);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.step_over(&mut gba);
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused() && dbg.is_debugger_open());
        assert_eq!(pc(&gba), CODE + 4);
        assert_eq!(gba.cpu().regs.r[2], 2, "the subroutine ran");
        assert_eq!(gba.cpu().regs.r[1], 0, "the return instruction has not");
    }

    #[test]
    fn step_over_a_plain_instruction_is_a_step_into() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.step_over(&mut gba);
        assert!(dbg.is_paused());
        assert_eq!(pc(&gba), CODE + 2);
    }

    #[test]
    fn write_breakpoint_stops_after_a_store_covering_its_address() {
        // MOV R0,#3 ; LSL R0,R0,#24 ; MOV R1,#7 ; STR R1,[R0] ; MOV R2,#1 ; b .
        let mut gba = gba_running_thumb(&[0x2003, 0x0600, 0x2107, 0x6001, 0x2201, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x0300_0002));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused());
        assert_eq!(pc(&gba), CODE + 8, "stopped after the STR");
        assert_eq!(gba.cpu().regs.r[2], 0);
    }

    #[test]
    fn write_breakpoint_on_the_first_slot_of_a_push_stops() {
        // PUSH {R4, LR} stores R4 at SP-8 and LR at SP-4; then b .
        let mut gba = gba_running_thumb(&[0xB510, LOOP]);
        gba.cpu_mut().regs.r[13] = 0x0300_7F08;
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut()
            .add(BreakpointKind::WriteAddress(0x0300_7F00));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused());
        assert_eq!(pc(&gba), CODE + 2, "stopped after the PUSH");
    }

    /// Thumb code that writes 0 to HALTCNT (04000301), then `MOV R2,#1`.
    const HALT_THEN_MOV_R2: [u16; 10] = [
        0x2004, 0x0600, 0x2103, 0x0209, 0x3101, 0x4408, 0x2100, 0x7001, 0x2201, LOOP,
    ];

    #[test]
    fn step_into_across_a_halt_runs_until_the_cpu_wakes_and_executes() {
        use crate::gba::cpu::Bus;
        let mut gba = gba_running_thumb(&HALT_THEN_MOV_R2);
        // A V-Blank request wakes the halt; IME off, so no IRQ is taken.
        gba.bus_mut().write16(0x0400_0004, 1 << 3);
        gba.bus_mut().write16(0x0400_0200, 1);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        for _ in 0..8 {
            dbg.step_into(&mut gba);
        }
        assert_eq!(pc(&gba), CODE + 16, "the HALTCNT store has run");
        assert_eq!(dbg.trace().len(), 8);

        dbg.step_into(&mut gba);
        assert_eq!(gba.cpu().regs.r[2], 1, "MOV R2,#1 ran after the wake");
        assert_eq!(pc(&gba), CODE + 18);
        assert_eq!(
            dbg.trace().len(),
            9,
            "only executed instructions are traced"
        );
        assert_eq!(dbg.trace().last().unwrap().pc, CODE + 16);
    }

    #[test]
    fn step_into_a_halt_that_is_already_woken_runs_one_instruction() {
        use crate::gba::cpu::Bus;
        let mut gba = gba_running_thumb(&HALT_THEN_MOV_R2);
        // V-Blank already requested and enabled, IME off: the halt exits at
        // once and the next instruction runs in the same tick.
        gba.bus_mut().write16(0x0400_0200, 1);
        gba.bus_mut().ic.if_flags = 1;
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        for _ in 0..8 {
            dbg.step_into(&mut gba);
        }
        assert_eq!(pc(&gba), CODE + 16);

        dbg.step_into(&mut gba);
        assert_eq!(gba.cpu().regs.r[2], 1);
        assert_eq!(pc(&gba), CODE + 18, "one instruction, not two");
        assert_eq!(dbg.trace().len(), 9);
        assert_eq!(dbg.trace().last().unwrap().pc, CODE + 16);
    }

    #[test]
    fn a_step_over_keeps_the_trace_built_by_stepping() {
        // C0: MOV R0,#0 ; C2: BL D0 ; C6: b . ... D0: BX LR
        let mut code = vec![MOV_R0_0, 0xF000, 0xF805, LOOP, 0, 0, 0, 0];
        code.push(0x4770);
        let mut gba = gba_running_thumb(&code);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.toggle_debugger(&gba);
        dbg.step_into(&mut gba);
        dbg.step_over(&mut gba);
        run_until_paused(&mut dbg, &mut gba, 2);
        assert_eq!(pc(&gba), CODE + 6);
        assert_eq!(
            dbg.trace().len(),
            1,
            "the line stepped before the step over stays"
        );
    }

    #[test]
    fn reaching_a_breakpoint_opens_with_an_empty_trace() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.toggle_debugger(&gba);
        dbg.step_into(&mut gba);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE + 4));
        dbg.toggle_debugger(&gba);
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused());
        assert!(dbg.trace().is_empty());
    }

    #[test]
    fn only_disabled_breakpoints_leave_the_plain_loop_running() {
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(CODE));
        dbg.breakpoints_mut().disable(0);
        assert!(!dbg.is_armed());
        dbg.breakpoints_mut().enable(0);
        assert!(dbg.is_armed());
    }

    #[test]
    fn cycle_breakpoint_stops_once_the_count_is_reached() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        let target = gba.cpu().cycles + 1000;
        dbg.breakpoints_mut().add(BreakpointKind::Cycle(target));
        run_until_paused(&mut dbg, &mut gba, 2);
        assert!(dbg.is_paused());
        assert!(gba.cpu().cycles >= target);
        assert!(gba.cpu().cycles < target + 10);
    }

    #[test]
    fn frame_breakpoint_stops_when_that_frame_is_reached() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Frame(2));
        run_until_paused(&mut dbg, &mut gba, 4);
        assert!(dbg.is_paused());
        assert_eq!(gba.bus().ppu.frame_count(), 2);
    }

    #[test]
    fn run_to_next_scanline_stops_when_vcount_changes() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        let before = gba.bus().ppu.read_vcount();
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_next_scanline: true,
                ..Default::default()
            },
        );
        assert!(!dbg.is_debugger_open());
        run_until_paused(&mut dbg, &mut gba, 1);
        assert!(dbg.is_paused());
        assert_eq!(gba.bus().ppu.read_vcount(), before + 1);
        assert!(dbg.breakpoints().is_empty(), "run-to leaves the list alone");
    }

    #[test]
    fn run_to_next_frame_stops_when_the_frame_count_advances() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        let before = gba.bus().ppu.frame_count();
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_next_frame: true,
                ..Default::default()
            },
        );
        run_until_paused(&mut dbg, &mut gba, 3);
        assert!(dbg.is_paused());
        assert_eq!(gba.bus().ppu.frame_count(), before + 1);
    }

    /// A game whose timers never run, on its way to a Run to Timer that never lands.
    fn waiting_for_a_timer() -> (GbaDebuggerController, Gba) {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_timer: true,
                ..Default::default()
            },
        );
        for _ in 0..3 {
            dbg.run_frame(&mut gba, &mut |_| {});
            gba.clear_ready_to_render();
        }
        assert!(!dbg.is_debugger_open(), "still on its way");
        (dbg, gba)
    }

    #[test]
    fn step_into_during_a_run_to_stops_there_and_steps() {
        let (mut dbg, mut gba) = waiting_for_a_timer();
        let before = gba.cpu().cycles;
        dbg.step_into(&mut gba);
        assert!(
            dbg.is_debugger_open() && dbg.is_paused(),
            "the step took over"
        );
        assert!(gba.cpu().cycles > before, "and ran an instruction");
        assert!(!dbg.is_armed(), "the run to Timer is dropped");
    }

    #[test]
    fn step_over_during_a_run_to_takes_over() {
        let (mut dbg, mut gba) = waiting_for_a_timer();
        dbg.step_over(&mut gba);
        assert!(dbg.is_debugger_open(), "a loop is no call: it steps into");
        assert!(!dbg.is_armed(), "the run to Timer is dropped");
    }

    #[test]
    fn a_run_to_during_a_run_to_replaces_it() {
        let (mut dbg, mut gba) = waiting_for_a_timer();
        let before = gba.bus().ppu.frame_count();
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_next_frame: true,
                ..Default::default()
            },
        );
        assert!(!dbg.is_debugger_open(), "the new run-to is on its way");
        run_until_paused(&mut dbg, &mut gba, 3);
        assert!(dbg.is_paused());
        assert_eq!(gba.bus().ppu.frame_count(), before + 1);
    }

    #[test]
    fn continue_during_a_run_to_runs_freely() {
        let (mut dbg, mut gba) = waiting_for_a_timer();
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                continue_run: true,
                ..Default::default()
            },
        );
        assert!(!dbg.is_debugger_open());
        assert!(!dbg.is_armed(), "nothing is left to stop the game");
    }

    #[test]
    fn a_step_while_the_game_runs_freely_does_nothing() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.step_into(&mut gba);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                run_to_next_frame: true,
                ..Default::default()
            },
        );
        assert!(!dbg.is_debugger_open());
        assert!(!dbg.is_armed());
    }

    fn run_to_interrupt_stops_before_dispatch(
        action: GbaDebuggerUiAction,
        setup: fn(&mut Gba),
        bit: u16,
    ) {
        let mut gba = gba_running_thumb(&[LOOP]);
        setup(&mut gba);
        enable_irq(&mut gba, bit);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.apply_ui_action(&mut gba, action);
        run_until_paused(&mut dbg, &mut gba, 3);
        assert!(dbg.is_paused());
        assert_eq!(pc(&gba), CODE, "stopped in the game, before the IRQ vector");
        assert_ne!(gba.bus().ic.if_flags & bit, 0);
    }

    #[test]
    fn run_to_vblank_stops_where_the_vblank_irq_is_about_to_be_taken() {
        use crate::gba::cpu::Bus;
        run_to_interrupt_stops_before_dispatch(
            GbaDebuggerUiAction {
                run_to_vblank: true,
                ..Default::default()
            },
            |gba| gba.bus_mut().write16(0x0400_0004, 1 << 3),
            1 << 0,
        );
    }

    #[test]
    fn run_to_hblank_stops_where_the_hblank_irq_is_about_to_be_taken() {
        use crate::gba::cpu::Bus;
        run_to_interrupt_stops_before_dispatch(
            GbaDebuggerUiAction {
                run_to_hblank: true,
                ..Default::default()
            },
            |gba| gba.bus_mut().write16(0x0400_0004, 1 << 4),
            1 << 1,
        );
    }

    #[test]
    fn run_to_timer_stops_where_a_timer_irq_is_about_to_be_taken() {
        use crate::gba::cpu::Bus;
        run_to_interrupt_stops_before_dispatch(
            GbaDebuggerUiAction {
                run_to_timer: true,
                ..Default::default()
            },
            |gba| {
                gba.bus_mut().write16(0x0400_0104, 0xFF00);
                gba.bus_mut().write16(0x0400_0106, 0x00C0); // timer 1: enable + IRQ
            },
            1 << 4,
        );
    }

    /// Ask for `action` on a game that enables no interrupt (IE=0, DISPSTAT and timer IRQ bits
    /// off) and run on until it stops.
    fn run_to_with_nothing_enabled(action: GbaDebuggerUiAction, setup: fn(&mut Gba)) -> Gba {
        let mut gba = gba_running_thumb(&[LOOP]);
        setup(&mut gba);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        dbg.apply_ui_action(&mut gba, action);
        run_until_paused(&mut dbg, &mut gba, 3);
        assert!(dbg.is_paused(), "the run-to stopped");
        assert_eq!(gba.bus().ic.ie, 0);
        assert_eq!(gba.bus().ic.if_flags, 0, "nothing was requested of the CPU");
        gba
    }

    #[test]
    fn run_to_vblank_stops_at_the_next_vblank_when_the_game_has_not_enabled_it() {
        let gba = run_to_with_nothing_enabled(
            GbaDebuggerUiAction {
                run_to_vblank: true,
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(gba.bus().ppu.read_vcount(), 160, "stopped as VBlank began");
    }

    #[test]
    fn run_to_hblank_stops_at_the_next_hblank_when_the_game_has_not_enabled_it() {
        use crate::gba::cpu::Bus;
        let mut gba = run_to_with_nothing_enabled(
            GbaDebuggerUiAction {
                run_to_hblank: true,
                ..Default::default()
            },
            |_| {},
        );
        assert_ne!(gba.bus_mut().read16(0x0400_0004) & 0x02, 0, "in HBlank");
    }

    #[test]
    fn run_to_timer_stops_at_the_next_overflow_when_the_game_has_not_enabled_it() {
        use crate::gba::cpu::Bus;
        let mut gba = run_to_with_nothing_enabled(
            GbaDebuggerUiAction {
                run_to_timer: true,
                ..Default::default()
            },
            |gba| {
                gba.bus_mut().write16(0x0400_0104, 0xF000);
                gba.bus_mut().write16(0x0400_0106, 0x0080); // timer 1: enable, no IRQ
            },
        );
        let counter = gba.bus_mut().read16(0x0400_0104);
        assert!(
            (0xF000..0xF080).contains(&counter),
            "stopped just after the reload, counter {counter:04X}"
        );
    }

    #[test]
    fn ui_actions_add_toggle_and_remove_breakpoints() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(true);
        let add = |kind| GbaDebuggerUiAction {
            add_breakpoint: Some(kind),
            ..Default::default()
        };
        dbg.apply_ui_action(&mut gba, add(BreakpointKind::Pc(0x0800_0124)));
        dbg.apply_ui_action(&mut gba, add(BreakpointKind::WriteAddress(0x0300_0000)));
        assert_eq!(dbg.breakpoints().len(), 2);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                disable_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert!(!dbg.breakpoints().iter().next().unwrap().enabled);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
                enable_breakpoint: Some(0),
                ..Default::default()
            },
        );
        assert!(dbg.breakpoints().iter().next().unwrap().enabled);
        dbg.apply_ui_action(
            &mut gba,
            GbaDebuggerUiAction {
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
        let rom_path = dir.path().join("game.gba");
        let rom = crate::gba::debugging::test_support::minimal_rom();
        let watches = vec![Watch {
            address: 0x0300_0000,
            size: WatchSize::Word,
        }];

        let mut gba = gba_running_thumb(&[LOOP]);
        gba.load_rom(&rom, rom_path.to_str().unwrap()).unwrap();
        let mut dbg = GbaDebuggerController::new(false);
        dbg.breakpoints_mut().add(BreakpointKind::Pc(0x0800_0124));
        dbg.save_debug_state(&gba, &watches);
        assert!(dir.path().join("game.debug").exists());

        let mut reopened = GbaDebuggerController::new(false);
        assert_eq!(reopened.load_debug_state(&gba), watches);
        assert_eq!(reopened.breakpoints(), dbg.breakpoints());
    }

    #[test]
    fn closed_debugger_with_nothing_armed_runs_a_whole_frame() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.run_frame(&mut gba, &mut |_| {});
        assert!(gba.is_ready_to_render());
        assert!(!dbg.is_paused());
    }
}
