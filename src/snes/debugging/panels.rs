//! The panels both SNES debugger windows are made of (nr-hhfy.5): the
//! Breakpoints fold, Disassembly and CPU Trace on the left, Registers, Memory
//! Watch and the Memory fold on the right, and the waiting card's dimming.
//!
//! The `SNES CPU/PPU Data` window (the 65816) and the `SNES SPC700 Data`
//! window draw the same panels from different text, so the panels take what
//! they show already formatted ([`Body`]), keep the text boxes in
//! [`PanelBoxes`], and hand back what the person changed ([`BodyEdits`]).
//! Each window reads its addresses and breakpoints with its own parsers.

use super::disasm::CodeLine;
use super::snapshot::{Watch, WatchSize};
use crate::gb::debugging::ui::{
    DEBUGGER_UI_FONT_SCALE, apply_debugger_ui_font_scale, debugger_font_id, error_text,
    submit_requested,
};
use crate::platform::debugging::run_to_wait::{WAIT_DIM, WaitCard, draw_wait_card};

pub(super) const INVALID_VALUE: &str = "Invalid value";
pub(super) const INVALID: &str = "Invalid";
const EMPTY_TRACE: &str = "No instructions traced yet";

/// Widest code line: address, four bytes and a long instruction, in chars.
const CODE_LINE_CHARS: f32 = 60.0;
const CHAR_WIDTH_AT_SCALE_ONE: f32 = 8.0;
const CODE_PANEL_PADDING: f32 = 36.0;
pub(super) const RIGHT_PANEL_MIN_WIDTH: f32 = 320.0;
pub(super) const COLUMN_GAP: f32 = 8.0;
const DISASM_VISIBLE_LINES: f32 = 20.0;
const WATCH_ROWS_HEIGHT: f32 = 120.0;
const MEMORY_VIEW_HEIGHT: f32 = 140.0;
const ADDRESS_BOX_WIDTH: f32 = 80.0;

/// Text boxes and inline errors, kept by the frontend across frames.
#[derive(Debug, Default)]
pub struct PanelBoxes {
    pub breakpoint_kind: usize,
    pub breakpoint_value: String,
    pub breakpoint_error: Option<String>,
    pub memory_input: String,
    pub memory_error: Option<String>,
    /// The view address the memory box last showed, so a new address
    /// refills it while a bad value typed stays put.
    pub(super) memory_input_base: Option<u32>,
    pub watch_add_input: String,
    pub watch_add_size: WatchSize,
    pub watch_add_error: Option<String>,
    pub watch_row_inputs: Vec<String>,
    pub watch_row_errors: Vec<Option<String>>,
    /// The PC the disassembly last scrolled to.
    pub(super) last_scrolled_pc: Option<u32>,
}

impl PanelBoxes {
    /// The breakpoint typed in the add row, read by `parse`, clearing the box
    /// and its error; a bad value keeps the box as typed and shows `Invalid value`.
    pub fn submit_breakpoint_with<K>(
        &mut self,
        parse: impl Fn(usize, &str) -> Option<K>,
    ) -> Option<K> {
        let kind = parse(self.breakpoint_kind, &self.breakpoint_value);
        match kind {
            Some(_) => {
                self.breakpoint_value.clear();
                self.breakpoint_error = None;
            }
            None => self.breakpoint_error = Some(INVALID_VALUE.to_string()),
        }
        kind
    }

    /// The watch typed in the add row; a bad address shows `Invalid`.
    pub fn submit_watch_with(&mut self, parse: impl Fn(&str) -> Option<u32>) -> Option<Watch> {
        match parse(&self.watch_add_input) {
            Some(address) => {
                let watch = Watch {
                    address,
                    size: self.watch_add_size,
                };
                self.watch_add_input.clear();
                self.watch_add_size = WatchSize::default();
                self.watch_add_error = None;
                Some(watch)
            }
            None => {
                self.watch_add_error = Some(INVALID.to_string());
                None
            }
        }
    }

    /// The address typed in the Memory box; a bad one shows `Invalid`.
    pub fn submit_memory_address_with(
        &mut self,
        parse: impl Fn(&str) -> Option<u32>,
    ) -> Option<u32> {
        let address = parse(&self.memory_input);
        if address.is_none() {
            self.memory_error = Some(INVALID.to_string());
        }
        address
    }
}

