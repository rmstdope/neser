//! The SNES debugger's CPU window (egui), laid out exactly as the Game Boy
//! Advance's: a row of buttons, a folding Breakpoints section, then
//! Disassembly and CPU Trace on the left, Registers, Memory Watch and Memory
//! on the right. Only what it shows differs: the 65816's registers, six-digit
//! addresses, `Run to IRQ` for `Run to Timer`, and two buttons that open other
//! windows: `SPC700` the audio processor's (nr-hhfy.5) and `PPU Viewer` the
//! SNES PPU Viewer ([`super::ppu_viewer_ui`]). The panels below the buttons are
//! [`super::panels`], shared with the SPC700 window.
//!
//! Drawing reads a [`SnesDebuggerSnapshot`]; what the person changes in the
//! view (memory address and region, watches) is written straight to the
//! [`SnesDebuggerViewState`], and what the game must do (step, continue,
//! breakpoints) comes back as a [`SnesDebuggerUiAction`].

use super::controller::SnesDebuggerUiAction;
use super::input::{BREAKPOINT_KINDS, breakpoint_label, parse_breakpoint, parse_snes_address};
pub(crate) use super::panels::Wait;
use super::panels::{self, Body, PanelBoxes};
use super::snapshot::{
    MemoryRegion, SnesDebuggerSnapshot, SnesDebuggerViewState, Watch, format_code_line,
    format_memory_line, format_watch_address, format_watch_value,
};
use crate::gb::debugging::ui::{
    DEBUGGER_OUTER_MARGIN, apply_debugger_ui_font_scale, debugger_window_frame,
};
use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList};
use crate::platform::debugging::run_to_wait::{RunToEvent, WaitCard};

pub const WINDOW_TITLE: &str = "SNES CPU/PPU Data";
#[cfg(test)]
const INVALID: &str = panels::INVALID;

/// The CPU window's text boxes and inline errors, kept by the frontend.
pub type SnesDebuggerUiState = PanelBoxes;

impl PanelBoxes {
    /// The 65816 breakpoint typed in the add row (see [`PanelBoxes::submit_breakpoint_with`]).
    pub fn submit_breakpoint(&mut self) -> Option<BreakpointKind<u32>> {
        self.submit_breakpoint_with(parse_breakpoint)
    }

    /// The 65816 watch typed in the add row; a bad address shows `Invalid`.
    pub fn submit_watch(&mut self) -> Option<Watch> {
        self.submit_watch_with(parse_snes_address)
    }

    /// The 65816 address typed in the Memory box; a bad one shows `Invalid`.
    pub fn submit_memory_address(&mut self) -> Option<u32> {
        self.submit_memory_address_with(parse_snes_address)
    }
}

/// Draw the window for one frame.
pub fn render(
    ui: &mut egui::Ui,
    snapshot: &SnesDebuggerSnapshot,
    alpha: f32,
    breakpoints: &BreakpointList<u32>,
    view: &mut SnesDebuggerViewState,
    state: &mut SnesDebuggerUiState,
    wait_card: Option<&WaitCard>,
) -> SnesDebuggerUiAction {
    let wait = wait_card.map_or(Wait::None, Wait::Card);
    render_with(ui, snapshot, alpha, breakpoints, view, state, wait)
}

