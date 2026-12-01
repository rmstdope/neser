//! The desktop frontend's state for the SPC700 window (nr-hhfy.5): whether it
//! is open and has focus, what it looks at, its text boxes, transparency and
//! the breakpoints it lists, and the stop it was last drawn over.
//!
//! The window starts closed in every session. The `SPC700` button toggles
//! it; opening it, or an SPC700 breakpoint opening it, puts focus on it; a
//! press anywhere moves focus to the window it lands in. Continue and F5
//! close it with the CPU window.

use super::controller::SpcDebuggerUiAction;
use super::panels::Wait;
use super::ppu_viewer_ui;
use super::spc_snapshot::{SpcDebuggerSnapshot, SpcDebuggerViewState};
use super::spc_ui::{self, SpcDebuggerUiState};
use crate::gba::debugging::snapshot::Watch;
use crate::platform::debugging::breakpoints::BreakpointList;

/// Transparency steps of `alpha-` and `alpha+`, and its bounds: the CPU window's.
const ALPHA_STEP: f32 = 0.1;
const ALPHA_MIN: f32 = 0.1;
const ALPHA_MAX: f32 = 1.0;

/// Whether the SPC700 window has focus after a press at `press`: a press
/// inside the window gives it focus, one anywhere else gives focus to the
/// CPU window; no press keeps what was.
pub fn focus_after_press(
    press: Option<egui::Pos2>,
    rect: Option<egui::Rect>,
    focused: bool,
) -> bool {
    match press {
        Some(pos) => rect.is_some_and(|r| r.contains(pos)),
        None => focused,
    }
}

#[derive(Debug)]
pub struct SpcWindowState {
    open: bool,
    focused: bool,
    view: SpcDebuggerViewState,
    ui: SpcDebuggerUiState,
    alpha: f32,
    breakpoints: BreakpointList<u16>,
    snapshot: Option<SpcDebuggerSnapshot>,
    /// The stop last drawn, shown under a waiting run-to's card.
    held: Option<SpcDebuggerSnapshot>,
    last_action: SpcDebuggerUiAction,
    /// Where the window was last drawn.
    rect: Option<egui::Rect>,
}

impl Default for SpcWindowState {
    fn default() -> Self {
        Self {
            open: false,
            focused: false,
            view: SpcDebuggerViewState::default(),
            ui: SpcDebuggerUiState::default(),
            alpha: ALPHA_MAX,
            breakpoints: BreakpointList::new(),
            snapshot: None,
            held: None,
            last_action: SpcDebuggerUiAction::default(),
            rect: None,
        }
    }
}

impl SpcWindowState {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether F10, F11 and F5 act on the SPC700: the window is open and in front.
    pub fn has_focus(&self) -> bool {
        self.open && self.focused
    }

