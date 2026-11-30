//! The "GBA PPU Viewer" window (egui): four tabs drawn from a
//! [`GbaPpuViewerSnapshot`], every choice written straight to the
//! [`GbaPpuViewerState`].

use super::ppu_viewer::{
    GbaPpuViewerSnapshot, GbaPpuViewerState, PaletteBank, RgbaImage, SPRITE_COLUMNS, SPRITE_COUNT,
    Tab, TileHalf, backgrounds_caption, format_colour_readout, format_frame_label,
    format_layer_info, format_layer_missing, format_layer_off, format_mode, format_sprite_details,
    format_sprite_header, format_tile_readout, frame_shown, has_frames, layer_kind, layer_name,
    layer_size, palette_colour, palette_name, render_layer, render_sprite_grid, render_tiles,
    screen_outline, shown_layer, tile_at,
};

pub const WINDOW_TITLE: &str = "GBA PPU Viewer";
const WINDOW_SIZE: [f32; 2] = [560.0, 700.0];
const GAP: f32 = 8.0;
const SPRITE_DETAIL_SIZE: f32 = 128.0;
const YELLOW: egui::Color32 = egui::Color32::from_rgb(255, 221, 0);
const ORANGE: egui::Color32 = egui::Color32::from_rgb(255, 150, 40);

/// The window's pictures as egui textures, redrawn only when the snapshot
/// or a choice that shapes them changes.
#[derive(Default)]
pub struct GbaPpuViewerTextures {
    drawn_from: Option<GbaPpuViewerSnapshot>,
    tiles: [Option<egui::TextureHandle>; 2],
    tiles_key: Option<(bool, u8)>,
    layer: Option<egui::TextureHandle>,
    layer_key: Option<(usize, u8)>,
    sprites: Option<egui::TextureHandle>,
    sprites_drawn: bool,
    /// Where the sprite grid was last drawn, for hit-testing in tests.
    pub(crate) sprite_grid: Option<egui::Rect>,
}

impl GbaPpuViewerTextures {
    /// Forget every picture when the game's video state has changed.
    fn follow(&mut self, snap: &GbaPpuViewerSnapshot) {
        if self.drawn_from.as_ref() != Some(snap) {
            self.drawn_from = Some(snap.clone());
            self.tiles_key = None;
            self.layer_key = None;
            self.sprites_drawn = false;
        }
    }
}

fn upload(
    ctx: &egui::Context,
    slot: &mut Option<egui::TextureHandle>,
    name: &str,
    image: &RgbaImage,
) {
    let colour =
        egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.pixels);
    match slot {
        Some(handle) => handle.set(colour, egui::TextureOptions::NEAREST),
        None => *slot = Some(ctx.load_texture(name, colour, egui::TextureOptions::NEAREST)),
    }
}

fn full_uv() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
}

/// A picture `width` wide keeping its aspect, answering hover; returns its
/// rect and the pointer's position on it in picture pixels.
fn picture(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    width: f32,
) -> (egui::Response, Option<(usize, usize)>) {
    let [w, h] = texture.size();
    let size = egui::vec2(width, width * h as f32 / w.max(1) as f32);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    ui.painter()
        .image(texture.id(), rect, full_uv(), egui::Color32::WHITE);
    let at = response.hover_pos().and_then(|p| {
        let rel = (p - rect.min) / rect.size();
        ((0.0..1.0).contains(&rel.x) && (0.0..1.0).contains(&rel.y))
            .then_some(((rel.x * w as f32) as usize, (rel.y * h as f32) as usize))
    });
    (response, at)
}

/// Draw the window for one frame, when it is open.
pub fn render(
    ui: &mut egui::Ui,
    snap: &GbaPpuViewerSnapshot,
    state: &mut GbaPpuViewerState,
    textures: &mut GbaPpuViewerTextures,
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
                Tab::Palettes => palettes_tab(ui, snap),
            }
        });
}

