//! The SNES debugger's SPC700 window (egui, nr-hhfy.5): `SNES SPC700 Data`,
//! the CPU window's layout and look over the audio processor. It floats in
//! front of the CPU window, movable and resizable, and is drawn from the same
//! [`super::panels`]; only its button row (no `Run to IRQ`, no `SPC700`) and
//! what it shows differ.
//!
//! Drawing reads an [`SpcDebuggerSnapshot`]; what the person changes in the
//! view (memory region and address, watches) is written straight to the
//! [`SpcDebuggerViewState`], and what the game must do comes back as an
//! [`SpcDebuggerUiAction`].

use super::controller::SpcDebuggerUiAction;
use super::input::{
    BREAKPOINT_KINDS, parse_spc_address, parse_spc_breakpoint, spc_breakpoint_label,
};
use super::panels::{self, Body, PanelBoxes, Wait};
use super::snapshot::format_watch_value;
use super::spc_snapshot::{
    SpcDebuggerSnapshot, SpcDebuggerViewState, SpcMemoryRegion, format_spc_address,
    format_spc_code_line,
};
use crate::gb::debugging::ui::{
    DEBUGGER_OUTER_MARGIN, apply_debugger_ui_font_scale, debugger_window_frame,
};
use crate::platform::debugging::breakpoints::BreakpointList;
use crate::platform::debugging::run_to_wait::RunToEvent;

pub const WINDOW_TITLE: &str = "SNES SPC700 Data";
/// How much of the screen the window opens over, anchored at the bottom
/// right, so the CPU window's buttons and code stay in view top left.
const OPEN_SIZE: f32 = 0.75;

/// The SPC700 window's text boxes and inline errors, kept by the frontend.
pub type SpcDebuggerUiState = PanelBoxes;

/// What one frame of the window gives back: the person's requests, and
/// where the window is, for focus and for dimming under a waiting card.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SpcWindowOutput {
    pub action: SpcDebuggerUiAction,
    pub rect: Option<egui::Rect>,
}

fn parse_spc_address_u32(text: &str) -> Option<u32> {
    parse_spc_address(text).map(u32::from)
}

