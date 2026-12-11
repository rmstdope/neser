//! Game Boy debugger controller.
//!
//! Manages debugger state: breakpoints, stepping, pause/continue flags, and view state.
//! Handles the run-frame loop with breakpoint evaluation.

use super::snapshot::GbDebuggerViewState;
use crate::gb::bus::GbBus;
use crate::gb::console::{CpuTraceLine, Gb};
use crate::platform::debugging::breakpoints::{
    BreakpointKind, BreakpointList, EvalContext, GbInterruptKind,
};
use crate::platform::debugging::controller::DebuggerControllerCore;
use crate::platform::debugging::run_to::{RunTo, RunToTarget};
use crate::platform::emulator::run_steps_until;

// Opcodes for CALL and RST instructions (for step-over)
const CALL_OPCODE: u8 = 0xCD; // CALL n16
const CALL_NZ_OPCODE: u8 = 0xC4; // CALL NZ,n16
const CALL_Z_OPCODE: u8 = 0xCC; // CALL Z,n16
const CALL_NC_OPCODE: u8 = 0xD4; // CALL NC,n16
const CALL_C_OPCODE: u8 = 0xDC; // CALL C,n16
const RST_00_OPCODE: u8 = 0xC7;
const RST_08_OPCODE: u8 = 0xCF;
const RST_10_OPCODE: u8 = 0xD7;
const RST_18_OPCODE: u8 = 0xDF;
const RST_20_OPCODE: u8 = 0xE7;
const RST_28_OPCODE: u8 = 0xEF;
const RST_30_OPCODE: u8 = 0xF7;
const RST_38_OPCODE: u8 = 0xFF;
const DEFAULT_FRAME_BUDGET_M_CYCLES: u64 = 35_112;

/// One thing a debugger front end asks of the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GbDebuggerCommand {
    /// Pause the game and open the debugger.
    Open,
    /// Close the debugger and let the game run on.
    Continue,
    /// Run one instruction.
    StepInto,
    /// Run one instruction, or a whole CALL/RST until it returns.
    StepOver,
    /// Run until the next frame starts.
    RunToNextFrame,
    /// Run until the hardware next requests the interrupt, whatever IE and IME say.
    RunToInterrupt(GbInterruptKind),
}

/// What a Game Boy Run to waits for; armed through the platform's `RunTo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GbRunToTarget {
    /// Stop once the PPU's frame count reaches this value.
    Frame(u64),
    /// Stop once the hardware requests this interrupt (IE and IME aside), or where it is
    /// already pending and about to be taken.
    Interrupt(GbInterruptKind),
}

/// What the controller reads off the core for a Run to to judge; read only while one is armed.
struct GbRunToProbe {
    frame: u64,
    /// The interrupts requested since the last probe (drained by reading).
    requests: u8,
    ie: u8,
    if_reg: u8,
    ime: bool,
}

impl RunToTarget for GbRunToTarget {
    type Core = GbRunToProbe;

    fn has_happened(&self, probe: &mut GbRunToProbe) -> bool {
        match *self {
            Self::Frame(target) => probe.frame >= target,
            // Pan Docs (Interrupts): IF is set when the condition occurs, so a game that never
            // enables VBlank still has one.
            Self::Interrupt(kind) => probe.requests & kind.bit_mask() != 0,
        }
    }

    fn about_to_happen(&self, probe: &GbRunToProbe) -> bool {
        match *self {
            Self::Interrupt(kind) => probe.ime && (probe.ie & probe.if_reg & kind.bit_mask()) != 0,
            Self::Frame(_) => false,
        }
    }
}

/// Central debugger state for Game Boy.
pub struct GbDebuggerController {
    /// Shared core debugger state (paused, breakpoints, temporary breakpoint, etc.)
    core: DebuggerControllerCore<GbInterruptKind>,
    view_state: GbDebuggerViewState,
    /// The Run to on its way, kept out of the user's breakpoint list.
    run_to: RunTo<GbRunToTarget>,
}

impl GbDebuggerController {
    /// Create a new controller with optional pre-loaded breakpoints.
    pub fn new(config_breakpoints: &[BreakpointKind], debugger_enabled: bool) -> Self {
        Self {
            core: DebuggerControllerCore::new(config_breakpoints, debugger_enabled),
            view_state: GbDebuggerViewState::default(),
            run_to: RunTo::default(),
        }
    }

    // ── State getters ──────────────────────────────────────────────────

    pub fn is_paused(&self) -> bool {
        self.core.is_paused()
    }

    pub fn is_debugger_open(&self) -> bool {
        self.core.is_debugger_open()
    }

    pub fn breakpoints(&self) -> &BreakpointList {
        self.core.breakpoints()
    }

    pub fn breakpoints_mut(&mut self) -> &mut BreakpointList {
        self.core.breakpoints_mut()
    }

    pub fn view_state_mut(&mut self) -> &mut GbDebuggerViewState {
        &mut self.view_state
    }

    /// Whether anything can stop a running game: a switched-on breakpoint, or the hidden one a
    /// step over or run-to left. Without one, the game may run unchecked. A breakpoint is switched
    /// on only while the game is held, and Continue then sets where cycle and frame breakpoints
    /// count from, so the unchecked frames before it lose nothing.
    pub fn has_armed_breakpoints(&self) -> bool {
        self.core.breakpoints().iter().any(|bp| bp.enabled)
            || self.core.temporary_breakpoint.is_some()
            || self.run_to.is_armed()
    }

