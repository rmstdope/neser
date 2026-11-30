//! The browser's GBA debugger: the desktop's controller and view state behind
//! the web panel. Plain Rust, so it is tested on the host; `WasmGba` owns one
//! and hands each `debugger_*` call to it.
//!
//! Every string the panel shows comes from the desktop's `format_*` functions
//! through [`GbaWebDebugger::snapshot_json`], so both frontends use the same words.

use crate::gba::Gba;
use crate::gba::debugging::GbaDebuggerController;
use crate::gba::debugging::controller::GbaDebuggerUiAction;
use crate::gba::debugging::input::{format_breakpoint, parse_breakpoint, parse_gba_address};
use crate::gba::debugging::persist;
use crate::gba::debugging::snapshot::{
    GbaDebuggerViewState, MemoryRegion, Watch, WatchSize, disassembly_heading, format_banked_lines,
    format_code_line, format_cpsr_line, format_cycles_line, format_interrupt_line,
    format_memory_line, format_mode_line, format_register_cells, format_scanline_line,
    format_spsr_line, format_watch_value,
};
use crate::platform::emulator::Emulator;
use serde_json::json;

/// The lower row's run-to buttons, in their order on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunToButton {
    NextFrame,
    NextScanline,
    VBlank,
    HBlank,
    Timer,
}

impl RunToButton {
    /// The panel's button index (0 = Run to next frame … 4 = Run to Timer).
    pub fn from_index(index: u8) -> Option<Self> {
        [
            Self::NextFrame,
            Self::NextScanline,
            Self::VBlank,
            Self::HBlank,
            Self::Timer,
        ]
        .get(usize::from(index))
        .copied()
    }
}

/// The debugger of the game in one `WasmGba`; a new game starts a new one.
pub struct GbaWebDebugger {
    controller: GbaDebuggerController,
    view: GbaDebuggerViewState,
    /// A running game stopped since the page last asked.
    just_stopped: bool,
}

impl Default for GbaWebDebugger {
    fn default() -> Self {
        Self {
            controller: GbaDebuggerController::new(false),
            view: GbaDebuggerViewState::default(),
            just_stopped: false,
        }
    }
}

impl GbaWebDebugger {
    pub fn is_open(&self) -> bool {
        self.controller.is_debugger_open()
    }

    pub fn is_paused(&self) -> bool {
        self.controller.is_paused()
    }

    /// F5 or the bug button: pause and open.
    pub fn open(&mut self, gba: &Gba) {
        self.controller.enter_debugger(gba);
    }

    /// Continue: close and run on. A step over or run-to still in flight is
    /// given up, so nothing stops the game until a breakpoint does.
    pub fn continue_run(&mut self, gba: &Gba) {
        if !self.controller.is_paused() {
            self.controller.enter_debugger(gba);
        }
        self.controller.continue_from_debugger(gba);
    }

    pub fn step_into(&mut self, gba: &mut Gba) {
        self.controller.step_into(gba);
    }

    pub fn step_over(&mut self, gba: &mut Gba) {
        self.controller.step_over(gba);
    }

    pub fn run_to(&mut self, gba: &mut Gba, button: RunToButton) {
        let mut action = GbaDebuggerUiAction::default();
        match button {
            RunToButton::NextFrame => action.run_to_next_frame = true,
            RunToButton::NextScanline => action.run_to_next_scanline = true,
            RunToButton::VBlank => action.run_to_vblank = true,
            RunToButton::HBlank => action.run_to_hblank = true,
            RunToButton::Timer => action.run_to_timer = true,
        }
        self.controller.apply_ui_action(gba, action);
    }

    /// One frame of the game, stopping wherever a breakpoint, step over or
    /// run-to says. A paused game does not run.
    pub fn run_frame(&mut self, gba: &mut Gba) {
        if self.controller.is_paused() {
            return;
        }
        self.controller.run_frame(gba, &mut |_| {});
        if gba.is_ready_to_render() {
            gba.clear_ready_to_render();
        }
        if self.controller.is_paused() {
            self.just_stopped = true;
        }
    }

