//! The browser's SNES PPU Viewer: the desktop viewer's model
//! ([`crate::snes::debugging::ppu_viewer`]) as JSON and RGBA for the web
//! panel. The page keeps the viewer's choices and passes them in, so every
//! word and picture is the desktop's. Plain Rust, tested on the host;
//! `WasmSnes` owns one and hands its `debugger_ppu_*` calls to it.

use crate::snes::console::Snes;
use crate::snes::debugging::ppu_viewer::{
    BLANKED_NOTE, COLOUR_POINT_AT, OUTLINE_CAPTION, PALETTE_HALVES, RgbaImage, SCREEN_LAYERS,
    SPRITE_CELL, SPRITE_COLUMNS, SPRITE_COUNT, ScreenSide, SnesPpuViewerSnapshot, TILES_CAPTION,
    TILES_POINT_AT, TOO_MANY, TileFormat, blanked, capture, format_brightness, format_colour_math,
    format_colour_readout, format_layer_info, format_layer_missing, format_layer_off, format_mode,
    format_sprite_details, format_sprite_header, format_tile_readout, format_windows, layer_bpp,
    layer_name, layer_on, layer_size, palette_colour, palette_name, render_layer, render_screen,
    render_sprite_grid, render_tiles, screen_layers, screen_outline, shown_layer, tile_at,
    tiles_size, too_many_on_a_line,
};
use serde_json::json;

/// What the page has chosen in the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PpuChoices {
    /// The Tiles colour format, an index into [`TileFormat::ALL`].
    pub format: u8,
    /// The palette of that format.
    pub palette: u8,
    /// The layer chosen on Backgrounds, 0–3.
    pub layer: usize,
    /// The picked sprite, 0–127.
    pub sprite: usize,
}

/// The video state the viewer was last drawn from. One copy serves every
/// picture and read-out of that drawing, so the screens are composed once.
#[derive(Debug, Default)]
pub struct SnesWebPpuViewer {
    snapshot: Option<SnesPpuViewerSnapshot>,
}

impl PpuChoices {
    /// Every choice within its range.
    fn clamped(self) -> Self {
        let format = self.format.min(TileFormat::ALL.len() as u8 - 1);
        Self {
            format,
            palette: self.palette
                % TileFormat::ALL[usize::from(format)]
                    .palette_choices()
                    .max(1),
            layer: self.layer.min(3),
            sprite: self.sprite.min(SPRITE_COUNT - 1),
        }
    }

    fn tile_format(self) -> TileFormat {
        TileFormat::ALL[usize::from(self.clamped().format)]
    }
}

fn tiles_choice(format: u8, palette: u8) -> (TileFormat, u8) {
    let choices = PpuChoices {
        format,
        palette,
        ..Default::default()
    }
    .clamped();
    (choices.tile_format(), choices.palette)
}

fn css(rgba: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2])
}

impl SnesWebPpuViewer {
    /// Copy the game's video state now (composing the screens only
    /// `with_screens`) and return everything the five tabs read, as JSON in
    /// the desktop's words; `"null"` with no game.
    pub fn refresh_json(&mut self, snes: &Snes, choices: PpuChoices, with_screens: bool) -> String {
        self.snapshot = capture(snes, with_screens);
        match &self.snapshot {
            Some(snap) => viewer_json(snap, &choices),
            None => "null".to_string(),
        }
    }

    /// A picture of the kept video state, empty with none.
    fn picture(&self, draw: impl Fn(&SnesPpuViewerSnapshot) -> Option<RgbaImage>) -> Vec<u8> {
        self.snapshot
            .as_ref()
            .and_then(draw)
            .map(|image| image.pixels)
            .unwrap_or_default()
    }

    /// All of video memory in a format and palette, RGBA.
    pub fn tiles_rgba(&self, format: u8, palette: u8) -> Vec<u8> {
        let (format, palette) = tiles_choice(format, palette);
        self.picture(|snap| Some(render_tiles(snap, format, palette)))
    }

    /// The whole map of the layer Backgrounds shows for the chosen one, RGBA.
    pub fn layer_rgba(&self, layer: usize) -> Vec<u8> {
        self.picture(|snap| render_layer(snap, shown_layer(snap.bg_mode, layer.min(3))))
    }

    /// The 16 × 8 grid of sprite squares, RGBA.
    pub fn sprite_grid_rgba(&self) -> Vec<u8> {
        self.picture(|snap| Some(render_sprite_grid(snap)))
    }

    /// The main (0) or sub (1) screen, RGBA; empty unless composed.
    pub fn screen_rgba(&self, side: u8) -> Vec<u8> {
        let side = if side == 0 {
            ScreenSide::Main
        } else {
            ScreenSide::Sub
        };
        self.picture(|snap| render_screen(snap, side))
    }

