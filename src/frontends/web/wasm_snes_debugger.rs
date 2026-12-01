//! The browser's SNES debugger: the desktop's 65816 controller and view state
//! (nr-hhfy.1) behind the web panel (nr-hhfy.3). Plain Rust, so it is tested
//! on the host; `WasmSnes` owns one and hands each `debugger_*` call to it.
//!
//! Every string the panel shows comes from the desktop's `format_*` functions
//! through [`SnesWebDebugger::snapshot_json`], so both frontends use the same words.

use crate::gba::debugging::persist;
use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::debugging::controller::{
    SnesDebuggerController, SnesDebuggerUiAction, irq_timer_off,
};
use crate::snes::debugging::input::{breakpoint_label, parse_breakpoint, parse_snes_address};
use crate::snes::debugging::snapshot::{
    MemoryRegion, SnesDebuggerViewState, Watch, WatchSize, format_code_line, format_memory_line,
    format_watch_address, format_watch_value,
};
use serde_json::json;

/// The lower row's run-to buttons, in their order on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunToButton {
    NextFrame,
    NextScanline,
    VBlank,
    HBlank,
    Irq,
}

impl RunToButton {
    /// The panel's button index (0 = Run to next frame … 4 = Run to IRQ).
    pub fn from_index(index: u8) -> Option<Self> {
        [
            Self::NextFrame,
            Self::NextScanline,
            Self::VBlank,
            Self::HBlank,
            Self::Irq,
        ]
        .get(usize::from(index))
        .copied()
    }
}

/// The debugger of the game in one `WasmSnes`; a new game starts a new one.
pub struct SnesWebDebugger {
    controller: SnesDebuggerController,
    view: SnesDebuggerViewState,
    /// A running game stopped since the page last asked.
    just_stopped: bool,
}

impl Default for SnesWebDebugger {
    fn default() -> Self {
        Self {
            controller: SnesDebuggerController::new(false),
            view: SnesDebuggerViewState::default(),
            just_stopped: false,
        }
    }
}

impl SnesWebDebugger {
    pub fn is_open(&self) -> bool {
        self.controller.is_debugger_open()
    }

    pub fn is_paused(&self) -> bool {
        self.controller.is_paused()
    }

    /// F5 or the bug button: pause and open.
    pub fn open(&mut self, snes: &mut Snes) {
        self.controller.enter_debugger(snes);
    }

    /// Continue: close and run on. A step over or run-to still in flight is
    /// given up, so nothing stops the game until a breakpoint does.
    pub fn continue_run(&mut self, snes: &mut Snes) {
        if !self.controller.is_paused() {
            self.controller.enter_debugger(snes);
        }
        self.controller.continue_from_debugger(snes);
    }

    /// The game was reset: see [`SnesDebuggerController::game_reset`].
    pub fn game_reset(&mut self, snes: &mut Snes) {
        self.controller.game_reset(snes);
    }

    pub fn step_into(&mut self, snes: &mut Snes) {
        self.controller.step_into(snes);
    }

    pub fn step_over(&mut self, snes: &mut Snes) {
        self.controller.step_over(snes);
    }

    pub fn run_to(&mut self, snes: &mut Snes, button: RunToButton) {
        let mut action = SnesDebuggerUiAction::default();
        match button {
            RunToButton::NextFrame => action.run_to_next_frame = true,
            RunToButton::NextScanline => action.run_to_next_scanline = true,
            RunToButton::VBlank => action.run_to_vblank = true,
            RunToButton::HBlank => action.run_to_hblank = true,
            RunToButton::Irq => action.run_to_irq = true,
        }
        self.controller.apply_ui_action(snes, action);
    }