/// What a window's panels show this frame, already in words.
pub(super) struct Body<'a> {
    /// Prefix of every widget id, so the two windows' widgets never meet.
    pub id: &'static str,
    /// Each breakpoint's tick and label.
    pub breakpoints: Vec<(bool, String)>,
    pub breakpoint_kinds: &'a [&'a str],
    pub heading: String,
    pub disasm: &'a [CodeLine],
    pub format_code: fn(&CodeLine) -> String,
    /// The PC the disassembly marks; a new one scrolls it into view.
    pub current_pc: u32,
    pub trace: &'a [CodeLine],
    pub registers: &'a [String],
    pub watches: &'a [Watch],
    pub watch_values: Vec<String>,
    pub format_address: fn(u32) -> String,
    pub parse_address: fn(&str) -> Option<u32>,
    pub regions: Vec<&'static str>,
    pub region: usize,
    pub memory_base: u32,
    pub memory_lines: Vec<String>,
    /// How the Memory box reads an address in the region shown.
    pub parse_memory_address: &'a dyn Fn(&str) -> Option<u32>,
}

/// What the person changed in the panels this frame.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct BodyEdits<K> {
    pub add_breakpoint: Option<K>,
    pub remove_breakpoint: Option<usize>,
    pub enable_breakpoint: Option<usize>,
    pub disable_breakpoint: Option<usize>,
    pub pick_region: Option<usize>,
    pub set_memory_base: Option<u32>,
    pub nudge_memory_base: Option<i32>,
    pub add_watch: Option<Watch>,
    pub remove_watch: Option<usize>,
    pub set_watch_address: Option<(usize, u32)>,
    pub set_watch_size: Option<(usize, WatchSize)>,
}

impl<K> Default for BodyEdits<K> {
    fn default() -> Self {
        Self {
            add_breakpoint: None,
            remove_breakpoint: None,
            enable_breakpoint: None,
            disable_breakpoint: None,
            pick_region: None,
            set_memory_base: None,
            nudge_memory_base: None,
            add_watch: None,
            remove_watch: None,
            set_watch_address: None,
            set_watch_size: None,
        }
    }
}

/// How a waiting Run to shows on a window.
#[derive(Clone, Copy)]
pub(crate) enum Wait<'a> {
    None,
    /// The card, over everything below the buttons.
    Card(&'a WaitCard),
    /// Only the dimming, painted in the window itself so a window in front
    /// covers it: the window behind the one that carries the card.
    DimOnly,
}

/// Draw everything below a window's button row, which the caller has drawn
/// and whose bottom is `below_buttons`.
pub(super) fn body<K>(
    ui: &mut egui::Ui,
    body: &Body<'_>,
    boxes: &mut PanelBoxes,
    parse_breakpoint: impl Fn(usize, &str) -> Option<K>,
    below_buttons: f32,
    wait: Wait<'_>,
) -> BodyEdits<K> {
    let mut edits = BodyEdits::default();
    breakpoints_fold(ui, body, boxes, parse_breakpoint, &mut edits);
    ui.separator();

    // Each column's group frame draws its margins outside the size it is given, and egui
    // spaces the three items of the row; a window that grows to fit its content (the
    // SPC700's) would otherwise widen by that much every frame.
    let framing = egui::Frame::group(ui.style()).total_margin().sum();
    let row_spacing = 2.0 * ui.spacing().item_spacing.x;
    let usable = egui::vec2(
        (ui.available_width() - 2.0 * framing.x - COLUMN_GAP - row_spacing).max(0.0),
        (ui.available_height() - framing.y).max(0.0),
    );
    let target_left =
        CODE_LINE_CHARS * CHAR_WIDTH_AT_SCALE_ONE * DEBUGGER_UI_FONT_SCALE + CODE_PANEL_PADDING;
    let left_w = target_left.min((usable.x - RIGHT_PANEL_MIN_WIDTH).max(0.0));
    let right_w = (usable.x - left_w).max(0.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, usable.y),
            egui::Layout::top_down(egui::Align::Min),
            |ui| code_column(ui, body, boxes, egui::vec2(left_w, usable.y)),
        );
        ui.add_space(COLUMN_GAP);
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, usable.y),
            egui::Layout::top_down(egui::Align::Min),
            |ui| right_column(ui, body, boxes, &mut edits, egui::vec2(right_w, usable.y)),
        );
    });

    let window = ui.max_rect();
    let lower = egui::Rect::from_min_max(
        egui::pos2(window.left(), below_buttons),
        window.right_bottom(),
    );
    match wait {
        Wait::None => {}
        Wait::Card(card) => draw_wait_card(ui.ctx(), lower, card),
        Wait::DimOnly => {
            ui.painter().rect_filled(lower, 0.0, WAIT_DIM);
        }
    }
    edits
}

