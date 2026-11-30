//! The browser's GBA PPU Viewer: the desktop viewer's model
//! ([`crate::gba::debugging::ppu_viewer`]) as JSON and RGBA for the web
//! panel. Stateless: the page keeps the viewer's choices and passes them in,
//! so every word and picture is the desktop's. Plain Rust, tested on the
//! host; `WasmGba`'s `debugger_ppu_*` methods hand their calls here.

use crate::gba::debugging::ppu_viewer::{
    GbaPpuViewerSnapshot, PALETTE_CHOICES, PaletteBank, RgbaImage, SPRITE_CELL, SPRITE_COLUMNS,
    SPRITE_COUNT, TileHalf, backgrounds_caption, format_colour_readout, format_frame_label,
    format_layer_info, format_layer_missing, format_layer_off, format_mode, format_sprite_details,
    format_sprite_header, format_tile_readout, has_frames, layer_kind, layer_name, layer_size,
    palette_colour, palette_name, render_layer, render_sprite_grid, render_tile_half, shown_layer,
    sprite_on_screen, tile_at, tile_half_size, visible_outline,
};
use serde_json::json;

/// What the page has chosen in the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PpuChoices {
    /// The layer chosen on Backgrounds, 0–3.
    pub layer: usize,
    /// The bitmap frame chosen in modes 4 and 5, 0 or 1.
    pub frame: u8,
    /// The picked sprite, 0–127.
    pub sprite: usize,
    pub colours_256: bool,
    /// The Tiles palette: 0–15 BG, 16–31 Sprites.
    pub palette: u8,
}

impl PpuChoices {
    /// Every choice within its range.
    fn clamped(self) -> Self {
        Self {
            layer: self.layer.min(3),
            frame: self.frame.min(1),
            sprite: self.sprite.min(SPRITE_COUNT - 1),
            colours_256: self.colours_256,
            palette: self.palette % PALETTE_CHOICES,
        }
    }
}

fn half(index: u8) -> TileHalf {
    if index == 0 {
        TileHalf::Backgrounds
    } else {
        TileHalf::Sprites
    }
}

fn css(rgba: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2])
}

/// Everything the four tabs read, in the desktop's words.
pub fn viewer_json(snap: &GbaPpuViewerSnapshot, choices: &PpuChoices) -> String {
    let c = choices.clamped();
    let mode = snap.mode();
    let layers: Vec<_> = (0..4)
        .map(|bg| {
            let present = layer_kind(mode, bg).is_some();
            json!({
                "name": layer_name(bg),
                "present": present,
                "missing": (!present).then(|| format_layer_missing(mode, bg)),
            })
        })
        .collect();
    let shown = shown_layer(mode, c.layer);
    let frames = shown.filter(|&bg| bg == 2 && has_frames(mode)).map(|_| {
        (0..2)
            .map(|f| format_frame_label(f, snap.frame_on_screen()))
            .collect::<Vec<_>>()
    });
    let outline: Vec<[f32; 4]> = shown
        .map(|bg| visible_outline(snap, bg, c.frame))
        .unwrap_or_default()
        .into_iter()
        .map(|[a, b]| [a.0, a.1, b.0, b.1])
        .collect();
    let tiles_sizes: Vec<[usize; 2]> = [TileHalf::Backgrounds, TileHalf::Sprites]
        .map(|h| {
            let (w, h) = tile_half_size(c.colours_256, h);
            [w, h]
        })
        .to_vec();
    let palettes: Vec<_> = [PaletteBank::Backgrounds, PaletteBank::Sprites]
        .into_iter()
        .map(|bank| {
            let colours: Vec<String> = (0..256)
                .map(|i| css(palette_colour(snap, bank, i / 16, i % 16)))
                .collect();
            json!({"name": bank.name(), "colours": colours})
        })
        .collect();
    json!({
        "mode_label": format_mode(mode),
        "layers": layers,
        "layer": shown,
        "frames": frames,
        "layer_off": shown.filter(|&bg| !snap.layer_on(bg)).map(format_layer_off),
        "layer_info": shown.and_then(|bg| format_layer_info(snap, bg)),
        "layer_size": shown.and_then(|bg| layer_size(snap, bg)).map(|(w, h)| [w, h]),
        "outline": outline,
        "caption": backgrounds_caption(snap, shown.unwrap_or(0), c.frame),
        "palette_name": palette_name(c.palette),
        "tiles_sizes": tiles_sizes,
        "sprite_cell": SPRITE_CELL,
        "sprite_columns": SPRITE_COLUMNS,
        "sprite_header": format_sprite_header(snap),
        "sprites_on_screen": (0..SPRITE_COUNT).map(|i| sprite_on_screen(snap, i)).collect::<Vec<_>>(),
        "sprite_details": format_sprite_details(snap, c.sprite),
        "palettes": palettes,
    })
    .to_string()
}

