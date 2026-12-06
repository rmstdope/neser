//! The SNES debugger's view of the audio processor (nr-hhfy.5).
//!
//! Reading: the SPC700's registers and run state, the ports, the timers, and
//! memory, without side effects. Stopping: the debugger arms
//! [`SpcDebugHooks`], and the APU holds the SPC700 at the first instruction
//! boundary where one of them applies. A held SPC700 runs no cycles but keeps
//! its cycle budget, so once released it catches up with the master clock in
//! one go. The 65816 finishes the step it is in, and then the debugger
//! pauses the console.

use super::SnesApu;

/// Whether the SPC700 runs, or what halted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpcRunState {
    Running,
    /// Halted by SLEEP.
    Sleeping,
    /// Halted by STOP, until reset.
    Stopped,
}

/// One timer as the Registers panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpcTimerView {
    /// Its enable bit in CONTROL ($F1).
    pub enabled: bool,
    /// The up-counter that is compared with the target.
    pub counter: u8,
    /// The target ($FA-$FC); 0 means 256.
    pub target: u8,
}

/// The SPC700 and what surrounds it, read at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpcDebugView {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub psw: u8,
    pub state: SpcRunState,
    /// SPC700 cycles since power-on (a save state restarts the count).
    pub cycles: u64,
    /// The four bytes the 65816 last wrote to the ports ($2140-$2143).
    pub ports_in: [u8; 4],
    /// The four bytes the SPC700 last wrote to $F4-$F7.
    pub ports_out: [u8; 4],
    pub timers: [SpcTimerView; 3],
}

/// What the debugger wants the SPC700 stopped at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpcDebugHooks {
    /// Hold before an instruction at any of these addresses.
    pub pc_breakpoints: Vec<u16>,
    /// Hold after an instruction that wrote any of these addresses.
    pub write_breakpoints: Vec<u16>,
    /// Hold at the first boundary once the cycle count reaches any of these.
    pub cycle_breakpoints: Vec<u64>,
    /// Hold when the PC reaches this address: where a step over returns.
    pub step_over_target: Option<u16>,
    /// Hold after one instruction has run: a step into.
    pub step: bool,
    /// Record each instruction started, for the debugger's trace.
    pub trace: bool,
}

/// Why the SPC700 is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpcStop {
    Pc(u16),
    Write(u16),
    Cycle(u64),
    StepOver,
    Step,
}

/// The armed hooks and what they have seen.
#[derive(Debug, Clone, Default)]
pub(super) struct SpcDebug {
    hooks: SpcDebugHooks,
    held: Option<SpcStop>,
    /// The PC whose breakpoint the first boundary after a release skips.
    skip_pc_once: Option<u16>,
    /// An instruction started since the last release.
    started: bool,
    /// A Write breakpoint's address, written by the instruction in flight.
    pending_write: Option<u16>,
    /// The cycle count at the last boundary checked.
    last_boundary_cycles: u64,
    trace: Vec<(u16, [u8; 3])>,
}

impl SpcDebug {
    /// The SPC700 wrote `addr` in the cycle just run.
    pub(super) fn note_write(&mut self, addr: u16) {
        if self.hooks.write_breakpoints.contains(&addr) {
            self.pending_write = Some(addr);
        }
    }

    /// Judge the instruction boundary before `pc`, and say whether the SPC700
    /// is held there. This is the one rule for every stop, whichever path
    /// brought the SPC700 to the boundary.
    ///
    /// A write the finished instruction made is judged even when it halted the
    /// SPC700; a halted SPC700 reaches no boundary, so nothing else is. The
    /// release's skip is used up by the first boundary judged. A breakpoint is
    /// named ahead of a step over or a step ending on the same boundary.
    fn stop_here(&mut self, pc: u16, halted: bool, cycles: u64) -> bool {
        if self.held.is_some() {
            return true;
        }
        if let Some(addr) = self.pending_write.take() {
            self.held = Some(SpcStop::Write(addr));
            return true;
        }
        if halted {
            return false;
        }
        let skip_pc = self.skip_pc_once.take() == Some(pc);
        let last = std::mem::replace(&mut self.last_boundary_cycles, cycles);
        let hooks = &self.hooks;
        let crossed = hooks
            .cycle_breakpoints
            .iter()
            .find(|&&target| last < target && target <= cycles);
        self.held = if !skip_pc && hooks.pc_breakpoints.contains(&pc) {
            Some(SpcStop::Pc(pc))
        } else if let Some(&target) = crossed {
            Some(SpcStop::Cycle(target))
        } else if hooks.step_over_target == Some(pc) && self.started {
            Some(SpcStop::StepOver)
        } else if hooks.step && self.started {
            Some(SpcStop::Step)
        } else {
            None
        };
        self.held.is_some()
    }
}