fn breakpoints_fold<K>(
    ui: &mut egui::Ui,
    body: &Body<'_>,
    boxes: &mut PanelBoxes,
    parse: impl Fn(usize, &str) -> Option<K>,
    edits: &mut BodyEdits<K>,
) {
    let id = body.id;
    egui::CollapsingHeader::new("Breakpoints")
        .id_salt(format!("{id}_bp_header"))
        .show(ui, |ui| {
            for (index, (enabled, label)) in body.breakpoints.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut ticked = *enabled;
                    if ui.checkbox(&mut ticked, "").changed() {
                        if ticked {
                            edits.enable_breakpoint = Some(index);
                        } else {
                            edits.disable_breakpoint = Some(index);
                        }
                    }
                    ui.label(label);
                    if ui.small_button("X").clicked() {
                        edits.remove_breakpoint = Some(index);
                    }
                });
            }
            ui.separator();
            let mut enter = false;
            let mut add = false;
            ui.horizontal(|ui| {
                let kinds = body.breakpoint_kinds;
                let kind = kinds
                    .get(boxes.breakpoint_kind)
                    .copied()
                    .unwrap_or(kinds[0]);
                egui::ComboBox::from_id_salt(format!("{id}_bp_kind"))
                    .selected_text(kind)
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for (index, name) in kinds.iter().enumerate() {
                            ui.selectable_value(&mut boxes.breakpoint_kind, index, *name);
                        }
                    });
                let response = ui.add_sized(
                    [120.0, 0.0],
                    egui::TextEdit::singleline(&mut boxes.breakpoint_value).desired_width(120.0),
                );
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add = ui.small_button("Add").clicked();
            });
            if submit_requested(add, enter) {
                edits.add_breakpoint = boxes.submit_breakpoint_with(&parse);
            }
            if let Some(err) = &boxes.breakpoint_error {
                ui.label(error_text(err));
            }
        });
}

fn code_column(ui: &mut egui::Ui, body: &Body<'_>, boxes: &mut PanelBoxes, size: egui::Vec2) {
    let id = body.id;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_size(size);
        apply_debugger_ui_font_scale(ui);
        ui.label(&body.heading);
        ui.separator();
        let line_height =
            ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let disasm_height =
            (line_height * DISASM_VISIBLE_LINES).min(ui.available_height().max(0.0));
        let scroll = boxes.last_scrolled_pc != Some(body.current_pc);
        boxes.last_scrolled_pc = Some(body.current_pc);
        egui::ScrollArea::vertical()
            .id_salt(format!("{id}_disasm"))
            .max_height(disasm_height)
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                for line in body.disasm {
                    let response = code_line(ui, line, body.format_code);
                    if line.is_current && scroll {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                }
            });

        ui.separator();
        ui.label("CPU Trace");
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(format!("{id}_trace"))
            .stick_to_bottom(true)
            .max_height(ui.available_height().max(0.0))
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                if body.trace.is_empty() {
                    ui.label(EMPTY_TRACE);
                }
                for line in body.trace {
                    mono(ui, (body.format_code)(line));
                }
            });
    });
}

fn code_line(
    ui: &mut egui::Ui,
    line: &CodeLine,
    format: fn(&CodeLine) -> String,
) -> egui::Response {
    let text = format(line);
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

fn right_column<K>(
    ui: &mut egui::Ui,
    body: &Body<'_>,
    boxes: &mut PanelBoxes,
    edits: &mut BodyEdits<K>,
    size: egui::Vec2,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_size(size);
        apply_debugger_ui_font_scale(ui);
        egui::ScrollArea::vertical()
            .id_salt(format!("{}_right_column", body.id))
            .max_height(size.y)
            .show(ui, |ui| {
                apply_debugger_ui_font_scale(ui);
                registers(ui, body.registers);
                ui.add_space(COLUMN_GAP);
                memory_watch(ui, body, boxes, edits);
                ui.add_space(COLUMN_GAP);
                memory_fold(ui, body, boxes, edits);
            });
    });
}

fn mono(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).monospace());
}

