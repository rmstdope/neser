//! The GBA debugger window (egui), laid out as the Game Boy's: a row of
//! buttons, a folding Breakpoints section, then Disassembly and CPU Trace on
//! the left, Registers, Memory Watch and Memory on the right.
//!
//! Drawing reads a [`GbaDebuggerSnapshot`]; what the person changes in the
//! view (memory address and region, watches) is written straight to the
//! [`GbaDebuggerViewState`], and what the game must do (step, continue,
//! breakpoints) comes back as a [`GbaDebuggerUiAction`].

use super::controller::GbaDebuggerUiAction;
use super::snapshot::{
    CodeLine, disassembly_heading, format_banked_lines, format_code_line, format_cpsr_line,
    format_cycles_line, format_interrupt_line, format_memory_byte, format_mode_line,
    format_register_cells, format_scanline_line, format_spsr_line, format_watch_value,
};
use super::snapshot::{GbaDebuggerSnapshot, GbaDebuggerViewState, MemoryRegion, Watch, WatchSize};
use crate::gb::debugging::ui::{
    DEBUGGER_OUTER_MARGIN, DEBUGGER_UI_FONT_SCALE, apply_debugger_ui_font_scale, debugger_font_id,
    debugger_window_frame, error_text, submit_requested,
};
use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList};

pub const WINDOW_TITLE: &str = "GBA CPU/PPU Data";
/// The breakpoint kind picker, in order; the index is what
/// [`parse_breakpoint`] takes.
pub const BREAKPOINT_KINDS: [&str; 4] = ["PC", "Cycle", "Write", "Frame"];
const INVALID_VALUE: &str = "Invalid value";
const INVALID: &str = "Invalid";
const EMPTY_TRACE: &str = "No instructions traced yet";

/// Widest code line: tag, address, bytes and a long instruction, in chars.
const CODE_LINE_CHARS: f32 = 60.0;
const CHAR_WIDTH_AT_SCALE_ONE: f32 = 8.0;
const CODE_PANEL_PADDING: f32 = 36.0;
const RIGHT_PANEL_MIN_WIDTH: f32 = 320.0;
const COLUMN_GAP: f32 = 8.0;
const DISASM_VISIBLE_LINES: f32 = 20.0;
const WATCH_ROWS_HEIGHT: f32 = 120.0;
const MEMORY_VIEW_HEIGHT: f32 = 140.0;
const ADDRESS_BOX_WIDTH: f32 = 80.0;

/// Text boxes and inline errors, kept by the frontend across frames.
#[derive(Debug, Default)]
pub struct GbaDebuggerUiState {
    pub breakpoint_kind: usize,
    pub breakpoint_value: String,
    pub breakpoint_error: Option<String>,
    pub memory_input: String,
    pub memory_error: Option<String>,
    /// The view address the memory box last showed, so a new address
    /// refills it while a bad value typed stays put.
    memory_input_base: Option<u32>,
    pub watch_add_input: String,
    pub watch_add_size: WatchSize,
    pub watch_add_error: Option<String>,
    pub watch_row_inputs: Vec<String>,
    pub watch_row_errors: Vec<Option<String>>,
    /// The PC the disassembly last scrolled to.
    last_scrolled_pc: Option<u32>,
}

/// A GBA address typed in hex, with or without `0x`, at most 8 digits.
pub fn parse_gba_address(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || digits.len() > 8 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// A breakpoint from the kind picker's index and the value box: addresses
/// in hex (PC, Write), counts in decimal (Cycle, Frame).
pub fn parse_breakpoint(kind: usize, value: &str) -> Option<BreakpointKind<u32>> {
    let value = value.trim();
    match kind {
        0 => parse_gba_address(value).map(BreakpointKind::Pc),
        1 => value.parse().ok().map(BreakpointKind::Cycle),
        2 => parse_gba_address(value).map(BreakpointKind::WriteAddress),
        3 => value.parse().ok().map(BreakpointKind::Frame),
        _ => None,
    }
}

/// Draw the window for one frame.
pub fn render(
    ui: &mut egui::Ui,
    snapshot: &GbaDebuggerSnapshot,
    alpha: f32,
    breakpoints: &BreakpointList<u32>,
    view: &mut GbaDebuggerViewState,
    state: &mut GbaDebuggerUiState,
) -> GbaDebuggerUiAction {
    let mut action = GbaDebuggerUiAction::default();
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
            render_breakpoints(ui, breakpoints, state, &mut action);
            ui.separator();

            let avail = egui::vec2(ui.available_width(), ui.available_height());
            let target_left = CODE_LINE_CHARS * CHAR_WIDTH_AT_SCALE_ONE * DEBUGGER_UI_FONT_SCALE
                + CODE_PANEL_PADDING;
            let left_w = target_left.min((avail.x - COLUMN_GAP - RIGHT_PANEL_MIN_WIDTH).max(0.0));
            let right_w = (avail.x - left_w - COLUMN_GAP).max(0.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, avail.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| render_code_column(ui, snapshot, state, egui::vec2(left_w, avail.y)),
                );
                ui.add_space(COLUMN_GAP);
                ui.allocate_ui_with_layout(
                    egui::vec2(right_w, avail.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        render_right_column(ui, snapshot, view, state, egui::vec2(right_w, avail.y))
                    },
                );
            });
        });
    action
}

