//! The "SNES PPU Viewer" window (egui): the GBA viewer's window with five
//! tabs drawn from a [`SnesPpuViewerSnapshot`], every choice written straight
//! to the [`SnesPpuViewerState`].

use super::ppu_viewer::{
    BLANKED_NOTE, OUTLINE_CAPTION, PALETTE_HALVES, SCREEN_LAYERS, SPRITE_COLUMNS, SPRITE_COUNT,
    ScreenSide, SnesPpuViewerSnapshot, SnesPpuViewerState, TILES_CAPTION, TOO_MANY, Tab,
    TileFormat, blanked, format_brightness, format_colour_math, format_colour_readout,
    format_layer_info, format_layer_missing, format_layer_off, format_mode, format_sprite_details,
    format_sprite_header, format_tile_readout, format_windows, layer_bpp, layer_name, layer_on,
    layer_size, palette_colour, palette_name, render_layer, render_screen, render_sprite_grid,
    render_tiles, screen_layers, screen_outline, shown_layer, tile_at, too_many_on_a_line,
};
use crate::gba::debugging::ppu_viewer_ui::{picture, upload};

pub const WINDOW_TITLE: &str = "SNES PPU Viewer";
/// As the GBA PPU Viewer.
const WINDOW_SIZE: [f32; 2] = [560.0, 700.0];
const GAP: f32 = 8.0;
const SPRITE_DETAIL_SIZE: f32 = 128.0;
/// The Screen tab's pictures sit side by side only when each gets at least
/// the console's 256 dots; narrower, they stack.
const SCREEN_MIN_WIDTH: f32 = 256.0;
/// Room left of the palette grid for its two labels.
const PALETTE_LABEL_WIDTH: f32 = 96.0;
const YELLOW: egui::Color32 = egui::Color32::from_rgb(255, 221, 0);
const ORANGE: egui::Color32 = egui::Color32::from_rgb(255, 150, 40);

/// The window's pictures as egui textures, redrawn only when the snapshot
/// or a choice that shapes them changes.
#[derive(Default)]
pub struct SnesPpuViewerTextures {
    drawn_from: Option<SnesPpuViewerSnapshot>,
    tiles: Option<egui::TextureHandle>,
    tiles_key: Option<(TileFormat, u8)>,
    layer: Option<egui::TextureHandle>,
    layer_key: Option<usize>,
    sprites: Option<egui::TextureHandle>,
    sprites_drawn: bool,
    screens: [Option<egui::TextureHandle>; 2],
    screens_drawn: bool,
    /// Where the sprite grid was last drawn, for hit-testing in tests.
    pub(crate) sprite_grid: Option<egui::Rect>,
    /// Where the palette grid was last drawn.
    pub(crate) palette_grid: Option<egui::Rect>,
}

impl SnesPpuViewerTextures {
    /// Forget every picture when the game's video state has changed.
    fn follow(&mut self, snap: &SnesPpuViewerSnapshot) {
        if self.drawn_from.as_ref() != Some(snap) {
            self.drawn_from = Some(snap.clone());
            self.tiles_key = None;
            self.layer_key = None;
            self.sprites_drawn = false;
            self.screens_drawn = false;
        }
    }
}

/// Draw the window for one frame, when it is open.
pub fn render(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    state: &mut SnesPpuViewerState,
    textures: &mut SnesPpuViewerTextures,
) {
    if !state.is_visible() {
        return;
    }
    textures.follow(snap);
    egui::Window::new(WINDOW_TITLE)
        .default_size(WINDOW_SIZE)
        // Above the debugger, which fills the game's window.
        .order(egui::Order::Foreground)
        .resizable(true)
        .vscroll(true)
        .show(ui.ctx(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for tab in Tab::ALL {
                    if ui.selectable_label(state.tab == tab, tab.name()).clicked() {
                        state.tab = tab;
                    }
                }
            });
            ui.separator();
            match state.tab {
                Tab::Tiles => tiles_tab(ui, snap, state, textures),
                Tab::Backgrounds => backgrounds_tab(ui, snap, state, textures),
                Tab::Sprites => sprites_tab(ui, snap, state, textures),
                Tab::Palettes => palettes_tab(ui, snap, textures),
                Tab::Screen => screen_tab(ui, snap, textures),
            }
        });
}