/// Draw the window for one frame, with the waiting card or only its dimming.
pub(crate) fn render_with(
    ui: &mut egui::Ui,
    snapshot: &SnesDebuggerSnapshot,
    alpha: f32,
    breakpoints: &BreakpointList<u32>,
    view: &mut SnesDebuggerViewState,
    state: &mut SnesDebuggerUiState,
    wait: Wait<'_>,
) -> SnesDebuggerUiAction {
    let mut action = SnesDebuggerUiAction::default();
    let content = ui.ctx().content_rect().size();
    let margin = DEBUGGER_OUTER_MARGIN;
    let size = egui::vec2(
        (content.x - 2.0 * margin).max(0.0),
        (content.y - 2.0 * margin).max(0.0),
    );
    egui::Window::new(WINDOW_TITLE)
        .fixed_pos(egui::pos2(margin, margin))
        .fixed_size(size)
        .frame(debugger_window_frame(ui, alpha))
        .show(ui.ctx(), |ui| {
            apply_debugger_ui_font_scale(ui);
            render_buttons(ui, &mut action);
            // Everything from here down is the stop a waiting Run to dims under its card.
            let below_buttons = ui.cursor().top();
            let regions: Vec<&'static str> = MemoryRegion::ALL.iter().map(|r| r.name()).collect();
            let region = MemoryRegion::ALL
                .iter()
                .position(|r| *r == snapshot.memory_region)
                .unwrap_or(0);
            let memory_lines = snapshot
                .memory
                .chunks(16)
                .enumerate()
                .map(|(row, chunk)| {
                    format_memory_line(snapshot.memory_base.wrapping_add(row as u32 * 16), chunk)
                })
                .collect();
            let registers = snapshot.register_lines();
            let body = Body {
                id: "snes",
                breakpoints: breakpoints
                    .iter()
                    .map(|bp| (bp.enabled, breakpoint_label(&bp.kind)))
                    .collect(),
                breakpoint_kinds: &BREAKPOINT_KINDS,
                heading: snapshot.heading(),
                disasm: &snapshot.disasm,
                format_code: format_code_line,
                current_pc: snapshot.probe.pc24(),
                trace: &snapshot.trace,
                registers: &registers,
                watches: &snapshot.watches,
                watch_values: snapshot
                    .watches
                    .iter()
                    .enumerate()
                    .map(|(i, w)| {
                        format_watch_value(w.size, snapshot.watch_values.get(i).copied().flatten())
                    })
                    .collect(),
                format_address: format_watch_address,
                parse_address: parse_snes_address,
                regions,
                region,
                memory_base: snapshot.memory_base,
                memory_lines,
                parse_memory_address: &parse_snes_address,
            };
            let edits = panels::body(ui, &body, state, parse_breakpoint, below_buttons, wait);
            action.add_breakpoint = edits.add_breakpoint;
            action.remove_breakpoint = edits.remove_breakpoint;
            action.enable_breakpoint = edits.enable_breakpoint;
            action.disable_breakpoint = edits.disable_breakpoint;
            if let Some(index) = edits.pick_region {
                view.pick_region(MemoryRegion::ALL[index], snapshot.save_ram);
            }
            if let Some(address) = edits.set_memory_base {
                view.set_memory_base(address);
            }
            if let Some(delta) = edits.nudge_memory_base {
                view.nudge_memory_base(delta);
            }
            if let Some((index, address)) = edits.set_watch_address {
                view.update_watch_address(index, address);
            }
            if let Some((index, size)) = edits.set_watch_size {
                view.set_watch_size(index, size);
            }
            if let Some(index) = edits.remove_watch {
                view.remove_watch(index);
            }
            if let Some(watch) = edits.add_watch {
                view.add_watch(watch);
            }
        });
    action
}

fn render_buttons(ui: &mut egui::Ui, action: &mut SnesDebuggerUiAction) {
    ui.horizontal_wrapped(|ui| {
        action.step_over |= ui.button("Step over").clicked();
        action.step_into |= ui.button("Step into").clicked();
        action.continue_run |= ui.button("Continue").clicked();
        action.run_to_next_frame |= ui.button("Run to next frame").clicked();
        action.run_to_next_scanline |= ui.button("Run to next scanline").clicked();
        action.run_to_vblank |= ui.button("Run to VBlank").clicked();
        action.run_to_hblank |= ui.button("Run to HBlank").clicked();
        action.run_to_irq |= ui.button("Run to IRQ").clicked();
        action.toggle_spc700 |= ui.button("SPC700").clicked();
        action.toggle_ppu_viewer |= ui.button("PPU Viewer").clicked();
        action.decrease_opacity |= ui.button("alpha-").clicked();
        action.increase_opacity |= ui.button("alpha+").clicked();
    });
}