    /// The `SPC700` button: open it with focus, or close it.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open_with_focus();
        }
    }

    /// Open the window and put focus on it (the button, an SPC700 breakpoint).
    pub fn open_with_focus(&mut self) {
        self.open = true;
        self.focused = true;
    }

    /// Close the window (Continue, F5, the button); its view and boxes stay
    /// for the rest of the session.
    pub fn close(&mut self) {
        self.open = false;
        self.focused = false;
        self.rect = None;
        self.snapshot = None;
        self.held = None;
    }

    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(ALPHA_MIN, ALPHA_MAX);
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn view(&self) -> &SpcDebuggerViewState {
        &self.view
    }

    pub fn watches(&self) -> Vec<Watch> {
        self.view.watches().to_vec()
    }

    pub fn set_watches(&mut self, watches: Vec<Watch>) {
        self.view.set_watches(watches);
    }

    pub fn set_breakpoints(&mut self, breakpoints: &BreakpointList<u16>) {
        self.breakpoints = breakpoints.clone();
    }

    /// The machine state to draw on the next render.
    pub fn set_snapshot(&mut self, snapshot: SpcDebuggerSnapshot) {
        self.snapshot = Some(snapshot);
    }

    /// What the window asked for on the last render.
    pub fn take_action(&mut self) -> SpcDebuggerUiAction {
        std::mem::take(&mut self.last_action)
    }

    /// The snapshot to draw this frame: the fresh one while the debugger is
    /// open, the one held from the last open frame while a run-to waits.
    pub(crate) fn frame_snapshot(
        &mut self,
        show_debugger: bool,
        waiting: bool,
    ) -> Option<SpcDebuggerSnapshot> {
        if !self.open {
            return None;
        }
        match self.snapshot.take() {
            Some(snapshot) if show_debugger => Some(snapshot),
            _ if waiting => self.held.take(),
            _ => None,
        }
    }

    /// Draw the window over `snapshot`, keeping where it is.
    pub(crate) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &SpcDebuggerSnapshot,
        wait: Wait<'_>,
    ) -> SpcDebuggerUiAction {
        let out = spc_ui::render(
            ui,
            snapshot,
            self.alpha,
            &self.breakpoints,
            &mut self.view,
            &mut self.ui,
            wait,
        );
        self.rect = out.rect;
        out.action
    }

    /// Move focus after a press this frame, wherever it landed. Call it once
    /// every window of the frame is drawn: the PPU Viewer floats on the same
    /// layer order, so a press on it where it covers this window is not ours.
    pub(crate) fn note_press(&mut self, ctx: &egui::Context, press: Option<egui::Pos2>) {
        let viewer = egui::Id::new(ppu_viewer_ui::WINDOW_TITLE);
        let on_viewer =
            press.is_some_and(|pos| ctx.layer_id_at(pos).is_some_and(|layer| layer.id == viewer));
        let rect = self.rect.filter(|_| !on_viewer);
        self.focused = focus_after_press(press, rect, self.focused);
    }

    /// After the render: apply the transparency buttons, keep the request for
    /// the event loop, and hold what was drawn for a run-to's wait.
    pub(crate) fn after_frame(
        &mut self,
        drawn: Option<SpcDebuggerSnapshot>,
        action: Option<SpcDebuggerUiAction>,
    ) {
        if let Some(action) = action {
            if action.increase_opacity {
                self.alpha = (self.alpha + ALPHA_STEP).min(ALPHA_MAX);
            }
            if action.decrease_opacity {
                self.alpha = (self.alpha - ALPHA_STEP).max(ALPHA_MIN);
            }
            self.last_action = action;
        }
        if drawn.is_some() {
            self.held = drawn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::debugging::controller::SnesDebuggerController;
    use crate::snes::debugging::ppu_viewer;
    use crate::snes::debugging::test_support::snes_running;

    fn snapshot() -> SpcDebuggerSnapshot {
        let snes = snes_running(&[0x80, 0xFE]);
        SpcDebuggerViewState::default()
            .snapshot(&snes, SnesDebuggerController::new(true).spc_trace())
            .unwrap()
    }

    #[test]
    fn it_starts_closed_and_the_button_toggles_it_with_focus() {
        let mut window = SpcWindowState::default();
        assert!(!window.is_open() && !window.has_focus());
        window.toggle();
        assert!(window.is_open() && window.has_focus());
        window.toggle();
        assert!(!window.is_open() && !window.has_focus());
    }

    #[test]
    fn a_press_gives_focus_to_the_window_it_lands_in() {
        let rect = Some(egui::Rect::from_min_size(
            egui::pos2(300.0, 200.0),
            egui::vec2(400.0, 300.0),
        ));
        assert!(focus_after_press(
            Some(egui::pos2(350.0, 250.0)),
            rect,
            false
        ));
        assert!(
            !focus_after_press(Some(egui::pos2(20.0, 20.0)), rect, true),
            "the CPU window"
        );
        assert!(focus_after_press(None, rect, true), "no press keeps it");
        assert!(!focus_after_press(None, rect, false));
        assert!(
            !focus_after_press(Some(egui::pos2(350.0, 250.0)), None, true),
            "never drawn"
        );
    }

    #[test]
    fn a_closed_window_has_no_focus_whatever_was_pressed() {
        let mut window = SpcWindowState::default();
        window.open_with_focus();
        window.close();
        window.note_press(&egui::Context::default(), None);
        assert!(!window.has_focus());
    }

    #[test]
    fn a_press_on_the_ppu_viewer_lying_over_it_does_not_give_it_focus() {
        let snes = snes_running(&[0x80, 0xFE]);
        let video = ppu_viewer::capture(&snes, false).unwrap();
        let mut viewer = ppu_viewer::SnesPpuViewerState::default();
        viewer.toggle();
        let mut textures = ppu_viewer_ui::SnesPpuViewerTextures::default();
        let mut window = SpcWindowState::default();
        window.open_with_focus();
        let ctx = egui::Context::default();
        let mut frame = |window: &mut SpcWindowState, press: Option<egui::Pos2>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                window.draw(ui, &snapshot(), Wait::None);
                ppu_viewer_ui::render(ui, &video, &mut viewer, &mut textures);
                window.note_press(ui.ctx(), press);
            });
        };
        for _ in 0..3 {
            frame(&mut window, None);
        }
        let area = |title: &str| {
            ctx.memory(|m| m.area_rect(egui::Id::new(title)))
                .expect("drawn")
        };
        let spc = area(spc_ui::WINDOW_TITLE);
        let over = spc.intersect(area(ppu_viewer_ui::WINDOW_TITLE));
        assert!(over.is_positive(), "the two windows overlap: {over:?}");
        frame(&mut window, Some(over.center()));
        assert!(!window.has_focus(), "the viewer is in front there");
        frame(&mut window, Some(spc.max - egui::vec2(20.0, 20.0)));
        assert!(window.has_focus(), "its own uncovered corner");
    }

    #[test]
    fn a_waiting_run_to_draws_the_stop_held_from_the_last_open_frame() {
        let mut window = SpcWindowState::default();
        window.open_with_focus();
        window.set_snapshot(snapshot());
        let drawn = window.frame_snapshot(true, false);
        assert!(drawn.is_some());
        window.after_frame(drawn, None);
        assert!(window.frame_snapshot(false, true).is_some(), "held");
        assert!(window.frame_snapshot(false, false).is_none());
        window.close();
        window.set_snapshot(snapshot());
        assert!(
            window.frame_snapshot(true, false).is_none(),
            "closed draws nothing"
        );
    }

    #[test]
    fn its_transparency_buttons_step_within_bounds() {
        let mut window = SpcWindowState::default();
        let press = |minus| SpcDebuggerUiAction {
            decrease_opacity: minus,
            increase_opacity: !minus,
            ..Default::default()
        };
        window.after_frame(None, Some(press(true)));
        assert!((window.alpha() - 0.9).abs() < 1e-6);
        for _ in 0..20 {
            window.after_frame(None, Some(press(true)));
        }
        assert!((window.alpha() - ALPHA_MIN).abs() < 1e-6);
        window.after_frame(None, Some(press(false)));
        assert!((window.alpha() - 0.2).abs() < 1e-6);
        assert!(window.take_action().increase_opacity);
        assert_eq!(
            window.take_action(),
            SpcDebuggerUiAction::default(),
            "taken"
        );
    }
}
