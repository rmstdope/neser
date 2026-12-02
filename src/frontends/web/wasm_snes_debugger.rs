//! The browser's SNES debugger: the desktop's controller and view states, for
//! the main 65816 (nr-hhfy.1) and the audio SPC700 (nr-hhfy.5), behind the web
//! panel (nr-hhfy.3, nr-hhfy.6). Plain Rust, so it is tested on the host;
//! `WasmSnes` owns one and hands each `debugger_*` call to it.
//!
//! The panel shows one processor at a time, and every call acts on the one
//! shown. Every string it shows comes from the desktop's `format_*` functions
//! through [`SnesWebDebugger::snapshot_json`], so both frontends use the same words.

use crate::platform::debugging::breakpoints::{BreakpointAddr, BreakpointList};
use crate::platform::emulator::Emulator;
use crate::snes::console::Snes;
use crate::snes::debugging::controller::{
    SnesDebuggerController, SnesDebuggerUiAction, irq_timer_off,
};
use crate::snes::debugging::disasm::CodeLine;
use crate::snes::debugging::input::{
    breakpoint_label, parse_breakpoint, parse_snes_address, parse_spc_breakpoint,
    spc_breakpoint_label,
};
use crate::snes::debugging::persist::{self, SnesDebugFile};
use crate::snes::debugging::snapshot::{
    MemoryRegion, SnesDebuggerViewState, Watch, WatchSize, format_code_line, format_memory_line,
    format_watch_address, format_watch_value,
};
use crate::snes::debugging::spc_snapshot::{
    SpcDebuggerViewState, SpcMemoryRegion, format_spc_address, format_spc_code_line,
};
use serde_json::{Value, json};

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

/// One processor's code and registers as the panel shows them.
struct Machine {
    heading: String,
    disasm: Vec<Value>,
    trace: Vec<String>,
    register_lines: Vec<String>,
}

/// The debugger of the game in one `WasmSnes`; a new game starts a new one.
pub struct SnesWebDebugger {
    controller: SnesDebuggerController,
    view: SnesDebuggerViewState,
    spc_view: SpcDebuggerViewState,
    /// Whether the panel shows the SPC700 rather than the 65816.
    spc700_shown: bool,
    /// The 65816's and the SPC700's code and registers as a stopped game was
    /// last released, shown while it runs: both views then show that one
    /// moment, and never an SPC700 in the middle of an instruction.
    at_stop: Option<[Machine; 2]>,
    /// A running game stopped since the page last asked.
    just_stopped: bool,
}