fn render_buttons(ui: &mut egui::Ui, action: &mut GbaDebuggerUiAction) {
    ui.horizontal_wrapped(|ui| {
        action.step_over |= ui.button("Step over").clicked();
        action.step_into |= ui.button("Step into").clicked();
        action.continue_run |= ui.button("Continue").clicked();
        action.run_to_next_frame |= ui.button("Run to next frame").clicked();
        action.run_to_next_scanline |= ui.button("Run to next scanline").clicked();
        action.run_to_vblank |= ui.button("Run to VBlank").clicked();
        action.run_to_hblank |= ui.button("Run to HBlank").clicked();
        action.run_to_timer |= ui.button("Run to Timer").clicked();
        action.toggle_ppu_viewer |= ui.button("PPU Viewer").clicked();
        action.decrease_opacity |= ui.button("alpha-").clicked();
        action.increase_opacity |= ui.button("alpha+").clicked();
    });
}

fn render_breakpoints(
    ui: &mut egui::Ui,
    breakpoints: &BreakpointList<u32>,
    state: &mut GbaDebuggerUiState,
    action: &mut GbaDebuggerUiAction,
) {
    egui::CollapsingHeader::new("Breakpoints")
        .id_salt("gba_bp_header")
        .show(ui, |ui| {
            for (index, bp) in breakpoints.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut enabled = bp.enabled;
                    if ui.checkbox(&mut enabled, "").changed() {
                        if enabled {
                            action.enable_breakpoint = Some(index);
                        } else {
                            action.disable_breakpoint = Some(index);
                        }
                    }
                    ui.label(bp.kind.to_string());
                    if ui.small_button("X").clicked() {
                        action.remove_breakpoint = Some(index);
                    }
                });
            }
            ui.separator();
            let mut enter = false;
            let mut add = false;
            ui.horizontal(|ui| {
                let kind = BREAKPOINT_KINDS
                    .get(state.breakpoint_kind)
                    .copied()
                    .unwrap_or(BREAKPOINT_KINDS[0]);
                egui::ComboBox::from_id_salt("gba_bp_kind")
                    .selected_text(kind)
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for (index, name) in BREAKPOINT_KINDS.iter().enumerate() {
                            ui.selectable_value(&mut state.breakpoint_kind, index, *name);
                        }
                    });
                let response = ui.add_sized(
                    [120.0, 0.0],
                    egui::TextEdit::singleline(&mut state.breakpoint_value).desired_width(120.0),
                );
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add = ui.small_button("Add").clicked();
            });
            if submit_requested(add, enter) {
                match parse_breakpoint(state.breakpoint_kind, &state.breakpoint_value) {
                    Some(kind) => {
                        action.add_breakpoint = Some(kind);
                        state.breakpoint_value.clear();
                        state.breakpoint_error = None;
                    }
                    None => state.breakpoint_error = Some(INVALID_VALUE.to_string()),
                }
            }
            if let Some(err) = &state.breakpoint_error {
                ui.label(error_text(err));
            }
        });
}

fn render_code_column(
    ui: &mut egui::Ui,
    snapshot: &GbaDebuggerSnapshot,
    state: &mut GbaDebuggerUiState,
    size: egui::Vec2,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_size(size);
        apply_debugger_ui_font_scale(ui);
        ui.label(disassembly_heading(snapshot.thumb));
        ui.separator();
        let line_height =
            ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let disasm_height =
            (line_height * DISASM_VISIBLE_LINES).min(ui.available_height().max(0.0));
        let pc = snapshot.regs[15];
        let scroll = state.last_scrolled_pc != Some(pc);
        state.last_scrolled_pc = Some(pc);
        egui::ScrollArea::vertical()
            .id_salt("gba_disasm")
            .max_height(disasm_height)
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                for line in &snapshot.disasm {
                    let response = render_code_line(ui, line);
                    if line.is_current && scroll {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                }
            });

        ui.separator();
        ui.label("CPU Trace");
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("gba_trace")
            .stick_to_bottom(true)
            .max_height(ui.available_height().max(0.0))
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                if snapshot.trace.is_empty() {
                    ui.label(EMPTY_TRACE);
                }
                for line in &snapshot.trace {
                    ui.label(egui::RichText::new(format_code_line(line)).monospace());
                }
            });
    });
}