fn tiles_tab(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    state: &mut SnesPpuViewerState,
    textures: &mut SnesPpuViewerTextures,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Colours:");
        for format in TileFormat::ALL {
            if ui
                .selectable_label(state.format == format, format.label())
                .clicked()
            {
                state.format = format;
            }
        }
        ui.add_space(GAP);
        ui.add_enabled_ui(state.format.palette_choices() > 0, |ui| {
            ui.label("Palette:");
            if ui.button("◀").clicked() {
                state.step_palette(-1);
            }
            ui.label(palette_name(state.format, state.palette()));
            if ui.button("▶").clicked() {
                state.step_palette(1);
            }
        });
    });
    let key = (state.format, state.palette());
    if textures.tiles_key != Some(key) {
        let image = render_tiles(snap, state.format, state.palette());
        upload(ui.ctx(), &mut textures.tiles, "snes_ppu_tiles", &image);
        textures.tiles_key = Some(key);
    }
    ui.label(TILES_CAPTION);
    let mut hovered = None;
    if let Some(texture) = &textures.tiles {
        let (_, at) = picture(ui, texture, ui.available_width());
        if let Some((x, y)) = at {
            hovered = tile_at(state.format, x, y);
        }
    }
    ui.label(format_tile_readout(hovered));
}

fn backgrounds_tab(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    state: &mut SnesPpuViewerState,
    textures: &mut SnesPpuViewerTextures,
) {
    let mode = snap.bg_mode;
    let shown = shown_layer(mode, state.layer);
    ui.horizontal_wrapped(|ui| {
        for bg in 0..4 {
            let name = layer_name(bg);
            if layer_bpp(mode, bg).is_some() {
                if ui.selectable_label(shown == bg, name).clicked() {
                    state.layer = bg;
                }
            } else {
                ui.add_enabled(false, egui::Button::new(name))
                    .on_disabled_hover_text(format_layer_missing(mode, bg));
            }
        }
        ui.label(format_mode(mode));
    });
    // A click above may have chosen another layer.
    let bg = shown_layer(mode, state.layer);
    if !layer_on(snap, bg) {
        ui.colored_label(ORANGE, format_layer_off(bg));
    }
    if let Some(info) = format_layer_info(snap, bg) {
        ui.label(info);
    }
    if textures.layer_key != Some(bg)
        && let Some(image) = render_layer(snap, bg)
    {
        upload(ui.ctx(), &mut textures.layer, "snes_ppu_layer", &image);
        textures.layer_key = Some(bg);
    }
    if let (Some(texture), Some((w, _))) = (&textures.layer, layer_size(snap, bg)) {
        let (response, _) = picture(ui, texture, ui.available_width());
        let rect = response.rect;
        let scale = rect.width() / w as f32;
        let painter = ui.painter_at(rect);
        for [a, b] in screen_outline(snap, bg) {
            painter.line_segment(
                [
                    rect.min + egui::vec2(a.0, a.1) * scale,
                    rect.min + egui::vec2(b.0, b.1) * scale,
                ],
                egui::Stroke::new(2.0_f32, YELLOW),
            );
        }
    }
    ui.label(OUTLINE_CAPTION);
}