    /// The Tiles read-out for pixel (x, y) of the picture.
    pub fn tile_readout(&self, format: u8, x: usize, y: usize) -> String {
        format_tile_readout(tile_at(tiles_choice(format, 0).0, x, y))
    }

    /// The Palettes read-out for colour memory entry `index`.
    pub fn colour_readout(&self, index: usize) -> String {
        match &self.snapshot {
            Some(snap) => format_colour_readout(snap, Some(index)),
            None => COLOUR_POINT_AT.to_string(),
        }
    }
}

/// Everything the five tabs read, in the desktop's words.
fn viewer_json(snap: &SnesPpuViewerSnapshot, choices: &PpuChoices) -> String {
    let c = choices.clamped();
    let format = c.tile_format();
    let mode = snap.bg_mode;
    let layers: Vec<_> = (0..4)
        .map(|bg| {
            let present = layer_bpp(mode, bg).is_some();
            json!({
                "name": layer_name(bg),
                "present": present,
                "missing": (!present).then(|| format_layer_missing(mode, bg)),
            })
        })
        .collect();
    let shown = shown_layer(mode, c.layer);
    let outline: Vec<[f32; 4]> = screen_outline(snap, shown)
        .into_iter()
        .map(|[a, b]| [a.0, a.1, b.0, b.1])
        .collect();
    let screens: Vec<_> = [ScreenSide::Main, ScreenSide::Sub]
        .into_iter()
        .map(|side| {
            let ticks: Vec<_> = screen_layers(snap, side)
                .into_iter()
                .zip(SCREEN_LAYERS)
                .map(|(on, name)| json!({"name": name, "on": on}))
                .collect();
            json!({"name": side.name(), "ticks": ticks})
        })
        .collect();
    let palette_halves: Vec<_> = PALETTE_HALVES
        .iter()
        .map(|(name, palettes)| json!({"name": name, "palettes": palettes}))
        .collect();
    let (tiles_width, tiles_height) = tiles_size(format);
    json!({
        "palette_name": palette_name(format, c.palette),
        "palette_greyed": format.palette_choices() == 0,
        "tiles_size": [tiles_width, tiles_height],
        "tiles_caption": TILES_CAPTION,
        "tiles_none": TILES_POINT_AT,
        "mode_label": format_mode(mode),
        "layers": layers,
        "layer": shown,
        "layer_off": (!layer_on(snap, shown)).then(|| format_layer_off(shown)),
        "layer_info": format_layer_info(snap, shown),
        "layer_size": layer_size(snap, shown).map(|(w, h)| [w, h]),
        "outline": outline,
        "caption": OUTLINE_CAPTION,
        "sprite_header": format_sprite_header(snap),
        "too_many": too_many_on_a_line(snap).then_some(TOO_MANY),
        "sprite_cell": SPRITE_CELL,
        "sprite_columns": SPRITE_COLUMNS,
        "sprite_details": format_sprite_details(snap, c.sprite),
        "palette_halves": palette_halves,
        "colours": (0..256).map(|i| css(palette_colour(snap, i))).collect::<Vec<_>>(),
        "colour_none": COLOUR_POINT_AT,
        "blanked": blanked(snap).then_some(BLANKED_NOTE),
        "screens": screens,
        "screen_size": snap.screens.as_ref().map(|s| [s.width, s.height]),
        "colour_math": format_colour_math(snap),
        "windows": format_windows(snap),
        "brightness": format_brightness(snap),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::debugging::ppu_viewer::test_support::{blank, set_colour};
    use crate::snes::debugging::test_support::snes_running;
    use crate::snes::ppu::viewer::ComposedScreens;
    use crate::snes::test_support::snes_test_app_context;
    use serde_json::{Value, json};

    fn words(snap: &SnesPpuViewerSnapshot, c: PpuChoices) -> Value {
        serde_json::from_str(&viewer_json(snap, &c)).expect("valid JSON")
    }

    fn mode(mode: u8) -> SnesPpuViewerSnapshot {
        let mut snap = blank();
        snap.bg_mode = mode;
        snap
    }

    fn holding(snap: SnesPpuViewerSnapshot) -> SnesWebPpuViewer {
        SnesWebPpuViewer {
            snapshot: Some(snap),
        }
    }

    fn size(v: &Value) -> usize {
        (v[0].as_u64().unwrap() * v[1].as_u64().unwrap() * 4) as usize
    }

    #[test]
    fn with_no_game_there_is_nothing_to_show() {
        let snes = Snes::new(snes_test_app_context());
        let mut viewer = SnesWebPpuViewer::default();
        assert_eq!(
            viewer.refresh_json(&snes, PpuChoices::default(), true),
            "null"
        );
        assert!(viewer.tiles_rgba(1, 0).is_empty());
        assert!(viewer.layer_rgba(0).is_empty());
        assert!(viewer.sprite_grid_rgba().is_empty());
        assert!(viewer.screen_rgba(0).is_empty());
    }

    #[test]
    fn the_screens_are_composed_only_when_asked_for_and_serve_both_pictures() {
        let snes = snes_running(&[0x80, 0xFE]);
        let mut viewer = SnesWebPpuViewer::default();
        let without: Value =
            serde_json::from_str(&viewer.refresh_json(&snes, PpuChoices::default(), false))
                .unwrap();
        assert_eq!(without["screen_size"], Value::Null);
        assert!(viewer.screen_rgba(0).is_empty());
        let with: Value =
            serde_json::from_str(&viewer.refresh_json(&snes, PpuChoices::default(), true)).unwrap();
        assert_eq!(with["screen_size"], json!([256, 224]));
        for side in 0..2 {
            assert_eq!(viewer.screen_rgba(side).len(), 256 * 224 * 4);
        }
    }

    #[test]
    fn each_format_has_its_picture_size_and_palette_words() {
        let viewer = holding(blank());
        let expected = [
            (0, 31, [512, 512], "Backgrounds palette 31", false),
            (1, 9, [512, 256], "Sprites palette 1", false),
            (2, 0, [512, 128], "Backgrounds palette 0", true),
            (3, 0, [512, 32], "Backgrounds palette 0", true),
        ];
        for (format, palette, wh, name, greyed) in expected {
            let c = PpuChoices {
                format,
                palette,
                ..Default::default()
            };
            let j = words(&blank(), c);
            assert_eq!(j["tiles_size"], json!(wh), "format {format}");
            assert_eq!(j["palette_name"], name);
            assert_eq!(j["palette_greyed"], greyed);
            assert_eq!(
                viewer.tiles_rgba(format, palette).len(),
                size(&j["tiles_size"])
            );
        }
        let j = words(&blank(), PpuChoices::default());
        assert_eq!(j["tiles_caption"], "Video memory 0000–7FFF");
        assert_eq!(j["tiles_none"], "Point at a tile to read its address.");
    }

    #[test]
    fn the_chosen_palette_colours_the_tiles() {
        let mut snap = blank();
        snap.vram[0] = 0x80; // tile 0, pixel (0,0): colour 1
        set_colour(&mut snap, 17, 0x001F);
        let viewer = holding(snap);
        assert_eq!(viewer.tiles_rgba(1, 1)[..4], [255, 0, 0, 255]);
        assert_ne!(viewer.tiles_rgba(1, 0)[..4], [255, 0, 0, 255]);
    }

    #[test]
    fn backgrounds_name_the_layers_and_a_missing_one_falls_back() {
        let mut snap = mode(1);
        snap.tm = 0x01;
        let chosen = PpuChoices {
            layer: 3,
            ..Default::default()
        };
        let j = words(&snap, chosen);
        assert_eq!(j["mode_label"], "· Mode 1");
        assert_eq!(j["layer"], 0);
        assert_eq!(
            j["layers"][2],
            json!({"name": "BG3", "present": true, "missing": null})
        );
        assert_eq!(
            j["layers"][3],
            json!({"name": "BG4", "present": false, "missing": "Mode 1 has no BG4"})
        );
        assert_eq!(
            j["layer_info"],
            "BG1: 256×256 · 16 colours · 8×8 tiles · scroll X=0 Y=0 · main screen"
        );
        assert_eq!(j["layer_off"], Value::Null);
        assert_eq!(j["caption"], "Yellow outline: the part on screen now.");
        assert!(!j["outline"].as_array().unwrap().is_empty());
        assert_eq!(holding(snap).layer_rgba(3).len(), size(&j["layer_size"]));

        let off = words(&mode(1), PpuChoices { layer: 2, ..chosen });
        assert_eq!(
            off["layer_off"],
            "BG3 is turned off: not on the main or sub screen."
        );
    }

    #[test]
    fn sprites_say_the_header_the_pick_and_too_many_on_a_line() {
        let mut snap = blank();
        // Every sprite parked below the screen.
        for i in 0..128 {
            snap.oam[i * 4 + 1] = 240;
        }
        let pick = PpuChoices {
            sprite: 5,
            ..Default::default()
        };
        let j = words(&snap, pick);
        assert_eq!(
            j["sprite_header"],
            "128 sprites · 0 on screen · small 8×8, large 16×16"
        );
        assert_eq!(j["too_many"], Value::Null);
        assert_eq!(j["sprite_details"], json!(["Sprite 5 · off screen"]));
        // All 128 on line 0.
        let crowded = words(&blank(), pick);
        assert_eq!(crowded["too_many"], "· too many on a line");
        assert_eq!(crowded["sprite_details"][0], "Sprite 5 · X=0 Y=0");
        let grid = holding(blank()).sprite_grid_rgba();
        let cell = j["sprite_cell"].as_u64().unwrap() as usize;
        let columns = j["sprite_columns"].as_u64().unwrap() as usize;
        assert_eq!(grid.len(), columns * cell * (128 / columns) * cell * 4);
    }

    #[test]
    fn palettes_are_one_grid_of_256_css_colours_in_two_halves() {
        let mut snap = blank();
        set_colour(&mut snap, 0x81, 0x7FE0);
        let j = words(&snap, PpuChoices::default());
        assert_eq!(j["colours"].as_array().unwrap().len(), 256);
        assert_eq!(j["colours"][0x81], "#00ffff");
        assert_eq!(
            j["palette_halves"],
            json!([
                {"name": "Backgrounds", "palettes": "palettes 0–7"},
                {"name": "Sprites", "palettes": "palettes 0–7"}
            ])
        );
        assert_eq!(j["colour_none"], "Point at a colour to read its value.");
        assert_eq!(
            holding(snap).colour_readout(0x81),
            "Sprites palette 0, colour 1 · CGRAM 81 · 7FE0 · R=0 G=31 B=31"
        );
    }

    #[test]
    fn the_screen_tab_says_ticks_math_windows_brightness_and_blank() {
        let mut snap = blank();
        snap.tm = 0x11;
        snap.ts = 0x04;
        let j = words(&snap, PpuChoices::default());
        let ticks: Vec<(&str, bool)> = j["screens"][0]["ticks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["name"].as_str().unwrap(), t["on"].as_bool().unwrap()))
            .collect();
        assert_eq!(
            ticks,
            [
                ("BG1", true),
                ("BG2", false),
                ("BG3", false),
                ("BG4", false),
                ("Sprites", true)
            ]
        );
        assert_eq!(j["screens"][0]["name"], "Main screen");
        assert_eq!(j["screens"][1]["name"], "Sub screen");
        assert_eq!(j["screens"][1]["ticks"][2]["on"], true);
        assert_eq!(j["colour_math"], "Colour math: off");
        assert_eq!(j["windows"], Value::Null);
        assert_eq!(j["brightness"], "Brightness: 15 of 15");
        assert_eq!(j["blanked"], Value::Null);

        snap.inidisp = 0x86;
        snap.w12sel = 0x02;
        snap.tmw = 0x01;
        snap.screens = Some(ComposedScreens {
            width: 256,
            height: 224,
            main: vec![0x7FFF; 256 * 224],
            sub: vec![0; 256 * 224],
        });
        let j = words(&snap, PpuChoices::default());
        assert_eq!(
            j["blanked"],
            "The game has blanked the screen: the TV shows black."
        );
        assert_eq!(j["windows"], "Windows: on BG1");
        assert_eq!(j["brightness"], "Brightness: 6 of 15");
        let viewer = holding(snap);
        // Dimmed as the TV would show it: 31 × 6 / 15 = 12, expanded to 99.
        assert_eq!(viewer.screen_rgba(0)[..4], [99, 99, 99, 255]);
        assert_eq!(viewer.screen_rgba(1)[..4], [0, 0, 0, 255]);
    }

    #[test]
    fn the_tile_readout_is_the_desktop_words() {
        let viewer = holding(blank());
        assert_eq!(viewer.tile_readout(1, 16, 8), "Tile 042 · VRAM 0420");
        assert_eq!(
            viewer.tile_readout(3, 0, 40),
            "Point at a tile to read its address."
        );
    }

    #[test]
    fn out_of_range_choices_are_clamped() {
        let wild = PpuChoices {
            format: 9,
            palette: 200,
            layer: 40,
            sprite: 4000,
        };
        let j = words(&blank(), wild);
        assert_eq!(j["tiles_size"], json!([512, 32]), "the last format");
        assert_eq!(j["layer"], 3);
        assert_eq!(j["sprite_details"][0], "Sprite 127 · X=0 Y=0");
        let sixteen = PpuChoices {
            format: 1,
            palette: 17,
            ..wild
        };
        assert_eq!(
            words(&blank(), sixteen)["palette_name"],
            "Backgrounds palette 1"
        );
        assert!(!holding(blank()).layer_rgba(40).is_empty());
    }

    #[test]
    fn the_formats_are_numbered_in_the_buttons_order() {
        assert_eq!(
            TileFormat::ALL.map(TileFormat::label),
            ["4", "16", "256", "Mode 7"]
        );
    }
}