fn tiles_tab(
    ui: &mut egui::Ui,
    snap: &GbaPpuViewerSnapshot,
    state: &mut GbaPpuViewerState,
    textures: &mut GbaPpuViewerTextures,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Colours:");
        if ui.selectable_label(!state.colours_256, "16").clicked() {
            state.colours_256 = false;
        }
        if ui.selectable_label(state.colours_256, "256").clicked() {
            state.colours_256 = true;
        }
        ui.add_space(GAP);
        ui.add_enabled_ui(!state.colours_256, |ui| {
            ui.label("Palette:");
            if ui.button("◀").clicked() {
                state.step_palette(-1);
            }
            ui.label(palette_name(state.palette));
            if ui.button("▶").clicked() {
                state.step_palette(1);
            }
        });
    });

    let key = (state.colours_256, state.palette);
    if textures.tiles_key != Some(key) {
        let [bg, obj] = render_tiles(snap, state.colours_256, state.palette);
        upload(ui.ctx(), &mut textures.tiles[0], "gba_ppu_tiles_bg", &bg);
        upload(ui.ctx(), &mut textures.tiles[1], "gba_ppu_tiles_obj", &obj);
        textures.tiles_key = Some(key);
    }
    let half_w = ((ui.available_width() - GAP) / 2.0).max(1.0);
    let mut hovered = None;
    ui.horizontal_top(|ui| {
        for (i, (half, heading)) in [
            (TileHalf::Backgrounds, "Backgrounds (blocks 0–3)"),
            (TileHalf::Sprites, "Sprites (blocks 4–5)"),
        ]
        .into_iter()
        .enumerate()
        {
            ui.allocate_ui_with_layout(
                egui::vec2(half_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(heading);
                    if let Some(texture) = &textures.tiles[i] {
                        let (_, at) = picture(ui, texture, half_w);
                        if let Some((x, y)) = at {
                            hovered = tile_at(state.colours_256, half, x, y);
                        }
                    }
                },
            );
        }
    });
    ui.label(format_tile_readout(hovered));
}