    /// Whether a running game stopped since the last call: the page then
    /// opens the panel, or redraws it after a step over or run-to.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.just_stopped)
    }

    // ── Breakpoints ────────────────────────────────────────────────────

    /// Add a breakpoint of the picker's kind; `false` when the value is not one.
    pub fn add_breakpoint(&mut self, kind: usize, value: &str) -> bool {
        let Some(kind) = parse_breakpoint(kind, value) else {
            return false;
        };
        self.controller.breakpoints_mut().add(kind);
        true
    }

    pub fn remove_breakpoint(&mut self, index: usize) {
        self.controller.breakpoints_mut().remove(index);
    }

    pub fn set_breakpoint_enabled(&mut self, index: usize, enabled: bool) {
        let list = self.controller.breakpoints_mut();
        if enabled {
            list.enable(index);
        } else {
            list.disable(index);
        }
    }

    // ── Memory and Memory Watch ────────────────────────────────────────

    /// Go: show memory from the typed address; `false` when it is not one.
    pub fn memory_go(&mut self, text: &str) -> bool {
        let Some(address) = parse_gba_address(text) else {
            return false;
        };
        self.view.set_memory_base(address);
        true
    }

    pub fn memory_nudge(&mut self, delta: i32) {
        self.view.nudge_memory_base(delta);
    }

    /// Pick a region by its index in the region picker.
    pub fn memory_pick_region(&mut self, index: usize) {
        if let Some(region) = MemoryRegion::ALL.get(index) {
            self.view.pick_region(*region);
        }
    }

    /// Add a watch of `bits` (8, 16, 32); `false` when the address is not one.
    pub fn watch_add(&mut self, text: &str, bits: u8) -> bool {
        let Some(address) = parse_gba_address(text) else {
            return false;
        };
        self.view.add_watch(Watch {
            address,
            size: watch_size(bits),
        });
        true
    }

    /// Change a watch's address; `false` when the text is not one.
    pub fn watch_update(&mut self, index: usize, text: &str) -> bool {
        let Some(address) = parse_gba_address(text) else {
            return false;
        };
        self.view.update_watch_address(index, address);
        true
    }

    pub fn watch_set_size(&mut self, index: usize, bits: u8) {
        self.view.set_watch_size(index, watch_size(bits));
    }

    pub fn watch_remove(&mut self, index: usize) {
        self.view.remove_watch(index);
    }

    // ── Kept in the browser ────────────────────────────────────────────

    /// The breakpoints and watches as the desktop's `.debug` text; empty when
    /// there are none, so the page can forget the game's entry.
    pub fn saved_text(&self) -> String {
        persist::to_debug_text(self.controller.breakpoints(), self.view.watches())
    }

    /// Bring back what [`Self::saved_text`] gave.
    pub fn restore_text(&mut self, text: &str) {
        let (breakpoints, watches) = persist::from_debug_text(text);
        *self.controller.breakpoints_mut() = breakpoints;
        self.view.set_watches(watches);
    }

    // ── What the panel shows ───────────────────────────────────────────

    /// Everything the panel draws, as JSON, in the desktop's words.
    pub fn snapshot_json(&self, gba: &mut Gba) -> String {
        let snap = self.view.snapshot(gba, self.controller.trace());
        let code_line = |line| format_code_line(line);
        let disasm: Vec<_> = snap
            .disasm
            .iter()
            .map(|line| json!({"text": code_line(line), "current": line.is_current}))
            .collect();
        let trace: Vec<String> = snap.trace.iter().map(code_line).collect();
        let memory_lines: Vec<String> = snap
            .memory
            .chunks(16)
            .enumerate()
            .map(|(row, bytes)| {
                format_memory_line(snap.memory_base.wrapping_add(row as u32 * 16), bytes)
            })
            .collect();
        let region = MemoryRegion::ALL
            .iter()
            .position(|r| *r == snap.memory_region)
            .unwrap_or(0);
        let watches: Vec<_> = snap
            .watches
            .iter()
            .zip(&snap.watch_values)
            .map(|(watch, value)| {
                json!({
                    "address": format!("{:08X}", watch.address),
                    "size": watch.size.bytes() * 8,
                    "value": format_watch_value(watch.size, *value),
                })
            })
            .collect();
        let breakpoints: Vec<_> = self
            .controller
            .breakpoints()
            .iter()
            .map(|bp| json!({"label": format_breakpoint(&bp.kind), "enabled": bp.enabled}))
            .collect();
        json!({
            "heading": disassembly_heading(snap.thumb),
            "disasm": disasm,
            "trace": trace,
            "register_cells": format_register_cells(&snap.regs),
            "register_lines": [
                format_cpsr_line(snap.cpsr),
                format_mode_line(snap.cpsr),
                format_spsr_line(snap.cpsr, snap.spsr),
                format_cycles_line(snap.cycles, snap.frame),
                format_scanline_line(snap.scanline, snap.dot),
                format_interrupt_line(snap.ime, snap.ie, snap.if_flags, snap.halted),
            ],
            "banked": format_banked_lines(&snap.banked),
            "memory": {
                "region": region,
                "base": format!("{:08X}", snap.memory_base),
                "lines": memory_lines,
            },
            "watches": watches,
            "breakpoints": breakpoints,
            "hit": self.controller.hit_breakpoint().map(|kind| format_breakpoint(&kind)),
        })
        .to_string()
    }
}