fn sprites_tab(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    state: &mut SnesPpuViewerState,
    textures: &mut SnesPpuViewerTextures,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(format_sprite_header(snap));
        if too_many_on_a_line(snap) {
            ui.colored_label(ORANGE, TOO_MANY);
        }
    });
    if !textures.sprites_drawn {
        let grid = render_sprite_grid(snap);
        upload(ui.ctx(), &mut textures.sprites, "snes_ppu_sprites", &grid);
        textures.sprites_drawn = true;
    }
    let Some(texture) = &textures.sprites else {
        return;
    };
    let (response, _) = picture(ui, texture, ui.available_width());
    let grid = response.rect;
    textures.sprite_grid = Some(grid);
    let square = grid.width() / SPRITE_COLUMNS as f32;
    let cell_rect = |i: usize| {
        egui::Rect::from_min_size(
            grid.min
                + egui::vec2(
                    (i % SPRITE_COLUMNS) as f32 * square,
                    (i / SPRITE_COLUMNS) as f32 * square,
                ),
            egui::vec2(square, square),
        )
    };
    let painter = ui.painter_at(grid.expand(2.0));
    if let Some(i) = response.hover_pos().and_then(|p| sprite_at(grid, p)) {
        let r = cell_rect(i).shrink(1.0);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        painter.extend(egui::Shape::dashed_line(
            &corners,
            egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
            4.0,
            3.0,
        ));
        if response.clicked() {
            state.picked_sprite = i;
        }
    }
    let picked = state.picked_sprite.min(SPRITE_COUNT - 1);
    painter.rect_stroke(
        cell_rect(picked).shrink(1.0),
        0.0,
        egui::Stroke::new(2.0_f32, YELLOW),
        egui::StrokeKind::Inside,
    );

    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(SPRITE_DETAIL_SIZE, SPRITE_DETAIL_SIZE),
            egui::Sense::hover(),
        );
        let rows = (SPRITE_COUNT / SPRITE_COLUMNS) as f32;
        let uv = egui::Rect::from_min_size(
            egui::pos2(
                (picked % SPRITE_COLUMNS) as f32 / SPRITE_COLUMNS as f32,
                (picked / SPRITE_COLUMNS) as f32 / rows,
            ),
            egui::vec2(1.0 / SPRITE_COLUMNS as f32, 1.0 / rows),
        );
        ui.painter()
            .image(texture.id(), rect, uv, egui::Color32::WHITE);
        ui.vertical(|ui| {
            for line in format_sprite_details(snap, picked) {
                ui.label(line);
            }
        });
    });
}

/// The sprite whose square in the 16 × 8 grid is under `p`; the grid's
/// right and bottom edges belong to the last column and row.
fn sprite_at(grid: egui::Rect, p: egui::Pos2) -> Option<usize> {
    if !grid.contains(p) {
        return None;
    }
    let rows = SPRITE_COUNT / SPRITE_COLUMNS;
    let square = grid.width() / SPRITE_COLUMNS as f32;
    let rel = (p - grid.min) / square;
    let (col, row) = (
        (rel.x as usize).min(SPRITE_COLUMNS - 1),
        (rel.y as usize).min(rows - 1),
    );
    Some(row * SPRITE_COLUMNS + col)
}