fn render_code_line(ui: &mut egui::Ui, line: &CodeLine) -> egui::Response {
    let text = format_code_line(line);
    if !line.is_current {
        return ui.label(egui::RichText::new(text).monospace());
    }
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(
        rect,
        0.0,
        egui::Color32::from_rgba_unmultiplied(0, 255, 0, 77),
    );
    ui.painter().text(
        rect.left_top(),
        egui::Align2::LEFT_TOP,
        text,
        debugger_font_id(),
        ui.visuals().text_color(),
    );
    response
}

fn render_right_column(
    ui: &mut egui::Ui,
    snapshot: &GbaDebuggerSnapshot,
    view: &mut GbaDebuggerViewState,
    state: &mut GbaDebuggerUiState,
    size: egui::Vec2,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_size(size);
        apply_debugger_ui_font_scale(ui);
        egui::ScrollArea::vertical()
            .id_salt("gba_right_column")
            .max_height(size.y)
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                render_registers(ui, snapshot);
                ui.add_space(COLUMN_GAP);
                render_memory_watch(ui, snapshot, view, state);
                ui.add_space(COLUMN_GAP);
                render_memory(ui, snapshot, view, state);
            });
    });
}

fn mono(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).monospace());
}

fn render_registers(ui: &mut egui::Ui, snapshot: &GbaDebuggerSnapshot) {
    ui.label("Registers");
    ui.separator();
    egui::Grid::new("gba_registers")
        .num_columns(4)
        .spacing([14.0, 0.0])
        .show(ui, |ui| {
            for (i, cell) in format_register_cells(&snapshot.regs)
                .into_iter()
                .enumerate()
            {
                mono(ui, cell);
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });
    ui.add_space(4.0);
    mono(ui, format_cpsr_line(snapshot.cpsr));
    mono(ui, format_mode_line(snapshot.cpsr));
    mono(ui, format_spsr_line(snapshot.cpsr, snapshot.spsr));
    ui.add_space(4.0);
    mono(ui, format_cycles_line(snapshot.cycles, snapshot.frame));
    mono(ui, format_scanline_line(snapshot.scanline, snapshot.dot));
    mono(
        ui,
        format_interrupt_line(
            snapshot.ime,
            snapshot.ie,
            snapshot.if_flags,
            snapshot.halted,
        ),
    );
    egui::CollapsingHeader::new("Banked registers")
        .id_salt("gba_banked")
        .default_open(false)
        .show(ui, |ui| {
            for line in format_banked_lines(&snapshot.banked) {
                mono(ui, line);
            }
        });
}

fn size_picker(ui: &mut egui::Ui, id: impl std::hash::Hash, size: &mut WatchSize) -> bool {
    let before = *size;
    egui::ComboBox::from_id_salt(id)
        .selected_text(size.label())
        .width(44.0)
        .show_ui(ui, |ui| {
            for option in WatchSize::ALL {
                ui.selectable_value(size, option, option.label());
            }
        });
    *size != before
}

fn render_memory_watch(
    ui: &mut egui::Ui,
    snapshot: &GbaDebuggerSnapshot,
    view: &mut GbaDebuggerViewState,
    state: &mut GbaDebuggerUiState,
) {
    ui.label("Memory Watch");
    ui.separator();
    let rows = snapshot.watches.len();
    state.watch_row_inputs.resize_with(rows, String::new);
    state.watch_row_errors.resize(rows, None);

    let mut remove = None;
    egui::ScrollArea::vertical()
        .id_salt("gba_watch_rows")
        .max_height(WATCH_ROWS_HEIGHT)
        .show(ui, |ui| {
            for (index, watch) in snapshot.watches.iter().enumerate() {
                let input = &mut state.watch_row_inputs[index];
                if input.is_empty() {
                    *input = format!("{:08X}", watch.address);
                }
                let mut enter = false;
                let mut size = watch.size;
                ui.horizontal(|ui| {
                    let response = ui.add_sized(
                        [ADDRESS_BOX_WIDTH, 0.0],
                        egui::TextEdit::singleline(input).desired_width(ADDRESS_BOX_WIDTH),
                    );
                    enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if size_picker(ui, ("gba_watch_size", index), &mut size) {
                        view.set_watch_size(index, size);
                    }
                    let value = snapshot.watch_values.get(index).copied().flatten();
                    mono(ui, format_watch_value(watch.size, value));
                    if ui.small_button("X").clicked() {
                        remove = Some(index);
                    }
                });
                if enter {
                    match parse_gba_address(&state.watch_row_inputs[index]) {
                        Some(address) => {
                            view.update_watch_address(index, address);
                            state.watch_row_inputs[index] = format!("{address:08X}");
                            state.watch_row_errors[index] = None;
                        }
                        None => state.watch_row_errors[index] = Some(INVALID.to_string()),
                    }
                }
                if let Some(err) = &state.watch_row_errors[index] {
                    ui.label(error_text(err));
                }
            }
        });
    if let Some(index) = remove {
        view.remove_watch(index);
        state.watch_row_inputs.remove(index);
        state.watch_row_errors.remove(index);
    }

    let mut enter = false;
    let mut add = false;
    ui.horizontal(|ui| {
        let response = ui.add_sized(
            [ADDRESS_BOX_WIDTH, 0.0],
            egui::TextEdit::singleline(&mut state.watch_add_input).desired_width(ADDRESS_BOX_WIDTH),
        );
        enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        size_picker(ui, "gba_watch_add_size", &mut state.watch_add_size);
        add = ui.small_button("Add").clicked();
    });
    if submit_requested(add, enter) {
        match parse_gba_address(&state.watch_add_input) {
            Some(address) => {
                view.add_watch(Watch {
                    address,
                    size: state.watch_add_size,
                });
                state.watch_add_input.clear();
                state.watch_add_size = WatchSize::default();
                state.watch_add_error = None;
            }
            None => state.watch_add_error = Some(INVALID.to_string()),
        }
    }
    if let Some(err) = &state.watch_add_error {
        ui.label(error_text(err));
    }
}

fn render_memory(
    ui: &mut egui::Ui,
    snapshot: &GbaDebuggerSnapshot,
    view: &mut GbaDebuggerViewState,
    state: &mut GbaDebuggerUiState,
) {
    egui::CollapsingHeader::new("Memory")
        .id_salt("gba_memory_header")
        .show(ui, |ui| {
            let base = snapshot.memory_base;
            if state.memory_input_base != Some(base) {
                state.memory_input = format!("{base:08X}");
                state.memory_input_base = Some(base);
                state.memory_error = None;
            }
            let mut enter = false;
            let mut go = false;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("gba_memory_region")
                    .selected_text(snapshot.memory_region.name())
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for region in MemoryRegion::ALL {
                            if ui
                                .selectable_label(region == snapshot.memory_region, region.name())
                                .clicked()
                            {
                                view.pick_region(region);
                            }
                        }
                    });
                let response = ui.add_sized(
                    [ADDRESS_BOX_WIDTH, 0.0],
                    egui::TextEdit::singleline(&mut state.memory_input)
                        .desired_width(ADDRESS_BOX_WIDTH),
                );
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                go = ui.small_button("Go").clicked();
                if ui.small_button("-16").clicked() {
                    view.nudge_memory_base(-16);
                }
                if ui.small_button("+16").clicked() {
                    view.nudge_memory_base(16);
                }
            });
            if submit_requested(go, enter) {
                match parse_gba_address(&state.memory_input) {
                    Some(address) => view.set_memory_base(address),
                    None => state.memory_error = Some(INVALID.to_string()),
                }
            }
            if let Some(err) = &state.memory_error {
                ui.label(error_text(err));
            }
            egui::ScrollArea::vertical()
                .id_salt("gba_memory_bytes")
                .max_height(MEMORY_VIEW_HEIGHT)
                .show(ui, |ui| {
                    for (row, chunk) in snapshot.memory.chunks(16).enumerate() {
                        let addr = base.wrapping_add(row as u32 * 16);
                        let bytes: Vec<String> =
                            chunk.iter().map(|b| format_memory_byte(*b)).collect();
                        mono(ui, format!("{addr:08X}: {}", bytes.join(" ")));
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::debugging::controller::GbaDebuggerController;
    use crate::gba::debugging::test_support::{LOOP, MOV_R0_0, gba_running_thumb};

    #[test]
    fn parse_gba_address_reads_up_to_eight_hex_digits() {
        assert_eq!(parse_gba_address("08000124"), Some(0x0800_0124));
        assert_eq!(parse_gba_address(" 0x3000000 "), Some(0x0300_0000));
        assert_eq!(parse_gba_address("ffffffff"), Some(0xFFFF_FFFF));
        assert_eq!(parse_gba_address("100000000"), None, "nine digits");
        assert_eq!(parse_gba_address("zz"), None);
        assert_eq!(parse_gba_address(""), None);
        assert_eq!(parse_gba_address("0x"), None);
    }

    #[test]
    fn parse_breakpoint_reads_each_kind() {
        assert_eq!(
            parse_breakpoint(0, "08000124"),
            Some(BreakpointKind::Pc(0x0800_0124))
        );
        assert_eq!(
            parse_breakpoint(1, "1823344"),
            Some(BreakpointKind::Cycle(1_823_344))
        );
        assert_eq!(
            parse_breakpoint(2, "0x03000000"),
            Some(BreakpointKind::WriteAddress(0x0300_0000))
        );
        assert_eq!(parse_breakpoint(3, "61"), Some(BreakpointKind::Frame(61)));
        assert_eq!(parse_breakpoint(0, "nope"), None);
        assert_eq!(parse_breakpoint(1, "1F"), None, "cycles are decimal");
        assert_eq!(parse_breakpoint(9, "1"), None);
    }

    #[test]
    fn breakpoint_kinds_are_pc_cycle_write_frame() {
        assert_eq!(BREAKPOINT_KINDS, ["PC", "Cycle", "Write", "Frame"]);
    }

    /// Every piece of text drawn in one frame of the window.
    fn drawn_text(
        snapshot: &GbaDebuggerSnapshot,
        view: &mut GbaDebuggerViewState,
        state: &mut GbaDebuggerUiState,
    ) -> (Vec<String>, GbaDebuggerUiAction) {
        fn collect(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 900.0),
            )),
            ..Default::default()
        };
        let breakpoints = BreakpointList::new();
        let mut action = GbaDebuggerUiAction::default();
        let mut texts = Vec::new();
        // The first frame sizes the window; the second draws it.
        for _ in 0..2 {
            let out = ctx.run_ui(input(), |ui| {
                action = render(ui, snapshot, 1.0, &breakpoints, view, state);
            });
            texts.clear();
            out.shapes
                .iter()
                .for_each(|c| collect(&c.shape, &mut texts));
        }
        (texts, action)
    }

    #[test]
    fn ppu_viewer_button_asks_for_the_viewer() {
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut view = GbaDebuggerViewState::default();
        let dbg = GbaDebuggerController::new(false);
        let snapshot = view.snapshot(&mut gba, dbg.trace());
        let mut state = GbaDebuggerUiState::default();
        let ctx = egui::Context::default();
        let breakpoints = BreakpointList::new();
        let mut action = GbaDebuggerUiAction::default();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                action = render(ui, &snapshot, 1.0, &breakpoints, &mut view, &mut state);
            });
            fn find(shape: &egui::epaint::Shape, out: &mut Option<egui::Pos2>) {
                match shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "PPU Viewer" => {
                        *out = Some(t.galley.rect.translate(t.pos.to_vec2()).center());
                    }
                    egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| find(s, out)),
                    _ => {}
                }
            }
            let mut button = None;
            out.shapes.iter().for_each(|c| find(&c.shape, &mut button));
            (action, button)
        };
        frame(vec![]);
        let pos = frame(vec![]).1.expect("PPU Viewer drawn");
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
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        let mut view = GbaDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x0300_0000,
            size: WatchSize::Word,
        });
        let snapshot = view.snapshot(&mut gba, dbg.trace());
        let mut state = GbaDebuggerUiState::default();

        let (texts, action) = drawn_text(&snapshot, &mut view, &mut state);
        let has = |s: &str| texts.iter().any(|t| t == s);
        for word in [
            "GBA CPU/PPU Data",
            "Step over",
            "Step into",
            "Continue",
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "Run to Timer",
            "PPU Viewer",
            "alpha-",
            "alpha+",
            "Breakpoints",
            "Disassembly — Thumb",
            "CPU Trace",
            "No instructions traced yet",
            "Registers",
            "Banked registers",
            "Memory Watch",
            "Memory",
            "Mode: System  State: Thumb",
            "SPSR: — (System has none)",
            "= 00000000",
        ] {
            assert!(has(word), "missing {word:?} in {texts:?}");
        }
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("T 080000C0: 2000      mov r0, #0"))
        );
        assert!(
            !texts.iter().any(|t| t.starts_with("FIQ ")),
            "Banked registers starts folded"
        );
        assert_eq!(action, GbaDebuggerUiAction::default());
    }
}