/// One half of the Tiles tab (0 = blocks 0–3, 1 = blocks 4–5), RGBA.
pub fn tiles_rgba(
    snap: &GbaPpuViewerSnapshot,
    half_index: u8,
    colours_256: bool,
    palette: u8,
) -> Vec<u8> {
    render_tile_half(
        snap,
        colours_256,
        palette % PALETTE_CHOICES,
        half(half_index),
    )
    .pixels
}

/// The layer Backgrounds shows for the chosen one, RGBA; empty where the
/// mode has no layer at all.
pub fn layer_rgba(snap: &GbaPpuViewerSnapshot, layer: usize, frame: u8) -> Vec<u8> {
    shown_layer(snap.mode(), layer.min(3))
        .and_then(|bg| render_layer(snap, bg, frame.min(1)))
        .map(|image: RgbaImage| image.pixels)
        .unwrap_or_default()
}

/// The 16 × 8 grid of sprite squares, RGBA.
pub fn sprite_grid_rgba(snap: &GbaPpuViewerSnapshot) -> Vec<u8> {
    render_sprite_grid(snap).pixels
}

/// The Tiles read-out for pixel (x, y) of a half's picture.
pub fn tile_readout(colours_256: bool, half_index: u8, x: usize, y: usize) -> String {
    format_tile_readout(tile_at(colours_256, half(half_index), x, y))
}