/// One 16 × 16 grid of all of colour memory, a line between rows 7 and 8,
/// each half labelled on its left.
fn palettes_tab(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    textures: &mut SnesPpuViewerTextures,
) {
    let side = (ui.available_width() - PALETTE_LABEL_WIDTH).max(16.0);
    let square = side / 16.0;
    let (whole, response) = ui.allocate_exact_size(
        egui::vec2(PALETTE_LABEL_WIDTH + side, side),
        egui::Sense::hover(),
    );
    let grid = egui::Rect::from_min_size(
        whole.min + egui::vec2(PALETTE_LABEL_WIDTH, 0.0),
        egui::vec2(side, side),
    );
    textures.palette_grid = Some(grid);
    let painter = ui.painter_at(whole);
    let cell = |index: usize| {
        egui::Rect::from_min_size(
            grid.min + egui::vec2((index % 16) as f32 * square, (index / 16) as f32 * square),
            egui::vec2(square, square),
        )
    };
    for index in 0..256 {
        let [r, g, b, _] = palette_colour(snap, index);
        painter.rect_filled(cell(index), 0.0, egui::Color32::from_rgb(r, g, b));
    }
    let text = ui.visuals().text_color();
    let font = egui::TextStyle::Body.resolve(ui.style());
    for (half, (name, palettes)) in PALETTE_HALVES.iter().enumerate() {
        let top = whole.top() + half as f32 * 8.0 * square;
        let at = egui::pos2(whole.left(), top);
        let line = painter.text(at, egui::Align2::LEFT_TOP, *name, font.clone(), text);
        painter.text(
            egui::pos2(whole.left(), line.bottom()),
            egui::Align2::LEFT_TOP,
            *palettes,
            font.clone(),
            text,
        );
    }
    let middle = grid.top() + 8.0 * square;
    painter.line_segment(
        [
            egui::pos2(whole.left(), middle),
            egui::pos2(grid.right(), middle),
        ],
        egui::Stroke::new(2.0_f32, text),
    );
    let hovered = response.hover_pos().filter(|p| grid.contains(*p)).map(|p| {
        let rel = (p - grid.min) / square;
        (rel.y as usize).min(15) * 16 + (rel.x as usize).min(15)
    });
    if let Some(index) = hovered {
        painter.rect_stroke(
            cell(index),
            0.0,
            egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    ui.label(format_colour_readout(snap, hovered));
}

fn screen_tab(
    ui: &mut egui::Ui,
    snap: &SnesPpuViewerSnapshot,
    textures: &mut SnesPpuViewerTextures,
) {
    if blanked(snap) {
        ui.colored_label(ORANGE, BLANKED_NOTE);
    }
    if !textures.screens_drawn {
        for (i, side) in [ScreenSide::Main, ScreenSide::Sub].into_iter().enumerate() {
            if let Some(image) = render_screen(snap, side) {
                let name = ["snes_ppu_main", "snes_ppu_sub"][i];
                upload(ui.ctx(), &mut textures.screens[i], name, &image);
            }
        }
        textures.screens_drawn = true;
    }
    let side_by_side = ui.available_width() >= 2.0 * SCREEN_MIN_WIDTH + GAP;
    let width = if side_by_side {
        (ui.available_width() - GAP) / 2.0
    } else {
        ui.available_width()
    };
    let one = |ui: &mut egui::Ui, i: usize, side: ScreenSide| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.label(side.name());
                if let Some(texture) = &textures.screens[i] {
                    picture(ui, texture, width);
                }
                ui.horizontal_wrapped(|ui| {
                    for (on, name) in screen_layers(snap, side).into_iter().zip(SCREEN_LAYERS) {
                        let mut on = on;
                        // Read-only: what the game puts on this screen.
                        ui.add_enabled(false, egui::Checkbox::new(&mut on, name));
                    }
                });
            },
        );
    };
    if side_by_side {
        ui.horizontal_top(|ui| {
            one(ui, 0, ScreenSide::Main);
            one(ui, 1, ScreenSide::Sub);
        });
    } else {
        one(ui, 0, ScreenSide::Main);
        ui.add_space(GAP);
        one(ui, 1, ScreenSide::Sub);
    }
    ui.add_space(GAP);
    ui.label(format_colour_math(snap));
    if let Some(windows) = format_windows(snap) {
        ui.label(windows);
    }
    ui.label(format_brightness(snap));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::debugging::ppu_viewer::Tab;
    use crate::snes::debugging::ppu_viewer::test_support::{blank, set_colour};
    use crate::snes::ppu::viewer::ComposedScreens;

    /// One drawn piece of text and where it is.
    struct Drawn {
        text: String,
        rect: egui::Rect,
        colour: egui::Color32,
    }

    fn collect(shape: &egui::epaint::Shape, out: &mut Vec<Drawn>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(Drawn {
                text: t.galley.text().to_string(),
                rect: t.galley.rect.translate(t.pos.to_vec2()),
                colour: t
                    .galley
                    .job
                    .sections
                    .first()
                    .map_or(t.fallback_color, |s| s.format.color),
            }),
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }

    /// A headless window: frames drawn with an optional pointer.
    struct Harness {
        ctx: egui::Context,
        screen: egui::Vec2,
        textures: SnesPpuViewerTextures,
        drawn: Vec<Drawn>,
        uploads: usize,
    }

    impl Harness {
        fn new() -> Self {
            Self::sized(1280.0, 1000.0)
        }

        fn sized(w: f32, h: f32) -> Self {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| {
                s.interaction.tooltip_delay = 0.0;
                s.interaction.show_tooltips_only_when_still = false;
            });
            Self {
                ctx,
                screen: egui::vec2(w, h),
                textures: SnesPpuViewerTextures::default(),
                drawn: Vec::new(),
                uploads: 0,
            }
        }

        fn frame(
            &mut self,
            snap: &SnesPpuViewerSnapshot,
            state: &mut SnesPpuViewerState,
            events: Vec<egui::Event>,
        ) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen)),
                events,
                ..Default::default()
            };
            let textures = &mut self.textures;
            let out = self
                .ctx
                .run_ui(input, |ui| render(ui, snap, state, textures));
            self.uploads = out.textures_delta.set.len();
            self.drawn.clear();
            for clipped in &out.shapes {
                collect(&clipped.shape, &mut self.drawn);
            }
        }

        /// Two frames, so the window has its size.
        fn draw(&mut self, snap: &SnesPpuViewerSnapshot, state: &mut SnesPpuViewerState) {
            self.frame(snap, state, vec![]);
            self.frame(snap, state, vec![]);
        }

        fn texts(&self) -> Vec<&str> {
            self.drawn.iter().map(|d| d.text.as_str()).collect()
        }

        fn has(&self, text: &str) -> bool {
            self.drawn.iter().any(|d| d.text == text)
        }

        fn find(&self, text: &str) -> &Drawn {
            self.drawn
                .iter()
                .find(|d| d.text == text)
                .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", self.texts()))
        }

        /// The last text drawn with these words (a heading below the tabs).
        fn find_last(&self, text: &str) -> &Drawn {
            self.drawn
                .iter()
                .rev()
                .find(|d| d.text == text)
                .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", self.texts()))
        }

        fn click_at(
            &mut self,
            snap: &SnesPpuViewerSnapshot,
            state: &mut SnesPpuViewerState,
            pos: egui::Pos2,
        ) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            self.frame(snap, state, vec![egui::Event::PointerMoved(pos)]);
            self.frame(snap, state, vec![button(true)]);
            self.frame(snap, state, vec![button(false)]);
            self.frame(snap, state, vec![]);
        }

        fn click(
            &mut self,
            snap: &SnesPpuViewerSnapshot,
            state: &mut SnesPpuViewerState,
            text: &str,
        ) {
            let pos = self.find(text).rect.center();
            self.click_at(snap, state, pos);
        }

        fn hover_at(
            &mut self,
            snap: &SnesPpuViewerSnapshot,
            state: &mut SnesPpuViewerState,
            pos: egui::Pos2,
        ) {
            self.frame(snap, state, vec![egui::Event::PointerMoved(pos)]);
            self.frame(snap, state, vec![]);
        }
    }

    fn mode1() -> SnesPpuViewerSnapshot {
        let mut snap = blank();
        snap.bg_mode = 1;
        snap.tm = 0x11;
        snap.ts = 0x02;
        for i in 0..128 {
            snap.oam[i * 4 + 1] = 240; // parked below the screen
        }
        snap
    }

    fn visible() -> SnesPpuViewerState {
        let mut state = SnesPpuViewerState::default();
        state.toggle();
        state
    }

    fn is_orange(c: egui::Color32) -> bool {
        c.r() > 200 && c.g() > 100 && c.b() < 80
    }

    #[test]
    fn the_window_opens_on_tiles_with_the_agreed_words() {
        let mut h = Harness::new();
        let mut state = visible();
        h.draw(&mode1(), &mut state);
        for word in [
            "SNES PPU Viewer",
            "Tiles",
            "Backgrounds",
            "Sprites",
            "Palettes",
            "Screen",
            "Colours:",
            "4",
            "16",
            "256",
            "Mode 7",
            "Palette:",
            "◀",
            "Backgrounds palette 0",
            "▶",
            "Video memory 0000–7FFF",
            "Point at a tile to read its address.",
        ] {
            assert!(h.has(word), "missing {word:?} in {:?}", h.texts());
        }
        let tabs: Vec<f32> = ["Tiles", "Backgrounds", "Sprites", "Palettes", "Screen"]
            .iter()
            .map(|t| h.find(t).rect.left())
            .collect();
        assert!(tabs.windows(2).all(|w| w[0] < w[1]), "tab order {tabs:?}");
    }

    #[test]
    fn a_hidden_viewer_draws_nothing() {
        let mut h = Harness::new();
        let mut state = SnesPpuViewerState::default();
        h.draw(&mode1(), &mut state);
        assert!(!h.has("SNES PPU Viewer"));
    }

    #[test]
    fn tiles_colours_and_palette_choices() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode1();
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "▶");
        assert!(h.has("Backgrounds palette 1"));
        h.click(&snap, &mut state, "◀");
        h.click(&snap, &mut state, "◀");
        assert!(h.has("Sprites palette 7"), "{:?}", h.texts());
        h.click(&snap, &mut state, "4");
        assert!(
            h.has("Backgrounds palette 0"),
            "the 4-colour stepper's own place"
        );
        h.click(&snap, &mut state, "◀");
        assert!(h.has("Backgrounds palette 31"), "{:?}", h.texts());
        for format in ["256", "Mode 7"] {
            h.click(&snap, &mut state, format);
            h.click(&snap, &mut state, "▶");
            assert_eq!(
                (state.palette_4, state.palette_16),
                (31, 15),
                "{format}: greyed"
            );
        }
        h.click(&snap, &mut state, "16");
        assert!(h.has("Sprites palette 7"));
    }

    #[test]
    fn tiles_read_out_the_tile_under_the_mouse() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode1();
        h.draw(&snap, &mut state);
        let caption = h.find("Video memory 0000–7FFF").rect;
        // Two tiles across, one down, in a picture scaled to the window's width.
        let pos = egui::pos2(caption.left() + 1.0, caption.bottom() + 6.0);
        h.hover_at(&snap, &mut state, pos);
        assert!(h.has("Tile 000 · VRAM 0000"), "{:?}", h.texts());
    }

    #[test]
    fn backgrounds_show_the_chosen_layer_its_screens_and_the_off_note() {
        let mut h = Harness::new();
        let mut state = visible();
        let mut snap = mode1();
        snap.bg_screen_size[0] = 1;
        snap.bg_hofs[0] = 96;
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "Backgrounds");
        assert_eq!(state.tab, Tab::Backgrounds);
        for word in [
            "BG1",
            "BG2",
            "BG3",
            "BG4",
            "· Mode 1",
            "BG1: 512×256 · 16 colours · 8×8 tiles · scroll X=96 Y=0 · main screen",
            "Yellow outline: the part on screen now.",
        ] {
            assert!(h.has(word), "missing {word:?} in {:?}", h.texts());
        }
        h.click(&snap, &mut state, "BG2");
        assert_eq!(state.layer, 1);
        assert!(h.has("BG2: 256×256 · 16 colours · 8×8 tiles · scroll X=0 Y=0 · sub screen"));
        assert!(!h.texts().iter().any(|t| t.contains("turned off")));
        h.click(&snap, &mut state, "BG3");
        let note = h.find("BG3 is turned off: not on the main or sub screen.");
        assert!(is_orange(note.colour), "orange: {:?}", note.colour);
        let info = h.find("BG3: 256×256 · 4 colours · 8×8 tiles · scroll X=0 Y=0");
        assert!(
            note.rect.top() < info.rect.top(),
            "the note is above the info line"
        );
        assert!(
            h.has("Yellow outline: the part on screen now."),
            "drawn as normal"
        );
    }

    #[test]
    fn a_layer_the_mode_lacks_is_greyed_and_says_why() {
        let mut state = visible();
        state.tab = Tab::Backgrounds;
        let mut snap = mode1();
        snap.bg_mode = 7;
        let mut h = Harness::new();
        h.draw(&snap, &mut state);
        assert!(
            h.has("BG1: 1024×1024 · Mode 7 · rotated/scaled · wraps · main screen"),
            "{:?}",
            h.texts()
        );
        let pos = h.find("BG4").rect.center();
        h.hover_at(&snap, &mut state, pos);
        assert!(h.has("Mode 7 has no BG4"), "hover text: {:?}", h.texts());
        h.click(&snap, &mut state, "BG2");
        assert_eq!(state.layer, 0, "greyed: nothing changes");
    }

    #[test]
    fn sprites_pick_by_click_and_say_when_there_are_too_many() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Sprites;
        let mut snap = mode1();
        h.draw(&snap, &mut state);
        assert!(
            h.has("128 sprites · 0 on screen · small 8×8, large 16×16"),
            "{:?}",
            h.texts()
        );
        assert!(h.has("Sprite 0 · off screen"));
        assert!(!h.has("· too many on a line"));
        // Sprite 1: 8×8 at (88, 96).
        snap.oam[4..8].copy_from_slice(&[88, 96, 0x42, 0x40]);
        h.draw(&snap, &mut state);
        let grid = h.textures.sprite_grid.expect("the grid was drawn");
        let square = grid.width() / 16.0;
        let pos = grid.left_top() + egui::vec2(square * 1.5, square * 0.5);
        h.hover_at(&snap, &mut state, pos);
        assert_eq!(state.picked_sprite, 0, "pointing does not pick");
        h.click_at(&snap, &mut state, pos);
        assert_eq!(state.picked_sprite, 1);
        for line in [
            "Sprite 1 · X=88 Y=96",
            "8×8 (small) · tile 042 · palette 0",
            "priority 0 · flipped H",
        ] {
            assert!(h.has(line), "missing {line:?} in {:?}", h.texts());
        }
        // A step moves it; the pick stays and the details follow.
        snap.oam[4] = 90;
        h.draw(&snap, &mut state);
        assert_eq!(state.picked_sprite, 1);
        assert!(h.has("Sprite 1 · X=90 Y=96"), "{:?}", h.texts());
        for i in 2..40 {
            snap.oam[i * 4 + 1] = 100;
        }
        h.draw(&snap, &mut state);
        let warning = h.find("· too many on a line");
        assert!(is_orange(warning.colour));
        assert!(h.has("128 sprites · 39 on screen · small 8×8, large 16×16"));
    }

    #[test]
    fn palettes_are_one_grid_split_in_half_reading_out_the_colour_pointed_at() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Palettes;
        let mut snap = mode1();
        set_colour(&mut snap, 0x81, 0x7FE0);
        h.draw(&snap, &mut state);
        assert!(
            h.has("Point at a colour to read its value."),
            "{:?}",
            h.texts()
        );
        assert_eq!(
            h.texts().iter().filter(|t| **t == "palettes 0–7").count(),
            2
        );
        let backgrounds = h.find_last("Backgrounds").rect;
        let sprites = h.find_last("Sprites").rect;
        assert!(
            backgrounds.top() < sprites.top(),
            "backgrounds above sprites"
        );
        let grid = h.textures.palette_grid.expect("the grid was drawn");
        let square = grid.width() / 16.0;
        let pos = grid.left_top() + egui::vec2(square * 1.5, square * 8.5);
        h.hover_at(&snap, &mut state, pos);
        assert!(
            h.has("Sprites palette 0, colour 1 · CGRAM 81 · 7FE0 · R=0 G=31 B=31"),
            "{:?}",
            h.texts()
        );
    }

    fn screens(snap: &mut SnesPpuViewerSnapshot) {
        snap.screens = Some(ComposedScreens {
            width: 256,
            height: 224,
            main: vec![0x001F; 256 * 224],
            sub: vec![0x03E0; 256 * 224],
        });
    }

    #[test]
    fn the_screen_tab_shows_main_and_sub_with_their_layers_and_plain_words() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Screen;
        let mut snap = mode1();
        screens(&mut snap);
        snap.cgwsel = 0x02;
        snap.cgadsub = 0x63;
        h.draw(&snap, &mut state);
        for word in [
            "Main screen",
            "Sub screen",
            "Colour math: add sub screen, halved · on BG1, BG2, backdrop",
            "Brightness: 15 of 15",
        ] {
            assert!(h.has(word), "missing {word:?} in {:?}", h.texts());
        }
        assert_eq!(
            h.texts().iter().filter(|t| **t == "Sprites").count(),
            3,
            "tab and two ticks"
        );
        assert!(!h.texts().iter().any(|t| t.starts_with("Windows:")));
        assert!(!h.has("The game has blanked the screen: the TV shows black."));
        let main = h.find("Main screen").rect;
        let sub = h.find("Sub screen").rect;
        assert!(
            (main.top() - sub.top()).abs() < 1.0 && main.left() < sub.left(),
            "side by side"
        );

        snap.w12sel = 0x02;
        snap.tmw = 0x01;
        snap.inidisp = 0x86;
        h.draw(&snap, &mut state);
        assert!(h.has("Windows: on BG1"));
        assert!(h.has("Brightness: 6 of 15"));
        let note = h.find("The game has blanked the screen: the TV shows black.");
        assert!(is_orange(note.colour));
        assert!(
            note.rect.top() < h.find("Main screen").rect.top(),
            "above both pictures"
        );
    }

    #[test]
    fn the_screen_ticks_cannot_be_changed() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Screen;
        let mut snap = mode1();
        screens(&mut snap);
        h.draw(&snap, &mut state);
        let pos = h.find_last("BG4").rect.center();
        h.click_at(&snap, &mut state, pos);
        assert_eq!((snap.tm, snap.ts), (0x11, 0x02));
        assert_eq!(state.tab, Tab::Screen);
    }

    #[test]
    fn a_narrow_window_stacks_the_sub_screen_under_the_main_screen() {
        let mut h = Harness::sized(420.0, 1000.0);
        let mut state = visible();
        state.tab = Tab::Screen;
        let mut snap = mode1();
        screens(&mut snap);
        h.draw(&snap, &mut state);
        let main = h.find("Main screen").rect;
        let sub = h.find("Sub screen").rect;
        assert!(
            sub.top() > main.bottom() + 100.0,
            "stacked: {main:?} {sub:?}"
        );
    }

    #[test]
    fn pictures_are_redrawn_when_the_game_moves_and_only_then() {
        let mut h = Harness::new();
        let mut state = visible();
        let mut snap = mode1();
        screens(&mut snap);
        for tab in [Tab::Tiles, Tab::Backgrounds, Tab::Sprites, Tab::Screen] {
            state.tab = tab;
            h.draw(&snap, &mut state);
            h.frame(&snap, &mut state, vec![]);
            assert_eq!(h.uploads, 0, "{tab:?}: a paused game re-uploads nothing");
            snap.vram[0] ^= 0x11;
            if let Some(s) = snap.screens.as_mut() {
                s.main[0] ^= 1;
            }
            h.frame(&snap, &mut state, vec![]);
            assert!(h.uploads > 0, "{tab:?}: the picture follows the new state");
        }
    }

    #[test]
    fn the_tab_choice_is_kept_in_the_state() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode1();
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "Screen");
        assert_eq!(state.tab, Tab::Screen);
        h.click(&snap, &mut state, "Palettes");
        assert_eq!(state.tab, Tab::Palettes);
    }
}