fn registers(ui: &mut egui::Ui, lines: &[String]) {
    ui.label("Registers");
    ui.separator();
    for line in lines {
        if line.is_empty() {
            ui.add_space(4.0);
        } else {
            mono(ui, line);
        }
    }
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

fn memory_watch<K>(
    ui: &mut egui::Ui,
    body: &Body<'_>,
    boxes: &mut PanelBoxes,
    edits: &mut BodyEdits<K>,
) {
    let id = body.id;
    ui.label("Memory Watch");
    ui.separator();
    let rows = body.watches.len();
    boxes.watch_row_inputs.resize_with(rows, String::new);
    boxes.watch_row_errors.resize(rows, None);

    egui::ScrollArea::vertical()
        .id_salt(format!("{id}_watch_rows"))
        .max_height(WATCH_ROWS_HEIGHT)
        .show(ui, |ui| {
            for (index, watch) in body.watches.iter().enumerate() {
                let input = &mut boxes.watch_row_inputs[index];
                if input.is_empty() {
                    *input = (body.format_address)(watch.address);
                }
                let mut enter = false;
                let mut size = watch.size;
                ui.horizontal(|ui| {
                    let response = ui.add_sized(
                        [ADDRESS_BOX_WIDTH, 0.0],
                        egui::TextEdit::singleline(input).desired_width(ADDRESS_BOX_WIDTH),
                    );
                    enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if size_picker(ui, (format!("{id}_watch_size"), index), &mut size) {
                        edits.set_watch_size = Some((index, size));
                    }
                    let value = body.watch_values.get(index).cloned().unwrap_or_default();
                    mono(ui, value);
                    if ui.small_button("X").clicked() {
                        edits.remove_watch = Some(index);
                    }
                });
                if enter {
                    match (body.parse_address)(&boxes.watch_row_inputs[index]) {
                        Some(address) => {
                            edits.set_watch_address = Some((index, address));
                            boxes.watch_row_inputs[index] = (body.format_address)(address);
                            boxes.watch_row_errors[index] = None;
                        }
                        None => boxes.watch_row_errors[index] = Some(INVALID.to_string()),
                    }
                }
                if let Some(err) = &boxes.watch_row_errors[index] {
                    ui.label(error_text(err));
                }
            }
        });
    if let Some(index) = edits.remove_watch {
        boxes.watch_row_inputs.remove(index);
        boxes.watch_row_errors.remove(index);
    }

    let mut enter = false;
    let mut add = false;
    ui.horizontal(|ui| {
        let response = ui.add_sized(
            [ADDRESS_BOX_WIDTH, 0.0],
            egui::TextEdit::singleline(&mut boxes.watch_add_input).desired_width(ADDRESS_BOX_WIDTH),
        );
        enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        size_picker(
            ui,
            format!("{id}_watch_add_size"),
            &mut boxes.watch_add_size,
        );
        add = ui.small_button("Add").clicked();
    });
    if submit_requested(add, enter) {
        edits.add_watch = boxes.submit_watch_with(body.parse_address);
    }
    if let Some(err) = &boxes.watch_add_error {
        ui.label(error_text(err));
    }
}

fn memory_fold<K>(
    ui: &mut egui::Ui,
    body: &Body<'_>,
    boxes: &mut PanelBoxes,
    edits: &mut BodyEdits<K>,
) {
    let id = body.id;
    egui::CollapsingHeader::new("Memory")
        .id_salt(format!("{id}_memory_header"))
        .show(ui, |ui| {
            let base = body.memory_base;
            if boxes.memory_input_base != Some(base) {
                boxes.memory_input = (body.format_address)(base);
                boxes.memory_input_base = Some(base);
                boxes.memory_error = None;
            }
            let mut enter = false;
            let mut go = false;
            ui.horizontal(|ui| {
                let shown = body.regions.get(body.region).copied().unwrap_or_default();
                egui::ComboBox::from_id_salt(format!("{id}_memory_region"))
                    .selected_text(shown)
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for (index, name) in body.regions.iter().enumerate() {
                            if ui.selectable_label(index == body.region, *name).clicked() {
                                edits.pick_region = Some(index);
                            }
                        }
                    });
                let response = ui.add_sized(
                    [ADDRESS_BOX_WIDTH, 0.0],
                    egui::TextEdit::singleline(&mut boxes.memory_input)
                        .desired_width(ADDRESS_BOX_WIDTH),
                );
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                go = ui.small_button("Go").clicked();
                if ui.small_button("-16").clicked() {
                    edits.nudge_memory_base = Some(-16);
                }
                if ui.small_button("+16").clicked() {
                    edits.nudge_memory_base = Some(16);
                }
            });
            if submit_requested(go, enter) {
                edits.set_memory_base = boxes.submit_memory_address_with(body.parse_memory_address);
            }
            if let Some(err) = &boxes.memory_error {
                ui.label(error_text(err));
            }
            egui::ScrollArea::vertical()
                .id_salt(format!("{id}_memory_bytes"))
                .max_height(MEMORY_VIEW_HEIGHT)
                .show(ui, |ui| {
                    for line in &body.memory_lines {
                        mono(ui, line);
                    }
                });
        });
}