fn backgrounds_tab(
    ui: &mut egui::Ui,
    snap: &GbaPpuViewerSnapshot,
    state: &mut GbaPpuViewerState,
    textures: &mut GbaPpuViewerTextures,
) {
    let mode = snap.mode();
    let shown = shown_layer(mode, state.layer);
    ui.horizontal_wrapped(|ui| {
        for bg in 0..4 {
            let name = layer_name(bg);
            if layer_kind(mode, bg).is_some() {
                if ui.selectable_label(shown == Some(bg), name).clicked() {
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
    let Some(bg) = shown_layer(mode, state.layer) else {
        return;
    };
    if bg == 2 && has_frames(mode) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Frame:");
            for frame in 0..2 {
                let label = format_frame_label(frame, snap.frame_on_screen());
                if ui.selectable_label(state.frame == frame, label).clicked() {
                    state.frame = frame;
                }
            }
        });
    }
    if !snap.layer_on(bg) {
        ui.colored_label(ORANGE, format_layer_off(bg));
    }
    if let Some(info) = format_layer_info(snap, bg) {
        ui.label(info);
    }
    let key = (bg, state.frame);
    if textures.layer_key != Some(key)
        && let Some(image) = render_layer(snap, bg, state.frame)
    {
        upload(ui.ctx(), &mut textures.layer, "gba_ppu_layer", &image);
        textures.layer_key = Some(key);
    }
    if let (Some(texture), Some((w, _))) = (&textures.layer, layer_size(snap, bg)) {
        let (response, _) = picture(ui, texture, ui.available_width());
        let rect = response.rect;
        let scale = rect.width() / w as f32;
        let painter = ui.painter_at(rect);
        let outline = if frame_shown(snap, bg, state.frame) {
            screen_outline(snap, bg)
        } else {
            Vec::new()
        };
        for [a, b] in outline {
            painter.line_segment(
                [
                    rect.min + egui::vec2(a.0, a.1) * scale,
                    rect.min + egui::vec2(b.0, b.1) * scale,
                ],
                egui::Stroke::new(2.0_f32, YELLOW),
            );
        }
    }
    ui.label(backgrounds_caption(snap, bg, state.frame));
}

fn sprites_tab(
    ui: &mut egui::Ui,
    snap: &GbaPpuViewerSnapshot,
    state: &mut GbaPpuViewerState,
    textures: &mut GbaPpuViewerTextures,
) {
    ui.label(format_sprite_header(snap));
    if !textures.sprites_drawn {
        let atlas = render_sprite_grid(snap);
        upload(ui.ctx(), &mut textures.sprites, "gba_ppu_sprites", &atlas);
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
    if let Some(i) = response.hover_pos().and_then(|p| sprite_at(grid, p))
        && i < SPRITE_COUNT
    {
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
        let (cx, cy) = (
            (picked % SPRITE_COLUMNS) as f32 / SPRITE_COLUMNS as f32,
            (picked / SPRITE_COLUMNS) as f32 / rows,
        );
        let uv = egui::Rect::from_min_size(
            egui::pos2(cx, cy),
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

fn palettes_tab(ui: &mut egui::Ui, snap: &GbaPpuViewerSnapshot) {
    let half_w = ((ui.available_width() - GAP) / 2.0).max(16.0);
    let square = half_w / 16.0;
    let mut hovered = None;
    ui.horizontal_top(|ui| {
        for bank in [PaletteBank::Backgrounds, PaletteBank::Sprites] {
            ui.allocate_ui_with_layout(
                egui::vec2(half_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(bank.name());
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(half_w, half_w), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    for palette in 0..16 {
                        for colour in 0..16 {
                            let [r, g, b, _] = palette_colour(snap, bank, palette, colour);
                            let cell = egui::Rect::from_min_size(
                                rect.min
                                    + egui::vec2(colour as f32 * square, palette as f32 * square),
                                egui::vec2(square, square),
                            );
                            painter.rect_filled(cell, 0.0, egui::Color32::from_rgb(r, g, b));
                        }
                    }
                    if let Some(p) = response.hover_pos().filter(|p| rect.contains(*p)) {
                        let rel = (p - rect.min) / square;
                        let (colour, palette) =
                            ((rel.x as usize).min(15), (rel.y as usize).min(15));
                        hovered = Some((bank, palette, colour));
                        let cell = egui::Rect::from_min_size(
                            rect.min + egui::vec2(colour as f32 * square, palette as f32 * square),
                            egui::vec2(square, square),
                        );
                        painter.rect_stroke(
                            cell,
                            0.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
                            egui::StrokeKind::Inside,
                        );
                    }
                },
            );
        }
    });
    ui.label(format_colour_readout(snap, hovered));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::debugging::ppu_viewer::{GbaPpuViewerSnapshot, GbaPpuViewerState, Tab};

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
        textures: GbaPpuViewerTextures,
        drawn: Vec<Drawn>,
        /// Textures uploaded in the last frame.
        uploads: usize,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| {
                s.interaction.tooltip_delay = 0.0;
                s.interaction.show_tooltips_only_when_still = false;
            });
            Self {
                ctx,
                textures: GbaPpuViewerTextures::default(),
                drawn: Vec::new(),
                uploads: 0,
            }
        }

        fn frame(
            &mut self,
            snap: &GbaPpuViewerSnapshot,
            state: &mut GbaPpuViewerState,
            events: Vec<egui::Event>,
        ) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 1000.0),
                )),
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
        fn draw(&mut self, snap: &GbaPpuViewerSnapshot, state: &mut GbaPpuViewerState) {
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

        fn click_at(
            &mut self,
            snap: &GbaPpuViewerSnapshot,
            state: &mut GbaPpuViewerState,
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
            snap: &GbaPpuViewerSnapshot,
            state: &mut GbaPpuViewerState,
            text: &str,
        ) {
            let pos = self.find(text).rect.center();
            self.click_at(snap, state, pos);
        }

        fn hover_at(
            &mut self,
            snap: &GbaPpuViewerSnapshot,
            state: &mut GbaPpuViewerState,
            pos: egui::Pos2,
        ) {
            self.frame(snap, state, vec![egui::Event::PointerMoved(pos)]);
            self.frame(snap, state, vec![]);
        }

        /// A point `dx`, `dy` from the bottom-left corner of the last text
        /// drawn with these words (a heading, not the tab of the same name).
        fn below(&self, text: &str, dx: f32, dy: f32) -> egui::Pos2 {
            let r = self
                .drawn
                .iter()
                .rev()
                .find(|d| d.text == text && d.rect.top() > self.find("Tiles").rect.bottom())
                .unwrap_or_else(|| panic!("{text:?} heading not drawn"))
                .rect;
            egui::pos2(r.left() + dx, r.bottom() + dy)
        }
    }

    fn mode0() -> GbaPpuViewerSnapshot {
        GbaPpuViewerSnapshot {
            dispcnt: 0x0700, // mode 0, BG0–2 on, BG3 off
            ..Default::default()
        }
    }

    fn visible() -> GbaPpuViewerState {
        let mut state = GbaPpuViewerState::default();
        state.toggle();
        state
    }

    #[test]
    fn the_window_opens_on_tiles_with_the_agreed_words() {
        let mut h = Harness::new();
        let mut state = visible();
        h.draw(&mode0(), &mut state);
        for word in [
            "GBA PPU Viewer",
            "Tiles",
            "Backgrounds",
            "Sprites",
            "Palettes",
            "Colours:",
            "16",
            "256",
            "Palette:",
            "◀",
            "BG 0",
            "▶",
            "Backgrounds (blocks 0–3)",
            "Sprites (blocks 4–5)",
            "Point at a tile to read its address.",
        ] {
            assert!(h.has(word), "missing {word:?} in {:?}", h.texts());
        }
        let tabs: Vec<f32> = ["Tiles", "Backgrounds", "Sprites", "Palettes"]
            .iter()
            .map(|t| h.find(t).rect.left())
            .collect();
        assert!(tabs.windows(2).all(|w| w[0] < w[1]), "tab order {tabs:?}");
    }

    #[test]
    fn a_hidden_viewer_draws_nothing() {
        let mut h = Harness::new();
        let mut state = GbaPpuViewerState::default();
        h.draw(&mode0(), &mut state);
        assert!(!h.has("GBA PPU Viewer"));
    }

    #[test]
    fn tiles_colours_and_palette_choices() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode0();
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "▶");
        assert_eq!(state.palette, 1);
        assert!(h.has("BG 1"));
        h.click(&snap, &mut state, "◀");
        h.click(&snap, &mut state, "◀");
        assert!(h.has("Sprites 15"), "{:?}", h.texts());
        h.click(&snap, &mut state, "256");
        assert!(state.colours_256);
        // Greyed out: the arrows do nothing.
        h.click(&snap, &mut state, "▶");
        assert_eq!(state.palette, 31);
        h.click(&snap, &mut state, "16");
        assert!(!state.colours_256);
    }

    #[test]
    fn tiles_read_out_the_tile_under_the_mouse() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode0();
        h.draw(&snap, &mut state);
        // Just under the left heading: tile 0 of block 0.
        let pos = h.below("Backgrounds (blocks 0–3)", 2.0, 6.0);
        h.hover_at(&snap, &mut state, pos);
        assert!(h.has("Tile 000 · block 0 · 06000000"), "{:?}", h.texts());
        let pos = h.below("Sprites (blocks 4–5)", 2.0, 6.0);
        h.hover_at(&snap, &mut state, pos);
        assert!(h.has("Tile 000 · block 4 · 06010000"), "{:?}", h.texts());
    }

    #[test]
    fn backgrounds_show_the_chosen_layer_and_its_states() {
        let mut h = Harness::new();
        let mut state = visible();
        let mut snap = mode0();
        snap.bg_cnt[1] = 0x4001;
        snap.bg_scroll[1] = (120, 0);
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "Backgrounds");
        assert_eq!(state.tab, Tab::Backgrounds);
        for word in [
            "BG0",
            "BG1",
            "BG2",
            "BG3",
            "· Mode 0",
            "Yellow outline: the part on screen now.",
        ] {
            assert!(h.has(word), "missing {word:?} in {:?}", h.texts());
        }
        assert!(h.has("BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0"));
        h.click(&snap, &mut state, "BG1");
        assert_eq!(state.layer, 1);
        assert!(h.has("BG1: 512×256 · 16 colours · priority 1 · scroll X=120 Y=0"));
        assert!(!h.texts().iter().any(|t| t.contains("turned off")));

        h.click(&snap, &mut state, "BG3");
        let note = h.find("BG3 is turned off: not on screen.");
        assert!(
            note.colour.r() > 200 && note.colour.g() > 100 && note.colour.b() < 80,
            "orange: {:?}",
            note.colour
        );
        assert!(
            note.rect.top()
                < h.find("BG3: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0")
                    .rect
                    .top()
        );
    }

    #[test]
    fn a_layer_the_mode_lacks_is_greyed_and_cannot_be_pressed() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Backgrounds;
        state.layer = 3;
        let mut snap = mode0();
        snap.dispcnt = 0x0F01; // mode 1
        h.draw(&snap, &mut state);
        // The remembered BG3 is not in mode 1: the tab shows BG0.
        assert!(
            h.has("BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0"),
            "{:?}",
            h.texts()
        );
        // Hovering it reads why (a fresh window: egui hides tooltips after a click).
        let mut fresh = Harness::new();
        fresh.draw(&snap, &mut state);
        let pos = fresh.find("BG3").rect.center();
        fresh.hover_at(&snap, &mut state, pos);
        assert!(
            fresh.has("Mode 1 has no BG3"),
            "hover text: {:?}",
            fresh.texts()
        );
        h.click(&snap, &mut state, "BG3");
        assert_eq!(state.layer, 3, "greyed: nothing changes");
        assert!(h.has("BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0"));

        h.click(&snap, &mut state, "BG2");
        assert!(
            h.has("BG2: 128×128 · rotated/scaled · priority 0 · doesn't wrap"),
            "{:?}",
            h.texts()
        );
    }

    #[test]
    fn bitmap_modes_show_frame_buttons_in_4_and_5_only() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Backgrounds;
        let mut snap = mode0();
        snap.dispcnt = 0x0403;
        h.draw(&snap, &mut state);
        assert!(
            h.has("BG2: bitmap 240×160 · 32768 colours"),
            "{:?}",
            h.texts()
        );
        assert!(!h.has("Frame:"));
        snap.dispcnt = 0x0414; // mode 4, frame 1 shown
        h.draw(&snap, &mut state);
        assert!(
            h.has("Frame:") && h.has("0") && h.has("1 (on screen)"),
            "{:?}",
            h.texts()
        );
        assert!(h.has("BG2: bitmap 240×160 · 256 colours"));
        h.click(&snap, &mut state, "1 (on screen)");
        assert_eq!(state.frame, 1);
        h.click(&snap, &mut state, "0");
        assert_eq!(state.frame, 0);
    }

    #[test]
    fn the_frame_not_on_screen_has_no_outline_caption_and_says_so() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Backgrounds;
        let mut snap = mode0();
        snap.dispcnt = 0x0404; // mode 4, frame 0 shown
        h.draw(&snap, &mut state);
        assert!(
            h.has("Yellow outline: the part on screen now."),
            "{:?}",
            h.texts()
        );
        assert!(!h.has("This frame is not on screen now."));
        h.click(&snap, &mut state, "1");
        assert_eq!(state.frame, 1);
        assert!(h.has("This frame is not on screen now."), "{:?}", h.texts());
        assert!(!h.has("Yellow outline: the part on screen now."));
        // The game flips frames: the pick stays and the line follows.
        snap.dispcnt |= 0x10;
        h.draw(&snap, &mut state);
        assert_eq!(state.frame, 1);
        assert!(
            h.has("Yellow outline: the part on screen now."),
            "{:?}",
            h.texts()
        );
        assert!(!h.has("This frame is not on screen now."));
    }

    #[test]
    fn sprites_pick_by_click_and_keep_the_pick_across_steps() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Sprites;
        let mut snap = mode0();
        for i in 0..128 {
            snap.oam[i * 8 + 1] = 0x02; // disabled
        }
        h.draw(&snap, &mut state);
        assert!(h.has("128 sprites · 0 on screen"), "{:?}", h.texts());
        assert!(h.has("Sprite 0 · hidden"));
        // Sprite 1: 8×8 at (88, 96).
        snap.oam[8..14].copy_from_slice(&[96, 0, 88, 0, 0, 0]);
        h.draw(&snap, &mut state);
        assert!(h.has("128 sprites · 1 on screen"));
        // Sprite 1 is the second square of the top row.
        let grid = h.textures.sprite_grid.expect("the grid was drawn");
        let square = grid.width() / 16.0;
        let pos = grid.left_top() + egui::vec2(square * 1.5, square * 0.5);
        h.hover_at(&snap, &mut state, pos);
        assert_eq!(state.picked_sprite, 0, "hovering does not pick");
        h.click_at(&snap, &mut state, pos);
        assert_eq!(state.picked_sprite, 1);
        assert!(h.has("Sprite 1 · X=88 Y=96"), "{:?}", h.texts());
        assert!(h.has("8×8 · tile 000 · palette 0"));
        assert!(h.has("priority 0 · not flipped"));
        assert!(h.has("normal"));
        // A step moves it; the pick stays.
        snap.oam[10] = 90;
        h.draw(&snap, &mut state);
        assert!(h.has("Sprite 1 · X=90 Y=96"));
    }

    #[test]
    fn palettes_show_two_grids_and_read_out_the_colour_under_the_mouse() {
        let mut h = Harness::new();
        let mut state = visible();
        state.tab = Tab::Palettes;
        let mut snap = mode0();
        snap.pram[0x200..0x202].copy_from_slice(&0x7FE0u16.to_le_bytes());
        h.draw(&snap, &mut state);
        assert!(
            h.has("Point at a colour to read its value."),
            "{:?}",
            h.texts()
        );
        let pos = h.below("Sprites", 2.0, 6.0);
        h.hover_at(&snap, &mut state, pos);
        assert!(
            h.has("Sprites palette 0, colour 0 · 7FE0 · R=0 G=31 B=31"),
            "{:?}",
            h.texts()
        );
    }

    #[test]
    fn pictures_are_redrawn_when_the_game_moves_and_only_then() {
        let mut h = Harness::new();
        let mut state = visible();
        let mut snap = mode0();
        for tab in [Tab::Tiles, Tab::Backgrounds, Tab::Sprites] {
            state.tab = tab;
            h.draw(&snap, &mut state);
            h.frame(&snap, &mut state, vec![]);
            assert_eq!(h.uploads, 0, "{tab:?}: a paused game re-uploads nothing");
            snap.vram[0] ^= 0x11; // a step changed video memory
            h.frame(&snap, &mut state, vec![]);
            assert!(h.uploads > 0, "{tab:?}: the picture follows the new state");
        }
    }

    #[test]
    fn sprite_squares_map_the_grid_edge_to_the_last_column() {
        let grid = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(160.0, 80.0));
        assert_eq!(sprite_at(grid, egui::pos2(10.0, 20.0)), Some(0));
        assert_eq!(sprite_at(grid, egui::pos2(25.0, 25.0)), Some(1));
        assert_eq!(
            sprite_at(grid, egui::pos2(170.0, 25.0)),
            Some(15),
            "right edge"
        );
        assert_eq!(
            sprite_at(grid, egui::pos2(170.0, 100.0)),
            Some(127),
            "bottom-right corner"
        );
        assert_eq!(sprite_at(grid, egui::pos2(171.0, 25.0)), None);
    }

    #[test]
    fn the_tab_choice_is_kept_in_the_state() {
        let mut h = Harness::new();
        let mut state = visible();
        let snap = mode0();
        h.draw(&snap, &mut state);
        h.click(&snap, &mut state, "Palettes");
        assert_eq!(state.tab, Tab::Palettes);
        h.click(&snap, &mut state, "Sprites");
        assert_eq!(state.tab, Tab::Sprites);
    }
}