/// The Palettes read-out for a square (bank 0 = Backgrounds, 1 = Sprites).
pub fn colour_readout(
    snap: &GbaPpuViewerSnapshot,
    bank: u8,
    palette: usize,
    colour: usize,
) -> String {
    let bank = if bank == 0 {
        PaletteBank::Backgrounds
    } else {
        PaletteBank::Sprites
    };
    format_colour_readout(snap, Some((bank, palette.min(15), colour.min(15))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::debugging::ppu_viewer::colour_rgba;
    use crate::gba::debugging::ppu_viewer::screen_outline;
    use crate::gba::debugging::ppu_viewer::{format_colour_readout, format_tile_readout};
    use serde_json::Value;

    /// A 15-bit colour as the page's CSS.
    fn colour_css(bgr555: u16) -> String {
        css(colour_rgba(bgr555))
    }

    fn json(snap: &GbaPpuViewerSnapshot, c: PpuChoices) -> Value {
        serde_json::from_str(&viewer_json(snap, &c)).expect("valid JSON")
    }

    fn mode(dispcnt: u16) -> GbaPpuViewerSnapshot {
        GbaPpuViewerSnapshot {
            dispcnt,
            ..Default::default()
        }
    }

    fn set_sprite(snap: &mut GbaPpuViewerSnapshot, i: usize, attrs: [u16; 3]) {
        for (k, a) in attrs.iter().enumerate() {
            let at = i * 8 + k * 2;
            snap.oam[at..at + 2].copy_from_slice(&a.to_le_bytes());
        }
    }

    fn all_hidden() -> GbaPpuViewerSnapshot {
        let mut snap = GbaPpuViewerSnapshot::default();
        for i in 0..SPRITE_COUNT {
            set_sprite(&mut snap, i, [0x0200, 0, 0]);
        }
        snap
    }

    #[test]
    fn json_names_the_layers_of_mode_1_and_greys_bg3() {
        let j = json(&mode(0x0F01), PpuChoices::default());
        assert_eq!(j["mode_label"], "· Mode 1");
        let names: Vec<_> = j["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].clone())
            .collect();
        assert_eq!(names, ["BG0", "BG1", "BG2", "BG3"]);
        assert_eq!(j["layers"][2]["present"], true);
        assert_eq!(j["layers"][2]["missing"], Value::Null);
        assert_eq!(j["layers"][3]["present"], false);
        assert_eq!(j["layers"][3]["missing"], "Mode 1 has no BG3");
    }

    #[test]
    fn a_remembered_layer_the_mode_lacks_falls_back_to_the_first_it_has() {
        let chosen = PpuChoices {
            layer: 3,
            ..Default::default()
        };
        assert_eq!(json(&mode(0x0F01), chosen)["layer"], 0);
        assert_eq!(json(&mode(0x0403), chosen)["layer"], 2);
        assert_eq!(json(&mode(0x0F00), chosen)["layer"], 3);
        let none = json(&mode(0x0006), chosen);
        assert_eq!(none["layer"], Value::Null);
        assert_eq!(none["layer_info"], Value::Null);
        assert_eq!(none["outline"], json!([]));
    }

    #[test]
    fn the_frame_not_on_screen_has_no_outline_and_says_so() {
        let mut snap = mode(0x0404); // mode 4, frame 0 shown
        snap.bg_affine[0].pa = 0x100;
        snap.bg_affine[0].pd = 0x100;
        let pick = |frame| PpuChoices {
            frame,
            ..Default::default()
        };
        let shown = json(&snap, pick(0));
        assert_ne!(shown["outline"], json!([]));
        assert_eq!(shown["caption"], "Yellow outline: the part on screen now.");
        let hidden = json(&snap, pick(1));
        assert_eq!(hidden["outline"], json!([]));
        assert_eq!(hidden["caption"], "This frame is not on screen now.");
        // The game flips frames: the pick stays and the outline follows.
        snap.dispcnt |= 0x10;
        assert_eq!(json(&snap, pick(0))["outline"], json!([]));
        assert_eq!(
            json(&snap, pick(0))["caption"],
            "This frame is not on screen now."
        );
        assert_ne!(json(&snap, pick(1))["outline"], json!([]));
        // A mode without frames keeps the caption whatever frame was picked.
        assert_eq!(
            json(&mode(0x0100), pick(1))["caption"],
            "Yellow outline: the part on screen now."
        );
    }

    #[test]
    fn bitmap_modes_4_and_5_offer_two_frames_and_mode_3_none() {
        assert_eq!(
            json(&mode(0x0404), PpuChoices::default())["frames"],
            json!(["0 (on screen)", "1"])
        );
        assert_eq!(
            json(&mode(0x0415), PpuChoices::default())["frames"],
            json!(["0", "1 (on screen)"])
        );
        assert_eq!(
            json(&mode(0x0403), PpuChoices::default())["frames"],
            Value::Null
        );
        assert_eq!(
            json(&mode(0x0F00), PpuChoices::default())["frames"],
            Value::Null
        );
    }

    #[test]
    fn a_turned_off_layer_has_the_orange_note() {
        let bg1 = PpuChoices {
            layer: 1,
            ..Default::default()
        };
        assert_eq!(
            json(&mode(0x0100), bg1)["layer_off"],
            "BG1 is turned off: not on screen."
        );
        assert_eq!(json(&mode(0x0200), bg1)["layer_off"], Value::Null);
    }

    #[test]
    fn a_text_layer_outline_is_the_screen_at_its_scroll() {
        let mut snap = mode(0x0100);
        snap.bg_scroll[0] = (8, 4);
        let j = json(&snap, PpuChoices::default());
        let want: Vec<[f32; 4]> = screen_outline(&snap, 0)
            .into_iter()
            .map(|[a, b]| [a.0, a.1, b.0, b.1])
            .collect();
        let got: Vec<[f32; 4]> = serde_json::from_value(j["outline"].clone()).unwrap();
        assert_eq!(got, want);
        assert_eq!(j["layer_info"], format_layer_info(&snap, 0).unwrap());
        assert_eq!(j["layer_size"], json!([256, 256]));
    }

    #[test]
    fn a_rotated_layer_says_so_and_its_outline_is_tilted() {
        let mut snap = mode(0x0401); // mode 1, BG2 on
        snap.bg_affine[0].pb = 0x40;
        let j = json(
            &snap,
            PpuChoices {
                layer: 2,
                ..Default::default()
            },
        );
        assert!(j["layer_info"].as_str().unwrap().contains("rotated/scaled"));
        let segments: Vec<[f32; 4]> = serde_json::from_value(j["outline"].clone()).unwrap();
        assert!(
            segments.iter().any(|s| s[0] != s[2] && s[1] != s[3]),
            "an edge is slanted: {segments:?}"
        );
    }

    #[test]
    fn sprites_header_details_and_hidden_pick() {
        let mut snap = all_hidden();
        let j = json(&snap, PpuChoices::default());
        assert_eq!(j["sprite_header"], "128 sprites · 0 on screen");
        assert!(
            j["sprites_on_screen"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v == false)
        );
        assert_eq!(j["sprites_on_screen"].as_array().unwrap().len(), 128);

        set_sprite(
            &mut snap,
            3,
            [96, 88 | 0x1000 | 0x4000, 0x2C | 0x400 | 0x2000],
        );
        let picked = json(
            &snap,
            PpuChoices {
                sprite: 3,
                ..Default::default()
            },
        );
        assert_eq!(picked["sprite_header"], "128 sprites · 1 on screen");
        assert_eq!(picked["sprites_on_screen"][3], true);
        assert_eq!(
            picked["sprite_details"],
            json!([
                "Sprite 3 · X=88 Y=96",
                "16×16 · tile 02C · palette 2",
                "priority 1 · flipped H",
                "normal"
            ])
        );
        let hidden = json(
            &snap,
            PpuChoices {
                sprite: 40,
                ..Default::default()
            },
        );
        assert_eq!(hidden["sprite_details"], json!(["Sprite 40 · hidden"]));
    }

    #[test]
    fn palettes_are_two_grids_of_256_css_colours() {
        let mut snap = GbaPpuViewerSnapshot::default();
        let at = (2 * 16 + 5) * 2; // BG palette 2, colour 5
        snap.pram[at..at + 2].copy_from_slice(&0x7FE0u16.to_le_bytes());
        let j = json(&snap, PpuChoices::default());
        assert_eq!(j["palettes"][0]["name"], "Backgrounds");
        assert_eq!(j["palettes"][1]["name"], "Sprites");
        assert_eq!(j["palettes"][1]["colours"].as_array().unwrap().len(), 256);
        assert_eq!(j["palettes"][0]["colours"][37], colour_css(0x7FE0));
        assert_eq!(j["palettes"][0]["colours"][0], "#000000");
        assert_eq!(j["palette_name"], "BG 0");
        let last = PpuChoices {
            palette: 31,
            ..Default::default()
        };
        assert_eq!(json(&snap, last)["palette_name"], "Sprites 15");
    }

    #[test]
    fn pictures_have_the_sizes_the_json_names() {
        let snap = mode(0x0100);
        for colours_256 in [false, true] {
            let c = PpuChoices {
                colours_256,
                ..Default::default()
            };
            let sizes: Vec<[usize; 2]> =
                serde_json::from_value(json(&snap, c)["tiles_sizes"].clone()).unwrap();
            for (i, [w, h]) in sizes.iter().enumerate() {
                assert_eq!(tiles_rgba(&snap, i as u8, colours_256, 0).len(), w * h * 4);
            }
        }
        assert_eq!(layer_rgba(&snap, 0, 0).len(), 256 * 256 * 4);
        assert_eq!(layer_rgba(&mode(0x0405), 2, 1).len(), 160 * 128 * 4);
        assert!(layer_rgba(&mode(0x0006), 0, 0).is_empty());
        let j = json(&snap, PpuChoices::default());
        assert_eq!(j["sprite_cell"], SPRITE_CELL);
        assert_eq!(j["sprite_columns"], SPRITE_COLUMNS);
        assert_eq!(
            sprite_grid_rgba(&snap).len(),
            SPRITE_COLUMNS * SPRITE_CELL * (SPRITE_COUNT / SPRITE_COLUMNS) * SPRITE_CELL * 4
        );
    }

    #[test]
    fn readouts_are_the_desktop_words() {
        assert_eq!(
            tile_readout(false, 0, 26 * 8 + 3, 2),
            format_tile_readout(tile_at(false, TileHalf::Backgrounds, 26 * 8 + 3, 2))
        );
        assert_eq!(
            tile_readout(false, 0, 26 * 8, 0),
            "Tile 01A · block 0 · 06000340"
        );
        assert_eq!(
            tile_readout(true, 1, 9, 9),
            format_tile_readout(tile_at(true, TileHalf::Sprites, 9, 9))
        );
        let mut snap = GbaPpuViewerSnapshot::default();
        let at = (2 * 16 + 5) * 2;
        snap.pram[at..at + 2].copy_from_slice(&0x7FE0u16.to_le_bytes());
        assert_eq!(
            colour_readout(&snap, 0, 2, 5),
            "Backgrounds palette 2, colour 5 · 7FE0 · R=0 G=31 B=31"
        );
        assert_eq!(
            colour_readout(&snap, 1, 0, 1),
            format_colour_readout(&snap, Some((PaletteBank::Sprites, 0, 1)))
        );
    }

    #[test]
    fn out_of_range_choices_are_clamped() {
        let wild = PpuChoices {
            layer: 9,
            frame: 7,
            sprite: 500,
            colours_256: false,
            palette: 33,
        };
        let j = json(&mode(0x0F00), wild);
        assert_eq!(j["layer"], 3);
        assert!(
            j["sprite_details"][0]
                .as_str()
                .unwrap()
                .starts_with("Sprite 127 ·")
        );
        assert_eq!(j["palette_name"], "BG 1");
    }
}