impl SnesApu {
    /// Whether the armed hooks hold the SPC700 before its next cycle. At an
    /// instruction boundary this judges it and, when no stop applies, counts
    /// and traces the instruction about to start.
    pub(super) fn debug_holds_here(&mut self) -> bool {
        let in_flight = self.spc700.has_in_progress_op();
        let halted = self.spc700.is_halted();
        let pc = self.spc700.pc();
        let cycles = self.spc_cycles_executed;
        let wants_bytes = self.debug.as_ref().is_some_and(|d| d.hooks.trace);
        let bytes = if wants_bytes && !in_flight && !halted {
            [0, 1, 2].map(|i| self.peek_opcode_at(pc.wrapping_add(i)))
        } else {
            [0; 3]
        };
        let Some(debug) = self.debug.as_deref_mut() else {
            return false;
        };
        if debug.held.is_some() {
            return true;
        }
        if in_flight {
            return false;
        }
        if debug.stop_here(pc, halted, cycles) {
            return true;
        }
        if halted {
            return false;
        }
        debug.started = true;
        if debug.hooks.trace {
            debug.trace.push((pc, bytes));
        }
        false
    }

    /// Arm the SPC700's stops with `hooks`, or disarm them (`None`), which
    /// also releases a held SPC700. Re-arming keeps a hold and the trace.
    pub fn debug_arm(&mut self, hooks: Option<SpcDebugHooks>) {
        let Some(hooks) = hooks else {
            self.debug = None;
            return;
        };
        let cycles = self.spc_cycles_executed;
        let debug = self.debug.get_or_insert_with(|| {
            Box::new(SpcDebug {
                last_boundary_cycles: cycles,
                ..SpcDebug::default()
            })
        });
        if !hooks.trace {
            debug.trace.clear();
        }
        debug.hooks = hooks;
    }

    /// Where the SPC700 is held, if it is.
    pub fn debug_stop(&self) -> Option<SpcStop> {
        self.debug.as_ref().and_then(|d| d.held)
    }

