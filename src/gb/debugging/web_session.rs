//! The Game Boy debugger as the web frontend drives it.
//!
//! One `GbWebDebugger` belongs to one web Game Boy core and holds everything the browser's
//! debugger panel shows or changes: pause and stepping, breakpoints, memory watches, and the text
//! the page remembers them by. The page asks for a snapshot as JSON and draws it; nothing here
//! knows about HTML.

use super::breakpoint_input::parse_breakpoint_kind;
use super::control::{GbDebuggerCommand, GbDebuggerController};
use crate::gb::console::gameboy::GameBoy;
use crate::platform::debugging::breakpoints::{
    BreakpointList, GbInterruptKind, parse_watch_addresses, serialize_watch_addresses,
};
use serde_json::json;

/// The debugger state of one web Game Boy core.
pub struct GbWebDebugger {
    controller: GbDebuggerController,
    /// A running game stopped since the page last asked.
    just_stopped: bool,
}

impl Default for GbWebDebugger {
    fn default() -> Self {
        Self::new()
    }
}

/// The breakpoint kinds the page's picker offers, in the parser's order.
const BREAKPOINT_KINDS: [&str; 4] = ["pc", "cycle", "write", "frame"];

/// Most trace lines the panel lists.
const TRACE_LINES: usize = 32;

impl GbWebDebugger {
    /// A closed debugger with no breakpoints or watches.
    pub fn new() -> Self {
        Self {
            controller: GbDebuggerController::new(&[], false),
            just_stopped: false,
        }
    }

    /// Forget everything: a newly loaded game starts with the debugger closed and empty.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Whether the game is stopped in the debugger.
    pub fn is_open(&self) -> bool {
        self.controller.is_debugger_open()
    }

    /// Pause the game and open the debugger; the trace starts recording now.
    pub fn open(&mut self, gb: &mut GameBoy) {
        gb.with_debugger(&mut self.controller, GbDebuggerCommand::Open);
    }

    /// Close the debugger and let the game run on, also from a step over or run-to still on its
    /// way: its stop is dropped.
    pub fn continue_run(&mut self, gb: &mut GameBoy) {
        gb.with_debugger(&mut self.controller, GbDebuggerCommand::Continue);
    }

    /// Run one instruction.
    pub fn step_into(&mut self, gb: &mut GameBoy) {
        gb.with_debugger(&mut self.controller, GbDebuggerCommand::StepInto);
    }

    /// Run one instruction, or a whole CALL/RST until it returns.
    pub fn step_over(&mut self, gb: &mut GameBoy) {
        gb.with_debugger(&mut self.controller, GbDebuggerCommand::StepOver);
    }

    /// Run until the next frame starts.
    pub fn run_to_next_frame(&mut self, gb: &mut GameBoy) {
        gb.with_debugger(&mut self.controller, GbDebuggerCommand::RunToNextFrame);
    }

    /// Run until the hardware next requests `kind`, whatever IE and IME say.
    pub fn run_to_interrupt(&mut self, gb: &mut GameBoy, kind: GbInterruptKind) {
        gb.with_debugger(
            &mut self.controller,
            GbDebuggerCommand::RunToInterrupt(kind),
        );
    }

    /// Run the game for one frame of the page's loop: nothing while it is stopped, and up to the
    /// next breakpoint when one could stop it. A finished frame is taken, as on a plain frame.
    pub fn run_frame(&mut self, gb: &mut GameBoy) {
        if self.controller.is_paused() || !gb.has_game() {
            return;
        }
        if !self.controller.has_armed_breakpoints() {
            while !gb.is_frame_ready() {
                gb.run_tick();
            }
        } else {
            while !gb.is_frame_ready() {
                gb.run_frame_with_controller(&mut self.controller);
                if self.controller.is_paused() {
                    self.just_stopped = true;
                    return;
                }
            }
        }
        gb.clear_frame_ready();
    }