/// What the Run to button pressed this frame waits for; Run to next scanline gets no card.
pub fn run_to_event(action: &SnesDebuggerUiAction) -> Option<RunToEvent> {
    if action.run_to_next_frame {
        Some(RunToEvent::NextFrame)
    } else if action.run_to_vblank {
        Some(RunToEvent::VBlank)
    } else if action.run_to_hblank {
        Some(RunToEvent::HBlank)
    } else if action.run_to_irq {
        Some(RunToEvent::Irq)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::debugging::run_to_wait::wait_card_words;
    use crate::snes::debugging::controller::SnesDebuggerController;
    use crate::snes::debugging::snapshot::WatchSize;
    use crate::snes::debugging::test_support::snes_running;

    /// Every piece of text drawn in one frame of the window.
    fn drawn(
        snapshot: &SnesDebuggerSnapshot,
        breakpoints: &BreakpointList<u32>,
        view: &mut SnesDebuggerViewState,
        state: &mut SnesDebuggerUiState,
        wait_card: Option<&WaitCard>,
    ) -> (Vec<String>, SnesDebuggerUiAction) {
        let ctx = egui::Context::default();
        let mut action = SnesDebuggerUiAction::default();
        let mut texts = Vec::new();
        // The first frame sizes the window; the second draws it.
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                action = render(ui, snapshot, 1.0, breakpoints, view, state, wait_card);
            });
            texts = crate::platform::debugging::run_to_wait::tests::drawn_texts(&out)
                .into_iter()
                .map(|(t, _)| t)
                .collect();
        }
        (texts, action)
    }

    /// The window after `steps` steps into `code`, with one 16-bit watch on 7E0010.
    fn window_after(code: &[u8], steps: usize) -> (Vec<String>, SnesDebuggerUiAction) {
        let mut snes = snes_running(code);
        let mut dbg = SnesDebuggerController::new(true);
        for _ in 0..steps {
            dbg.step_into(&mut snes);
        }
        let mut view = SnesDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x7E_0010,
            size: WatchSize::Half,
        });
        let snapshot = view.snapshot(&snes, dbg.trace()).unwrap();
        let mut breakpoints = BreakpointList::new();
        breakpoints.add(BreakpointKind::Pc(0x00_8124));
        breakpoints.add(BreakpointKind::WriteAddress(0x7E_0010));
        let mut state = SnesDebuggerUiState::default();
        drawn(&snapshot, &breakpoints, &mut view, &mut state, None)
    }

    #[test]
    fn ppu_viewer_button_sits_after_run_to_irq_and_asks_for_the_viewer() {
        let snes = snes_running(&[0xEA]);
        let dbg = SnesDebuggerController::new(true);
        let mut view = SnesDebuggerViewState::default();
        let snapshot = view.snapshot(&snes, dbg.trace()).unwrap();
        let mut state = SnesDebuggerUiState::default();
        let ctx = egui::Context::default();
        let breakpoints = BreakpointList::new();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut action = SnesDebuggerUiAction::default();
            let out = ctx.run_ui(input, |ui| {
                action = render(
                    ui,
                    &snapshot,
                    1.0,
                    &breakpoints,
                    &mut view,
                    &mut state,
                    None,
                );
            });
            fn find(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::epaint::Shape::Text(t) => out.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| find(s, out)),
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| find(&c.shape, &mut texts));
            (action, texts)
        };
        frame(vec![]);
        let texts = frame(vec![]).1;
        let rect = |word: &str| {
            texts
                .iter()
                .find(|(t, _)| t == word)
                .unwrap_or_else(|| panic!("{word} not drawn"))
                .1
        };
        let (irq, viewer, alpha) = (rect("Run to IRQ"), rect("PPU Viewer"), rect("alpha-"));
        assert!(irq.left() < viewer.left() && viewer.left() < alpha.left());
        let pos = viewer.center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![press(true)]);
        let (clicked, _) = frame(vec![press(false)]);
        assert!(clicked.toggle_ppu_viewer, "the button is live");
        assert!(!frame(vec![]).0.toggle_ppu_viewer, "one press, one toggle");
    }

    #[test]
    fn window_draws_the_agreed_words_and_asks_for_nothing_untouched() {
        let (texts, action) = window_after(&[0xA9, 0x00, 0xEA], 0);
        let has = |s: &str| texts.iter().any(|t| t == s);
        for word in [
            "SNES CPU/PPU Data",
            "Step over",
            "Step into",
            "Continue",
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "Run to IRQ",
            "PPU Viewer",
            "alpha-",
            "alpha+",
            "Breakpoints",
            "Disassembly — emulation · A 8-bit · X/Y 8-bit",
            "CPU Trace",
            "No instructions traced yet",
            "Registers",
            "A: 0000    X: 0000    Y: 0000",
            "S: 01FF    D: 0000    DB: 00",
            "PC: 008000 (PB 00)",
            "Widths: A 8-bit · X/Y 8-bit",
            "NMI: off  IRQ: off  TIMEUP: clear  State: Running",
            "Memory Watch",
            "Memory",
            "= 0000",
        ] {
            assert!(has(word), "missing {word:?} in {texts:?}");
        }
        assert!(
            texts.iter().any(|t| t == "008000: A9 00     lda #$00"),
            "{texts:?}"
        );
        for absent in ["Banked registers", "Run to Timer"] {
            assert!(!has(absent), "{absent} should not be drawn");
        }
        assert_eq!(action, SnesDebuggerUiAction::default());
    }

    /// Draw the CPU window of a fresh game, for pressing its buttons.
    fn cpu_window() -> impl FnMut(&mut egui::Ui) -> SnesDebuggerUiAction {
        let snes = snes_running(&[0x80, 0xFE]);
        let mut view = SnesDebuggerViewState::default();
        let snapshot = view
            .snapshot(&snes, SnesDebuggerController::new(true).trace())
            .unwrap();
        let breakpoints = BreakpointList::new();
        let mut state = SnesDebuggerUiState::default();
        move |ui| {
            render(
                ui,
                &snapshot,
                1.0,
                &breakpoints,
                &mut view,
                &mut state,
                None,
            )
        }
    }

    #[test]
    fn the_spc700_button_sits_between_run_to_irq_and_alpha_minus() {
        let (_, drawn) = crate::snes::debugging::ui_test_support::texts(&mut cpu_window());
        let at = |label: &str| {
            drawn
                .iter()
                .find(|(t, _)| t == label)
                .unwrap_or_else(|| panic!("{label}"))
                .1
        };
        let (irq, spc, alpha) = (at("Run to IRQ"), at("SPC700"), at("alpha-"));
        let reading_order = |a: egui::Rect, b: egui::Rect| {
            a.top() < b.top() - 1.0 || (a.top() - b.top()).abs() <= 1.0 && a.left() < b.left()
        };
        assert!(reading_order(irq, spc), "{irq:?} {spc:?}");
        assert!(reading_order(spc, alpha), "{spc:?} {alpha:?}");
    }

    #[test]
    fn pressing_spc700_asks_for_the_spc700_window_once() {
        let mut window = cpu_window();
        let action = crate::snes::debugging::ui_test_support::click(&mut window, "SPC700");
        assert_eq!(
            action,
            SnesDebuggerUiAction {
                toggle_spc700: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_step_fills_the_trace_in_the_disassembly_format() {
        let (texts, _) = window_after(&[0xA9, 0x00, 0xEA], 1);
        assert!(texts.iter().any(|t| t == "008000: A9 00     lda #$00"));
        assert!(!texts.iter().any(|t| t == "No instructions traced yet"));
    }

    #[test]
    fn bad_values_keep_the_box_and_say_why() {
        let mut state = SnesDebuggerUiState {
            breakpoint_value: "12345678".to_string(),
            watch_add_input: "7G0010".to_string(),
            memory_input: "zz".to_string(),
            ..Default::default()
        };
        assert_eq!(state.submit_breakpoint(), None);
        assert_eq!(state.breakpoint_error.as_deref(), Some("Invalid value"));
        assert_eq!(state.breakpoint_value, "12345678", "kept as typed");
        assert_eq!(state.submit_watch(), None);
        assert_eq!(state.watch_add_error.as_deref(), Some("Invalid"));
        assert_eq!(state.watch_add_input, "7G0010");
        assert_eq!(state.submit_memory_address(), None);
        assert_eq!(state.memory_error.as_deref(), Some("Invalid"));

        state.breakpoint_value = "0x008124".to_string();
        assert_eq!(
            state.submit_breakpoint(),
            Some(BreakpointKind::Pc(0x00_8124))
        );
        assert_eq!(state.breakpoint_error, None, "a good value clears it");
        state.watch_add_input = "7E0010".to_string();
        assert!(state.submit_watch().is_some());
        assert_eq!(state.watch_add_error, None);
    }

    #[test]
    fn a_watch_error_is_drawn_under_its_box() {
        // The Breakpoints fold starts closed, as on the Game Boy Advance, so only the
        // always-open Memory Watch shows its error in a fresh window.
        let snes = snes_running(&[0xEA]);
        let mut view = SnesDebuggerViewState::default();
        let snapshot = view
            .snapshot(&snes, SnesDebuggerController::new(true).trace())
            .unwrap();
        let mut state = SnesDebuggerUiState {
            watch_add_error: Some(INVALID.to_string()),
            ..Default::default()
        };
        let (texts, _) = drawn(
            &snapshot,
            &BreakpointList::new(),
            &mut view,
            &mut state,
            None,
        );
        assert!(texts.iter().any(|t| t == "Invalid"));
    }

    #[test]
    fn a_waiting_run_to_irq_draws_its_card_over_the_window() {
        let snes = snes_running(&[0x80, 0xFE]);
        let mut view = SnesDebuggerViewState::default();
        let snapshot = view
            .snapshot(&snes, SnesDebuggerController::new(true).trace())
            .unwrap();
        let card = WaitCard {
            words: wait_card_words(RunToEvent::Irq, false),
            dim_also: Vec::new(),
        };
        let mut state = SnesDebuggerUiState::default();
        let (texts, _) = drawn(
            &snapshot,
            &BreakpointList::new(),
            &mut view,
            &mut state,
            Some(&card),
        );
        for word in [
            "Running to IRQ…",
            "The game runs on until the next IRQ event or a breakpoint.",
            "Continue (F5) lets it run freely.",
            "Run to IRQ",
        ] {
            assert!(texts.iter().any(|t| t == word), "{word} in {texts:?}");
        }
    }

    #[test]
    fn each_run_to_button_names_its_event_and_scanline_none() {
        let pressed = |set: fn(&mut SnesDebuggerUiAction)| {
            let mut action = SnesDebuggerUiAction::default();
            set(&mut action);
            run_to_event(&action)
        };
        assert_eq!(
            pressed(|a| a.run_to_next_frame = true),
            Some(RunToEvent::NextFrame)
        );
        assert_eq!(
            pressed(|a| a.run_to_vblank = true),
            Some(RunToEvent::VBlank)
        );
        assert_eq!(
            pressed(|a| a.run_to_hblank = true),
            Some(RunToEvent::HBlank)
        );
        assert_eq!(pressed(|a| a.run_to_irq = true), Some(RunToEvent::Irq));
        assert_eq!(pressed(|a| a.run_to_next_scanline = true), None);
        assert_eq!(pressed(|a| a.step_over = true), None);
    }
}