    // ── Debugger open/close ────────────────────────────────────────────

    /// Open the debugger and pause emulation.
    pub fn enter_debugger<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        // Clear any leftover temporary breakpoints from previous run-to operations
        self.clear_temporary_breakpoint();
        // Remove run_to breakpoint if it was hit
        self.run_to.clear();
        gb.set_cpu_trace_enabled(true);
        self.core.paused = true;
        self.core.debugger_open = true;
    }

    /// Forget the stop a step over or run-to still on its way has left, so the game runs freely.
    fn drop_pending_stops(&mut self) {
        self.clear_temporary_breakpoint();
        self.run_to.clear();
    }

    /// Whether a step over or run-to is on its way: the game runs, and the stop it heads for is
    /// armed.
    fn heading_for_stop(&self) -> bool {
        !self.core.paused && (self.core.temporary_breakpoint.is_some() || self.run_to.is_armed())
    }

    /// A step or run-to asked for while a step over or run-to is on its way takes over: the game
    /// stops where it is, dropping the stop it was heading for, and the new command starts there.
    fn take_over<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        if self.heading_for_stop() {
            self.enter_debugger(gb);
        }
    }

    /// Close the debugger and resume emulation.
    pub fn continue_from_debugger<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        self.prepare_to_run_on(gb);
        gb.set_cpu_trace_enabled(false);
        self.core.paused = false;
        self.core.debugger_open = false;
    }

    /// Lets the game leave where it stopped: a breakpoint on this very instruction does not stop
    /// it again, and cycle and frame breakpoints count from here.
    fn prepare_to_run_on<B: GbBus>(&mut self, gb: &Gb<B>) {
        if self
            .core
            .breakpoints()
            .has_enabled_pc_breakpoint_at(gb.cpu.regs.pc)
        {
            self.core.breakpoint_ignore_once_at_pc = Some(gb.cpu.regs.pc);
        }
        self.core.last_post_instruction_cycles = gb.cpu.cycles();
        self.core.last_post_instruction_frame = gb.cpu.bus.ppu().frame_count();
    }

    /// Toggle the debugger: open+pause if closed, continue if open.
    pub fn toggle_debugger<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        if self.core.debugger_open {
            self.continue_from_debugger(gb);
        } else {
            self.enter_debugger(gb);
        }
    }

    /// Carry out `command`. A run-to lets the game run on until it stops there; Continue lets it
    /// run on freely, dropping a step over's or run-to's stop still on its way.
    pub fn apply_command<B: GbBus>(&mut self, gb: &mut Gb<B>, command: GbDebuggerCommand) {
        match command {
            GbDebuggerCommand::Open => self.enter_debugger(gb),
            GbDebuggerCommand::Continue => {
                self.drop_pending_stops();
                self.continue_from_debugger(gb);
            }
            GbDebuggerCommand::StepInto => self.step_into(gb),
            GbDebuggerCommand::StepOver => self.step_over(gb),
            GbDebuggerCommand::RunToNextFrame => {
                self.take_over(gb);
                if self.core.paused {
                    self.run_to_next_frame(gb);
                    self.continue_from_debugger(gb);
                }
            }
            GbDebuggerCommand::RunToInterrupt(kind) => {
                self.take_over(gb);
                if self.core.paused {
                    self.run_to_interrupt(gb, kind);
                    self.continue_from_debugger(gb);
                }
            }
        }
    }

    // ── Stepping ───────────────────────────────────────────────────────

    /// Execute one instruction and re-enter the debugger.
    pub fn step_into<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        self.take_over(gb);
        if self.core.paused {
            self.core.paused = false;
            self.run_one_instruction(gb);
            self.core.paused = true;
        }
    }

    /// Step over CALL/RST instructions (break at return address).
    pub fn step_over<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        self.take_over(gb);
        if !self.core.paused {
            return;
        }

        let pc = gb.cpu.regs.pc;
        let opcode = gb.read_for_debugger(pc);

        // Check if it's a CALL or RST instruction
        let is_call_or_rst = matches!(
            opcode,
            CALL_OPCODE
                | CALL_NZ_OPCODE
                | CALL_Z_OPCODE
                | CALL_NC_OPCODE
                | CALL_C_OPCODE
                | RST_00_OPCODE
                | RST_08_OPCODE
                | RST_10_OPCODE
                | RST_18_OPCODE
                | RST_20_OPCODE
                | RST_28_OPCODE
                | RST_30_OPCODE
                | RST_38_OPCODE
        );

        if is_call_or_rst {
            // Calculate return address (CALL is 3 bytes, RST is 1 byte)
            let return_addr = if opcode == CALL_OPCODE
                || opcode == CALL_NZ_OPCODE
                || opcode == CALL_Z_OPCODE
                || opcode == CALL_NC_OPCODE
                || opcode == CALL_C_OPCODE
            {
                pc.wrapping_add(3)
            } else {
                pc.wrapping_add(1)
            };

            self.set_temporary_breakpoint(return_addr);
            self.prepare_to_run_on(gb);
            self.core.paused = false;
            self.core.debugger_open = false;
        } else {
            // Not a call - just step into
            self.step_into(gb);
        }
    }

    /// Run until next frame boundary.
    pub fn run_to_next_frame<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        if !self.core.paused {
            return;
        }

        let target_frame = gb.cpu.bus.ppu().frame_count() + 1;
        self.run_to.arm(GbRunToTarget::Frame(target_frame));
    }

    /// Run until next scanline.
    /// Run to next scanline (not yet implemented).
    ///
    /// Scanline stepping is not yet implemented for the Game Boy debugger.
    /// This method intentionally leaves the debugger paused rather than
    /// approximating with a frame breakpoint, which would be misleading.
    /// True scanline stepping support requires scanline polling with a
    /// max-steps guard or a dedicated breakpoint type.
    pub fn run_to_next_scanline<B: GbBus>(&mut self, _gb: &mut Gb<B>) {
        // Intentionally left as a no-op until true scanline stepping support
        // is implemented. Approximating with run_to_next_frame() would confuse
        // debugger users expecting single-scanline behavior.
    }

    /// Run until the hardware next requests `kind`, or until it is about to be taken if it is
    /// already pending. The request counts whatever IE and IME say: Pan Docs (Interrupts) has
    /// IF set when the condition occurs, so a game that never enables VBlank still has one.
    pub fn run_to_interrupt<B: GbBus>(&mut self, gb: &mut Gb<B>, kind: GbInterruptKind) {
        if !self.core.paused {
            return;
        }

        // Only a request made from here on stops the run.
        gb.cpu.bus.take_irq_requests();

        self.run_to.arm(GbRunToTarget::Interrupt(kind));
    }

    /// Apply UI actions from the debugger interface.
    #[cfg(feature = "native")]
    ///
    /// Handles step over, step into, continue, run-to commands, and breakpoint management.
    pub fn apply_ui_action<B: GbBus>(
        &mut self,
        gb: &mut Gb<B>,
        action: super::ui::GbDebuggerUiAction,
    ) {
        if action.continue_run
            || action.step_over
            || action.step_into
            || action.run_to_next_frame
            || action.run_to_vblank
            || action.run_to_stat
            || action.run_to_timer
        {
            self.take_over(gb);
        }
        if !self.core.debugger_open {
            return;
        }

        let mut should_continue = action.continue_run;

        if action.step_over {
            self.step_over(gb);
            should_continue = false; // step_over unpauses internally
        }

        if action.step_into {
            self.step_into(gb);
            should_continue = false; // step_into unpauses internally
        }

        if action.run_to_next_frame {
            self.run_to_next_frame(gb);
            should_continue = true; // will call continue_from_debugger
        }

        if action.run_to_next_scanline {
            self.run_to_next_scanline(gb);
            // Note: currently a no-op, leaves debugger paused
        }

        if action.run_to_vblank {
            self.run_to_interrupt(gb, GbInterruptKind::VBlank);
            should_continue = true; // will call continue_from_debugger
        }

        if action.run_to_stat {
            self.run_to_interrupt(gb, GbInterruptKind::Stat);
            should_continue = true; // will call continue_from_debugger
        }

        if action.run_to_timer {
            self.run_to_interrupt(gb, GbInterruptKind::Timer);
            should_continue = true; // will call continue_from_debugger
        }

        if should_continue {
            self.continue_from_debugger(gb);
        }

        if let Some(kind) = action.add_breakpoint {
            self.core.breakpoints_mut().add(kind);
        }
        if let Some(index) = action.remove_breakpoint {
            self.core.breakpoints_mut().remove(index);
        }
        if let Some(index) = action.enable_breakpoint {
            self.core.breakpoints_mut().enable(index);
        }
        if let Some(index) = action.disable_breakpoint {
            self.core.breakpoints_mut().disable(index);
        }
    }

    // ── Main execution loop ────────────────────────────────────────────

    /// Run the emulator until frame ready or debugger pause.
    ///
    /// audio_drain: callback to drain audio samples during execution.
    pub fn run_frame<B: GbBus, F>(&mut self, gb: &mut Gb<B>, audio_drain: &mut F)
    where
        F: FnMut(&mut Gb<B>),
    {
        self.run_frame_with_cycle_budget(gb, DEFAULT_FRAME_BUDGET_M_CYCLES, audio_drain);
    }

    /// Run the emulator until frame ready, debugger pause, or a frontend safety budget.
    ///
    /// The budget prevents native rendering from blocking forever before presenting
    /// a window if a ROM/hardware path fails to raise `frame_ready`.
    fn run_frame_with_cycle_budget<B: GbBus, F>(
        &mut self,
        gb: &mut Gb<B>,
        max_m_cycles: u64,
        audio_drain: &mut F,
    ) where
        F: FnMut(&mut Gb<B>),
    {
        if self.core.paused {
            return;
        }

        if !self.is_armed(gb) {
            // Nothing can stop the game: the frame in one call of the console's own loop, within
            // the same budget, its sound drained once (nr-99pa.7). The bookkeeping stepping keeps
            // per instruction is left where stepping would have left it, so a breakpoint set
            // later sees no cycle or frame crossed that was passed here.
            run_steps_until(gb, max_m_cycles, Gb::step, Gb::is_frame_ready);
            let cycles = gb.cpu.cycles();
            let frame = gb.cpu.bus.ppu().frame_count();
            self.core.update_post_instruction_state(cycles, frame);
            self.core.breakpoint_ignore_once_at_pc = None;
            gb.cpu.clear_last_write_addr();
            audio_drain(gb);
            return;
        }

        let start_cycles = gb.cycles();
        while !gb.is_frame_ready() {
            if gb.cycles().saturating_sub(start_cycles) >= max_m_cycles {
                return;
            }

            // Check pre-instruction breakpoints (PC, interrupt)
            if self.check_breakpoint_hit_pre_instruction(gb) {
                self.enter_debugger(gb);
                return;
            }

            // Execute one instruction
            self.run_one_instruction(gb);

            // Check post-instruction breakpoints (cycle, frame, write)
            if self.check_post_instruction_breakpoints(gb) {
                self.enter_debugger(gb);
                return;
            }

            // Drain audio
            audio_drain(gb);
        }
    }

    /// Whether anything can stop the game or must see every instruction, so frames run the
    /// checked path: an enabled breakpoint, a step over or run-to's temporary one, a Run to, or
    /// the CPU trace.
    fn is_armed<B: GbBus>(&self, gb: &Gb<B>) -> bool {
        self.core.breakpoints().iter().any(|bp| bp.enabled)
            || self.core.temporary_breakpoint.is_some()
            || self.run_to.is_armed()
            || gb.cpu_trace_enabled()
    }

    // ── Internal helpers ───────────────────────────────────────────────

    fn run_one_instruction<B: GbBus>(&mut self, gb: &mut Gb<B>) {
        // Capture trace before execution
        if gb.cpu_trace_enabled() {
            let pc = gb.cpu.regs.pc;
            let opcode = gb.read_for_debugger(pc);

            // Determine instruction length
            let len = if opcode == 0xCB {
                2
            } else {
                crate::gb::cpu::opcode::lookup(opcode).bytes() as usize
            };

            let mut bytes = Vec::with_capacity(len);
            for i in 0..len {
                bytes.push(gb.read_for_debugger(pc.wrapping_add(i as u16)));
            }

            let actual_op = if opcode == 0xCB {
                bytes.get(1).copied().unwrap_or(0)
            } else {
                opcode
            };
            let text = crate::gb::debugging::disasm::format_instruction(actual_op, pc, &bytes);

            gb.push_cpu_trace_line(CpuTraceLine {
                addr: pc,
                bytes,
                text,
            });
        }

        // Execute instruction
        gb.step();

        // Clear last write address after checking post-instruction breakpoints
        // (We need it for write-address breakpoint evaluation)
    }

    fn check_breakpoint_hit_pre_instruction<B: GbBus>(&mut self, gb: &Gb<B>) -> bool {
        let pc = gb.cpu.regs.pc;

        // Skip if we're ignoring this PC once
        if self.core.breakpoint_ignore_once_at_pc == Some(pc) {
            self.core.breakpoint_ignore_once_at_pc = None;
            return false;
        }

        // Build eval context for pre-instruction checks (PC, interrupt)
        let ie = gb.read_for_debugger(0xFFFF);
        let if_reg = gb.read_for_debugger(0xFF0F);
        let ime = gb.cpu.ime;

        let ctx = EvalContext {
            pc,
            prev_cpu_cycles: gb.cpu.cycles(),
            cpu_cycles: gb.cpu.cycles(),
            prev_frame: gb.cpu.bus.ppu().frame_count(),
            frame: gb.cpu.bus.ppu().frame_count(),
            write_addr: None,
            gb_ie: Some(ie),
            gb_if: Some(if_reg),
            gb_ime: Some(ime),
        };

        // Check temporary breakpoint first
        if let Some(ref mut tb) = self.core.temporary_breakpoint {
            // Check if we've exited the required interrupt
            if let Some(required) = tb.required_interrupt {
                let pending = (ie & if_reg & required.bit_mask()) != 0;
                if !pending && !tb.has_exited_required_interrupt {
                    tb.has_exited_required_interrupt = true;
                }
            }

            // Check if temporary breakpoint is hit
            if tb.pc == pc {
                let should_trigger = if let Some(required) = tb.required_interrupt {
                    tb.has_exited_required_interrupt
                        && (ie & if_reg & required.bit_mask()) != 0
                        && ime
                } else {
                    true
                };

                if should_trigger {
                    self.clear_temporary_breakpoint();
                    return true;
                }
            }

            // If ignoring other breakpoints, skip regular evaluation
            if tb.ignore_other_breakpoints {
                return false;
            }
        }

        // Check regular breakpoints
        self.core
            .breakpoints()
            .iter()
            .any(|bp| bp.enabled && bp.is_hit(&ctx))
            || (self.run_to.is_armed() && self.run_to.is_about_to_happen(&Self::run_to_probe(gb)))
    }

    fn check_post_instruction_breakpoints<B: GbBus>(&mut self, gb: &mut Gb<B>) -> bool {
        let cycles = gb.cpu.cycles();
        let frame = gb.cpu.bus.ppu().frame_count();
        let write_addr = gb.cpu.last_cpu_write_addr();

        // Skip temporary breakpoint interference
        if let Some(ref tb) = self.core.temporary_breakpoint
            && tb.ignore_other_breakpoints
        {
            self.core.last_post_instruction_cycles = cycles;
            self.core.last_post_instruction_frame = frame;
            return false;
        }

        let ctx = EvalContext {
            pc: gb.cpu.regs.pc,
            prev_cpu_cycles: self.core.last_post_instruction_cycles,
            cpu_cycles: cycles,
            prev_frame: self.core.last_post_instruction_frame,
            frame,
            write_addr,
            gb_ie: None,
            gb_if: None,
            gb_ime: None,
        };

        self.core.last_post_instruction_cycles = cycles;
        self.core.last_post_instruction_frame = frame;

        let hit = self
            .core
            .breakpoints()
            .iter()
            .any(|bp| bp.enabled && bp.is_hit(&ctx));

        // Clear last_write_addr after evaluating post-instruction breakpoints
        // to enforce strict "this instruction only" semantics for write-address
        // breakpoints. Even though the CPU clears at instruction boundary,
        // this extra clear ensures the debugger doesn't hold stale write info.
        gb.cpu.clear_last_write_addr();

        hit || self.run_to_has_happened(gb)
    }

    /// What a Run to judges, read off the core. The interrupt requests are drained only by the
    /// post-instruction check, so the pre-instruction one cannot swallow a request.
    fn run_to_probe<B: GbBus>(gb: &Gb<B>) -> GbRunToProbe {
        GbRunToProbe {
            frame: gb.cpu.bus.ppu().frame_count(),
            requests: 0,
            ie: gb.read_for_debugger(0xFFFF),
            if_reg: gb.read_for_debugger(0xFF0F),
            ime: gb.cpu.ime,
        }
    }

    /// Whether the armed Run to's target happened during the instruction just run.
    fn run_to_has_happened<B: GbBus>(&mut self, gb: &mut Gb<B>) -> bool {
        if !self.run_to.is_armed() {
            return false;
        }
        let mut probe = Self::run_to_probe(gb);
        probe.requests = gb.cpu.bus.take_irq_requests();
        self.run_to.has_happened(&mut probe)
    }

    // ── Temporary breakpoint management ────────────────────────────────

    fn clear_temporary_breakpoint(&mut self) {
        if let Some(tb) = self.core.temporary_breakpoint.take() {
            if tb.already_present {
                // Restore original enabled state
                if !tb.was_enabled_before {
                    self.core
                        .breakpoints_mut()
                        .set_pc_breakpoint_enabled(tb.pc, false);
                }
            } else {
                self.remove_pc_breakpoint(tb.pc);
            }
        }
    }

    fn set_temporary_breakpoint(&mut self, pc: u16) {
        use crate::platform::debugging::controller::TemporaryBreakpoint;
        self.clear_temporary_breakpoint();

        let already_present = self.core.breakpoints().has_pc_breakpoint_at(pc);
        let was_enabled_before = if already_present {
            self.core
                .breakpoints_mut()
                .force_enable_pc_breakpoint_at(pc)
                .unwrap_or(false)
        } else {
            self.add_pc_breakpoint(pc);
            true
        };

        self.core.temporary_breakpoint = Some(TemporaryBreakpoint::new(
            pc,
            already_present,
            was_enabled_before,
        ));
    }

    fn add_pc_breakpoint(&mut self, addr: u16) {
        self.core.breakpoints_mut().add(BreakpointKind::Pc(addr));
    }

    fn remove_pc_breakpoint(&mut self, addr: u16) {
        if let Some(idx) = self
            .core
            .breakpoints()
            .iter()
            .position(|b| b.kind == BreakpointKind::Pc(addr))
        {
            self.core.breakpoints_mut().remove(idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gb::bus::{DmgBus, GbBus};
    use crate::gb::cartridge::load_cartridge;
    use crate::gb::console::Gb;
    use crate::gb::model::DmgModel;
    use crate::gb::ppu::Ppu;

    // ── Test helpers ───────────────────────────────────────────────────

    fn minimal_cart_with_nop_loop() -> Box<dyn crate::gb::cartridge::GbCartridge> {
        let mut rom = vec![0u8; 0x8000];
        // Write NOP loop at $0000: NOP; JP $0000
        rom[0x0000] = 0x00; // NOP
        rom[0x0001] = 0xC3; // JP $0000
        rom[0x0002] = 0x00; // low byte
        rom[0x0003] = 0x00; // high byte
        // Cartridge header
        rom[0x0147] = 0x00; // ROM only
        rom[0x0148] = 0x00; // 32 KB
        rom[0x0149] = 0x00; // no RAM
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        load_cartridge(&rom).expect("valid ROM")
    }

    fn default_controller() -> GbDebuggerController {
        GbDebuggerController::new(&[], false)
    }

    fn gb_with_nop_loop() -> Gb<DmgBus> {
        let bus = DmgBus::new(minimal_cart_with_nop_loop(), DmgModel::DmgB);
        let mut gb = Gb::new(bus);

        // Disable boot ROM so we can execute code from $0000
        gb.cpu.bus.write(0xFF50, 0x01);
        gb.cpu.regs.pc = 0x0000;
        gb
    }

    struct NoFrameBus {
        ppu: Ppu,
    }

    impl GbBus for NoFrameBus {
        fn read(&mut self, _addr: u16) -> u8 {
            0x00
        }

        fn write(&mut self, _addr: u16, _val: u8) {}

        fn ppu(&self) -> &Ppu {
            &self.ppu
        }

        fn read_for_debugger(&self, _addr: u16) -> u8 {
            0x00
        }
    }

    fn gb_without_frame_ready() -> Gb<NoFrameBus> {
        Gb::new(NoFrameBus { ppu: Ppu::new() })
    }

    // ── State management tests ─────────────────────────────────────────

    #[test]
    fn test_new_controller_is_not_paused_and_debugger_closed() {
        let ctrl = default_controller();
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_debugger_open());
    }

    #[test]
    fn test_new_controller_with_debugger_enabled() {
        let ctrl = GbDebuggerController::new(&[], true);
        assert!(ctrl.is_paused());
        assert!(ctrl.is_debugger_open());
    }

    #[test]
    fn test_new_controller_with_config_breakpoints() {
        let ctrl = GbDebuggerController::new(
            &[BreakpointKind::Pc(0xC000), BreakpointKind::Cycle(1000)],
            false,
        );
        assert_eq!(ctrl.breakpoints().len(), 2);
    }

    #[test]
    fn test_enter_debugger_sets_paused_and_open() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();
        ctrl.enter_debugger(&mut gb);
        assert!(ctrl.is_paused());
        assert!(ctrl.is_debugger_open());
    }

    #[test]
    fn test_continue_from_debugger_clears_paused_and_open() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);
        ctrl.continue_from_debugger(&mut gb);

        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_debugger_open());
    }

    #[test]
    fn test_toggle_debugger_opens_when_closed() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.toggle_debugger(&mut gb);
        assert!(ctrl.is_paused());
        assert!(ctrl.is_debugger_open());
    }

    #[test]
    fn test_toggle_debugger_closes_when_open() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);
        ctrl.toggle_debugger(&mut gb);

        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_debugger_open());
    }

    // ── Stepping tests ─────────────────────────────────────────────────

    #[test]
    fn test_step_into_executes_one_instruction() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);
        let initial_pc = gb.cpu.regs.pc;

        ctrl.step_into(&mut gb);

        // NOP should advance PC by 1
        assert_eq!(gb.cpu.regs.pc, initial_pc.wrapping_add(1));
        assert!(ctrl.is_paused());
    }

    #[test]
    fn test_step_over_on_nop_behaves_like_step_into() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);
        let initial_pc = gb.cpu.regs.pc;

        ctrl.step_over(&mut gb);

        // NOP is not a CALL/RST, should just step
        assert_eq!(gb.cpu.regs.pc, initial_pc.wrapping_add(1));
        assert!(ctrl.is_paused());
    }

    // ── Breakpoint tests ───────────────────────────────────────────────

    #[test]
    fn test_pc_breakpoint_pauses_execution() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        // Add breakpoint at PC+1
        ctrl.breakpoints_mut().add(BreakpointKind::Pc(0x0001));

        let mut audio_drain = |_: &mut Gb<DmgBus>| {};

        // Run should stop at breakpoint
        ctrl.run_frame(&mut gb, &mut audio_drain);

        assert_eq!(gb.cpu.regs.pc, 0x0001);
        assert!(ctrl.is_paused());
        assert!(
            ctrl.is_debugger_open(),
            "Debugger should open when breakpoint is hit"
        );
    }

    #[test]
    fn an_unarmed_frame_runs_in_one_call_and_drains_its_sound_once() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();
        let mut drains = 0;
        ctrl.run_frame(&mut gb, &mut |_: &mut Gb<DmgBus>| drains += 1);
        // The fixture's LCD is off: its frame ends at the frontend's budget.
        assert!(
            gb.cycles() >= DEFAULT_FRAME_BUDGET_M_CYCLES,
            "the frame ran"
        );
        assert_eq!(drains, 1);
    }

    #[test]
    fn an_armed_frame_drains_its_sound_after_every_instruction() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();
        // Never reached: it only arms the checked path.
        ctrl.breakpoints_mut().add(BreakpointKind::Pc(0x7000));
        let mut drains = 0;
        ctrl.run_frame(&mut gb, &mut |_: &mut Gb<DmgBus>| drains += 1);
        assert!(
            gb.cycles() >= DEFAULT_FRAME_BUDGET_M_CYCLES,
            "the frame ran"
        );
        assert!(drains > 1_000, "{drains} drains");
    }

    /// A cycle long passed in frames run unarmed is not crossed again when a breakpoint on it
    /// is set: the fast frame leaves the controller where stepping would have.
    #[test]
    fn a_cycle_breakpoint_set_after_a_fast_frame_on_a_passed_cycle_does_not_fire() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();
        for _ in 0..2 {
            ctrl.run_frame(&mut gb, &mut |_: &mut Gb<DmgBus>| {});
            gb.clear_frame_ready();
        }
        ctrl.breakpoints_mut().add(BreakpointKind::Cycle(1_000));
        ctrl.run_frame(&mut gb, &mut |_: &mut Gb<DmgBus>| {});
        assert!(!ctrl.is_paused(), "cycle 1000 was passed two frames ago");
    }

    #[test]
    fn an_unarmed_frame_still_stops_at_the_frame_budget() {
        let mut ctrl = default_controller();
        let mut gb = gb_without_frame_ready();
        let mut drains = 0;
        ctrl.run_frame_with_cycle_budget(&mut gb, 8, &mut |_: &mut Gb<NoFrameBus>| drains += 1);
        assert!((8..20).contains(&gb.cycles()), "{} cycles", gb.cycles());
        assert_eq!(drains, 1);
    }

    #[test]
    fn test_run_frame_returns_when_frame_budget_is_exhausted() {
        let mut ctrl = default_controller();
        let mut gb = gb_without_frame_ready();
        let mut audio_drain = |_: &mut Gb<NoFrameBus>| {};

        ctrl.run_frame_with_cycle_budget(&mut gb, 8, &mut audio_drain);

        assert!(
            gb.cycles() >= 8,
            "run_frame should execute until the safety budget is reached"
        );
        assert!(
            !ctrl.is_paused(),
            "exhausting the safety budget should not enter the debugger"
        );
        assert!(
            !gb.is_frame_ready(),
            "test bus intentionally never produces a complete frame"
        );
    }

    #[test]
    fn test_breakpoint_ignore_once_on_continue() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        // Set PC to where we have a breakpoint
        gb.cpu.regs.pc = 0x0001;
        ctrl.breakpoints_mut().add(BreakpointKind::Pc(0x0001));

        ctrl.enter_debugger(&mut gb);
        ctrl.continue_from_debugger(&mut gb);

        // Should set ignore flag so we don't immediately re-trigger
        assert!(ctrl.core.breakpoint_ignore_once_at_pc.is_some());
    }

    #[test]
    fn test_step_over_on_call_sets_temporary_breakpoint() {
        let mut ctrl = default_controller();

        // Create ROM with CALL instruction
        let mut rom = vec![0u8; 0x8000];
        rom[0x0000] = 0xCD; // CALL n16
        rom[0x0001] = 0x10; // target low
        rom[0x0002] = 0xC0; // target high -> CALL $C010
        rom[0x0010] = 0xC9; // RET at target
        // Cartridge header
        rom[0x0147] = 0x00;
        rom[0x0148] = 0x00;
        rom[0x0149] = 0x00;
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;

        let cart = load_cartridge(&rom).expect("valid ROM");
        let bus = DmgBus::new(cart, DmgModel::DmgB);
        let mut gb = Gb::new(bus);

        gb.cpu.bus.write(0xFF50, 0x01); // Disable boot ROM
        gb.cpu.regs.pc = 0x0000;

        ctrl.enter_debugger(&mut gb);
        ctrl.step_over(&mut gb);

        // Should have set temporary breakpoint at return address (PC + 3)
        assert!(ctrl.core.temporary_breakpoint.is_some());
        let temp_bp = ctrl.core.temporary_breakpoint.as_ref().unwrap();
        assert_eq!(temp_bp.pc, 0x0003);
        // Should unpause and close debugger UI to run until breakpoint
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_debugger_open());
    }

    #[test]
    fn test_step_over_on_rst_sets_temporary_breakpoint() {
        let mut ctrl = default_controller();

        // Create ROM with RST instruction
        let mut rom = vec![0u8; 0x8000];
        rom[0x0000] = 0xC7; // RST $00
        rom[0x0001] = 0x00; // next instruction
        // Cartridge header
        rom[0x0147] = 0x00;
        rom[0x0148] = 0x00;
        rom[0x0149] = 0x00;
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;

        let cart = load_cartridge(&rom).expect("valid ROM");
        let bus = DmgBus::new(cart, DmgModel::DmgB);
        let mut gb = Gb::new(bus);

        gb.cpu.bus.write(0xFF50, 0x01);
        gb.cpu.regs.pc = 0x0000;

        ctrl.enter_debugger(&mut gb);
        ctrl.step_over(&mut gb);

        // Should have set temporary breakpoint at return address (PC + 1)
        assert!(ctrl.core.temporary_breakpoint.is_some());
        let temp_bp = ctrl.core.temporary_breakpoint.as_ref().unwrap();
        assert_eq!(temp_bp.pc, 0x0001);
        // Should unpause and close debugger UI to run until breakpoint
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_debugger_open());
    }

    // ── UI Action tests ────────────────────────────────────────────────

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_run_to_next_scanline() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            run_to_next_scanline: true,
            ..Default::default()
        };

        ctrl.apply_ui_action(&mut gb, action);

        // Currently run_to_next_scanline is a no-op, so should stay paused
        assert!(ctrl.is_paused());
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_run_to_next_frame() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            run_to_next_frame: true,
            ..Default::default()
        };

        ctrl.apply_ui_action(&mut gb, action);

        // The run to is armed, and sits in no breakpoint list
        assert!(ctrl.has_armed_breakpoints(), "the run to is armed");
        assert!(ctrl.breakpoints().is_empty(), "not in the breakpoint list");
        assert!(!ctrl.is_paused(), "should be running");
        assert!(!ctrl.is_debugger_open(), "debugger should be closed");
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_run_to_vblank() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb);

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            run_to_vblank: true,
            ..Default::default()
        };

        ctrl.apply_ui_action(&mut gb, action);

        assert!(ctrl.has_armed_breakpoints(), "the run to is armed");
        assert!(ctrl.breakpoints().is_empty(), "not in the breakpoint list");
        assert!(!ctrl.is_paused(), "should be running");
        assert!(!ctrl.is_debugger_open(), "debugger should be closed");
    }

    /// The desktop's window while a run to Timer is on its way (the NOP loop never starts the timer).
    #[cfg(feature = "native")]
    fn waiting_for_a_timer() -> (GbDebuggerController, Gb<DmgBus>) {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();
        ctrl.enter_debugger(&mut gb);
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            run_to_timer: true,
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);
        ctrl.run_frame(&mut gb, &mut |_| {});
        assert!(!ctrl.is_debugger_open(), "still on its way");
        (ctrl, gb)
    }

    #[cfg(feature = "native")]
    #[test]
    fn continue_from_the_window_during_a_run_to_lets_the_game_run_freely() {
        let (mut ctrl, mut gb) = waiting_for_a_timer();
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            continue_run: true,
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);
        assert!(!ctrl.is_debugger_open());
        assert!(!ctrl.has_armed_breakpoints(), "the run to Timer is dropped");
    }

    #[cfg(feature = "native")]
    #[test]
    fn step_into_from_the_window_during_a_run_to_takes_over() {
        let (mut ctrl, mut gb) = waiting_for_a_timer();
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            step_into: true,
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);
        assert!(ctrl.is_debugger_open(), "stopped after one instruction");
        assert!(ctrl.breakpoints().is_empty(), "the run to Timer is dropped");
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_run_to_from_the_window_during_a_run_to_replaces_it() {
        let (mut ctrl, mut gb) = waiting_for_a_timer();
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            run_to_vblank: true,
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);
        assert!(!ctrl.is_debugger_open());
        assert!(ctrl.breakpoints().is_empty(), "not in the breakpoint list");
        assert_eq!(
            ctrl.run_to.target(),
            Some(GbRunToTarget::Interrupt(GbInterruptKind::VBlank))
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_add_breakpoint() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb); // Open debugger

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            add_breakpoint: Some(BreakpointKind::Pc(0xC000)),
            ..Default::default()
        };

        ctrl.apply_ui_action(&mut gb, action);

        // Should have added breakpoint
        assert_eq!(ctrl.breakpoints().len(), 1);
        assert!(
            ctrl.breakpoints()
                .iter()
                .any(|b| b.kind == BreakpointKind::Pc(0xC000))
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_remove_breakpoint() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb); // Open debugger

        // Add a breakpoint first
        ctrl.breakpoints_mut().add(BreakpointKind::Pc(0xC000));
        ctrl.breakpoints_mut().add(BreakpointKind::Cycle(1000));

        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            remove_breakpoint: Some(0),
            ..Default::default()
        };

        ctrl.apply_ui_action(&mut gb, action);

        // Should have removed first breakpoint
        assert_eq!(ctrl.breakpoints().len(), 1);
        assert!(
            ctrl.breakpoints()
                .iter()
                .any(|b| b.kind == BreakpointKind::Cycle(1000))
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn test_apply_ui_action_enable_disable_breakpoint() {
        let mut ctrl = default_controller();
        let mut gb = gb_with_nop_loop();

        ctrl.enter_debugger(&mut gb); // Open debugger

        // Add a breakpoint
        ctrl.breakpoints_mut().add(BreakpointKind::Pc(0xC000));
        assert!(ctrl.breakpoints().iter().next().unwrap().enabled);

        // Disable it
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            disable_breakpoint: Some(0),
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);

        // Should have disabled breakpoint
        assert!(!ctrl.breakpoints().iter().next().unwrap().enabled);

        // Enable it again
        let action = crate::gb::debugging::ui::GbDebuggerUiAction {
            enable_breakpoint: Some(0),
            ..Default::default()
        };
        ctrl.apply_ui_action(&mut gb, action);

        // Should be enabled again
        assert!(ctrl.breakpoints().iter().next().unwrap().enabled);
    }

    // ── PC advancement tests ───────────────────────────────────────────

    #[test]
    fn test_step_into_advances_pc_by_one_instruction() {
        let mut gb = gb_with_nop_loop();
        let mut ctrl = default_controller();
        ctrl.enter_debugger(&mut gb);

        // Set PC to 0x0000 (NOP instruction, 1 byte)
        gb.cpu.regs.pc = 0x0000;
        let pc_before = gb.cpu.regs.pc;

        // Step one instruction
        ctrl.step_into(&mut gb);

        // Should advance by exactly 1 byte (NOP is 1 byte)
        assert_eq!(
            gb.cpu.regs.pc,
            pc_before + 1,
            "step_into should execute exactly one NOP instruction"
        );
    }

    #[test]
    fn test_step_over_non_call_advances_pc_by_one_instruction() {
        let mut gb = gb_with_nop_loop();
        let mut ctrl = default_controller();
        ctrl.enter_debugger(&mut gb);

        // Set PC to 0x0000 (NOP instruction, 1 byte)
        gb.cpu.regs.pc = 0x0000;
        let pc_before = gb.cpu.regs.pc;

        // Step over (NOP is not a CALL, so should behave like step_into)
        ctrl.step_over(&mut gb);

        // Should advance by exactly 1 byte
        assert_eq!(
            gb.cpu.regs.pc,
            pc_before + 1,
            "step_over on NOP should execute exactly one instruction"
        );
    }

    // ── View state tests ───────────────────────────────────────────────

    #[test]
    fn test_view_state_is_accessible() {
        let mut ctrl = default_controller();
        let view_state = ctrl.view_state_mut();

        // Should be able to modify view state
        view_state.set_wram_hexdump_base(0xC100);
        assert_eq!(ctrl.view_state_mut().wram_hexdump_base(), Some(0xC100));
    }
}