    /// Whether a running game stopped since the last call: a breakpoint, or the end of a step
    /// over or run-to.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.just_stopped)
    }

    /// Add the breakpoint the page's kind picker (`"pc"`, `"cycle"`, `"write"`, `"frame"`) and
    /// value box describe; `false`, and nothing added, when the value does not fit the kind.
    pub fn add_breakpoint(&mut self, kind: &str, value: &str) -> bool {
        let parsed = BREAKPOINT_KINDS
            .iter()
            .position(|name| *name == kind)
            .and_then(|index| parse_breakpoint_kind(index, value));
        match parsed {
            Some(breakpoint) => {
                self.controller.breakpoints_mut().add(breakpoint);
                true
            }
            None => false,
        }
    }

    /// Remove the breakpoint in row `index`.
    pub fn remove_breakpoint(&mut self, index: usize) {
        self.controller.breakpoints_mut().remove(index);
    }

    /// Switch the breakpoint in row `index` on or off.
    pub fn set_breakpoint_enabled(&mut self, index: usize, enabled: bool) {
        let breakpoints = self.controller.breakpoints_mut();
        if enabled {
            breakpoints.enable(index);
        } else {
            breakpoints.disable(index);
        }
    }

    /// Watch the byte at `address`; an address already watched is not listed twice.
    pub fn add_watch(&mut self, address: u16) {
        self.controller.view_state_mut().add_watch_address(address);
    }

    /// Stop watching row `index`.
    pub fn remove_watch(&mut self, index: usize) {
        self.controller.view_state_mut().remove_watch_address(index);
    }

    /// Watch `address` in row `index` instead.
    pub fn update_watch(&mut self, index: usize, address: u16) {
        self.controller
            .view_state_mut()
            .update_watch_address(index, address);
    }

    /// `len` bytes from `base` as the game reads them, wrapping past FFFF to 0000.
    pub fn memory(&self, gb: &GameBoy, base: u16, len: u16) -> Vec<u8> {
        (0..len)
            .map(|offset| gb.read_for_debugger(base.wrapping_add(offset)))
            .collect()
    }

    /// The breakpoints as text the page keeps for this game.
    pub fn saved_breakpoints(&self) -> String {
        self.controller.breakpoints().save_to_string()
    }

    /// The watched addresses as text the page keeps for this game.
    pub fn saved_watches(&mut self) -> String {
        serialize_watch_addresses(&self.controller.view_state_mut().watch_addresses())
    }

    /// Bring back what `saved_breakpoints` and `saved_watches` wrote.
    pub fn restore(&mut self, breakpoints: &str, watches: &str) {
        *self.controller.breakpoints_mut() = BreakpointList::load_from_str(breakpoints);
        let view_state = self.controller.view_state_mut();
        view_state.clear_watch_addresses();
        for address in parse_watch_addresses(watches) {
            view_state.add_watch_address(address);
        }
    }

    /// Replaces the breakpoints and watches with those in `text`, laid out as a `.debug` file;
    /// empty text clears both.
    pub fn restore_text(&mut self, text: &str) {
        self.restore(text, text);
    }

    /// Everything the panel shows, as JSON.
    pub fn snapshot_json(&mut self, gb: &GameBoy) -> String {
        let snap = gb.create_debugger_snapshot(self.controller.view_state_mut());
        let r = &snap.cpu_regs;
        let line = |addr: u16, bytes: &[u8], text: &str| json!({"addr": addr, "bytes": bytes, "text": text});
        json!({
            "regs": {
                "af": r.af, "bc": r.bc, "de": r.de, "hl": r.hl, "sp": r.sp, "pc": r.pc,
                "z": r.z_flag, "n": r.n_flag, "h": r.h_flag, "c": r.c_flag,
                "cycles": r.cycles, "frame": r.frame_count, "scanline": r.scanline, "dot": r.dot,
                "ppu_mode": r.ppu_mode, "ime": r.ime, "halted": r.halted, "ie": r.ie, "if": r.if_reg,
            },
            "disasm": snap.cpu_disasm.iter().map(|l| {
                let mut value = line(l.addr, &l.bytes, &l.text);
                value["is_current"] = json!(l.is_current);
                value
            }).collect::<Vec<_>>(),
            "trace": snap.recent_trace.iter().rev().take(TRACE_LINES)
                .map(|l| line(l.addr, &l.bytes, &l.text)).collect::<Vec<_>>(),
            "watches": snap.watch_values.iter()
                .map(|w| json!({"address": w.address, "value": w.value})).collect::<Vec<_>>(),
            "breakpoints": self.controller.breakpoints().iter()
                .map(|b| json!({"text": b.kind.to_string(), "enabled": b.enabled})).collect::<Vec<_>>(),
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::app_context::{AppContext, IntoSharedAppContext};
    use crate::platform::config::Config;
    use serde_json::Value;

    const LOOP_START: u16 = 0x0150;
    const CALL_AT: u16 = 0x0155;
    const AFTER_CALL: u16 = 0x0158;
    const SUBROUTINE: u16 = 0x0200;

    /// 0100: NOP; JP 0150
    /// 0150: LD A,$42; LD ($C000),A; CALL 0200; JR 0150
    /// 0200: INC B; RET
    fn loop_rom(cgb_flag: u8, program: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x0100..0x0104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
        rom[0x0143] = cgb_flag;
        rom[0x0147] = 0x00;
        rom[0x0148] = 0x00;
        rom[0x0149] = 0x00;
        rom[0x0150..0x0150 + program.len()].copy_from_slice(program);
        rom[0x0200..0x0202].copy_from_slice(&[0x04, 0xC9]);
        let chk = rom[0x0134..=0x014C]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_sub(b).wrapping_sub(1));
        rom[0x014D] = chk;
        rom
    }

    const LOOP_PROGRAM: [u8; 10] = [
        0x3E, 0x42, // LD A,$42
        0xEA, 0x00, 0xC0, // LD ($C000),A
        0xCD, 0x00, 0x02, // CALL $0200
        0x18, 0xF6, // JR $0150
    ];

    fn game(rom: &[u8]) -> GameBoy {
        let app_context = AppContext::new_with_config(Config::default()).into_shared();
        let mut gb = GameBoy::new(app_context);
        gb.load_rom(rom, "test.gb").expect("loads");
        gb
    }

    fn loop_game() -> GameBoy {
        game(&loop_rom(0x00, &LOOP_PROGRAM))
    }

    fn pc(debugger: &mut GbWebDebugger, gb: &GameBoy) -> u16 {
        snapshot(debugger, gb)["regs"]["pc"].as_u64().unwrap() as u16
    }

    /// The CPU's M-cycle count, read the way the panel reads it.
    fn cycles(gb: &GameBoy) -> u64 {
        snapshot(&mut GbWebDebugger::new(), gb)["regs"]["cycles"]
            .as_u64()
            .unwrap()
    }

    fn snapshot(debugger: &mut GbWebDebugger, gb: &GameBoy) -> Value {
        serde_json::from_str(&debugger.snapshot_json(gb)).expect("valid JSON")
    }

    /// Run the game until something stops it, through the boot ROM if need be.
    fn run_until_stopped(debugger: &mut GbWebDebugger, gb: &mut GameBoy) {
        for _ in 0..400 {
            debugger.run_frame(gb);
            if debugger.is_open() {
                return;
            }
        }
        panic!("nothing stopped the game");
    }

    /// Run the game (through the boot ROM) until it is stopped at `target`, leaving no
    /// breakpoint behind.
    fn stop_at(debugger: &mut GbWebDebugger, gb: &mut GameBoy, target: u16) {
        let before = debugger.saved_breakpoints();
        assert!(debugger.add_breakpoint("pc", &format!("{target:04X}")));
        for _ in 0..400 {
            debugger.run_frame(gb);
            if debugger.is_open() {
                break;
            }
        }
        assert!(debugger.is_open(), "never reached {target:04X}");
        assert_eq!(pc(debugger, gb), target);
        let added = snapshot(debugger, gb)["breakpoints"]
            .as_array()
            .unwrap()
            .len()
            - 1;
        debugger.remove_breakpoint(added);
        assert_eq!(debugger.saved_breakpoints(), before);
    }

    #[test]
    fn a_new_debugger_is_closed_and_lets_the_game_run() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        assert!(!debugger.is_open());
        let before = cycles(&gb);
        debugger.run_frame(&mut gb);
        assert!(cycles(&gb) > before);
    }

    #[test]
    fn opening_pauses_the_game() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.open(&mut gb);
        assert!(debugger.is_open());
        let before = cycles(&gb);
        debugger.run_frame(&mut gb);
        assert_eq!(cycles(&gb), before, "a stopped game does not run");
    }

    #[test]
    fn a_breakpoint_stop_is_taken_once() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        assert!(!debugger.take_stop(), "nothing has stopped yet");
        assert!(debugger.add_breakpoint("pc", "0200"));
        run_until_stopped(&mut debugger, &mut gb);
        assert!(debugger.take_stop());
        assert!(!debugger.take_stop());
        debugger.run_frame(&mut gb);
        assert!(!debugger.take_stop(), "a held game does not stop again");
    }

    #[test]
    fn only_a_stop_the_running_game_reaches_is_reported() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.open(&mut gb);
        assert!(!debugger.take_stop(), "pausing is the page's own doing");
        debugger.continue_run(&mut gb);
        stop_at(&mut debugger, &mut gb, CALL_AT);
        assert!(debugger.take_stop());
        debugger.step_over(&mut gb);
        debugger.run_frame(&mut gb);
        assert!(debugger.take_stop(), "a step over landing is a stop");
        debugger.step_into(&mut gb);
        assert!(!debugger.take_stop(), "a single step is not");
    }

    #[test]
    fn step_into_runs_one_instruction() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, LOOP_START);
        debugger.step_into(&mut gb);
        assert_eq!(pc(&mut debugger, &gb), 0x0152);
        assert!(debugger.is_open());
    }

    #[test]
    fn step_over_a_call_stops_after_it_returns() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, CALL_AT);
        debugger.step_over(&mut gb);
        debugger.run_frame(&mut gb);
        assert!(debugger.is_open());
        assert_eq!(pc(&mut debugger, &gb), AFTER_CALL);
    }

    #[test]
    fn step_over_a_call_sitting_on_a_breakpoint_still_leaves_it() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, CALL_AT);
        assert!(debugger.add_breakpoint("pc", "0155"));
        debugger.step_over(&mut gb);
        debugger.run_frame(&mut gb);
        assert_eq!(pc(&mut debugger, &gb), AFTER_CALL);
    }

    #[test]
    fn a_pc_breakpoint_stops_before_its_instruction_runs() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        assert!(debugger.add_breakpoint("pc", "0200"));
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(pc(&mut debugger, &gb), SUBROUTINE);
        assert_eq!(
            snapshot(&mut debugger, &gb)["regs"]["bc"],
            0x0013,
            "INC B has not run"
        );
    }

    #[test]
    fn continuing_from_a_breakpoint_runs_on_to_its_next_hit() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "0200");
        run_until_stopped(&mut debugger, &mut gb);
        let first = snapshot(&mut debugger, &gb)["regs"]["cycles"]
            .as_u64()
            .unwrap();
        debugger.continue_run(&mut gb);
        assert!(!debugger.is_open());
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(pc(&mut debugger, &gb), SUBROUTINE);
        let second = snapshot(&mut debugger, &gb)["regs"]["cycles"]
            .as_u64()
            .unwrap();
        assert!(second > first, "it went round the loop again");
    }

    #[test]
    fn a_switched_off_breakpoint_does_not_stop_the_game() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "0200");
        debugger.set_breakpoint_enabled(0, false);
        for _ in 0..400 {
            debugger.run_frame(&mut gb);
        }
        assert!(!debugger.is_open(), "the loop ran past 0200 many times");
        debugger.set_breakpoint_enabled(0, true);
        run_until_stopped(&mut debugger, &mut gb);
    }

    #[test]
    fn a_write_breakpoint_stops_after_the_write() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("write", "C000");
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(pc(&mut debugger, &gb), CALL_AT);
        assert_eq!(debugger.memory(&gb, 0xC000, 1), vec![0x42]);
    }

    #[test]
    fn cycle_and_frame_breakpoints_stop_once_reached() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("cycle", "5000");
        debugger.run_frame(&mut gb);
        let cycles = snapshot(&mut debugger, &gb)["regs"]["cycles"]
            .as_u64()
            .unwrap();
        assert!(debugger.is_open());
        assert!((5000..5010).contains(&cycles), "stopped at {cycles}");

        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("frame", "2");
        for _ in 0..4 {
            debugger.run_frame(&mut gb);
        }
        assert!(debugger.is_open());
        assert_eq!(snapshot(&mut debugger, &gb)["regs"]["frame"], 2);
    }

    #[test]
    fn a_past_cycle_breakpoint_does_not_stop_a_step_over() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, CALL_AT);
        debugger.add_breakpoint("cycle", "1");
        debugger.step_over(&mut gb);
        debugger.run_frame(&mut gb);
        assert_eq!(pc(&mut debugger, &gb), AFTER_CALL);
    }

    #[test]
    fn run_to_next_frame_stops_at_the_next_frame() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.open(&mut gb);
        let frame = snapshot(&mut debugger, &gb)["regs"]["frame"]
            .as_u64()
            .unwrap();
        debugger.run_to_next_frame(&mut gb);
        assert!(!debugger.is_open());
        for _ in 0..3 {
            debugger.run_frame(&mut gb);
        }
        assert!(debugger.is_open());
        assert_eq!(snapshot(&mut debugger, &gb)["regs"]["frame"], frame + 1);
        assert!(
            snapshot(&mut debugger, &gb)["breakpoints"]
                .as_array()
                .unwrap()
                .is_empty(),
            "the run-to leaves no breakpoint behind"
        );
    }

    #[test]
    fn continuing_during_a_step_over_lets_the_game_run_on() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, CALL_AT);
        debugger.step_over(&mut gb);
        debugger.continue_run(&mut gb);
        for _ in 0..5 {
            debugger.run_frame(&mut gb);
        }
        assert!(!debugger.is_open(), "the step over's stop was dropped");
    }

    #[test]
    fn continuing_during_a_run_to_lets_the_game_run_on() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, LOOP_START);
        debugger.run_to_next_frame(&mut gb);
        debugger.continue_run(&mut gb);
        for _ in 0..5 {
            debugger.run_frame(&mut gb);
        }
        assert!(!debugger.is_open());
        assert_eq!(
            debugger.saved_breakpoints(),
            "",
            "no hidden FRM= left in the list"
        );
    }

    /// The loop game on its way to a Run to Timer that never lands: its timer is off.
    fn waiting_for_a_timer(debugger: &mut GbWebDebugger, gb: &mut GameBoy) {
        stop_at(debugger, gb, LOOP_START);
        debugger.run_to_interrupt(gb, GbInterruptKind::Timer);
        for _ in 0..3 {
            debugger.run_frame(gb);
        }
        assert!(!debugger.is_open(), "the run to Timer is still on its way");
    }

    #[test]
    fn a_step_into_during_a_run_to_stops_there_and_runs_one_instruction() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        waiting_for_a_timer(&mut debugger, &mut gb);
        let before = cycles(&gb);
        debugger.step_into(&mut gb);
        assert!(debugger.is_open(), "the step took over");
        assert!(cycles(&gb) > before, "and ran an instruction");
        assert_eq!(debugger.saved_breakpoints(), "", "the run to Timer is gone");
        debugger.continue_run(&mut gb);
        for _ in 0..5 {
            debugger.run_frame(&mut gb);
        }
        assert!(!debugger.is_open(), "nothing is left to stop the game");
    }

    #[test]
    fn a_step_over_during_a_run_to_takes_over() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        waiting_for_a_timer(&mut debugger, &mut gb);
        debugger.step_over(&mut gb);
        // Over a CALL the step runs on to its return; anything else stops at once.
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(debugger.saved_breakpoints(), "", "the run to Timer is gone");
    }

    #[test]
    fn a_run_to_during_a_run_to_replaces_it() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        waiting_for_a_timer(&mut debugger, &mut gb);
        let frame = snapshot(&mut debugger, &gb)["regs"]["frame"]
            .as_u64()
            .unwrap();
        debugger.run_to_next_frame(&mut gb);
        assert!(!debugger.is_open(), "the new run-to is on its way");
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(snapshot(&mut debugger, &gb)["regs"]["frame"], frame + 1);
        assert_eq!(debugger.saved_breakpoints(), "", "neither run-to is left");
    }

    #[test]
    fn a_step_while_the_game_runs_freely_does_nothing() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.run_frame(&mut gb);
        debugger.step_into(&mut gb);
        debugger.run_to_next_frame(&mut gb);
        assert!(!debugger.is_open());
        assert_eq!(debugger.saved_breakpoints(), "");
    }

    #[test]
    fn run_to_vblank_stops_as_the_interrupt_is_about_to_be_taken() {
        // 0150: LD A,1; LDH ($FF),A; EI; JR self      0040: RETI
        let mut rom = loop_rom(0x00, &[0x3E, 0x01, 0xE0, 0xFF, 0xFB, 0x18, 0xFE]);
        rom[0x0040] = 0xD9;
        let mut gb = game(&rom);
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, 0x0155);
        debugger.run_to_interrupt(&mut gb, GbInterruptKind::VBlank);
        assert!(!debugger.is_open());
        run_until_stopped(&mut debugger, &mut gb);
        let regs = snapshot(&mut debugger, &gb)["regs"].clone();
        let (ie, if_reg) = (regs["ie"].as_u64().unwrap(), regs["if"].as_u64().unwrap());
        assert_eq!(ie & if_reg & 0x01, 0x01, "VBlank is pending and enabled");
        assert_eq!(regs["ime"], true);
        assert_eq!(regs["pc"], 0x0155, "the handler has not been entered yet");
        assert_eq!(
            debugger.saved_breakpoints(),
            "",
            "the run-to leaves no breakpoint behind"
        );
    }

    /// Stop at the spin loop `program` ends in (at `spin`), ask for a run to `kind`, and run on
    /// until it stops; returns the registers it stopped with.
    fn run_to_from_spin_loop(program: &[u8], spin: u16, kind: GbInterruptKind) -> Value {
        let mut gb = game(&loop_rom(0x00, program));
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, spin);
        debugger.run_to_interrupt(&mut gb, kind);
        assert!(!debugger.is_open());
        run_until_stopped(&mut debugger, &mut gb);
        assert_eq!(debugger.saved_breakpoints(), "", "no breakpoint left");
        snapshot(&mut debugger, &gb)["regs"].clone()
    }

    #[test]
    fn run_to_vblank_stops_at_the_next_vblank_when_the_game_has_not_enabled_it() {
        // Pan Docs, Interrupts: IF bit 0 is requested at LY=144 whatever IE says.
        // 0150: DI; XOR A; LDH ($FF),A; JR self
        let regs = run_to_from_spin_loop(
            &[0xF3, 0xAF, 0xE0, 0xFF, 0x18, 0xFE],
            0x0154,
            GbInterruptKind::VBlank,
        );
        assert_eq!(regs["ie"], 0);
        assert_eq!(regs["scanline"], 144, "stopped as VBlank began");
    }

    /// Run cgb-acid2 (IE=02, IF=E1, waiting in HALT with IME on) for a second, ask for a run
    /// to `kind`, and return the registers it stopped with.
    fn cgb_acid2_run_to(kind: GbInterruptKind) -> Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/roms/gb/automated_tests/acid/cgb-acid2.gbc"
        );
        let mut gb = game(&std::fs::read(path).expect("cgb-acid2 is in roms/"));
        let mut debugger = GbWebDebugger::new();
        for _ in 0..60 {
            debugger.run_frame(&mut gb);
        }
        debugger.open(&mut gb);
        assert_eq!(snapshot(&mut debugger, &gb)["regs"]["ie"], 0x02);
        debugger.run_to_interrupt(&mut gb, kind);
        run_until_stopped(&mut debugger, &mut gb);
        snapshot(&mut debugger, &gb)["regs"].clone()
    }

    #[test]
    fn run_to_vblank_stops_on_cgb_acid2_which_enables_only_stat() {
        assert_eq!(cgb_acid2_run_to(GbInterruptKind::VBlank)["scanline"], 144);
    }

    #[test]
    fn run_to_stat_stops_on_cgb_acid2_which_waits_in_halt() {
        // HALT wakes and enters the handler in one step, so STAT is never seen pending before
        // an instruction; its request is, and the run stops on entering the handler.
        assert_eq!(
            cgb_acid2_run_to(GbInterruptKind::Stat)["pc"],
            0x0048,
            "at the STAT vector"
        );
    }

    #[test]
    fn run_to_stat_stops_when_the_game_has_enabled_it_but_keeps_ime_off() {
        // 0150: DI; LD A,$40; LDH ($41),A (LYC source); LD A,$02; LDH ($FF),A; LD A,$40;
        //       LDH ($45),A (LYC=64); JR self
        let regs = run_to_from_spin_loop(
            &[
                0xF3, 0x3E, 0x40, 0xE0, 0x41, 0x3E, 0x02, 0xE0, 0xFF, 0x3E, 0x40, 0xE0, 0x45, 0x18,
                0xFE,
            ],
            0x015D,
            GbInterruptKind::Stat,
        );
        assert_eq!(regs["ime"], false);
        assert_eq!(regs["scanline"], 64, "stopped as LY matched LYC");
    }

    #[test]
    fn run_to_timer_stops_at_the_next_overflow_when_the_game_has_not_enabled_it() {
        // 0150: DI; XOR A; LDH ($FF),A; LD A,$05; LDH ($07),A (on, 16 cycles); JR self
        let regs = run_to_from_spin_loop(
            &[0xF3, 0xAF, 0xE0, 0xFF, 0x3E, 0x05, 0xE0, 0x07, 0x18, 0xFE],
            0x0158,
            GbInterruptKind::Timer,
        );
        assert_eq!(regs["ie"], 0);
        assert_eq!(regs["if"].as_u64().unwrap() & 0x04, 0x04, "TIMA overflowed");
    }

    #[test]
    fn only_switched_on_breakpoints_slow_the_game_down() {
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "0150");
        debugger.set_breakpoint_enabled(0, false);
        assert!(!debugger.controller.has_armed_breakpoints());
        debugger.set_breakpoint_enabled(0, true);
        assert!(debugger.controller.has_armed_breakpoints());
    }

    #[test]
    fn breakpoint_values_that_do_not_fit_are_refused() {
        let mut debugger = GbWebDebugger::new();
        assert!(!debugger.add_breakpoint("pc", "zz"));
        assert!(!debugger.add_breakpoint("cycle", "C000"));
        assert!(!debugger.add_breakpoint("pc", ""));
        assert!(!debugger.add_breakpoint("nonsense", "10"));
        assert_eq!(debugger.saved_breakpoints(), "");
    }

    #[test]
    fn breakpoint_rows_are_written_the_desktop_way() {
        let gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "150");
        debugger.add_breakpoint("write", "C000");
        debugger.add_breakpoint("cycle", "1823344");
        debugger.add_breakpoint("frame", "61");
        debugger.set_breakpoint_enabled(1, false);
        let rows = snapshot(&mut debugger, &gb)["breakpoints"].clone();
        assert_eq!(
            rows,
            serde_json::json!([
                {"text": "PC=0150", "enabled": true},
                {"text": "WR=C000", "enabled": false},
                {"text": "CYC=1823344", "enabled": true},
                {"text": "FRM=61", "enabled": true},
            ])
        );
        debugger.remove_breakpoint(0);
        assert_eq!(
            snapshot(&mut debugger, &gb)["breakpoints"][0]["text"],
            "WR=C000"
        );
    }

    #[test]
    fn saved_breakpoints_and_watches_come_back() {
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "0150");
        debugger.add_breakpoint("write", "C000");
        debugger.set_breakpoint_enabled(1, false);
        debugger.add_watch(0xC000);
        debugger.add_watch(0xFF44);
        let (bps, watches) = (debugger.saved_breakpoints(), debugger.saved_watches());

        let gb = loop_game();
        let mut again = GbWebDebugger::new();
        again.restore(&bps, &watches);
        let snap = snapshot(&mut again, &gb);
        assert_eq!(
            snap["breakpoints"],
            snapshot(&mut debugger, &gb)["breakpoints"]
        );
        let addresses: Vec<u64> = snap["watches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["address"].as_u64().unwrap())
            .collect();
        assert_eq!(addresses, vec![0xC000, 0xFF44]);
    }

    #[test]
    fn reset_forgets_everything() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        debugger.add_breakpoint("pc", "0150");
        debugger.add_watch(0xC000);
        debugger.open(&mut gb);
        debugger.reset();
        assert!(!debugger.is_open());
        assert_eq!(debugger.saved_breakpoints(), "");
        assert_eq!(debugger.saved_watches(), "");
    }

    #[test]
    fn watches_show_the_byte_and_can_be_moved_and_removed() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, CALL_AT);
        debugger.add_watch(0xC000);
        debugger.add_watch(0xC000);
        assert_eq!(
            snapshot(&mut debugger, &gb)["watches"],
            serde_json::json!([{"address": 0xC000, "value": 0x42}])
        );
        debugger.update_watch(0, 0x0150);
        assert_eq!(snapshot(&mut debugger, &gb)["watches"][0]["value"], 0x3E);
        debugger.remove_watch(0);
        assert_eq!(
            snapshot(&mut debugger, &gb)["watches"],
            serde_json::json!([])
        );
    }

    #[test]
    fn the_trace_starts_empty_and_lists_the_newest_first() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, LOOP_START);
        debugger.continue_run(&mut gb);
        debugger.open(&mut gb);
        assert_eq!(snapshot(&mut debugger, &gb)["trace"], serde_json::json!([]));
        let start = pc(&mut debugger, &gb);
        debugger.step_into(&mut gb);
        let next = pc(&mut debugger, &gb);
        debugger.step_into(&mut gb);
        let trace = snapshot(&mut debugger, &gb)["trace"].clone();
        assert_eq!(trace[0]["addr"], next);
        assert_eq!(trace[1]["addr"], start);
    }

    #[test]
    fn the_disassembly_marks_the_current_instruction() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, LOOP_START);
        let snap = snapshot(&mut debugger, &gb);
        let current: Vec<&Value> = snap["disasm"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["is_current"] == true)
            .collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0]["addr"], LOOP_START);
        assert_eq!(current[0]["bytes"], serde_json::json!([0x3E, 0x42]));
        assert_eq!(current[0]["text"], "LD A,$42");
    }

    #[test]
    fn registers_carry_every_desktop_line() {
        let mut gb = loop_game();
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, LOOP_START);
        let regs = snapshot(&mut debugger, &gb)["regs"].clone();
        for key in [
            "af", "bc", "de", "hl", "sp", "pc", "z", "n", "h", "c", "cycles", "frame", "scanline",
            "dot", "ppu_mode", "ime", "halted", "ie", "if",
        ] {
            assert!(!regs[key].is_null(), "{key} missing");
        }
        assert_eq!(regs["pc"], LOOP_START);
    }

    #[test]
    fn memory_wraps_past_ffff_and_reads_ff_without_cartridge_ram() {
        let gb = loop_game();
        let debugger = GbWebDebugger::new();
        let bytes = debugger.memory(&gb, 0xFFFF, 3);
        assert_eq!(bytes.len(), 3);
        assert_eq!(
            bytes[1..],
            debugger.memory(&gb, 0x0000, 2),
            "0000 follows FFFF"
        );
        assert_eq!(debugger.memory(&gb, 0xA000, 4), vec![0xFF; 4]);
    }

    #[test]
    fn a_color_game_shows_the_switched_in_banks() {
        let program = [
            0x3E, 0x00, 0xE0, 0x40, // LD A,0; LDH ($40),A   LCD off
            0x3E, 0x02, 0xE0, 0x70, // SVBK = 2
            0x3E, 0x22, 0xEA, 0x00, 0xD0, // LD ($D000),$22
            0x3E, 0x01, 0xE0, 0x4F, // VBK = 1
            0x3E, 0x55, 0xEA, 0x00, 0x80, // LD ($8000),$55
            0x18, 0xFE, // JR self
        ];
        let mut gb = game(&loop_rom(0xC0, &program));
        let mut debugger = GbWebDebugger::new();
        stop_at(&mut debugger, &mut gb, 0x0150 + 22);
        assert_eq!(debugger.memory(&gb, 0xD000, 1), vec![0x22]);
        assert_eq!(debugger.memory(&gb, 0x8000, 1), vec![0x55]);
    }

    #[test]
    fn with_nothing_armed_a_frame_runs_as_without_the_debugger() {
        let mut plain = loop_game();
        let mut debugged = loop_game();
        let mut debugger = GbWebDebugger::new();
        for _ in 0..3 {
            while !plain.is_frame_ready() {
                plain.run_tick();
            }
            plain.clear_frame_ready();
            debugger.run_frame(&mut debugged);
        }
        assert_eq!(cycles(&debugged), cycles(&plain));
    }

    #[test]
    fn restore_text_brings_back_breakpoints_and_watches_and_empty_text_clears() {
        let gb = game(&loop_rom(0x00, &LOOP_PROGRAM));
        let mut dbg = GbWebDebugger::new();
        assert!(dbg.add_breakpoint("frame", "61"));
        dbg.add_watch(0xFF40);
        let breakpoints = dbg.saved_breakpoints();
        let text = format!("{breakpoints}\n{}", dbg.saved_watches());

        let mut again = GbWebDebugger::new();
        again.restore_text(&text);
        assert_eq!(again.saved_breakpoints(), breakpoints);
        assert_eq!(again.saved_watches(), dbg.saved_watches());
        assert!(again.snapshot_json(&gb).contains("FRM=61"));

        again.restore_text("");
        assert_eq!(again.saved_breakpoints(), "");
        assert_eq!(again.saved_watches(), "");
    }
}