    /// One frame of the game, stopping wherever a breakpoint, step over or
    /// run-to says. A paused game does not run. The sound made meanwhile
    /// waits in the core for the page to collect after the frame.
    pub fn run_frame(&mut self, snes: &mut Snes) {
        if self.controller.is_paused() {
            return;
        }
        self.controller.run_frame(snes, &mut |_| {});
        if snes.is_ready_to_render() {
            snes.clear_ready_to_render();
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

    /// Whether a Run to IRQ has nothing to stop at: the game has the timer interrupt off.
    pub fn irq_timer_off(&self, snes: &Snes) -> bool {
        irq_timer_off(snes)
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
        let Some(address) = parse_snes_address(text) else {
            return false;
        };
        self.view.set_memory_base(address);
        true
    }

    pub fn memory_nudge(&mut self, delta: i32) {
        self.view.nudge_memory_base(delta);
    }

    /// Pick a region by its index in the region picker; Save RAM goes where
    /// the game keeps it.
    pub fn memory_pick_region(&mut self, index: usize, snes: &Snes) {
        if let Some(region) = MemoryRegion::ALL.get(index) {
            self.view.pick_region(*region, snes.sram_cpu_address());
        }
    }

    /// Add a watch of `bits` (8, 16, 32); `false` when the address is not one.
    pub fn watch_add(&mut self, text: &str, bits: u8) -> bool {
        let Some(address) = parse_snes_address(text) else {
            return false;
        };
        self.view.add_watch(Watch {
            address,
            size: WatchSize::from_bits(bits),
        });
        true
    }

    /// Change a watch's address; `false` when the text is not one.
    pub fn watch_update(&mut self, index: usize, text: &str) -> bool {
        let Some(address) = parse_snes_address(text) else {
            return false;
        };
        self.view.update_watch_address(index, address);
        true
    }

    pub fn watch_set_size(&mut self, index: usize, bits: u8) {
        self.view.set_watch_size(index, WatchSize::from_bits(bits));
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

    /// Everything the panel draws, as JSON, in the desktop's words; `null`
    /// with no game.
    pub fn snapshot_json(&self, snes: &Snes) -> String {
        let Some(snap) = self.view.snapshot(snes, self.controller.trace()) else {
            return "null".to_string();
        };
        let disasm: Vec<_> = snap
            .disasm
            .iter()
            .map(|line| json!({"text": format_code_line(line), "current": line.is_current}))
            .collect();
        let trace: Vec<String> = snap.trace.iter().map(format_code_line).collect();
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
                    "address": format_watch_address(watch.address),
                    "size": watch.size.bytes() * 8,
                    "value": format_watch_value(watch.size, *value),
                })
            })
            .collect();
        let breakpoints: Vec<_> = self
            .controller
            .breakpoints()
            .iter()
            .map(|bp| json!({"label": breakpoint_label(&bp.kind), "enabled": bp.enabled}))
            .collect();
        json!({
            "heading": snap.heading(),
            "disasm": disasm,
            "trace": trace,
            "register_lines": snap.register_lines(),
            "memory": {
                "region": region,
                "base": format_watch_address(snap.memory_base),
                "lines": memory_lines,
            },
            "watches": watches,
            "breakpoints": breakpoints,
            "hit": self.controller.hit_breakpoint().map(|kind| breakpoint_label(&kind)),
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::debugging::test_support::{
        CODE, lorom_with_code, snes_running, snes_with_rom,
    };
    use serde_json::{Value, json};

    const NOP: u8 = 0xEA;
    /// `bra *`: the CPU spins at [`CODE`] + its offset.
    const SPIN: [u8; 2] = [0x80, 0xFE];

    fn snap(dbg: &SnesWebDebugger, snes: &Snes) -> Value {
        serde_json::from_str(&dbg.snapshot_json(snes)).expect("valid JSON")
    }

    fn run_frames(dbg: &mut SnesWebDebugger, snes: &mut Snes, frames: u32) {
        for _ in 0..frames {
            dbg.run_frame(snes);
        }
    }

    fn pc(snes: &Snes) -> u32 {
        snes.debug_probe().unwrap().pc24()
    }

    #[test]
    fn opening_pauses_and_the_trace_is_empty() {
        let mut snes = snes_running(&[NOP, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        assert!(!dbg.is_open());
        dbg.open(&mut snes);
        assert!(dbg.is_open() && dbg.is_paused());
        let before = pc(&snes);
        dbg.run_frame(&mut snes);
        assert_eq!(pc(&snes), before, "a paused game does not run");
        let s = snap(&dbg, &snes);
        assert_eq!(s["trace"], json!([]));
        assert_eq!(s["hit"], Value::Null);
        assert_eq!(s["breakpoints"], json!([]));
        assert!(!dbg.take_stop(), "opening is not a stop the page reacts to");
    }

    #[test]
    fn a_reset_shows_the_restarted_game_held_with_breakpoints_and_watches_kept() {
        let mut snes = snes_running(&[NOP, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.add_breakpoint(0, "008001"));
        assert!(dbg.watch_add("7E0010", 8));
        assert!(dbg.memory_go("7E0100"));
        run_frames(&mut dbg, &mut snes, 2);
        assert_eq!(snap(&dbg, &snes)["hit"], "PC=008001");

        snes.reset(true);
        dbg.game_reset(&mut snes);
        run_frames(&mut dbg, &mut snes, 1);

        assert!(dbg.is_open() && dbg.is_paused());
        let s = snap(&dbg, &snes);
        assert_eq!(pc(&snes), CODE);
        assert_eq!(
            s["heading"],
            "Disassembly — emulation · A 8-bit · X/Y 8-bit"
        );
        let current = s["disasm"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["current"] == true)
            .expect("a current line");
        assert_eq!(
            current["text"],
            format!("{CODE:06X}: EA        nop").as_str()
        );
        assert_eq!(s["register_lines"][2], "PC: 008000 (PB 00)");
        assert_eq!(s["hit"], Value::Null);
        assert_eq!(s["trace"], json!([]));
        assert_eq!(s["breakpoints"][0]["label"], "PC=008001");
        assert_eq!(s["watches"][0]["address"], "7E0010");
        assert_eq!(s["memory"]["base"], "7E0100");
    }

    #[test]
    fn snapshot_carries_the_desktop_words() {
        let mut snes = snes_running(&[NOP, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        dbg.open(&mut snes);
        dbg.step_into(&mut snes);
        let s = snap(&dbg, &snes);
        assert_eq!(
            s["heading"],
            "Disassembly — emulation · A 8-bit · X/Y 8-bit"
        );
        let current: Vec<&Value> = s["disasm"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["current"] == true)
            .collect();
        assert_eq!(current.len(), 1);
        assert_eq!(
            current[0]["text"],
            format!("{:06X}: 80 FE     bra ${:04X}", CODE + 1, CODE + 1).as_str()
        );
        assert_eq!(s["trace"], json!([format!("{CODE:06X}: EA        nop")]));
        let lines = s["register_lines"].as_array().unwrap();
        assert_eq!(lines.len(), 10);
        assert!(lines[0].as_str().unwrap().starts_with("A: "));
        assert_eq!(lines[2], format!("PC: {:06X} (PB 00)", CODE + 1).as_str());
        assert_eq!(lines[3], "");
        assert!(
            lines[4].as_str().unwrap().ends_with("E: emulation"),
            "{}",
            lines[4]
        );
        assert_eq!(lines[5], "Widths: A 8-bit · X/Y 8-bit");
        assert_eq!(lines[6], "");
        assert!(
            lines[9]
                .as_str()
                .unwrap()
                .starts_with("NMI: off  IRQ: off  State: Running")
        );
        assert_eq!(s["memory"]["region"], 0, "WRAM is the view's first region");
        assert_eq!(s["memory"]["base"], "7E0000");
        assert_eq!(s["memory"]["lines"].as_array().unwrap().len(), 16);
        assert!(
            s["memory"]["lines"][0]
                .as_str()
                .unwrap()
                .starts_with("7E0000: ")
        );
    }

    #[test]
    fn breakpoints_are_added_labelled_toggled_and_removed() {
        let snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.add_breakpoint(0, "008124"));
        assert!(dbg.add_breakpoint(2, "0x7e0010"));
        assert!(dbg.add_breakpoint(1, "1834562"));
        assert!(
            !dbg.add_breakpoint(0, "1234567"),
            "seven digits add nothing"
        );
        assert!(!dbg.add_breakpoint(1, "1F"), "cycles are decimal");
        dbg.set_breakpoint_enabled(1, false);
        assert_eq!(
            snap(&dbg, &snes)["breakpoints"],
            json!([
                {"label": "PC=008124", "enabled": true},
                {"label": "WR=7E0010", "enabled": false},
                {"label": "CYC=1834562", "enabled": true},
            ])
        );
        dbg.remove_breakpoint(0);
        assert_eq!(
            snap(&dbg, &snes)["breakpoints"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn a_breakpoint_hit_stops_names_itself_and_is_reported_once() {
        let mut snes = snes_running(&[NOP, NOP, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.add_breakpoint(0, &format!("{:06X}", CODE + 1)));
        run_frames(&mut dbg, &mut snes, 2);
        assert!(dbg.is_open() && dbg.is_paused());
        assert_eq!(pc(&snes), CODE + 1);
        assert!(dbg.take_stop());
        assert!(!dbg.take_stop(), "reported once");
        assert_eq!(
            snap(&dbg, &snes)["hit"],
            format!("PC={:06X}", CODE + 1).as_str()
        );
        dbg.step_into(&mut snes);
        assert_eq!(snap(&dbg, &snes)["hit"], Value::Null);
    }

    #[test]
    fn run_to_irq_waits_while_no_timer_runs_and_a_step_takes_over() {
        let mut snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        dbg.open(&mut snes);
        dbg.run_to(&mut snes, RunToButton::Irq);
        run_frames(&mut dbg, &mut snes, 2);
        assert!(
            !dbg.is_paused(),
            "no timer IRQ is enabled, so the run-to is still on its way"
        );
        dbg.step_into(&mut snes);
        assert!(dbg.is_open() && dbg.is_paused());
        assert!(
            !dbg.take_stop(),
            "the step's stop is drawn by the panel itself"
        );
    }

    #[test]
    fn the_irq_timer_is_off_until_the_game_enables_it() {
        // lda #$20 ; sta $4200 ; bra *
        let mut snes = snes_running(&[0xA9, 0x20, 0x8D, 0x00, 0x42, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.irq_timer_off(&snes));
        dbg.open(&mut snes);
        dbg.step_into(&mut snes);
        dbg.step_into(&mut snes);
        assert!(!dbg.irq_timer_off(&snes));
    }

    #[test]
    fn a_run_to_reports_its_stop() {
        let mut snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        dbg.open(&mut snes);
        dbg.run_to(&mut snes, RunToButton::NextScanline);
        run_frames(&mut dbg, &mut snes, 1);
        assert!(dbg.is_paused());
        assert!(dbg.take_stop());
        assert_eq!(snap(&dbg, &snes)["hit"], Value::Null);
    }

    #[test]
    fn continue_during_a_run_to_lets_the_game_run_on() {
        let mut snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        dbg.open(&mut snes);
        dbg.run_to(&mut snes, RunToButton::NextFrame);
        dbg.continue_run(&mut snes);
        run_frames(&mut dbg, &mut snes, 3);
        assert!(!dbg.is_paused(), "the run-to was given up");
        assert!(!dbg.take_stop());
    }

    #[test]
    fn run_to_buttons_are_numbered_in_panel_order() {
        assert_eq!(RunToButton::from_index(0), Some(RunToButton::NextFrame));
        assert_eq!(RunToButton::from_index(1), Some(RunToButton::NextScanline));
        assert_eq!(RunToButton::from_index(4), Some(RunToButton::Irq));
        assert_eq!(RunToButton::from_index(5), None);
    }

    #[test]
    fn memory_go_refuses_bad_addresses_and_regions_jump() {
        let snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        assert!(!dbg.memory_go("1234567"));
        assert!(!dbg.memory_go("zz"));
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "7E0000");
        assert!(dbg.memory_go("0x7e0010"));
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "7E0010");
        dbg.memory_nudge(-16);
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "7E0000");
        dbg.memory_pick_region(1, &snes);
        let s = snap(&dbg, &snes);
        assert_eq!(
            (s["memory"]["region"].clone(), s["memory"]["base"].clone()),
            (json!(1), json!("008000"))
        );
        dbg.memory_pick_region(3, &snes);
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "002100");
        dbg.memory_pick_region(2, &snes);
        let s = snap(&dbg, &snes);
        assert_eq!(s["memory"]["region"], 2);
        assert_eq!(
            s["memory"]["lines"][0],
            format!("700000: {}", ["--"; 16].join(" ")).as_str(),
            "a game with no Save RAM has nothing there"
        );
    }

    #[test]
    fn save_ram_picks_the_games_own_place() {
        let snes = snes_with_rom(&lorom_with_code(&SPIN, true));
        let mut dbg = SnesWebDebugger::default();
        dbg.memory_pick_region(2, &snes);
        let s = snap(&dbg, &snes);
        assert_eq!(s["memory"]["region"], 2);
        assert!(
            !s["memory"]["lines"][0].as_str().unwrap().contains("--"),
            "{}",
            s["memory"]["lines"][0]
        );
    }

    #[test]
    fn watches_are_six_digits_and_dash_where_nothing_is() {
        let snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.watch_add("7e0010", 16));
        assert!(!dbg.watch_add("nope", 8));
        assert!(dbg.watch_add("700000", 32));
        let s = snap(&dbg, &snes);
        assert_eq!(s["watches"][0]["address"], "7E0010");
        assert_eq!(s["watches"][0]["size"], 16);
        assert_eq!(
            s["watches"][1],
            json!({"address": "700000", "size": 32, "value": "= --------"})
        );
        assert!(!dbg.watch_update(0, "zz"));
        assert!(dbg.watch_update(0, "10"));
        dbg.watch_set_size(0, 8);
        dbg.watch_remove(1);
        let s = snap(&dbg, &snes);
        assert_eq!(s["watches"].as_array().unwrap().len(), 1);
        assert_eq!(s["watches"][0]["address"], "000010");
        assert_eq!(s["watches"][0]["size"], 8);
    }

    #[test]
    fn saved_text_brings_back_breakpoints_and_watches() {
        let snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        assert_eq!(dbg.saved_text(), "", "nothing to keep");
        assert!(dbg.add_breakpoint(0, "008124"));
        dbg.set_breakpoint_enabled(0, false);
        assert!(dbg.add_breakpoint(3, "61"));
        assert!(dbg.watch_add("7E0010", 16));
        let text = dbg.saved_text();

        let mut again = SnesWebDebugger::default();
        again.restore_text(&text);
        assert_eq!(
            snap(&again, &snes)["breakpoints"],
            snap(&dbg, &snes)["breakpoints"]
        );
        assert_eq!(snap(&again, &snes)["watches"], snap(&dbg, &snes)["watches"]);
    }
}