/// A size picker's bits as a watch size; anything else reads a byte.
fn watch_size(bits: u8) -> WatchSize {
    WatchSize::from_label(&bits.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::debugging::test_support::{CODE, LOOP, MOV_R0_0, gba_running_thumb};
    use serde_json::Value;

    fn snap(dbg: &GbaWebDebugger, gba: &mut Gba) -> Value {
        serde_json::from_str(&dbg.snapshot_json(gba)).expect("valid JSON")
    }

    fn run_frames(dbg: &mut GbaWebDebugger, gba: &mut Gba, frames: u32) {
        for _ in 0..frames {
            dbg.run_frame(gba);
        }
    }

    #[test]
    fn opening_pauses_and_the_trace_is_empty() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaWebDebugger::default();
        assert!(!dbg.is_open());
        dbg.open(&gba);
        assert!(dbg.is_open() && dbg.is_paused());
        let pc = gba.cpu().regs.r[15];
        dbg.run_frame(&mut gba);
        assert_eq!(gba.cpu().regs.r[15], pc, "a paused game does not run");
        let s = snap(&dbg, &mut gba);
        assert_eq!(s["trace"], json!([]));
        assert_eq!(s["hit"], Value::Null);
        assert_eq!(s["breakpoints"], json!([]));
        assert!(
            !dbg.take_stop(),
            "opening is not a stop the page must react to"
        );
    }

    #[test]
    fn snapshot_carries_the_desktop_words() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaWebDebugger::default();
        dbg.open(&gba);
        dbg.step_into(&mut gba);
        let s = snap(&dbg, &mut gba);
        assert_eq!(s["heading"], "Disassembly — Thumb");
        let current: Vec<&Value> = s["disasm"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["current"] == true)
            .collect();
        assert_eq!(current.len(), 1);
        assert!(
            current[0]["text"]
                .as_str()
                .unwrap()
                .starts_with(&format!("T {:08X}: E7FE", CODE + 2)),
            "{}",
            current[0]["text"]
        );
        assert_eq!(s["trace"].as_array().unwrap().len(), 1);
        assert!(s["trace"][0].as_str().unwrap().contains("mov r0, #0"));
        assert_eq!(s["register_cells"].as_array().unwrap().len(), 16);
        assert_eq!(
            s["register_cells"][15],
            format!("pc: {:08X}", CODE + 2).as_str()
        );
        assert!(
            s["register_lines"][0]
                .as_str()
                .unwrap()
                .starts_with("CPSR: ")
        );
        assert_eq!(s["register_lines"].as_array().unwrap().len(), 6);
        assert_eq!(s["banked"].as_array().unwrap().len(), 5);
        assert_eq!(s["memory"]["region"], 2, "IWRAM is the view's first region");
        assert_eq!(s["memory"]["base"], "03000000");
        assert_eq!(s["memory"]["lines"].as_array().unwrap().len(), 16);
    }

    #[test]
    fn breakpoints_are_added_named_toggled_and_removed() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        assert!(dbg.add_breakpoint(0, "08000124"));
        assert!(dbg.add_breakpoint(2, "3007ff0"));
        assert!(!dbg.add_breakpoint(0, "nope"), "a bad value adds nothing");
        assert!(!dbg.add_breakpoint(1, "1F"), "cycles are decimal");
        dbg.set_breakpoint_enabled(1, false);
        assert_eq!(
            snap(&dbg, &mut gba)["breakpoints"],
            json!([
                {"label": "PC 08000124", "enabled": true},
                {"label": "Write 03007FF0", "enabled": false},
            ])
        );
        dbg.remove_breakpoint(0);
        assert_eq!(
            snap(&dbg, &mut gba)["breakpoints"],
            json!([{"label": "Write 03007FF0", "enabled": false}])
        );
    }

    #[test]
    fn a_breakpoint_hit_stops_names_itself_and_is_reported_once() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, 0x2101, LOOP]);
        let mut dbg = GbaWebDebugger::default();
        assert!(dbg.add_breakpoint(0, &format!("{:08X}", CODE + 2)));
        run_frames(&mut dbg, &mut gba, 2);
        assert!(dbg.is_open() && dbg.is_paused());
        assert_eq!(gba.cpu().regs.r[15], CODE + 2);
        assert!(dbg.take_stop());
        assert!(!dbg.take_stop(), "reported once");
        assert_eq!(
            snap(&dbg, &mut gba)["hit"],
            format!("PC {:08X}", CODE + 2).as_str()
        );
        dbg.step_into(&mut gba);
        assert_eq!(snap(&dbg, &mut gba)["hit"], Value::Null);
    }

    #[test]
    fn a_run_to_reports_its_stop() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        dbg.open(&gba);
        dbg.run_to(&mut gba, RunToButton::NextScanline);
        run_frames(&mut dbg, &mut gba, 1);
        assert!(dbg.is_paused());
        assert!(dbg.take_stop());
        assert_eq!(snap(&dbg, &mut gba)["hit"], Value::Null);
    }

    #[test]
    fn continue_during_a_run_to_lets_the_game_run_on() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        dbg.open(&gba);
        dbg.run_to(&mut gba, RunToButton::NextFrame);
        dbg.continue_run(&gba);
        run_frames(&mut dbg, &mut gba, 3);
        assert!(!dbg.is_paused(), "the run-to was given up");
        assert!(!dbg.take_stop());
    }

    #[test]
    fn a_step_during_a_run_to_takes_over_where_the_game_is() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        dbg.open(&gba);
        dbg.run_to(&mut gba, RunToButton::Timer);
        run_frames(&mut dbg, &mut gba, 2);
        assert!(
            !dbg.is_paused(),
            "no timer runs, so the run-to is still on its way"
        );
        dbg.step_into(&mut gba);
        assert!(dbg.is_open() && dbg.is_paused());
        run_frames(&mut dbg, &mut gba, 2);
        assert!(
            !dbg.take_stop(),
            "the step's stop is drawn by the panel itself"
        );
    }

    #[test]
    fn run_to_buttons_are_numbered_in_panel_order() {
        assert_eq!(RunToButton::from_index(0), Some(RunToButton::NextFrame));
        assert_eq!(RunToButton::from_index(4), Some(RunToButton::Timer));
        assert_eq!(RunToButton::from_index(5), None);
    }

    #[test]
    fn memory_go_refuses_a_bad_address_and_shows_dashes_in_a_gap() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        assert!(!dbg.memory_go("zz"));
        assert_eq!(snap(&dbg, &mut gba)["memory"]["base"], "03000000");
        assert!(dbg.memory_go("00004000"));
        let s = snap(&dbg, &mut gba);
        assert_eq!(s["memory"]["base"], "00004000");
        assert_eq!(
            s["memory"]["lines"][0],
            format!("00004000: {}", ["--"; 16].join(" ")).as_str()
        );
        dbg.memory_nudge(16);
        assert_eq!(snap(&dbg, &mut gba)["memory"]["base"], "00004010");
        dbg.memory_pick_region(7);
        let s = snap(&dbg, &mut gba);
        assert_eq!(s["memory"]["region"], 7);
        assert_eq!(s["memory"]["base"], "08000000");
    }

    #[test]
    fn watches_round_down_pad_to_their_size_and_show_dashes_where_nothing_is() {
        use crate::gba::cpu::Bus;
        let mut gba = gba_running_thumb(&[LOOP]);
        gba.bus_mut().write32(0x0300_0000, 0x1234_5678);
        let mut dbg = GbaWebDebugger::default();
        assert!(dbg.watch_add("03000003", 32));
        assert!(dbg.watch_add("03000001", 8));
        assert!(!dbg.watch_add("nope", 8));
        assert!(dbg.watch_add("00004000", 16));
        assert_eq!(
            snap(&dbg, &mut gba)["watches"],
            json!([
                {"address": "03000003", "size": 32, "value": "= 12345678"},
                {"address": "03000001", "size": 8, "value": "= 56"},
                {"address": "00004000", "size": 16, "value": "= ----"},
            ])
        );
        assert!(!dbg.watch_update(1, "zz"));
        assert!(dbg.watch_update(1, "3000000"));
        dbg.watch_set_size(1, 16);
        dbg.watch_remove(2);
        assert_eq!(
            snap(&dbg, &mut gba)["watches"],
            json!([
                {"address": "03000003", "size": 32, "value": "= 12345678"},
                {"address": "03000000", "size": 16, "value": "= 5678"},
            ])
        );
    }

    #[test]
    fn saved_text_brings_back_breakpoints_and_watches() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaWebDebugger::default();
        assert_eq!(dbg.saved_text(), "", "nothing to keep");
        assert!(dbg.add_breakpoint(0, "08000124"));
        dbg.set_breakpoint_enabled(0, false);
        assert!(dbg.add_breakpoint(3, "61"));
        assert!(dbg.watch_add("03007FF0", 16));
        let text = dbg.saved_text();

        let mut again = GbaWebDebugger::default();
        again.restore_text(&text);
        assert_eq!(
            snap(&again, &mut gba)["breakpoints"],
            snap(&dbg, &mut gba)["breakpoints"]
        );
        assert_eq!(
            snap(&again, &mut gba)["watches"],
            snap(&dbg, &mut gba)["watches"]
        );
    }
}