    /// Release a held SPC700. A PC breakpoint at its PC is skipped once, as
    /// the 65816's is on Continue, so it leaves the instruction it stopped at
    /// (one a settle reached was judged then, see [`Self::debug_settle`]). A
    /// step counts afresh.
    pub fn debug_resume(&mut self) {
        let pc = self.spc700.pc();
        let cycles = self.spc_cycles_executed;
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.held = None;
            debug.skip_pc_once = Some(pc);
            debug.started = false;
            debug.last_boundary_cycles = cycles;
        }
    }

    /// The instructions started since the last call: address and three bytes.
    pub fn debug_take_trace(&mut self) -> Vec<(u16, [u8; 3])> {
        self.debug
            .as_deref_mut()
            .map(|d| std::mem::take(&mut d.trace))
            .unwrap_or_default()
    }

    /// Finish the instruction in flight now, ahead of the master clock; the
    /// SPC700 then waits for the clock to catch up. A pause for the 65816's
    /// reasons does this, so the SPC700 is always shown at a boundary.
    ///
    /// The boundary it reaches is judged as the tick loop judges one, so the
    /// pause reports a stop that applies there and a release leaves it once.
    /// No instruction is started, so the boundary is judged again by the tick
    /// loop: a release (which re-arms the skip) must come before the SPC700
    /// runs on, as the controller always does.
    pub fn debug_settle(&mut self) {
        while !self.spc_frozen && self.spc700.has_in_progress_op() {
            self.run_spc_cycle();
        }
        if self.spc700.has_in_progress_op() {
            return;
        }
        let pc = self.spc700.pc();
        let halted = self.spc700.is_halted();
        let cycles = self.spc_cycles_executed;
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.stop_here(pc, halted, cycles);
        }
    }

    pub fn debug_view(&self) -> SpcDebugView {
        let cpu = &self.spc700;
        let state = if !cpu.is_halted() {
            SpcRunState::Running
        } else if self.peek_opcode_at(cpu.pc().wrapping_sub(1)) == 0xFF {
            // Both halts leave the PC past their opcode; only STOP is `FF`.
            SpcRunState::Stopped
        } else {
            SpcRunState::Sleeping
        };
        SpcDebugView {
            a: cpu.a(),
            x: cpu.x(),
            y: cpu.y(),
            sp: cpu.sp(),
            pc: cpu.pc(),
            psw: cpu.psw(),
            state,
            cycles: self.spc_cycles_executed,
            ports_in: self.main_to_spc_latch,
            ports_out: self.spc_to_main_ports,
            timers: std::array::from_fn(|i| {
                let (enabled, counter, target) = self.timers.debug_view(i);
                SpcTimerView {
                    enabled,
                    counter,
                    target,
                }
            }),
        }
    }

    /// The byte the SPC700 would fetch at `addr`: the boot ROM over
    /// $FFC0-$FFFF while it is mapped, the port and $F8/$F9 registers, RAM
    /// elsewhere. Reading it changes nothing.
    pub fn debug_peek_code(&self, addr: u16) -> u8 {
        self.peek_opcode_at(addr)
    }

    /// The audio RAM itself at `addr`.
    pub fn debug_ram(&self, addr: u16) -> u8 {
        self.aram[usize::from(addr)]
    }

    /// The DSP register `reg` (00-7F).
    pub fn debug_dsp_register(&self, reg: u8) -> u8 {
        self.dsp.read_reg(reg & 0x7F)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An APU whose SPC700 is about to run `code` from `addr`.
    fn running(addr: u16, code: &[u8]) -> SnesApu {
        let mut apu = SnesApu::new(None);
        for (i, &byte) in code.iter().enumerate() {
            apu.aram[usize::from(addr) + i] = byte;
        }
        apu.spc700.set_pc_for_test(addr);
        apu
    }

    /// Tick master clocks until `done`, at most `max`.
    fn tick_until(apu: &mut SnesApu, max: u32, done: impl Fn(&SnesApu) -> bool) {
        for _ in 0..max {
            if done(apu) {
                return;
            }
            apu.tick();
        }
        assert!(done(apu), "not reached in {max} master clocks");
    }

    #[test]
    fn view_after_reset_is_at_the_boot_rom_entry() {
        let apu = SnesApu::new(None);
        let v = apu.debug_view();
        assert_eq!(v.pc, 0xFFC0);
        assert_eq!(v.state, SpcRunState::Running);
        assert_eq!((v.ports_in, v.ports_out), ([0; 4], [0; 4]));
        assert!(v.timers.iter().all(|t| !t.enabled));
        assert_eq!(v.cycles, 0);
    }

    #[test]
    fn the_boot_rom_answers_aa_bb_on_its_ports() {
        let mut apu = SnesApu::new(None);
        tick_until(&mut apu, 200_000, |a| {
            a.debug_view().ports_out == [0xAA, 0xBB, 0, 0]
        });
        let v = apu.debug_view();
        assert_eq!(v.sp, 0xEF, "mov x,#$ef ; mov sp,x ran");
        assert!(v.cycles > 0);
        assert_eq!(v.cycles, apu.spc_cycles_executed_for_test());
    }

    #[test]
    fn sleep_and_stop_are_told_apart() {
        for (opcode, state) in [(0xEF, SpcRunState::Sleeping), (0xFF, SpcRunState::Stopped)] {
            let mut apu = running(0x0200, &[0x00, opcode]);
            tick_until(&mut apu, 2_000, |a| {
                a.debug_view().state != SpcRunState::Running
            });
            assert_eq!(apu.debug_view().state, state);
            assert_eq!(
                apu.debug_view().pc,
                0x0202,
                "the PC is past the halting instruction"
            );
        }
    }

    #[test]
    fn timers_read_on_with_counter_and_target_or_off() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00FA, 0x20);
        apu.write_spc_control_for_test(0x01);
        let timers = apu.debug_view().timers;
        assert_eq!(
            timers[0],
            SpcTimerView {
                enabled: true,
                counter: 0,
                target: 0x20
            }
        );
        assert!(!timers[1].enabled && !timers[2].enabled);
    }

    #[test]
    fn ports_in_are_what_the_65816_last_wrote() {
        let mut apu = SnesApu::new(None);
        apu.write_main_port(0, 0x01);
        apu.write_main_port(3, 0xCC);
        assert_eq!(apu.debug_view().ports_in, [0x01, 0, 0, 0xCC]);
    }

    #[test]
    fn code_ram_and_dsp_reads_change_nothing() {
        let mut apu = SnesApu::new(None);
        apu.aram[0xFFC0] = 0x12;
        apu.aram[0x0200] = 0x34;
        assert_eq!(apu.debug_peek_code(0xFFC0), 0xCD, "the boot ROM is mapped");
        assert_eq!(apu.debug_ram(0xFFC0), 0x12, "the RAM under it");
        assert_eq!(apu.debug_peek_code(0x0200), 0x34);
        assert_eq!(apu.debug_ram(0x0200), 0x34);
        apu.write_spc_memory_for_test(0x00F2, 0x0C); // MVOLL
        apu.write_spc_memory_for_test(0x00F3, 0x7F);
        assert_eq!(apu.debug_dsp_register(0x0C), 0x7F);
        assert_eq!(
            apu.debug_dsp_register(0x8C),
            0x7F,
            "the register number wraps at 7F"
        );
        let before = apu.capture_state();
        let _ = (
            apu.debug_view(),
            apu.debug_peek_code(0x00FD),
            apu.debug_ram(0x00FD),
        );
        assert_eq!(apu.capture_state(), before);
    }

    // ── Stops ──────────────────────────────────────────────────────────

    /// Arm `apu` with `hooks` and release it, as the debugger does before running.
    fn armed(apu: &mut SnesApu, hooks: SpcDebugHooks) {
        apu.debug_arm(Some(hooks));
        apu.debug_resume();
    }

    fn held(apu: &SnesApu) -> bool {
        apu.debug_stop().is_some()
    }

    /// mov a,#$05 ; mov a,#$07 ; bra *
    const LOADS: [u8; 6] = [0xE8, 0x05, 0xE8, 0x07, 0x2F, 0xFE];

    #[test]
    fn a_pc_hook_holds_the_spc700_before_the_instruction() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0202],
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::Pc(0x0202)));
        let v = apu.debug_view();
        assert_eq!((v.pc, v.a), (0x0202, 0x05), "mov a,#$07 has not run");
        for _ in 0..1_000 {
            apu.tick();
        }
        assert_eq!(apu.debug_view(), v, "held while the clock runs on");
    }

    #[test]
    fn resuming_skips_the_breakpoint_under_the_pc_once_and_catches_up() {
        let mut apu = running(0x0200, &LOADS);
        let mut twin = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0202],
                ..Default::default()
            },
        );
        let mut ticks = 0;
        while !held(&apu) {
            apu.tick();
            twin.tick();
            ticks += 1;
        }
        for _ in 0..500 {
            apu.tick();
            twin.tick();
            ticks += 1;
        }
        apu.debug_resume();
        apu.tick();
        twin.tick();
        assert!(!held(&apu));
        assert_eq!(apu.debug_view().a, 0x07, "mov a,#$07 ran");
        assert_eq!(
            apu.debug_view().cycles,
            twin.debug_view().cycles,
            "the banked cycles ran at once ({ticks} ticks)"
        );
    }

    #[test]
    fn settling_onto_a_breakpoint_holds_the_spc700_there() {
        // Settling reaches the boundary before mov a,#$07 ahead of the clock.
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0202],
                ..Default::default()
            },
        );
        while !apu.spc700.has_in_progress_op() {
            apu.tick();
        }
        apu.debug_settle();
        assert_eq!(apu.debug_view().pc, 0x0202);
        assert_eq!(
            apu.debug_stop(),
            Some(SpcStop::Pc(0x0202)),
            "held where it settled"
        );
        assert_eq!(apu.debug_view().a, 0x05, "mov a,#$07 has not run");
        apu.debug_resume();
        tick_until(&mut apu, 2_000, |a| a.debug_view().a == 0x07);
        assert!(!held(&apu), "a release leaves it once");
    }

    #[test]
    fn a_cycle_breakpoint_crossed_while_settling_holds_there() {
        let mut apu = running(0x0200, &[0x00, 0x00, 0x00, 0x00, 0x2F, 0xFE]);
        armed(&mut apu, SpcDebugHooks::default());
        while !apu.spc700.has_in_progress_op() {
            apu.tick();
        }
        let target = apu.debug_view().cycles + 1;
        apu.debug_arm(Some(SpcDebugHooks {
            cycle_breakpoints: vec![target],
            ..Default::default()
        }));
        apu.debug_settle();
        assert!(apu.debug_view().cycles >= target, "the settle crossed it");
        assert_eq!(apu.debug_stop(), Some(SpcStop::Cycle(target)));
    }

    #[test]
    fn a_settle_reports_no_cycle_breakpoint_a_sleeping_spc700_passed() {
        // sleep
        let mut apu = running(0x0200, &[0xEF]);
        armed(&mut apu, SpcDebugHooks::default());
        tick_until(&mut apu, 2_000, |a| {
            a.spc700.is_halted() && !a.spc700.has_in_progress_op()
        });
        let target = apu.debug_view().cycles + 5;
        apu.debug_arm(Some(SpcDebugHooks {
            cycle_breakpoints: vec![target],
            ..Default::default()
        }));
        tick_until(&mut apu, 2_000, |a| a.debug_view().cycles > target);
        assert_eq!(apu.debug_stop(), None, "asleep, it never stops");
        apu.debug_settle();
        assert_eq!(apu.debug_stop(), None, "nor at a later pause");
    }

    #[test]
    fn a_settle_holds_a_step_after_its_one_instruction() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                step: true,
                ..Default::default()
            },
        );
        while !apu.spc700.has_in_progress_op() {
            apu.tick();
        }
        apu.debug_settle();
        assert_eq!(apu.debug_stop(), Some(SpcStop::Step));
        assert_eq!(apu.debug_view().pc, 0x0202);
    }

    #[test]
    fn a_settle_holds_on_the_step_over_target_it_reaches() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                step_over_target: Some(0x0202),
                ..Default::default()
            },
        );
        while !apu.spc700.has_in_progress_op() {
            apu.tick();
        }
        apu.debug_settle();
        assert_eq!(apu.debug_stop(), Some(SpcStop::StepOver));
    }

    #[test]
    fn a_settle_uses_up_the_skip_so_a_run_on_needs_a_release_first() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0200],
                ..Default::default()
            },
        );
        apu.debug_settle();
        assert_eq!(apu.debug_stop(), None, "the release skips it");
        tick_until(&mut apu, 2_000, held);
        assert_eq!(
            apu.debug_stop(),
            Some(SpcStop::Pc(0x0200)),
            "the settle used the skip up; a release must precede a run"
        );
        assert_eq!(apu.debug_view().cycles, 0);
    }

    #[test]
    fn a_write_hook_holds_after_the_instruction_that_wrote() {
        // mov $f5,#$bb ; nop ; bra *
        let mut apu = running(0x0200, &[0x8F, 0xBB, 0xF5, 0x00, 0x2F, 0xFE]);
        armed(
            &mut apu,
            SpcDebugHooks {
                write_breakpoints: vec![0x00F5],
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::Write(0x00F5)));
        assert_eq!(apu.debug_view().pc, 0x0203);
        assert_eq!(apu.debug_view().ports_out[1], 0xBB);
    }

    #[test]
    fn a_write_just_before_sleep_still_holds() {
        // mov $f4,#$aa ; sleep
        let mut apu = running(0x0200, &[0x8F, 0xAA, 0xF4, 0xEF]);
        armed(
            &mut apu,
            SpcDebugHooks {
                write_breakpoints: vec![0x00F4],
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::Write(0x00F4)));
    }

    #[test]
    fn a_cycle_hook_holds_at_the_first_boundary_past_it() {
        let mut apu = running(0x0200, &[0x2F, 0xFE]);
        let target = apu.debug_view().cycles + 41;
        armed(
            &mut apu,
            SpcDebugHooks {
                cycle_breakpoints: vec![target],
                ..Default::default()
            },
        );
        tick_until(&mut apu, 5_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::Cycle(target)));
        let cycles = apu.debug_view().cycles;
        assert!((target..target + 4).contains(&cycles), "{cycles}");
    }

    #[test]
    fn a_step_holds_after_exactly_one_instruction() {
        let mut apu = running(0x0200, &LOADS);
        let step = SpcDebugHooks {
            step: true,
            ..Default::default()
        };
        armed(&mut apu, step.clone());
        tick_until(&mut apu, 2_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::Step));
        assert_eq!(apu.debug_view().pc, 0x0202);
        armed(&mut apu, step);
        tick_until(&mut apu, 2_000, held);
        assert_eq!(apu.debug_view().pc, 0x0204);
        assert_eq!(apu.debug_view().a, 0x07);
    }

    #[test]
    fn a_step_never_holds_a_sleeping_spc700() {
        let mut apu = running(0x0200, &[0xEF]);
        tick_until(&mut apu, 2_000, |a| {
            a.debug_view().state == SpcRunState::Sleeping
        });
        armed(
            &mut apu,
            SpcDebugHooks {
                step: true,
                ..Default::default()
            },
        );
        for _ in 0..10_000 {
            apu.tick();
        }
        assert!(!held(&apu));
    }

    #[test]
    fn a_step_over_target_holds_when_the_call_returns() {
        // 0200: call $0300 ; mov a,#$01 ; bra *     0300: mov x,#$02 ; ret
        let mut apu = running(0x0200, &[0x3F, 0x00, 0x03, 0xE8, 0x01, 0x2F, 0xFE]);
        apu.aram[0x0300..0x0303].copy_from_slice(&[0xCD, 0x02, 0x6F]);
        apu.spc700
            .load_state_for_processor_test(0, 0, 0, 0xEF, 0x0200, 0);
        armed(
            &mut apu,
            SpcDebugHooks {
                step_over_target: Some(0x0203),
                ..Default::default()
            },
        );
        tick_until(&mut apu, 5_000, held);
        assert_eq!(apu.debug_stop(), Some(SpcStop::StepOver));
        let v = apu.debug_view();
        assert_eq!((v.pc, v.x, v.a), (0x0203, 0x02, 0x00));
    }

    #[test]
    fn the_trace_lists_each_instruction_started_with_its_bytes() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                trace: true,
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, |a| a.debug_view().pc == 0x0206);
        assert_eq!(
            apu.debug_take_trace(),
            vec![
                (0x0200, [0xE8, 0x05, 0xE8]),
                (0x0202, [0xE8, 0x07, 0x2F]),
                (0x0204, [0x2F, 0xFE, 0x00]),
            ]
        );
        assert!(apu.debug_take_trace().is_empty(), "taken");
    }

    #[test]
    fn settling_finishes_the_instruction_in_flight_and_then_waits_for_the_clock() {
        let mut apu = running(0x0200, &LOADS);
        let mut twin = running(0x0200, &LOADS);
        while !apu.spc700.has_in_progress_op() {
            apu.tick();
            twin.tick();
        }
        apu.debug_settle();
        assert!(!apu.spc700.has_in_progress_op());
        assert_eq!(apu.debug_view().a, 0x05, "mov a,#$05 finished early");
        for _ in 0..3_000 {
            apu.tick();
            twin.tick();
        }
        assert_eq!(apu.debug_view().cycles, twin.debug_view().cycles);
        assert_eq!(apu.debug_view().pc, twin.debug_view().pc);
    }

    #[test]
    fn disarming_lets_a_held_spc700_run_on() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0202],
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, held);
        apu.debug_arm(None);
        tick_until(&mut apu, 2_000, |a| a.debug_view().a == 0x07);
        assert!(!held(&apu));
    }

    #[test]
    fn a_reset_disarms() {
        let mut apu = running(0x0200, &LOADS);
        armed(
            &mut apu,
            SpcDebugHooks {
                pc_breakpoints: vec![0x0202],
                trace: true,
                ..Default::default()
            },
        );
        tick_until(&mut apu, 2_000, held);
        apu.reset();
        assert_eq!(apu.debug_stop(), None);
        assert!(apu.debug_take_trace().is_empty());
    }

    #[test]
    fn hooks_are_not_part_of_the_save_state() {
        let mut apu = running(0x0200, &LOADS);
        let twin = apu.clone();
        apu.debug_arm(Some(SpcDebugHooks {
            pc_breakpoints: vec![0x0202],
            trace: true,
            ..Default::default()
        }));
        assert_eq!(apu.capture_state(), twin.capture_state());
        apu.restore_state(&twin.capture_state()).unwrap();
        assert_eq!(apu.debug_stop(), None);
        assert!(apu.debug_take_trace().is_empty(), "a restore disarms");
    }
}