/// Draw the window for one frame.
pub(crate) fn render(
    ui: &mut egui::Ui,
    snapshot: &SpcDebuggerSnapshot,
    alpha: f32,
    breakpoints: &BreakpointList<u16>,
    view: &mut SpcDebuggerViewState,
    state: &mut SpcDebuggerUiState,
    wait: Wait<'_>,
) -> SpcWindowOutput {
    let mut action = SpcDebuggerUiAction::default();
    let content = ui.ctx().content_rect();
    let margin = DEBUGGER_OUTER_MARGIN;
    // Anchored by its bottom-right corner: a window that grows past its
    // opening size to fit its columns grows up and left, still on screen.
    let open_corner = content.max - egui::vec2(margin, margin);
    let open_size =
        (content.size() * OPEN_SIZE - egui::vec2(2.0, 2.0) * margin).max(egui::Vec2::ZERO);
    let region = view.memory_region();
    let response = egui::Window::new(WINDOW_TITLE)
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .default_pos(open_corner)
        .default_size(open_size)
        .resizable(true)
        .frame(debugger_window_frame(ui, alpha))
        .show(ui.ctx(), |ui| {
            apply_debugger_ui_font_scale(ui);
            render_buttons(ui, &mut action);
            let below_buttons = ui.cursor().top();
            let registers = snapshot.register_lines();
            let parse_memory = move |text: &str| region.parse_address(text).map(u32::from);
            let body = Body {
                id: "spc",
                breakpoints: breakpoints
                    .iter()
                    .map(|bp| (bp.enabled, spc_breakpoint_label(&bp.kind)))
                    .collect(),
                breakpoint_kinds: &BREAKPOINT_KINDS,
                heading: "Disassembly".to_string(),
                disasm: &snapshot.disasm,
                format_code: format_spc_code_line,
                current_pc: u32::from(snapshot.current_pc()),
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
                format_address: format_spc_address,
                parse_address: parse_spc_address_u32,
                regions: SpcMemoryRegion::ALL.iter().map(|r| r.name()).collect(),
                region: SpcMemoryRegion::ALL
                    .iter()
                    .position(|r| *r == snapshot.memory_region)
                    .unwrap_or(0),
                memory_base: u32::from(snapshot.memory_base),
                memory_lines: snapshot.memory_lines(),
                parse_memory_address: &parse_memory,
            };
            let edits = panels::body(ui, &body, state, parse_spc_breakpoint, below_buttons, wait);
            action.add_breakpoint = edits.add_breakpoint;
            action.remove_breakpoint = edits.remove_breakpoint;
            action.enable_breakpoint = edits.enable_breakpoint;
            action.disable_breakpoint = edits.disable_breakpoint;
            if let Some(index) = edits.pick_region {
                view.pick_region(SpcMemoryRegion::ALL[index]);
            }
            if let Some(address) = edits.set_memory_base {
                view.set_memory_base(address as u16);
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
    SpcWindowOutput {
        action,
        rect: response.map(|r| r.response.rect),
    }
}

fn render_buttons(ui: &mut egui::Ui, action: &mut SpcDebuggerUiAction) {
    ui.horizontal_wrapped(|ui| {
        action.step_over |= ui.button("Step over").clicked();
        action.step_into |= ui.button("Step into").clicked();
        action.continue_run |= ui.button("Continue").clicked();
        action.run_to_next_frame |= ui.button("Run to next frame").clicked();
        action.run_to_next_scanline |= ui.button("Run to next scanline").clicked();
        action.run_to_vblank |= ui.button("Run to VBlank").clicked();
        action.run_to_hblank |= ui.button("Run to HBlank").clicked();
        action.decrease_opacity |= ui.button("alpha-").clicked();
        action.increase_opacity |= ui.button("alpha+").clicked();
    });
}

/// What the Run to button pressed this frame waits for; Run to next
/// scanline gets no card, as in the CPU window.
pub fn spc_run_to_event(action: &SpcDebuggerUiAction) -> Option<RunToEvent> {
    if action.run_to_next_frame {
        Some(RunToEvent::NextFrame)
    } else if action.run_to_vblank {
        Some(RunToEvent::VBlank)
    } else if action.run_to_hblank {
        Some(RunToEvent::HBlank)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::debugging::breakpoints::BreakpointKind;
    use crate::platform::debugging::run_to_wait::{WaitCard, wait_card_words};
    use crate::snes::debugging::controller::SnesDebuggerController;
    use crate::snes::debugging::snapshot::{Watch, WatchSize};
    use crate::snes::debugging::test_support::snes_running;
    use crate::snes::debugging::ui_test_support::{click, texts};

    /// The SPC700 window over `code` at 0200 after `steps` SPC700 steps, with
    /// a watch on 00F5 and two breakpoints.
    fn window(
        code: &[u8],
        steps: usize,
        wait: Option<WaitCard>,
    ) -> impl FnMut(&mut egui::Ui) -> SpcWindowOutput {
        let mut snes = snes_running(&[0x80, 0xFE]);
        snes.load_spc_program_for_test(0x0200, code);
        let mut dbg = SnesDebuggerController::new(true);
        for _ in 0..steps {
            dbg.spc_step_into(&mut snes);
        }
        let mut view = SpcDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x00F5,
            size: WatchSize::Byte,
        });
        let snapshot = view.snapshot(&snes, dbg.spc_trace()).unwrap();
        let mut breakpoints = BreakpointList::new();
        breakpoints.add(BreakpointKind::Pc(0x0813));
        breakpoints.add(BreakpointKind::WriteAddress(0x00F5));
        let mut state = SpcDebuggerUiState::default();
        move |ui| {
            let wait = wait.as_ref().map_or(Wait::None, Wait::Card);
            render(
                ui,
                &snapshot,
                1.0,
                &breakpoints,
                &mut view,
                &mut state,
                wait,
            )
        }
    }

    fn drawn(code: &[u8], steps: usize) -> (SpcWindowOutput, Vec<String>) {
        let (out, drawn) = texts(&mut window(code, steps, None));
        (out, drawn.into_iter().map(|(t, _)| t).collect())
    }

    /// cmp a,#$01 ; bra *
    const CODE: [u8; 4] = [0x68, 0x01, 0x2F, 0xFE];

    #[test]
    fn window_draws_the_agreed_words_and_asks_for_nothing_untouched() {
        let (out, texts) = drawn(&CODE, 0);
        let has = |s: &str| texts.iter().any(|t| t == s);
        for word in [
            "SNES SPC700 Data",
            "Step over",
            "Step into",
            "Continue",
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "alpha-",
            "alpha+",
            "Breakpoints",
            "Disassembly",
            "CPU Trace",
            "No instructions traced yet",
            "Registers",
            "A: 00    X: 00    Y: 00    SP: EF",
            "YA: 0000         PC: 0200",
            "PSW: 00  Flags: nvpbhizc",
            "Ports in:  00 00 00 00   (from 65816)",
            "Timers: T0 off · T1 off · T2 off",
            "State: Running",
            "Memory Watch",
            "Memory",
            "0200: 68 01     cmp a,#$01",
            "00F5",
        ] {
            assert!(has(word), "missing {word:?} in {texts:?}");
        }
        for absent in ["Run to IRQ", "SPC700", "PPU Viewer"] {
            assert!(!has(absent), "{absent} should not be drawn");
        }
        assert_eq!(out.action, SpcDebuggerUiAction::default());
        assert!(out.rect.is_some_and(|r| r.width() > 0.0));
    }

    #[test]
    fn the_window_opens_on_screen_and_stays_put() {
        let mut draw = window(&CODE, 0, None);
        let ctx = egui::Context::default();
        let rects: Vec<egui::Rect> = (0..4)
            .map(|_| {
                crate::snes::debugging::ui_test_support::frame(&ctx, vec![], &mut draw)
                    .0
                    .rect
                    .unwrap()
            })
            .collect();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
        assert!(screen.contains_rect(rects[3]), "{:?}", rects[3]);
        assert_eq!(rects[2], rects[3], "settled");
        assert!(
            rects[3].left() > 100.0 && rects[3].top() > 100.0,
            "the CPU window shows top left"
        );
    }

    #[test]
    fn a_step_fills_the_trace_in_the_disassembly_format() {
        let (_, texts) = drawn(&CODE, 1);
        assert!(
            texts
                .iter()
                .filter(|t| *t == "0200: 68 01     cmp a,#$01")
                .count()
                >= 2
        );
        assert!(!texts.iter().any(|t| t == "No instructions traced yet"));
    }

    #[test]
    fn the_buttons_ask_for_what_they_say() {
        let pressed = |label| click(&mut window(&CODE, 0, None), label).action;
        assert!(pressed("Step over").step_over);
        assert!(pressed("Step into").step_into);
        assert!(pressed("Continue").continue_run);
        assert!(pressed("Run to next frame").run_to_next_frame);
        assert!(pressed("Run to VBlank").run_to_vblank);
        assert!(pressed("alpha-").decrease_opacity);
    }

    #[test]
    fn sleeping_shows_its_state_with_the_bar_on_the_sleep() {
        let (_, texts) = drawn(&[0xEF], 1);
        assert!(texts.iter().any(|t| t == "State: Sleeping"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "0200: EF        sleep"));
    }

    #[test]
    fn a_waiting_run_to_draws_its_card_over_the_window() {
        let card = WaitCard {
            words: wait_card_words(RunToEvent::VBlank, false),
            dim_also: Vec::new(),
        };
        let (_, drawn) = texts(&mut window(&CODE, 0, Some(card)));
        for word in [
            "Running to VBlank…",
            "The game runs on until the next VBlank event or a breakpoint.",
            "Continue (F5) lets it run freely.",
        ] {
            assert!(drawn.iter().any(|(t, _)| t == word), "{word}");
        }
    }

    #[test]
    fn each_run_to_button_names_its_event_and_scanline_none() {
        let event = |set: fn(&mut SpcDebuggerUiAction)| {
            let mut action = SpcDebuggerUiAction::default();
            set(&mut action);
            spc_run_to_event(&action)
        };
        assert_eq!(
            event(|a| a.run_to_next_frame = true),
            Some(RunToEvent::NextFrame)
        );
        assert_eq!(event(|a| a.run_to_vblank = true), Some(RunToEvent::VBlank));
        assert_eq!(event(|a| a.run_to_hblank = true), Some(RunToEvent::HBlank));
        assert_eq!(event(|a| a.run_to_next_scanline = true), None);
        assert_eq!(event(|a| a.step_into = true), None);
    }

    #[test]
    fn bad_values_keep_the_box_and_say_why() {
        let mut state = SpcDebuggerUiState {
            breakpoint_value: "008124".to_string(),
            watch_add_input: "10000".to_string(),
            memory_input: "80".to_string(),
            ..Default::default()
        };
        assert_eq!(state.submit_breakpoint_with(parse_spc_breakpoint), None);
        assert_eq!(state.breakpoint_error.as_deref(), Some("Invalid value"));
        assert_eq!(state.breakpoint_value, "008124", "kept as typed");
        assert_eq!(state.submit_watch_with(parse_spc_address_u32), None);
        assert_eq!(state.watch_add_error.as_deref(), Some("Invalid"));
        let dsp = |t: &str| {
            SpcMemoryRegion::DspRegisters
                .parse_address(t)
                .map(u32::from)
        };
        assert_eq!(state.submit_memory_address_with(dsp), None, "above 7F");
        assert_eq!(state.memory_error.as_deref(), Some("Invalid"));
        state.breakpoint_value = "0x0813".to_string();
        assert_eq!(
            state.submit_breakpoint_with(parse_spc_breakpoint),
            Some(BreakpointKind::Pc(0x0813))
        );
        assert_eq!(state.breakpoint_error, None, "a good value clears it");
    }
}