impl Default for SnesWebDebugger {
    fn default() -> Self {
        Self {
            controller: SnesDebuggerController::new(false),
            view: SnesDebuggerViewState::default(),
            spc_view: SpcDebuggerViewState::default(),
            spc700_shown: false,
            at_stop: None,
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
        self.follow_stop();
    }

    /// The `SPC700` button: show the audio processor, or the 65816.
    pub fn show_spc700(&mut self, shown: bool) {
        self.spc700_shown = shown;
    }

    /// A breakpoint shows its processor, the SPC700 first where both hit, as
    /// the desktop brings its window to the front. Any other stop stays on
    /// the processor shown.
    fn follow_stop(&mut self) {
        if self.controller.take_spc_breakpoint_stop() {
            self.spc700_shown = true;
        } else if self.controller.hit_breakpoint().is_some() {
            self.spc700_shown = false;
        }
    }

    /// A stopped game is about to be released: keep what both views show.
    fn keep_stop(&mut self, snes: &Snes) {
        if self.controller.is_paused() {
            let machines = self.machine(snes, false).zip(self.machine(snes, true));
            self.at_stop = machines.map(|(cpu, spc)| [cpu, spc]);
        }
    }

    /// Continue: close and run on. A step over or run-to still in flight is
    /// given up, so nothing stops the game until a breakpoint does.
    pub fn continue_run(&mut self, snes: &mut Snes) {
        self.keep_stop(snes);
        if !self.controller.is_paused() {
            self.controller.enter_debugger(snes);
        }
        self.controller.continue_from_debugger(snes);
        // Giving up a step over or run-to can settle the SPC700 onto a
        // breakpoint: the released game has nothing to show for it.
        self.controller.take_spc_breakpoint_stop();
    }

    /// The game was reset: see [`SnesDebuggerController::game_reset`].
    pub fn game_reset(&mut self, snes: &mut Snes) {
        self.controller.game_reset(snes);
        self.follow_stop();
    }

    /// One instruction of the processor shown.
    pub fn step_into(&mut self, snes: &mut Snes) {
        if self.spc700_shown {
            self.controller.spc_step_into(snes);
        } else {
            self.controller.step_into(snes);
        }
        self.follow_stop();
    }

    /// Step past a call of the processor shown.
    pub fn step_over(&mut self, snes: &mut Snes) {
        self.keep_stop(snes);
        if self.spc700_shown {
            self.controller.spc_step_over(snes);
        } else {
            self.controller.step_over(snes);
        }
        self.follow_stop();
    }

    pub fn run_to(&mut self, snes: &mut Snes, button: RunToButton) {
        self.keep_stop(snes);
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
            self.follow_stop();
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
        if self.spc700_shown {
            let kind = parse_spc_breakpoint(kind, value);
            kind.map(|kind| self.controller.spc_breakpoints_mut().add(kind))
                .is_some()
        } else {
            let kind = parse_breakpoint(kind, value);
            kind.map(|kind| self.controller.breakpoints_mut().add(kind))
                .is_some()
        }
    }

    pub fn remove_breakpoint(&mut self, index: usize) {
        if self.spc700_shown {
            self.controller.spc_breakpoints_mut().remove(index);
        } else {
            self.controller.breakpoints_mut().remove(index);
        }
    }

    pub fn set_breakpoint_enabled(&mut self, index: usize, enabled: bool) {
        if self.spc700_shown {
            set_enabled(self.controller.spc_breakpoints_mut(), index, enabled);
        } else {
            set_enabled(self.controller.breakpoints_mut(), index, enabled);
        }
    }

    // ── Memory and Memory Watch ────────────────────────────────────────

    /// An address typed for the processor shown, in its Memory box.
    fn memory_address(&self, text: &str) -> Option<u32> {
        if self.spc700_shown {
            let region = self.spc_view.memory_region();
            region.parse_address(text).map(u32::from)
        } else {
            parse_snes_address(text)
        }
    }

    /// An address typed for a watch: the SPC700's are over audio RAM,
    /// whatever its Memory panel shows.
    fn watch_address(&self, text: &str) -> Option<u32> {
        if self.spc700_shown {
            SpcMemoryRegion::AudioRam.parse_address(text).map(u32::from)
        } else {
            parse_snes_address(text)
        }
    }

    /// Go: show memory from the typed address; `false` when it is not one.
    pub fn memory_go(&mut self, text: &str) -> bool {
        let Some(address) = self.memory_address(text) else {
            return false;
        };
        if self.spc700_shown {
            self.spc_view.set_memory_base(address as u16);
        } else {
            self.view.set_memory_base(address);
        }
        true
    }

    pub fn memory_nudge(&mut self, delta: i32) {
        if self.spc700_shown {
            self.spc_view.nudge_memory_base(delta);
        } else {
            self.view.nudge_memory_base(delta);
        }
    }

    /// Pick a region by its index in the region picker; Save RAM goes where
    /// the game keeps it.
    pub fn memory_pick_region(&mut self, index: usize, snes: &Snes) {
        if self.spc700_shown {
            if let Some(region) = SpcMemoryRegion::ALL.get(index) {
                self.spc_view.pick_region(*region);
            }
        } else if let Some(region) = MemoryRegion::ALL.get(index) {
            self.view.pick_region(*region, snes.sram_cpu_address());
        }
    }

    /// Add a watch of `bits` (8, 16, 32); `false` when the address is not one.
    pub fn watch_add(&mut self, text: &str, bits: u8) -> bool {
        let Some(address) = self.watch_address(text) else {
            return false;
        };
        let watch = Watch {
            address,
            size: WatchSize::from_bits(bits),
        };
        if self.spc700_shown {
            self.spc_view.add_watch(watch);
        } else {
            self.view.add_watch(watch);
        }
        true
    }

    /// Change a watch's address; `false` when the text is not one.
    pub fn watch_update(&mut self, index: usize, text: &str) -> bool {
        let Some(address) = self.watch_address(text) else {
            return false;
        };
        if self.spc700_shown {
            self.spc_view.update_watch_address(index, address);
        } else {
            self.view.update_watch_address(index, address);
        }
        true
    }

    pub fn watch_set_size(&mut self, index: usize, bits: u8) {
        let size = WatchSize::from_bits(bits);
        if self.spc700_shown {
            self.spc_view.set_watch_size(index, size);
        } else {
            self.view.set_watch_size(index, size);
        }
    }

    pub fn watch_remove(&mut self, index: usize) {
        if self.spc700_shown {
            self.spc_view.remove_watch(index);
        } else {
            self.view.remove_watch(index);
        }
    }

    // ── Kept in the browser ────────────────────────────────────────────

    /// Both processors' breakpoints and watches as the desktop's `.debug`
    /// text; empty when there are none, so the page can forget the game's entry.
    pub fn saved_text(&self) -> String {
        persist::to_debug_text(&SnesDebugFile {
            cpu_breakpoints: self.controller.breakpoints().clone(),
            cpu_watches: self.view.watches().to_vec(),
            spc_breakpoints: self.controller.spc_breakpoints().clone(),
            spc_watches: self.spc_view.watches().to_vec(),
        })
    }

    /// Bring back what [`Self::saved_text`] gave.
    pub fn restore_text(&mut self, text: &str) {
        let file = persist::from_debug_text(text);
        *self.controller.breakpoints_mut() = file.cpu_breakpoints;
        *self.controller.spc_breakpoints_mut() = file.spc_breakpoints;
        self.view.set_watches(file.cpu_watches);
        self.spc_view.set_watches(file.spc_watches);
    }

    // ── What the panel shows ───────────────────────────────────────────

    /// A processor's code and registers as they stand now.
    fn machine(&self, snes: &Snes, spc700: bool) -> Option<Machine> {
        let lines = |disasm: &[CodeLine], trace: &[CodeLine], format: fn(&CodeLine) -> String| {
            let disasm = disasm
                .iter()
                .map(|line| json!({"text": format(line), "current": line.is_current}))
                .collect();
            (disasm, trace.iter().map(format).collect())
        };
        if spc700 {
            let snap = self.spc_view.snapshot(snes, self.controller.spc_trace())?;
            let (disasm, trace) = lines(&snap.disasm, &snap.trace, format_spc_code_line);
            Some(Machine {
                heading: "Disassembly".to_string(),
                disasm,
                trace,
                register_lines: snap.register_lines().to_vec(),
            })
        } else {
            let snap = self.view.snapshot(snes, self.controller.trace())?;
            let (disasm, trace) = lines(&snap.disasm, &snap.trace, format_code_line);
            Some(Machine {
                heading: snap.heading(),
                disasm,
                trace,
                register_lines: snap.register_lines().to_vec(),
            })
        }
    }

    /// The Memory and Memory Watch panels of the processor shown, which read
    /// the machine as it is now.
    fn memory_and_watches(&self, snes: &Snes) -> Option<(Value, Vec<Value>)> {
        let row = |address: String, watch: &Watch, value: Option<u32>| {
            json!({
                "address": address,
                "size": watch.size.bytes() * 8,
                "value": format_watch_value(watch.size, value),
            })
        };
        if self.spc700_shown {
            let snap = self.spc_view.snapshot(snes, self.controller.spc_trace())?;
            let region = SpcMemoryRegion::ALL
                .iter()
                .position(|r| *r == snap.memory_region);
            let memory = json!({
                "region": region.unwrap_or(0),
                "base": format_spc_address(u32::from(snap.memory_base)),
                "lines": snap.memory_lines(),
            });
            let watches = snap.watches.iter().zip(&snap.watch_values);
            let watches = watches
                .map(|(w, value)| row(format_spc_address(w.address), w, *value))
                .collect();
            Some((memory, watches))
        } else {
            let snap = self.view.snapshot(snes, self.controller.trace())?;
            let region = MemoryRegion::ALL
                .iter()
                .position(|r| *r == snap.memory_region);
            let memory_lines: Vec<String> = snap
                .memory
                .chunks(16)
                .enumerate()
                .map(|(row, bytes)| {
                    format_memory_line(snap.memory_base.wrapping_add(row as u32 * 16), bytes)
                })
                .collect();
            let memory = json!({
                "region": region.unwrap_or(0),
                "base": format_watch_address(snap.memory_base),
                "lines": memory_lines,
            });
            let watches = snap.watches.iter().zip(&snap.watch_values);
            let watches = watches
                .map(|(w, value)| row(format_watch_address(w.address), w, *value))
                .collect();
            Some((memory, watches))
        }
    }

    /// The breakpoints of the processor shown, and the one of them the game is
    /// stopped at.
    fn breakpoint_rows(&self) -> (Vec<Value>, Option<String>) {
        let row = |label: String, enabled: bool| json!({"label": label, "enabled": enabled});
        if self.spc700_shown {
            let list = self.controller.spc_breakpoints().iter();
            let hit = self.controller.spc_hit_breakpoint();
            (
                list.map(|bp| row(spc_breakpoint_label(&bp.kind), bp.enabled))
                    .collect(),
                hit.map(|kind| spc_breakpoint_label(&kind)),
            )
        } else {
            let list = self.controller.breakpoints().iter();
            let hit = self.controller.hit_breakpoint();
            (
                list.map(|bp| row(breakpoint_label(&bp.kind), bp.enabled))
                    .collect(),
                hit.map(|kind| breakpoint_label(&kind)),
            )
        }
    }

    /// Everything the panel draws, as JSON, in the desktop's words; `null`
    /// with no game.
    pub fn snapshot_json(&self, snes: &Snes) -> String {
        let live;
        let machine = match &self.at_stop {
            Some(held) if !self.controller.is_paused() => &held[usize::from(self.spc700_shown)],
            _ => {
                let Some(machine) = self.machine(snes, self.spc700_shown) else {
                    return "null".to_string();
                };
                live = machine;
                &live
            }
        };
        let Some((memory, watches)) = self.memory_and_watches(snes) else {
            return "null".to_string();
        };
        let (breakpoints, hit) = self.breakpoint_rows();
        json!({
            "spc700": self.spc700_shown,
            "heading": machine.heading,
            "disasm": machine.disasm,
            "trace": machine.trace,
            "register_lines": machine.register_lines,
            "memory": memory,
            "watches": watches,
            "breakpoints": breakpoints,
            "hit": hit,
        })
        .to_string()
    }
}

/// Switch the breakpoint at `index` on or off.
fn set_enabled<A: BreakpointAddr>(list: &mut BreakpointList<A>, index: usize, enabled: bool) {
    if enabled {
        list.enable(index);
    } else {
        list.disable(index);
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
                .starts_with("NMI: off  IRQ: off  TIMEUP: clear  State: Running")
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

    // ── The SPC700 view (nr-hhfy.6) ────────────────────────────────────

    /// `mov a,#$05`, `call $0210`, `sleep`; at $0210 `nop`, `ret`.
    fn spc_program(snes: &mut Snes) {
        let mut code = [0u8; 0x12];
        code[..6].copy_from_slice(&[0xE8, 0x05, 0x3F, 0x10, 0x02, 0xEF]);
        code[0x10..].copy_from_slice(&[0x00, 0x6F]);
        snes.load_spc_program_for_test(0x0200, &code);
    }

    /// A debugger showing the SPC700, held at the start of [`spc_program`].
    fn on_the_spc700() -> (SnesWebDebugger, Snes) {
        let mut snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        dbg.open(&mut snes);
        spc_program(&mut snes);
        dbg.show_spc700(true);
        (dbg, snes)
    }

    #[test]
    fn the_spc700_view_shows_the_desktop_words() {
        let (mut dbg, mut snes) = on_the_spc700();
        dbg.step_into(&mut snes);
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], true);
        assert_eq!(s["heading"], "Disassembly");
        assert_eq!(s["trace"], json!(["0200: E8 05     mov a,#$05"]));
        let current: Vec<&Value> = s["disasm"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["current"] == true)
            .collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0]["text"], "0202: 3F 10 02  call $0210");
        let lines = s["register_lines"].as_array().unwrap();
        assert_eq!(lines.len(), 10);
        assert_eq!(lines[0], "A: 05    X: 00    Y: 00    SP: EF");
        assert_eq!(lines[1], "YA: 0005         PC: 0202");
        assert_eq!(lines[9], "State: Running");
        assert_eq!(s["memory"]["region"], 0);
        assert_eq!(s["memory"]["base"], "0000");
        assert_eq!(s["memory"]["lines"].as_array().unwrap().len(), 16);

        dbg.show_spc700(false);
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], false);
        assert!(
            s["register_lines"][2]
                .as_str()
                .unwrap()
                .starts_with("PC: 0080")
        );
    }

    #[test]
    fn step_over_on_the_spc700_runs_the_whole_call() {
        let (mut dbg, mut snes) = on_the_spc700();
        dbg.step_into(&mut snes);
        dbg.step_over(&mut snes);
        assert!(!dbg.is_paused(), "the call is on its way");
        run_frames(&mut dbg, &mut snes, 1);
        assert!(dbg.is_paused() && dbg.take_stop());
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], true);
        assert_eq!(s["register_lines"][1], "YA: 0005         PC: 0205");
    }

    #[test]
    fn spc700_breakpoints_are_its_own_and_four_digits() {
        let (mut dbg, snes) = on_the_spc700();
        assert!(dbg.add_breakpoint(0, "0813"));
        assert!(dbg.add_breakpoint(2, "0x00f5"));
        assert!(dbg.add_breakpoint(1, "1048576"));
        assert!(dbg.add_breakpoint(3, "60"));
        assert!(!dbg.add_breakpoint(0, "008124"), "six digits add nothing");
        dbg.set_breakpoint_enabled(1, false);
        dbg.remove_breakpoint(3);
        assert_eq!(
            snap(&dbg, &snes)["breakpoints"],
            json!([
                {"label": "PC=0813", "enabled": true},
                {"label": "WR=00F5", "enabled": false},
                {"label": "CYC=1048576", "enabled": true},
            ])
        );
        dbg.show_spc700(false);
        assert_eq!(snap(&dbg, &snes)["breakpoints"], json!([]));
    }

    #[test]
    fn the_spc700_memory_has_audio_ram_and_the_sound_registers() {
        let (mut dbg, snes) = on_the_spc700();
        assert!(dbg.memory_go("0x0200"));
        let s = snap(&dbg, &snes);
        assert_eq!(s["memory"]["base"], "0200");
        assert!(
            s["memory"]["lines"][0]
                .as_str()
                .unwrap()
                .starts_with("0200: E8 05 3F 10 02 EF ")
        );
        assert!(!dbg.memory_go("10000"));
        dbg.memory_pick_region(1, &snes);
        let s = snap(&dbg, &snes);
        assert_eq!(s["memory"]["region"], 1);
        assert_eq!(s["memory"]["base"], "0000");
        let lines = s["memory"]["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 8);
        assert!(lines[7].as_str().unwrap().starts_with("70: "));
        assert!(!dbg.memory_go("80"), "above 7F");
        assert!(dbg.memory_go("7F"));
        dbg.memory_nudge(16);
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "000F");
        dbg.show_spc700(false);
        assert_eq!(snap(&dbg, &snes)["memory"]["base"], "7E0000");
    }

    #[test]
    fn spc700_watches_read_audio_ram() {
        let (mut dbg, snes) = on_the_spc700();
        assert!(dbg.watch_add("0200", 16));
        assert!(!dbg.watch_add("10000", 8));
        assert!(dbg.watch_add("0210", 8));
        assert!(!dbg.watch_update(1, "zz"));
        assert!(dbg.watch_update(1, "0x201"));
        dbg.watch_set_size(1, 32);
        assert_eq!(
            snap(&dbg, &snes)["watches"],
            json!([
                {"address": "0200", "size": 16, "value": "= 05E8"},
                {"address": "0201", "size": 32, "value": "= 02103F05"},
            ])
        );
        dbg.watch_remove(0);
        assert_eq!(snap(&dbg, &snes)["watches"].as_array().unwrap().len(), 1);
        dbg.show_spc700(false);
        assert_eq!(snap(&dbg, &snes)["watches"], json!([]));
    }

    #[test]
    fn saved_text_keeps_both_processors_lists_apart() {
        let (mut dbg, snes) = on_the_spc700();
        assert!(dbg.add_breakpoint(0, "0813"));
        assert!(dbg.watch_add("00F5", 8));
        dbg.show_spc700(false);
        assert!(dbg.add_breakpoint(0, "008124"));
        let text = dbg.saved_text();
        assert_eq!(
            text,
            "pc 0x00008124 enabled\nspc pc 0x0813 enabled\nspc watch 0x00F5 8"
        );

        let mut again = SnesWebDebugger::default();
        again.restore_text(&text);
        assert_eq!(snap(&again, &snes)["breakpoints"][0]["label"], "PC=008124");
        again.show_spc700(true);
        let s = snap(&again, &snes);
        assert_eq!(s["breakpoints"][0]["label"], "PC=0813");
        assert_eq!(s["watches"][0]["address"], "00F5");
        again.restore_text("");
        assert_eq!(snap(&again, &snes)["breakpoints"], json!([]));
        assert_eq!(snap(&again, &snes)["watches"], json!([]));
    }

    #[test]
    fn an_spc700_breakpoint_switches_the_view_and_names_itself() {
        let mut snes = snes_running(&SPIN);
        let mut dbg = SnesWebDebugger::default();
        dbg.show_spc700(true);
        assert!(dbg.add_breakpoint(0, "0202"));
        dbg.show_spc700(false);
        spc_program(&mut snes);
        run_frames(&mut dbg, &mut snes, 1);
        assert!(dbg.is_paused() && dbg.take_stop(), "the panel was closed");
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], true);
        assert_eq!(s["hit"], "PC=0202");
        dbg.show_spc700(false);
        assert_eq!(
            snap(&dbg, &snes)["hit"],
            Value::Null,
            "the 65816 hit nothing"
        );
        dbg.show_spc700(true);
        dbg.step_into(&mut snes);
        assert_eq!(snap(&dbg, &snes)["hit"], Value::Null);
    }

    #[test]
    fn a_65816_step_that_reaches_an_spc700_breakpoint_switches_to_it() {
        let (mut dbg, mut snes) = on_the_spc700();
        assert!(dbg.add_breakpoint(0, "0202"));
        dbg.show_spc700(false);
        for _ in 0..8 {
            dbg.step_into(&mut snes);
            if snap(&dbg, &snes)["spc700"] == true {
                break;
            }
        }
        assert_eq!(snap(&dbg, &snes)["hit"], "PC=0202");
    }

    #[test]
    fn a_65816_breakpoint_brings_the_65816_back() {
        let mut snes = snes_running(&[NOP, SPIN[0], SPIN[1]]);
        let mut dbg = SnesWebDebugger::default();
        assert!(dbg.add_breakpoint(0, "008001"));
        dbg.show_spc700(true);
        run_frames(&mut dbg, &mut snes, 1);
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], false);
        assert_eq!(s["hit"], "PC=008001");
        dbg.show_spc700(true);
        assert_eq!(snap(&dbg, &snes)["hit"], Value::Null);
    }

    #[test]
    fn a_pause_stays_on_the_view_shown() {
        let (mut dbg, mut snes) = on_the_spc700();
        dbg.continue_run(&mut snes);
        run_frames(&mut dbg, &mut snes, 1);
        dbg.open(&mut snes);
        assert_eq!(snap(&dbg, &snes)["spc700"], true);
    }

    #[test]
    fn closing_onto_an_spc700_breakpoint_leaves_the_next_opening_on_the_65816() {
        let (mut dbg, mut snes) = on_the_spc700();
        assert!(dbg.add_breakpoint(0, "0202"));
        dbg.show_spc700(false);
        dbg.run_to(&mut snes, RunToButton::Irq);
        // The panel closes while the SPC700 is in the instruction before the
        // breakpoint: settling it for the close reaches the breakpoint.
        while !snes.spc_in_flight_for_test() {
            snes.run_tick();
        }
        dbg.continue_run(&mut snes);
        dbg.open(&mut snes);
        let s = snap(&dbg, &snes);
        assert_eq!(s["spc700"], false);
        assert_eq!(s["hit"], Value::Null);
    }

    #[test]
    fn a_running_game_shows_the_last_stop_on_both_views() {
        let (mut dbg, mut snes) = on_the_spc700();
        dbg.step_into(&mut snes);
        let machine =
            |s: &Value| ["heading", "disasm", "trace", "register_lines"].map(|key| s[key].clone());
        let spc = machine(&snap(&dbg, &snes));
        dbg.show_spc700(false);
        let cpu = machine(&snap(&dbg, &snes));

        dbg.continue_run(&mut snes);
        run_frames(&mut dbg, &mut snes, 2);
        assert_eq!(machine(&snap(&dbg, &snes)), cpu);
        dbg.show_spc700(true);
        assert_eq!(machine(&snap(&dbg, &snes)), spc);
        // Lists and memory still answer while the game runs.
        assert!(dbg.add_breakpoint(1, "999999999"));
        assert!(dbg.memory_go("0200"));
        let s = snap(&dbg, &snes);
        assert_eq!(s["breakpoints"][0]["label"], "CYC=999999999");
        assert_eq!(s["memory"]["base"], "0200");

        dbg.open(&mut snes);
        assert_ne!(machine(&snap(&dbg, &snes)), spc, "a new stop is shown live");
    }

    #[test]
    fn a_run_to_on_its_way_shows_the_stop_it_left() {
        let (mut dbg, mut snes) = on_the_spc700();
        dbg.step_into(&mut snes);
        let before = snap(&dbg, &snes)["register_lines"].clone();
        dbg.run_to(&mut snes, RunToButton::Irq);
        run_frames(&mut dbg, &mut snes, 2);
        assert!(!dbg.is_paused());
        assert_eq!(snap(&dbg, &snes)["register_lines"], before);
    }
}
