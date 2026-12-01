//! The GBA PPU Viewer's model: a copy of video memory and the video
//! registers, the choices the viewer remembers, the pictures drawn from them
//! and every string the window shows. No egui here; the window is
//! [`super::ppu_viewer_ui`].
//!
//! Decoding follows GBATek: "LCD I/O BG Control", "LCD VRAM BG Screen Data
//! Format (BG Map)", "LCD VRAM Character Data", "LCD VRAM Bitmap BG Modes",
//! "LCD I/O BG Rotation/Scaling" and "LCD OBJ - OAM Attributes".

use crate::gba::Gba;

/// BG2's and BG3's rotation/scaling registers as the game wrote them:
/// PA–PD in 8.8, the reference point in 19.8 (sign-extended).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffineParams {
    pub pa: i16,
    pub pb: i16,
    pub pc: i16,
    pub pd: i16,
    pub x: i32,
    pub y: i32,
}

impl Default for AffineParams {
    /// The power-on identity (GBATek: PA = PD = 1.0).
    fn default() -> Self {
        Self {
            pa: 0x100,
            pb: 0,
            pc: 0,
            pd: 0x100,
            x: 0,
            y: 0,
        }
    }
}

/// Everything the viewer draws from, copied out of the GBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaPpuViewerSnapshot {
    /// 96 KiB of video memory, from 06000000.
    pub vram: Vec<u8>,
    /// 1 KiB of palette memory: backgrounds at 0, sprites at 0x200.
    pub pram: Vec<u8>,
    /// 1 KiB of OAM: 128 sprites of 8 bytes (the fourth halfword of each
    /// group of four is a rotation/scaling parameter).
    pub oam: Vec<u8>,
    pub dispcnt: u16,
    pub bg_cnt: [u16; 4],
    /// BGnHOFS, BGnVOFS (9 bits).
    pub bg_scroll: [(u16, u16); 4],
    /// BG2, BG3.
    pub bg_affine: [AffineParams; 2],
}

impl Default for GbaPpuViewerSnapshot {
    fn default() -> Self {
        Self {
            vram: vec![0; VRAM_BYTES],
            pram: vec![0; PRAM_BYTES],
            oam: vec![0; OAM_BYTES],
            dispcnt: 0,
            bg_cnt: [0; 4],
            bg_scroll: [(0, 0); 4],
            bg_affine: [AffineParams::default(); 2],
        }
    }
}

pub const VRAM_BYTES: usize = 96 * 1024;
pub const PRAM_BYTES: usize = 1024;
pub const OAM_BYTES: usize = 1024;

impl GbaPpuViewerSnapshot {
    /// Copy the GBA's video state now. Reads nothing through the bus, so
    /// nothing the game can observe changes.
    pub fn capture(gba: &Gba) -> Self {
        let bus = gba.bus();
        let (vram, pram, oam) = bus.video_memory();
        let ppu = &bus.ppu;
        let affine = |i: usize| {
            ppu.bg_affine(i)
                .map(|a| AffineParams {
                    pa: a.pa,
                    pb: a.pb,
                    pc: a.pc,
                    pd: a.pd,
                    x: a.x,
                    y: a.y,
                })
                .unwrap_or_default()
        };
        Self {
            vram: vram.to_vec(),
            pram: pram.to_vec(),
            oam: oam.to_vec(),
            dispcnt: ppu.read_dispcnt(),
            bg_cnt: std::array::from_fn(|n| ppu.read_bg_cnt(n)),
            bg_scroll: std::array::from_fn(|n| (ppu.read_bg_hofs(n), ppu.read_bg_vofs(n))),
            bg_affine: [affine(0), affine(1)],
        }
    }

    /// The BG mode, DISPCNT bits 0–2.
    pub fn mode(&self) -> u8 {
        (self.dispcnt & 7) as u8
    }

    /// Whether DISPCNT turns layer `bg` on (bits 8–11).
    pub fn layer_on(&self, bg: usize) -> bool {
        self.dispcnt & (0x100 << bg) != 0
    }

    /// The frame shown in modes 4 and 5 (DISPCNT bit 4).
    pub fn frame_on_screen(&self) -> u8 {
        ((self.dispcnt >> 4) & 1) as u8
    }

    /// Sprite tiles mapped one-dimensionally (DISPCNT bit 6).
    pub fn obj_1d(&self) -> bool {
        self.dispcnt & 0x40 != 0
    }

    pub(crate) fn pram16(&self, index: usize) -> u16 {
        let i = (index * 2) % PRAM_BYTES;
        u16::from_le_bytes([self.pram[i], self.pram[i + 1]])
    }

    pub(crate) fn vram8(&self, offset: usize) -> Option<u8> {
        self.vram.get(offset).copied()
    }

    pub(crate) fn vram16(&self, offset: usize) -> Option<u16> {
        Some(u16::from_le_bytes([
            *self.vram.get(offset)?,
            *self.vram.get(offset + 1)?,
        ]))
    }

    pub(crate) fn oam16(&self, offset: usize) -> u16 {
        let i = offset % OAM_BYTES;
        u16::from_le_bytes([self.oam[i], self.oam[(i + 1) % OAM_BYTES]])
    }
}

/// What a layer is in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    /// A tile map that scrolls.
    Text,
    /// A tile map that rotates and scales.
    Affine,
    /// BG2 as a bitmap (modes 3, 4, 5).
    Bitmap,
}

/// The kind of layer `bg` is in `mode`, or `None` where the mode has none
/// (GBATek, "LCD I/O Display Control": modes 0–2 tiled, 3–5 bitmap).
pub fn layer_kind(mode: u8, bg: usize) -> Option<LayerKind> {
    use LayerKind::*;
    match (mode, bg) {
        (0, 0..=3) => Some(Text),
        (1, 0 | 1) => Some(Text),
        (1, 2) => Some(Affine),
        (2, 2 | 3) => Some(Affine),
        (3..=5, 2) => Some(Bitmap),
        _ => None,
    }
}

/// The layer the Backgrounds tab shows: the chosen one, or the first the
/// mode has when it has not that one. `None` in modes 6 and 7.
pub fn shown_layer(mode: u8, chosen: usize) -> Option<usize> {
    if layer_kind(mode, chosen).is_some() {
        return Some(chosen);
    }
    (0..4).find(|&bg| layer_kind(mode, bg).is_some())
}

/// The viewer's tabs, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Tiles,
    Backgrounds,
    Sprites,
    Palettes,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Tiles, Tab::Backgrounds, Tab::Sprites, Tab::Palettes];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Tiles => "Tiles",
            Tab::Backgrounds => "Backgrounds",
            Tab::Sprites => "Sprites",
            Tab::Palettes => "Palettes",
        }
    }
}

/// What the viewer remembers while the app runs: whether it is open, and
/// every choice made in it. Nothing is saved to disk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GbaPpuViewerState {
    visible: bool,
    pub tab: Tab,
    /// The layer chosen on the Backgrounds tab, 0–3.
    pub layer: usize,
    /// The bitmap frame chosen in modes 4 and 5, 0 or 1.
    pub frame: u8,
    /// The sprite picked on the Sprites tab, 0–127.
    pub picked_sprite: usize,
    /// Tiles drawn with 256 colours instead of 16.
    pub colours_256: bool,
    /// The Tiles tab's palette: 0–15 are BG 0–15, 16–31 Sprites 0–15.
    pub palette: u8,
}

/// BG 0–15 and Sprites 0–15.
pub const PALETTE_CHOICES: u8 = 32;

impl GbaPpuViewerState {
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The PPU Viewer button: open it, or close it.
    pub fn toggle(&mut self) {
        self.visible = !self.visible;
    }

    /// ◀ (−1) or ▶ (+1), wrapping from Sprites 15 back to BG 0.
    pub fn step_palette(&mut self, delta: i8) {
        self.palette =
            (self.palette as i16 + delta as i16).rem_euclid(PALETTE_CHOICES as i16) as u8;
    }
}

/// "BG 0" … "BG 15", "Sprites 0" … "Sprites 15".
pub fn palette_name(palette: u8) -> String {
    if palette < 16 {
        format!("BG {palette}")
    } else {
        format!("Sprites {}", palette - 16)
    }
}

/// A picture, 4 bytes (RGBA) per pixel, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    pub fn filled(width: usize, height: usize, rgba: [u8; 4]) -> Self {
        Self {
            width,
            height,
            pixels: rgba.repeat(width * height),
        }
    }

    pub fn put(&mut self, x: usize, y: usize, rgba: [u8; 4]) {
        if x < self.width && y < self.height {
            let i = (y * self.width + x) * 4;
            self.pixels[i..i + 4].copy_from_slice(&rgba);
        }
    }
}

/// A 15-bit colour as opaque RGBA, without LCD colour correction.
pub fn colour_rgba(bgr555: u16) -> [u8; 4] {
    let (r, g, b) = crate::gba::ppu::color::bgr555_to_rgb888(bgr555);
    [r, g, b, 255]
}

/// Background palette colour 0: what shows through a transparent pixel.
fn backdrop(snap: &GbaPpuViewerSnapshot) -> [u8; 4] {
    colour_rgba(snap.pram16(0))
}

/// Where the sprite half of video memory starts (block 4).
pub const OBJ_VRAM: usize = 0x1_0000;
const BLOCK_BYTES: usize = 0x4000;
const TILES_PER_ROW: usize = 32;

fn tile_bytes(colours_256: bool) -> usize {
    if colours_256 { 64 } else { 32 }
}

/// Colour index of pixel (x, y) of the tile at `offset`, 4 or 8 bits per
/// pixel (GBATek "LCD VRAM Character Data"). `None` past video memory.
fn tile_pixel(
    snap: &GbaPpuViewerSnapshot,
    offset: usize,
    colours_256: bool,
    x: usize,
    y: usize,
) -> Option<u8> {
    if colours_256 {
        snap.vram8(offset + y * 8 + x)
    } else {
        let byte = snap.vram8(offset + y * 4 + x / 2)?;
        Some(if x.is_multiple_of(2) {
            byte & 0xF
        } else {
            byte >> 4
        })
    }
}

/// The two halves of the Tiles tab's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileHalf {
    /// Blocks 0–3, 06000000–0600FFFF.
    Backgrounds,
    /// Blocks 4–5, 06010000–06017FFF.
    Sprites,
}

impl TileHalf {
    fn range(self) -> (usize, usize) {
        match self {
            TileHalf::Backgrounds => (0, OBJ_VRAM),
            TileHalf::Sprites => (OBJ_VRAM, OBJ_VRAM + 2 * BLOCK_BYTES),
        }
    }
}

/// The width and height of a half's picture: 32 tiles to a row.
pub fn tile_half_size(colours_256: bool, half: TileHalf) -> (usize, usize) {
    let (start, end) = half.range();
    let tiles = (end - start) / tile_bytes(colours_256);
    (TILES_PER_ROW * 8, tiles / TILES_PER_ROW * 8)
}

/// One half of the Tiles picture, 32 tiles to a row. With 16 colours every
/// tile uses `palette` (0–15 BG, 16–31 Sprites); with 256 colours the
/// background blocks use the background palette and the sprite blocks the
/// sprite palette. Colour 0 is the backdrop.
pub fn render_tile_half(
    snap: &GbaPpuViewerSnapshot,
    colours_256: bool,
    palette: u8,
    half: TileHalf,
) -> RgbaImage {
    let bytes = tile_bytes(colours_256);
    let backdrop = backdrop(snap);
    let (start, _) = half.range();
    let (width, height) = tile_half_size(colours_256, half);
    let mut image = RgbaImage::new(width, height);
    let base = if colours_256 {
        if half == TileHalf::Sprites { 256 } else { 0 }
    } else {
        palette as usize * 16
    };
    for tile in 0..(width / 8) * (height / 8) {
        let (tx, ty) = (tile % TILES_PER_ROW * 8, tile / TILES_PER_ROW * 8);
        for y in 0..8 {
            for x in 0..8 {
                let index = tile_pixel(snap, start + tile * bytes, colours_256, x, y).unwrap_or(0);
                let rgba = if index == 0 {
                    backdrop
                } else {
                    colour_rgba(snap.pram16(base + index as usize))
                };
                image.put(tx + x, ty + y, rgba);
            }
        }
    }
    image
}

/// Blocks 0–3 and blocks 4–5, as [`render_tile_half`] draws each.
pub fn render_tiles(snap: &GbaPpuViewerSnapshot, colours_256: bool, palette: u8) -> [RgbaImage; 2] {
    [TileHalf::Backgrounds, TileHalf::Sprites]
        .map(|half| render_tile_half(snap, colours_256, palette, half))
}

/// A tile under the mouse on the Tiles tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRef {
    /// For a background block, the number a map would use with that block
    /// as its tile base; for a sprite block, the sprite tile number.
    pub number: usize,
    pub block: usize,
    pub address: u32,
}

/// The tile at pixel (x, y) of a half of the Tiles picture.
pub fn tile_at(colours_256: bool, half: TileHalf, x: usize, y: usize) -> Option<TileRef> {
    let bytes = tile_bytes(colours_256);
    let (start, end) = half.range();
    if x >= TILES_PER_ROW * 8 {
        return None;
    }
    let rel = ((y / 8) * TILES_PER_ROW + x / 8) * bytes;
    let offset = start + rel;
    if offset >= end {
        return None;
    }
    let number = match half {
        TileHalf::Backgrounds => (offset % BLOCK_BYTES) / bytes,
        TileHalf::Sprites => rel / 32,
    };
    Some(TileRef {
        number,
        block: offset / BLOCK_BYTES,
        address: 0x0600_0000 + offset as u32,
    })
}

/// The Tiles tab's read-out line.
pub fn format_tile_readout(tile: Option<TileRef>) -> String {
    match tile {
        Some(t) => format!(
            "Tile {:03X} · block {} · {:08X}",
            t.number, t.block, t.address
        ),
        None => "Point at a tile to read its address.".to_string(),
    }
}

/// "BG0" … "BG3".
pub fn layer_name(bg: usize) -> String {
    format!("BG{bg}")
}

/// The mode beside the layer buttons.
pub fn format_mode(mode: u8) -> String {
    format!("· Mode {mode}")
}

/// The orange note over a layer the game has turned off.
pub fn format_layer_off(bg: usize) -> String {
    format!("BG{bg} is turned off: not on screen.")
}

/// Hovering a greyed layer button.
pub fn format_layer_missing(mode: u8, bg: usize) -> String {
    format!("Mode {mode} has no BG{bg}")
}

/// Modes 4 and 5 have two bitmap frames.
pub fn has_frames(mode: u8) -> bool {
    matches!(mode, 4 | 5)
}

/// A Frame button: "0", or "0 (on screen)" for the frame shown.
pub fn format_frame_label(frame: u8, on_screen: u8) -> String {
    if frame == on_screen {
        format!("{frame} (on screen)")
    } else {
        frame.to_string()
    }
}

pub const OUTLINE_CAPTION: &str = "Yellow outline: the part on screen now.";

/// The caption's place on the bitmap frame that is not on screen.
pub const HIDDEN_FRAME_CAPTION: &str = "This frame is not on screen now.";

/// Whether the picture of layer `bg`, at the picked bitmap `frame`, is what
/// the screen shows: false only for the frame of modes 4 and 5 that DISPCNT
/// bit 4 does not select. That frame has no outline.
pub fn frame_shown(snap: &GbaPpuViewerSnapshot, bg: usize, frame: u8) -> bool {
    !(bg == 2 && has_frames(snap.mode()) && frame != snap.frame_on_screen())
}

/// The yellow outline as drawn over layer `bg` at the picked `frame`: the
/// screen's outline, or nothing on the bitmap frame that is not on screen.
pub fn visible_outline(snap: &GbaPpuViewerSnapshot, bg: usize, frame: u8) -> Vec<[(f32, f32); 2]> {
    if frame_shown(snap, bg, frame) {
        screen_outline(snap, bg)
    } else {
        Vec::new()
    }
}

/// The line under the Backgrounds picture.
pub fn backgrounds_caption(snap: &GbaPpuViewerSnapshot, bg: usize, frame: u8) -> &'static str {
    if frame_shown(snap, bg, frame) {
        OUTLINE_CAPTION
    } else {
        HIDDEN_FRAME_CAPTION
    }
}

const SCREEN_W: usize = 240;
const SCREEN_H: usize = 160;
/// Where frame 1 of a mode 4 or 5 bitmap starts.
const FRAME_1: usize = 0xA000;

/// BGnCNT's fields (GBATek "LCD I/O BG Control").
#[derive(Debug, Clone, Copy)]
struct BgControl {
    priority: u16,
    char_base: usize,
    colours_256: bool,
    screen_base: usize,
    wraps: bool,
    size: usize,
}

impl BgControl {
    fn of(cnt: u16) -> Self {
        Self {
            priority: cnt & 3,
            char_base: ((cnt >> 2) & 3) as usize * BLOCK_BYTES,
            colours_256: cnt & 0x80 != 0,
            screen_base: ((cnt >> 8) & 0x1F) as usize * 0x800,
            wraps: cnt & 0x2000 != 0,
            size: (cnt >> 14) as usize,
        }
    }

    fn text_size(self) -> (usize, usize) {
        [(256, 256), (512, 256), (256, 512), (512, 512)][self.size]
    }

    fn affine_size(self) -> usize {
        128 << self.size
    }
}

/// The width and height of a layer's map, or of BG2's bitmap.
pub fn layer_size(snap: &GbaPpuViewerSnapshot, bg: usize) -> Option<(usize, usize)> {
    let ctl = BgControl::of(snap.bg_cnt[bg]);
    Some(match layer_kind(snap.mode(), bg)? {
        LayerKind::Text => ctl.text_size(),
        LayerKind::Affine => (ctl.affine_size(), ctl.affine_size()),
        LayerKind::Bitmap if snap.mode() == 5 => (160, 128),
        LayerKind::Bitmap => (SCREEN_W, SCREEN_H),
    })
}

/// The colour of a background tile pixel: `palette` is the 16-colour
/// palette (ignored at 256 colours); colour 0 is the backdrop.
fn bg_tile_colour(
    snap: &GbaPpuViewerSnapshot,
    tile_offset: usize,
    colours_256: bool,
    palette: usize,
    x: usize,
    y: usize,
) -> [u8; 4] {
    // Background tiles never come from the sprite half of video memory.
    if tile_offset + tile_bytes(colours_256) > OBJ_VRAM {
        return backdrop(snap);
    }
    match tile_pixel(snap, tile_offset, colours_256, x, y) {
        None | Some(0) => backdrop(snap),
        Some(i) if colours_256 => colour_rgba(snap.pram16(i as usize)),
        Some(i) => colour_rgba(snap.pram16(palette * 16 + i as usize)),
    }
}

/// A layer's whole map, or BG2's bitmap frame `frame` (0 or 1; mode 3 has
/// only frame 0). `None` where the mode has no such layer.
pub fn render_layer(snap: &GbaPpuViewerSnapshot, bg: usize, frame: u8) -> Option<RgbaImage> {
    let kind = layer_kind(snap.mode(), bg)?;
    let (w, h) = layer_size(snap, bg)?;
    let ctl = BgControl::of(snap.bg_cnt[bg]);
    let mut image = RgbaImage::new(w, h);
    match kind {
        LayerKind::Text => {
            let bytes = tile_bytes(ctl.colours_256);
            for ty in 0..h / 8 {
                for tx in 0..w / 8 {
                    let block = tx / 32 + (ty / 32) * (w / 256);
                    let at = ctl.screen_base + block * 0x800 + ((ty % 32) * 32 + tx % 32) * 2;
                    let entry = snap.vram16(at).unwrap_or(0);
                    let tile = (entry & 0x3FF) as usize;
                    let (hflip, vflip) = (entry & 0x400 != 0, entry & 0x800 != 0);
                    let palette = (entry >> 12) as usize;
                    for y in 0..8 {
                        for x in 0..8 {
                            let sx = if hflip { 7 - x } else { x };
                            let sy = if vflip { 7 - y } else { y };
                            let rgba = bg_tile_colour(
                                snap,
                                ctl.char_base + tile * bytes,
                                ctl.colours_256,
                                palette,
                                sx,
                                sy,
                            );
                            image.put(tx * 8 + x, ty * 8 + y, rgba);
                        }
                    }
                }
            }
        }
        LayerKind::Affine => {
            let row = w / 8;
            for ty in 0..h / 8 {
                for tx in 0..row {
                    let tile = snap.vram8(ctl.screen_base + ty * row + tx).unwrap_or(0) as usize;
                    for y in 0..8 {
                        for x in 0..8 {
                            let rgba =
                                bg_tile_colour(snap, ctl.char_base + tile * 64, true, 0, x, y);
                            image.put(tx * 8 + x, ty * 8 + y, rgba);
                        }
                    }
                }
            }
        }
        LayerKind::Bitmap => {
            let mode = snap.mode();
            let base = if has_frames(mode) && frame == 1 {
                FRAME_1
            } else {
                0
            };
            for y in 0..h {
                for x in 0..w {
                    let rgba = if mode == 4 {
                        match snap.vram8(base + y * w + x).unwrap_or(0) {
                            0 => backdrop(snap),
                            i => colour_rgba(snap.pram16(i as usize)),
                        }
                    } else {
                        colour_rgba(snap.vram16(base + (y * w + x) * 2).unwrap_or(0))
                    };
                    image.put(x, y, rgba);
                }
            }
        }
    }
    Some(image)
}

/// The info line under the layer buttons, or `None` where the mode has no
/// such layer.
pub fn format_layer_info(snap: &GbaPpuViewerSnapshot, bg: usize) -> Option<String> {
    let kind = layer_kind(snap.mode(), bg)?;
    let (w, h) = layer_size(snap, bg)?;
    let ctl = BgControl::of(snap.bg_cnt[bg]);
    Some(match kind {
        LayerKind::Text => {
            let colours = if ctl.colours_256 { 256 } else { 16 };
            let (x, y) = snap.bg_scroll[bg];
            format!(
                "BG{bg}: {w}×{h} · {colours} colours · priority {} · scroll X={x} Y={y}",
                ctl.priority
            )
        }
        LayerKind::Affine => {
            let wrap = if ctl.wraps { "wraps" } else { "doesn't wrap" };
            format!(
                "BG{bg}: {w}×{h} · rotated/scaled · priority {} · {wrap}",
                ctl.priority
            )
        }
        LayerKind::Bitmap => {
            let colours = if snap.mode() == 4 { 256 } else { 32768 };
            format!("BG{bg}: bitmap {w}×{h} · {colours} colours")
        }
    })
}

/// The yellow outline: the screen's four edges as line segments in the
/// layer's map pixels. A text layer is the 240×160 screen at its scroll
/// offset; a rotated/scaled layer or bitmap maps each screen pixel through
/// PA–PD from the reference point (GBATek "LCD I/O BG Rotation/Scaling").
/// Edges are cut where they cross the map's border; on a layer that wraps
/// each piece is moved back onto the map, on one that doesn't the pieces
/// off it are dropped. Empty where the mode has no such layer.
pub fn screen_outline(snap: &GbaPpuViewerSnapshot, bg: usize) -> Vec<[(f32, f32); 2]> {
    let Some(kind) = layer_kind(snap.mode(), bg) else {
        return Vec::new();
    };
    let Some((w, h)) = layer_size(snap, bg) else {
        return Vec::new();
    };
    let (origin, dx, dy, wraps) = match kind {
        LayerKind::Text => {
            let (x, y) = snap.bg_scroll[bg];
            ((x as f32, y as f32), (1.0, 0.0), (0.0, 1.0), true)
        }
        LayerKind::Affine | LayerKind::Bitmap => {
            let a = snap.bg_affine[bg - 2];
            let f = |v: i32| v as f32 / 256.0;
            let wraps = kind == LayerKind::Affine && BgControl::of(snap.bg_cnt[bg]).wraps;
            (
                (f(a.x), f(a.y)),
                (f(a.pa as i32), f(a.pc as i32)),
                (f(a.pb as i32), f(a.pd as i32)),
                wraps,
            )
        }
    };
    let at = |sx: f32, sy: f32| {
        (
            origin.0 + dx.0 * sx + dy.0 * sy,
            origin.1 + dx.1 * sx + dy.1 * sy,
        )
    };
    let (sw, sh) = (SCREEN_W as f32, SCREEN_H as f32);
    let corners = [at(0.0, 0.0), at(sw, 0.0), at(sw, sh), at(0.0, sh)];
    wrap_outline(corners, (w as f32, h as f32), wraps)
}

/// The four edges of the quadrilateral `corners` (a screen mapped onto a
/// layer's map) as line segments in a `size` map. Edges are cut where they
/// cross the map's border; on a map that wraps each piece is moved back onto
/// it, on one that doesn't the pieces off it are dropped. Shared with the
/// SNES PPU Viewer.
pub(crate) fn wrap_outline(
    corners: [(f32, f32); 4],
    size: (f32, f32),
    wraps: bool,
) -> Vec<[(f32, f32); 2]> {
    let (w, h) = size;
    // On a map that wraps, a screen a whole map away is the same screen:
    // bring its top-left onto the map first, so the far-border rule below
    // only ever meets the box's far sides.
    let corners = if wraps {
        let min_x = corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min);
        let min_y = corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min);
        let (sx, sy) = ((min_x / w).floor() * w, (min_y / h).floor() * h);
        corners.map(|(x, y)| (x - sx, y - sy))
    } else {
        corners
    };
    let mut segments = Vec::new();
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let mut cuts = vec![0.0, 1.0];
        for (from, to, size) in [(a.0, b.0, w), (a.1, b.1, h)] {
            if from == to {
                continue;
            }
            let (lo, hi) = (from.min(to), from.max(to));
            let mut k = (lo / size).ceil();
            while k * size <= hi {
                let t = (k * size - from) / (to - from);
                if t > 0.0 && t < 1.0 {
                    cuts.push(t);
                }
                k += 1.0;
            }
        }
        cuts.sort_by(f32::total_cmp);
        let lerp = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        for pair in cuts.windows(2) {
            let (p, q) = (lerp(pair[0]), lerp(pair[1]));
            if (q.0 - p.0).abs() < 1e-4 && (q.1 - p.1).abs() < 1e-4 {
                continue;
            }
            let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
            if wraps {
                // An edge lying exactly on the far border stays there, so a
                // screen as wide as the map keeps its right (or bottom) side.
                let back = |m: f32, size: f32| {
                    let k = (m / size).floor();
                    if k > 0.0 && m == k * size {
                        (k - 1.0) * size
                    } else {
                        k * size
                    }
                };
                let shift = (back(mid.0, w), back(mid.1, h));
                segments.push([
                    (p.0 - shift.0, p.1 - shift.1),
                    (q.0 - shift.0, q.1 - shift.1),
                ]);
            } else if (0.0..=w).contains(&mid.0) && (0.0..=h).contains(&mid.1) {
                segments.push([p, q]);
            }
        }
    }
    segments
}

pub const SPRITE_COUNT: usize = 128;
/// A hidden sprite's square.
pub const HIDDEN_SPRITE_RGBA: [u8; 4] = [0x20, 0x20, 0x20, 255];

/// One sprite's OAM attributes, decoded (GBATek "LCD OBJ - OAM Attributes").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteInfo {
    pub index: usize,
    /// −256 … 255.
    pub x: i32,
    /// 0 … 255, as written.
    pub y: u32,
    pub width: usize,
    pub height: usize,
    /// OAM mode 1 or 3.
    pub affine: bool,
    pub double_size: bool,
    /// OAM mode 2.
    pub disabled: bool,
    pub semi_transparent: bool,
    pub window: bool,
    pub colours_256: bool,
    pub hflip: bool,
    pub vflip: bool,
    pub matrix: u16,
    pub tile: usize,
    pub priority: u16,
    pub palette: usize,
    /// Shape 3, which the hardware does not have.
    pub bad_shape: bool,
}

/// Sprite sizes by shape (square, wide, tall) and size (GBATek).
const SPRITE_SIZES: [[(usize, usize); 4]; 3] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
];

pub fn sprite_info(snap: &GbaPpuViewerSnapshot, index: usize) -> SpriteInfo {
    let base = (index % SPRITE_COUNT) * 8;
    let (a0, a1, a2) = (snap.oam16(base), snap.oam16(base + 2), snap.oam16(base + 4));
    let mode = (a0 >> 8) & 3;
    let shape = (a0 >> 14) as usize;
    let size = (a1 >> 14) as usize;
    let (width, height) = SPRITE_SIZES.get(shape).map_or((8, 8), |s| s[size]);
    let affine = mode & 1 != 0;
    let x = (a1 & 0x1FF) as i32;
    SpriteInfo {
        index,
        x: if x >= 256 { x - 512 } else { x },
        y: (a0 & 0xFF) as u32,
        width,
        height,
        affine,
        double_size: mode == 3,
        disabled: mode == 2,
        semi_transparent: (a0 >> 10) & 3 == 1,
        window: (a0 >> 10) & 3 == 2,
        colours_256: a0 & 0x2000 != 0,
        hflip: !affine && a1 & 0x1000 != 0,
        vflip: !affine && a1 & 0x2000 != 0,
        matrix: (a1 >> 9) & 0x1F,
        tile: (a2 & 0x3FF) as usize,
        priority: (a2 >> 10) & 3,
        palette: (a2 >> 12) as usize,
        bad_shape: shape == 3,
    }
}

/// Whether any of the sprite's box (doubled for double size) lies on the
/// 240×160 screen, X wrapping at 512 and Y at 256. A disabled sprite never.
pub fn sprite_on_screen(snap: &GbaPpuViewerSnapshot, index: usize) -> bool {
    let s = sprite_info(snap, index);
    if s.disabled || s.bad_shape {
        return false;
    }
    let k = if s.double_size { 2 } else { 1 };
    let (w, h) = (s.width as u32 * k, s.height as u32 * k);
    let x = (s.x as u32) & 0x1FF;
    (x < SCREEN_W as u32 || x + w > 512) && (s.y < SCREEN_H as u32 || s.y + h > 256)
}

pub fn sprites_on_screen(snap: &GbaPpuViewerSnapshot) -> usize {
    (0..SPRITE_COUNT)
        .filter(|&i| sprite_on_screen(snap, i))
        .count()
}

/// "128 sprites · 23 on screen".
pub fn format_sprite_header(snap: &GbaPpuViewerSnapshot) -> String {
    format!(
        "{SPRITE_COUNT} sprites · {} on screen",
        sprites_on_screen(snap)
    )
}

/// The picked sprite's detail lines; a hidden one has just one.
pub fn format_sprite_details(snap: &GbaPpuViewerSnapshot, index: usize) -> Vec<String> {
    if !sprite_on_screen(snap, index) {
        return vec![format!("Sprite {index} · hidden")];
    }
    let s = sprite_info(snap, index);
    let colours = if s.colours_256 {
        "256 colours".to_string()
    } else {
        format!("palette {}", s.palette)
    };
    let flip = match (s.hflip, s.vflip) {
        (false, false) => "not flipped",
        (true, false) => "flipped H",
        (false, true) => "flipped V",
        (true, true) => "flipped H+V",
    };
    let mut kind = match (s.affine, s.double_size) {
        (false, _) => "normal".to_string(),
        (true, false) => format!("rotated/scaled · matrix {}", s.matrix),
        (true, true) => format!("rotated/scaled, double size · matrix {}", s.matrix),
    };
    if s.semi_transparent {
        kind.push_str(" · semi-transparent");
    } else if s.window {
        kind.push_str(" · window");
    }
    vec![
        format!("Sprite {index} · X={} Y={}", s.x, s.y),
        format!("{}×{} · tile {:03X} · {colours}", s.width, s.height, s.tile),
        format!("priority {} · {flip}", s.priority),
        kind,
    ]
}

/// The sprite as stored, flips applied, not rotated or scaled; colour 0 is
/// the backdrop. Tiles follow DISPCNT's 1D or 2D mapping (GBATek "LCD VRAM
/// Character Data": 2D rows are 32 tiles apart).
pub fn render_sprite(snap: &GbaPpuViewerSnapshot, index: usize) -> RgbaImage {
    let s = sprite_info(snap, index);
    let bytes = tile_bytes(s.colours_256);
    let mut image = RgbaImage::new(s.width, s.height);
    for y in 0..s.height {
        for x in 0..s.width {
            let (cx, cy) = (x / 8, y / 8);
            let row = if snap.obj_1d() {
                cy * (s.width / 8) * bytes
            } else {
                cy * 32 * 32
            };
            // In 2D mapping a 256-colour sprite ignores the tile number's
            // low bit (GBATek; the renderer's `tile_id & !1` in `ppu::obj`).
            let tile = if s.colours_256 && !snap.obj_1d() {
                s.tile & !1
            } else {
                s.tile
            };
            let offset = (tile * 32 + row + cx * bytes) % (2 * BLOCK_BYTES);
            let index = tile_pixel(snap, OBJ_VRAM + offset, s.colours_256, x % 8, y % 8)
                .unwrap_or(0) as usize;
            let rgba = match index {
                0 => backdrop(snap),
                i if s.colours_256 => colour_rgba(snap.pram16(256 + i)),
                i => colour_rgba(snap.pram16(256 + s.palette * 16 + i)),
            };
            let px = if s.hflip { s.width - 1 - x } else { x };
            let py = if s.vflip { s.height - 1 - y } else { y };
            image.put(px, py, rgba);
        }
    }
    image
}

/// The sprite scaled by a whole factor to fit a `cell`×`cell` square,
/// centred on clear pixels; a hidden sprite's square is dark.
pub fn render_sprite_cell(snap: &GbaPpuViewerSnapshot, index: usize, cell: usize) -> RgbaImage {
    if !sprite_on_screen(snap, index) {
        return RgbaImage::filled(cell, cell, HIDDEN_SPRITE_RGBA);
    }
    let sprite = render_sprite(snap, index);
    let scale = (cell / sprite.width.max(sprite.height)).max(1);
    let (ox, oy) = (
        cell.saturating_sub(sprite.width * scale) / 2,
        cell.saturating_sub(sprite.height * scale) / 2,
    );
    let mut image = RgbaImage::new(cell, cell);
    for y in 0..sprite.height * scale {
        for x in 0..sprite.width * scale {
            let i = ((y / scale) * sprite.width + x / scale) * 4;
            let rgba = sprite.pixels[i..i + 4].try_into().unwrap_or([0; 4]);
            image.put(ox + x, oy + y, rgba);
        }
    }
    image
}

/// The Sprites tab's grid: 16 columns.
pub const SPRITE_COLUMNS: usize = 16;
/// Each sprite's square in the grid, in pixels: room for a 64×64 sprite.
pub const SPRITE_CELL: usize = 64;

/// All 128 sprites as one picture, 16 × 8 squares of [`render_sprite_cell`],
/// sprite 0 top left, row by row.
pub fn render_sprite_grid(snap: &GbaPpuViewerSnapshot) -> RgbaImage {
    let rows = SPRITE_COUNT / SPRITE_COLUMNS;
    let mut atlas = RgbaImage::new(SPRITE_COLUMNS * SPRITE_CELL, rows * SPRITE_CELL);
    for i in 0..SPRITE_COUNT {
        let cell = render_sprite_cell(snap, i, SPRITE_CELL);
        let (cx, cy) = (
            i % SPRITE_COLUMNS * SPRITE_CELL,
            i / SPRITE_COLUMNS * SPRITE_CELL,
        );
        for y in 0..SPRITE_CELL {
            let from = y * SPRITE_CELL * 4;
            let to = ((cy + y) * atlas.width + cx) * 4;
            atlas.pixels[to..to + SPRITE_CELL * 4]
                .copy_from_slice(&cell.pixels[from..from + SPRITE_CELL * 4]);
        }
    }
    atlas
}

/// The two grids on the Palettes tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteBank {
    Backgrounds,
    Sprites,
}

impl PaletteBank {
    pub fn name(self) -> &'static str {
        match self {
            PaletteBank::Backgrounds => "Backgrounds",
            PaletteBank::Sprites => "Sprites",
        }
    }

    fn base(self) -> usize {
        match self {
            PaletteBank::Backgrounds => 0,
            PaletteBank::Sprites => 256,
        }
    }
}

fn palette_value(
    snap: &GbaPpuViewerSnapshot,
    bank: PaletteBank,
    palette: usize,
    colour: usize,
) -> u16 {
    snap.pram16(bank.base() + palette * 16 + colour)
}

/// A square on the Palettes tab.
pub fn palette_colour(
    snap: &GbaPpuViewerSnapshot,
    bank: PaletteBank,
    palette: usize,
    colour: usize,
) -> [u8; 4] {
    colour_rgba(palette_value(snap, bank, palette, colour))
}

/// The Palettes tab's read-out line for the square under the mouse.
pub fn format_colour_readout(
    snap: &GbaPpuViewerSnapshot,
    at: Option<(PaletteBank, usize, usize)>,
) -> String {
    let Some((bank, palette, colour)) = at else {
        return "Point at a colour to read its value.".to_string();
    };
    let v = palette_value(snap, bank, palette, colour);
    format!(
        "{} palette {palette}, colour {colour} · {v:04X} · R={} G={} B={}",
        bank.name(),
        v & 0x1F,
        (v >> 5) & 0x1F,
        (v >> 10) & 0x1F
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::cpu::bus::Bus;
    use crate::gba::debugging::test_support::{LOOP, gba_running_thumb};

    #[test]
    fn capture_copies_video_memory_and_registers() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let bus = gba.bus_mut();
        bus.write16(0x0400_0000, 0x0F41); // mode 1, 1D sprites, BG0–3 on
        bus.write16(0x0400_000C, 0x2084); // BG2CNT
        bus.write16(0x0400_0014, 120); // BG1HOFS
        bus.write16(0x0400_0016, 7); // BG1VOFS
        bus.write16(0x0400_0022, 0x0040); // BG2PB
        bus.write16(0x0400_0028, 0x0300); // BG2X low
        bus.write16(0x0600_0340, 0xBEEF);
        bus.write16(0x0500_0204, 0x7FE0);
        bus.write16(0x0700_0010, 0x1234);

        let snap = GbaPpuViewerSnapshot::capture(&gba);

        assert_eq!(snap.vram.len(), VRAM_BYTES);
        assert_eq!(snap.vram16(0x340), Some(0xBEEF));
        assert_eq!(snap.pram16(0x102), 0x7FE0);
        assert_eq!(snap.oam16(0x10), 0x1234);
        assert_eq!(snap.dispcnt, 0x0F41);
        assert_eq!(snap.mode(), 1);
        assert!(snap.obj_1d());
        assert_eq!(snap.bg_cnt[2], 0x2084);
        assert_eq!(snap.bg_scroll[1], (120, 7));
        assert_eq!(snap.bg_affine[0].pb, 0x40);
        assert_eq!(snap.bg_affine[0].pa, 0x100, "power-on identity kept");
        assert_eq!(snap.bg_affine[0].x, 0x300);
    }

    #[test]
    fn layer_kind_follows_the_mode() {
        use LayerKind::*;
        let row = |mode| (0..4).map(|bg| layer_kind(mode, bg)).collect::<Vec<_>>();
        assert_eq!(row(0), [Some(Text); 4]);
        assert_eq!(row(1), [Some(Text), Some(Text), Some(Affine), None]);
        assert_eq!(row(2), [None, None, Some(Affine), Some(Affine)]);
        for mode in 3..=5 {
            assert_eq!(row(mode), [None, None, Some(Bitmap), None]);
        }
        assert_eq!(row(6), [None; 4]);
        assert_eq!(row(7), [None; 4]);
    }

    #[test]
    fn shown_layer_falls_back_to_the_modes_first_layer() {
        assert_eq!(shown_layer(0, 3), Some(3));
        assert_eq!(shown_layer(1, 3), Some(0));
        assert_eq!(shown_layer(2, 0), Some(2));
        assert_eq!(shown_layer(4, 1), Some(2));
        assert_eq!(shown_layer(6, 0), None);
    }

    #[test]
    fn dispcnt_fields() {
        let snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0A14, // mode 4, frame 1, BG1 and BG3 on
            ..Default::default()
        };
        assert_eq!(snap.mode(), 4);
        assert_eq!(snap.frame_on_screen(), 1);
        assert!(!snap.layer_on(0) && snap.layer_on(1) && !snap.layer_on(2) && snap.layer_on(3));
        assert!(!snap.obj_1d());
    }
}

#[cfg(test)]
mod tiles_tests {
    use super::*;

    #[test]
    fn a_tile_half_alone_is_the_picture_render_tiles_gives_and_of_its_size() {
        let mut snap = GbaPpuViewerSnapshot::default();
        snap.vram[5] = 0x12;
        snap.vram[OBJ_VRAM + 70] = 0x34;
        snap.pram[2..4].copy_from_slice(&0x001Fu16.to_le_bytes());
        for colours_256 in [false, true] {
            let both = render_tiles(&snap, colours_256, 3);
            for (image, half) in both.iter().zip([TileHalf::Backgrounds, TileHalf::Sprites]) {
                assert_eq!(&render_tile_half(&snap, colours_256, 3, half), image);
                assert_eq!(
                    tile_half_size(colours_256, half),
                    (image.width, image.height)
                );
            }
        }
    }

    /// A snapshot whose BG palette 2 colour 5 is red, sprite palette 1
    /// colour 5 is green, and backdrop blue.
    fn palette_snapshot() -> GbaPpuViewerSnapshot {
        let mut snap = GbaPpuViewerSnapshot::default();
        let mut set = |index: usize, colour: u16| {
            snap.pram[index * 2..index * 2 + 2].copy_from_slice(&colour.to_le_bytes());
        };
        set(0, 0x7C00); // backdrop: blue
        set(2 * 16 + 5, 0x001F); // BG 2 colour 5: red
        set(5, 0x03E0); // BG 256-colour index 5: green
        set(256 + 16 + 5, 0x7FFF); // Sprites 1 colour 5: white
        set(256 + 5, 0x7FE0); // sprite 256-colour index 5: cyan
        snap
    }

    fn pixel(image: &RgbaImage, x: usize, y: usize) -> [u8; 4] {
        let i = (y * image.width + x) * 4;
        image.pixels[i..i + 4].try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const CYAN: [u8; 4] = [0, 255, 255, 255];

    #[test]
    fn tiles_16_colours_use_the_chosen_palette() {
        let mut snap = palette_snapshot();
        // Tile 0x1A of block 0, row 0: pixel 0 = 5, pixel 1 = 0 (4bpp, low nibble first).
        snap.vram[0x340] = 0x05;
        // First tile of block 4, pixel 0 = 5.
        snap.vram[0x10000] = 0x05;

        let [bg, obj] = render_tiles(&snap, false, 2);
        assert_eq!((bg.width, bg.height), (256, 512));
        assert_eq!((obj.width, obj.height), (256, 256));
        // Tile 0x1A sits at column 26 of row 0.
        assert_eq!(pixel(&bg, 26 * 8, 0), RED);
        assert_eq!(pixel(&bg, 26 * 8 + 1, 0), BLUE, "colour 0 is the backdrop");
        assert_eq!(pixel(&obj, 0, 0), RED, "one palette for the whole picture");

        let [_, obj] = render_tiles(&snap, false, 16 + 1);
        assert_eq!(pixel(&obj, 0, 0), WHITE, "Sprites 1");
    }

    #[test]
    fn tiles_256_colours_use_each_halfs_full_palette() {
        let mut snap = palette_snapshot();
        // 8bpp tile 1 of block 0 (offset 64), pixel (1, 0) = 5.
        snap.vram[64 + 1] = 5;
        snap.vram[0x10000] = 5;

        let [bg, obj] = render_tiles(&snap, true, 2);
        assert_eq!((bg.width, bg.height), (256, 256));
        assert_eq!((obj.width, obj.height), (256, 128));
        assert_eq!(pixel(&bg, 9, 0), GREEN);
        assert_eq!(pixel(&bg, 8, 0), BLUE);
        assert_eq!(
            pixel(&obj, 0, 0),
            CYAN,
            "sprite tiles use the sprite palette"
        );
    }

    #[test]
    fn tile_at_reads_number_block_and_address() {
        use TileHalf::*;
        let at = |c256, half, x, y| tile_at(c256, half, x, y);
        assert_eq!(
            at(false, Backgrounds, 26 * 8 + 3, 5),
            Some(TileRef {
                number: 0x1A,
                block: 0,
                address: 0x0600_0340
            })
        );
        // Row 16 of the left picture starts block 1.
        assert_eq!(
            at(false, Backgrounds, 8, 16 * 8),
            Some(TileRef {
                number: 1,
                block: 1,
                address: 0x0600_4020
            })
        );
        // Sprite tiles are numbered from 06010000 in 32-byte units across both blocks.
        assert_eq!(
            at(false, Sprites, 0, 16 * 8),
            Some(TileRef {
                number: 0x200,
                block: 5,
                address: 0x0601_4000
            })
        );
        // 256 colours: background numbers count 64-byte tiles, sprite numbers stay 32-byte.
        assert_eq!(
            at(true, Backgrounds, 8, 0),
            Some(TileRef {
                number: 1,
                block: 0,
                address: 0x0600_0040
            })
        );
        assert_eq!(
            at(true, Sprites, 8, 0),
            Some(TileRef {
                number: 2,
                block: 4,
                address: 0x0601_0040
            })
        );
        assert_eq!(at(false, Backgrounds, 256, 0), None);
        assert_eq!(at(false, Sprites, 0, 256), None);
        assert_eq!(at(true, Backgrounds, 0, 256), None);
    }

    #[test]
    fn tile_readout_words() {
        assert_eq!(
            format_tile_readout(Some(TileRef {
                number: 0x1A,
                block: 0,
                address: 0x0600_0340
            })),
            "Tile 01A · block 0 · 06000340"
        );
        assert_eq!(
            format_tile_readout(None),
            "Point at a tile to read its address."
        );
    }

    #[test]
    fn palette_names_and_steps() {
        assert_eq!(palette_name(0), "BG 0");
        assert_eq!(palette_name(15), "BG 15");
        assert_eq!(palette_name(16), "Sprites 0");
        assert_eq!(palette_name(31), "Sprites 15");
        let mut state = GbaPpuViewerState::default();
        state.step_palette(-1);
        assert_eq!(state.palette, 31, "◀ from BG 0 wraps to Sprites 15");
        state.step_palette(1);
        assert_eq!(state.palette, 0);
        for _ in 0..16 {
            state.step_palette(1);
        }
        assert_eq!(palette_name(state.palette), "Sprites 0");
    }

    #[test]
    fn a_fresh_viewer_opens_on_the_agreed_defaults() {
        let mut state = GbaPpuViewerState::default();
        assert!(!state.is_visible());
        assert_eq!(state.tab, Tab::Tiles);
        assert_eq!(state.layer, 0);
        assert_eq!(state.frame, 0);
        assert_eq!(state.picked_sprite, 0);
        assert!(!state.colours_256);
        assert_eq!(palette_name(state.palette), "BG 0");
        state.toggle();
        assert!(state.is_visible());
        state.toggle();
        assert!(!state.is_visible());
    }

    #[test]
    fn tab_names_in_order() {
        assert_eq!(
            Tab::ALL.map(Tab::name),
            ["Tiles", "Backgrounds", "Sprites", "Palettes"]
        );
    }
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    fn set_colour(snap: &mut GbaPpuViewerSnapshot, index: usize, colour: u16) {
        snap.pram[index * 2..index * 2 + 2].copy_from_slice(&colour.to_le_bytes());
    }

    fn set16(snap: &mut GbaPpuViewerSnapshot, offset: usize, value: u16) {
        snap.vram[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn pixel(image: &RgbaImage, x: usize, y: usize) -> [u8; 4] {
        let i = (y * image.width + x) * 4;
        image.pixels[i..i + 4].try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    /// Mode 0 with BG1 at 512×256, 16 colours, tiles at block 1, map at
    /// screenblock 8; tile 3 has its top-left pixel set to colour 5.
    fn text_snapshot() -> GbaPpuViewerSnapshot {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0200,
            ..Default::default()
        };
        snap.bg_cnt[1] = 0x4000 | (8 << 8) | (1 << 2) | 1; // 512×256, SB 8, CB 1, priority 1
        snap.bg_scroll[1] = (120, 0);
        set_colour(&mut snap, 0, 0x7C00);
        set_colour(&mut snap, 2 * 16 + 5, 0x001F);
        snap.vram[0x4000 + 3 * 32] = 0x05;
        snap
    }

    #[test]
    fn a_text_map_reads_its_screenblocks_in_order() {
        let mut snap = text_snapshot();
        // Map (33, 1) is in the second screenblock: tile 3, palette 2, H-flipped.
        set16(
            &mut snap,
            0x4000 + 0x800 + (32 + 1) * 2,
            3 | (1 << 10) | (2 << 12),
        );
        // Map (0, 0): tile 3, palette 2, V-flipped.
        set16(&mut snap, 0x4000, 3 | (1 << 11) | (2 << 12));

        let image = render_layer(&snap, 1, 0).expect("mode 0 has BG1");
        assert_eq!((image.width, image.height), (512, 256));
        assert_eq!(
            pixel(&image, 33 * 8 + 7, 8),
            RED,
            "H flip moves pixel 0 to 7"
        );
        assert_eq!(pixel(&image, 33 * 8, 8), BLUE);
        assert_eq!(pixel(&image, 0, 7), RED, "V flip moves row 0 to 7");
        assert_eq!(pixel(&image, 0, 0), BLUE);
    }

    #[test]
    fn a_tall_text_map_puts_the_second_screenblock_below() {
        let mut snap = text_snapshot();
        snap.bg_cnt[1] = 0x8000 | (8 << 8) | (1 << 2); // 256×512
        set16(&mut snap, 0x4000 + 0x800, 3 | (2 << 12)); // SB 9, entry (0, 0)
        let image = render_layer(&snap, 1, 0).unwrap();
        assert_eq!((image.width, image.height), (256, 512));
        assert_eq!(pixel(&image, 0, 256), RED);
    }

    #[test]
    fn a_256_colour_text_map_uses_the_whole_palette() {
        let mut snap = text_snapshot();
        snap.bg_cnt[1] |= 0x80;
        set_colour(&mut snap, 9, 0x03E0);
        snap.vram[0x4000 + 2 * 64] = 9; // 8bpp tile 2, pixel 0
        set16(&mut snap, 0x4000, 2);
        let image = render_layer(&snap, 1, 0).unwrap();
        assert_eq!(pixel(&image, 0, 0), GREEN);
    }

    #[test]
    fn text_tiles_past_background_memory_are_backdrop() {
        let mut snap = text_snapshot();
        snap.bg_cnt[1] = (8 << 8) | (3 << 2); // CB 3: tile 512 is at 06010000
        snap.vram[0x10000] = 0x05;
        set16(&mut snap, 0x4000, 512 | (2 << 12));
        let image = render_layer(&snap, 1, 0).unwrap();
        assert_eq!(pixel(&image, 0, 0), BLUE);
    }

    #[test]
    fn an_affine_map_has_one_byte_per_tile_and_256_colours() {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0401, // mode 1, BG2 on
            ..Default::default()
        };
        snap.bg_cnt[2] = 0x8000 | (16 << 8) | (1 << 2); // 512×512, SB 16, CB 1
        set_colour(&mut snap, 9, 0x03E0);
        snap.vram[0x4000 + 7 * 64 + 8 + 2] = 9; // tile 7, pixel (2, 1)
        snap.vram[16 * 0x800 + 64 + 1] = 7; // map (1, 1) of 64 tiles a row
        let image = render_layer(&snap, 2, 0).unwrap();
        assert_eq!((image.width, image.height), (512, 512));
        assert_eq!(pixel(&image, 8 + 2, 8 + 1), GREEN);
    }

    #[test]
    fn bitmap_modes_draw_the_chosen_frame() {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0403, // mode 3
            ..Default::default()
        };
        set16(&mut snap, (2 * 240 + 3) * 2, 0x001F);
        let image = render_layer(&snap, 2, 1).unwrap();
        assert_eq!((image.width, image.height), (240, 160));
        assert_eq!(pixel(&image, 3, 2), RED, "mode 3 has one frame");

        snap.dispcnt = 0x0404; // mode 4
        set_colour(&mut snap, 6, 0x03E0);
        snap.vram[0xA000 + 240 + 4] = 6;
        assert_eq!(pixel(&render_layer(&snap, 2, 1).unwrap(), 4, 1), GREEN);
        assert_ne!(pixel(&render_layer(&snap, 2, 0).unwrap(), 4, 1), GREEN);

        snap.dispcnt = 0x0405; // mode 5
        set16(&mut snap, 0xA000 + (160 + 5) * 2, 0x7C00);
        let image = render_layer(&snap, 2, 1).unwrap();
        assert_eq!((image.width, image.height), (160, 128));
        assert_eq!(pixel(&image, 5, 1), BLUE);
    }

    #[test]
    fn a_layer_the_mode_lacks_has_no_picture() {
        let snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0001,
            ..Default::default()
        };
        assert!(render_layer(&snap, 3, 0).is_none());
    }

    #[test]
    fn layer_info_lines() {
        let mut snap = text_snapshot();
        assert_eq!(
            format_layer_info(&snap, 1).unwrap(),
            "BG1: 512×256 · 16 colours · priority 1 · scroll X=120 Y=0"
        );
        snap.bg_cnt[1] |= 0x80;
        assert_eq!(
            format_layer_info(&snap, 1).unwrap(),
            "BG1: 512×256 · 256 colours · priority 1 · scroll X=120 Y=0"
        );
        snap.dispcnt = 0x0001;
        snap.bg_cnt[2] = 0x8000 | 0x2000;
        assert_eq!(
            format_layer_info(&snap, 2).unwrap(),
            "BG2: 512×512 · rotated/scaled · priority 0 · wraps"
        );
        snap.bg_cnt[2] = 0x4003;
        assert_eq!(
            format_layer_info(&snap, 2).unwrap(),
            "BG2: 256×256 · rotated/scaled · priority 3 · doesn't wrap"
        );
        assert_eq!(format_layer_info(&snap, 3), None);
        for (mode, words) in [
            (3, "BG2: bitmap 240×160 · 32768 colours"),
            (4, "BG2: bitmap 240×160 · 256 colours"),
            (5, "BG2: bitmap 160×128 · 32768 colours"),
        ] {
            snap.dispcnt = mode;
            assert_eq!(format_layer_info(&snap, 2).unwrap(), words);
        }
    }

    #[test]
    fn backgrounds_tab_words() {
        assert_eq!(format_mode(0), "· Mode 0");
        assert_eq!(format_mode(5), "· Mode 5");
        assert_eq!(format_layer_off(3), "BG3 is turned off: not on screen.");
        assert_eq!(format_layer_missing(1, 3), "Mode 1 has no BG3");
        assert_eq!(layer_name(2), "BG2");
        assert_eq!(format_frame_label(0, 0), "0 (on screen)");
        assert_eq!(format_frame_label(1, 0), "1");
        assert_eq!(format_frame_label(1, 1), "1 (on screen)");
        assert!(!has_frames(3) && has_frames(4) && has_frames(5) && !has_frames(0));
        assert_eq!(OUTLINE_CAPTION, "Yellow outline: the part on screen now.");
        assert_eq!(HIDDEN_FRAME_CAPTION, "This frame is not on screen now.");
    }

    #[test]
    fn only_the_frame_on_screen_has_the_outline() {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0404, // mode 4, frame 0 shown
            ..Default::default()
        };
        assert!(frame_shown(&snap, 2, 0));
        assert!(!frame_shown(&snap, 2, 1));
        assert_eq!(backgrounds_caption(&snap, 2, 0), OUTLINE_CAPTION);
        assert_eq!(backgrounds_caption(&snap, 2, 1), HIDDEN_FRAME_CAPTION);
        snap.bg_affine[0].pa = 0x100;
        snap.bg_affine[0].pd = 0x100;
        assert_eq!(visible_outline(&snap, 2, 0), screen_outline(&snap, 2));
        assert!(!visible_outline(&snap, 2, 0).is_empty());
        assert!(visible_outline(&snap, 2, 1).is_empty());
        // The game flips frames: the same pick follows the marker.
        snap.dispcnt |= 0x10;
        assert!(!frame_shown(&snap, 2, 0) && frame_shown(&snap, 2, 1));
        assert_eq!(backgrounds_caption(&snap, 2, 0), HIDDEN_FRAME_CAPTION);
        // Mode 5 likewise.
        snap.dispcnt = 0x0405;
        assert!(!frame_shown(&snap, 2, 1));
        // Modes without frames are unchanged, whatever frame was picked before.
        for dispcnt in [0x0403, 0x0100] {
            snap.dispcnt = dispcnt;
            for bg in 0..4 {
                assert!(frame_shown(&snap, bg, 1), "dispcnt {dispcnt:#x} bg {bg}");
                assert_eq!(backgrounds_caption(&snap, bg, 1), OUTLINE_CAPTION);
            }
        }
    }
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    type Seg = [(f32, f32); 2];

    fn close(a: Seg, b: Seg) -> bool {
        a.iter()
            .zip(b.iter())
            .all(|(p, q)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01)
    }

    fn has(segments: &[Seg], want: Seg) -> bool {
        segments.iter().any(|s| close(*s, want))
    }

    fn mode0_bg0(hofs: u16, vofs: u16) -> GbaPpuViewerSnapshot {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0100,
            ..Default::default()
        };
        snap.bg_scroll[0] = (hofs, vofs);
        snap
    }

    #[test]
    fn outline_of_an_unscrolled_text_layer_is_the_screen() {
        let segments = screen_outline(&mode0_bg0(0, 0), 0);
        assert_eq!(segments.len(), 4, "{segments:?}");
        for want in [
            [(0.0, 0.0), (240.0, 0.0)],
            [(240.0, 0.0), (240.0, 160.0)],
            [(240.0, 160.0), (0.0, 160.0)],
            [(0.0, 160.0), (0.0, 0.0)],
        ] {
            assert!(has(&segments, want), "{want:?} in {segments:?}");
        }
    }

    #[test]
    fn an_outline_as_big_as_its_map_keeps_its_far_sides() {
        let corners = [(0.0, 0.0), (256.0, 0.0), (256.0, 256.0), (0.0, 256.0)];
        let segments = wrap_outline(corners, (256.0, 256.0), true);
        assert!(
            has(&segments, [(256.0, 0.0), (256.0, 256.0)]),
            "{segments:?}"
        );
        assert!(
            has(&segments, [(256.0, 256.0), (0.0, 256.0)]),
            "{segments:?}"
        );
        assert!(has(&segments, [(0.0, 256.0), (0.0, 0.0)]), "{segments:?}");
    }

    #[test]
    fn an_outline_a_whole_map_away_is_drawn_as_if_it_were_not() {
        let base = [(0.0, 0.0), (256.0, 0.0), (256.0, 224.0), (0.0, 224.0)];
        let want = wrap_outline(base, (256.0, 256.0), true);
        for (dx, dy) in [(0.0, 256.0), (256.0, 0.0), (512.0, 512.0), (-256.0, -256.0)] {
            let moved = base.map(|(x, y)| (x + dx, y + dy));
            let got = wrap_outline(moved, (256.0, 256.0), true);
            assert_eq!(got.len(), want.len(), "moved by ({dx}, {dy}): {got:?}");
            for seg in &want {
                assert!(has(&got, *seg), "moved by ({dx}, {dy}): {seg:?} in {got:?}");
            }
        }
    }

    #[test]
    fn outline_wraps_a_scrolled_text_layer() {
        let segments = screen_outline(&mode0_bg0(200, 150), 0);
        // The top edge runs from x=200 past the right edge and on from 0.
        assert!(
            has(&segments, [(200.0, 150.0), (256.0, 150.0)]),
            "{segments:?}"
        );
        assert!(
            has(&segments, [(0.0, 150.0), (184.0, 150.0)]),
            "{segments:?}"
        );
        // The right edge starts at y=150 and wraps to the top.
        assert!(
            has(&segments, [(184.0, 150.0), (184.0, 256.0)]),
            "{segments:?}"
        );
        assert!(
            has(&segments, [(184.0, 0.0), (184.0, 54.0)]),
            "{segments:?}"
        );
        for s in &segments {
            for p in s {
                assert!((0.0..=256.0).contains(&p.0) && (0.0..=256.0).contains(&p.1));
            }
        }
    }

    #[test]
    fn outline_of_a_rotated_layer_is_tilted() {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0402, // mode 2, BG2 on
            ..Default::default()
        };
        snap.bg_cnt[2] = 0x4000 | 0x2000; // 256×256, wraps
        // A quarter turn: texture x = 200 − screen y, texture y = screen x.
        snap.bg_affine[0] = AffineParams {
            pa: 0,
            pb: -256,
            pc: 256,
            pd: 0,
            x: 200 * 256,
            y: 0,
        };
        let segments = screen_outline(&snap, 2);
        assert_eq!(segments.len(), 4, "{segments:?}");
        assert!(has(&segments, [(200.0, 0.0), (200.0, 240.0)]));
        assert!(has(&segments, [(200.0, 240.0), (40.0, 240.0)]));
        assert!(has(&segments, [(40.0, 240.0), (40.0, 0.0)]));
        assert!(has(&segments, [(40.0, 0.0), (200.0, 0.0)]));
    }

    #[test]
    fn outline_of_a_non_wrapping_affine_layer_is_clipped() {
        let mut snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0402,
            ..Default::default()
        };
        snap.bg_cnt[2] = 0x4000; // 256×256, doesn't wrap
        snap.bg_affine[0].x = -16 * 256;
        let segments = screen_outline(&snap, 2);
        assert!(has(&segments, [(0.0, 0.0), (224.0, 0.0)]), "{segments:?}");
        assert!(!segments.iter().any(|s| s.iter().any(|p| p.0 < 0.0)));
        assert_eq!(
            segments.len(),
            3,
            "the left edge is off the map: {segments:?}"
        );
    }

    #[test]
    fn a_mode_5_bitmap_shows_the_screen_clipped_to_it() {
        let snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0405,
            ..Default::default()
        };
        let segments = screen_outline(&snap, 2);
        // Only the top and left edges lie on the 160×128 bitmap.
        assert!(has(&segments, [(0.0, 0.0), (160.0, 0.0)]), "{segments:?}");
        assert!(has(&segments, [(0.0, 128.0), (0.0, 0.0)]), "{segments:?}");
        assert_eq!(segments.len(), 2, "{segments:?}");
    }

    #[test]
    fn a_layer_the_mode_lacks_has_no_outline() {
        assert!(screen_outline(&mode0_bg0(0, 0), 3).len() == 4);
        let snap = GbaPpuViewerSnapshot {
            dispcnt: 0x0001,
            ..Default::default()
        };
        assert!(screen_outline(&snap, 3).is_empty());
    }
}

#[cfg(test)]
mod sprite_tests {
    use super::*;

    fn set_sprite(snap: &mut GbaPpuViewerSnapshot, i: usize, attrs: [u16; 3]) {
        for (k, a) in attrs.iter().enumerate() {
            let at = i * 8 + k * 2;
            snap.oam[at..at + 2].copy_from_slice(&a.to_le_bytes());
        }
    }

    fn set_colour(snap: &mut GbaPpuViewerSnapshot, index: usize, colour: u16) {
        snap.pram[index * 2..index * 2 + 2].copy_from_slice(&colour.to_le_bytes());
    }

    fn pixel(image: &RgbaImage, x: usize, y: usize) -> [u8; 4] {
        let i = (y * image.width + x) * 4;
        image.pixels[i..i + 4].try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];

    /// Every sprite disabled (OAM mode 2), as a cleared OAM is not.
    fn all_hidden() -> GbaPpuViewerSnapshot {
        let mut snap = GbaPpuViewerSnapshot::default();
        for i in 0..128 {
            set_sprite(&mut snap, i, [0x0200, 0, 0]);
        }
        snap
    }

    #[test]
    fn render_sprite_grid_is_16_by_8_squares_with_hidden_ones_dark() {
        let mut snap = all_hidden();
        set_colour(&mut snap, 256 + 1, 0x001F); // sprite palette 0, colour 1: red
        snap.vram[OBJ_VRAM] = 0x11; // tile 0's top-left pixels use colour 1
        set_sprite(&mut snap, 17, [96, 88, 0]); // 8×8, tile 0, on screen
        let grid = render_sprite_grid(&snap);
        assert_eq!((grid.width, grid.height), (16 * 64, 8 * 64));
        assert_eq!(pixel(&grid, 3, 3), HIDDEN_SPRITE_RGBA, "sprite 0 is hidden");
        // Sprite 17 is column 1, row 1; an 8×8 sprite is scaled ×8 to fill its square.
        assert_eq!(pixel(&grid, 64, 64), RED);
        assert_eq!(
            render_sprite_cell(&snap, 17, SPRITE_CELL).pixels[..4],
            grid.pixels[(64 * grid.width + 64) * 4..][..4]
        );
    }

    #[test]
    fn sprites_on_screen_counts_only_visible_enabled_sprites() {
        let mut snap = all_hidden();
        assert_eq!(sprites_on_screen(&snap), 0);
        assert_eq!(format_sprite_header(&snap), "128 sprites · 0 on screen");
        set_sprite(&mut snap, 0, [96, 88, 0]); // 8×8 at (88, 96)
        set_sprite(&mut snap, 1, [160, 0, 0]); // below the screen
        set_sprite(&mut snap, 2, [250, 0, 0]); // wraps to the top: rows 250..258
        set_sprite(&mut snap, 3, [0, 240, 0]); // right of the screen
        set_sprite(&mut snap, 4, [0, 508, 0]); // X = −4: its right half shows
        set_sprite(&mut snap, 5, [0, 248, 0]); // right of the screen
        set_sprite(&mut snap, 6, [150 | 0x0300, 232, 0]); // rotated, double size: 16×16 at (232, 150)
        assert_eq!(sprites_on_screen(&snap), 4, "0, 2, 4 and 6");
        assert!(sprite_on_screen(&snap, 0) && !sprite_on_screen(&snap, 1));
        assert_eq!(format_sprite_header(&snap), "128 sprites · 4 on screen");
    }

    #[test]
    fn sprite_details_read_out_four_lines() {
        let mut snap = all_hidden();
        // 16×16 (square, size 1) at (88, 96), H-flipped, tile 0x2C, priority 1, palette 2.
        set_sprite(
            &mut snap,
            3,
            [96, 88 | 0x1000 | 0x4000, 0x2C | 0x400 | 0x2000],
        );
        assert_eq!(
            format_sprite_details(&snap, 3),
            [
                "Sprite 3 · X=88 Y=96",
                "16×16 · tile 02C · palette 2",
                "priority 1 · flipped H",
                "normal",
            ]
        );
        // 256 colours, rotated, double size, matrix 3, semi-transparent; 32×16 (wide, size 2).
        set_sprite(
            &mut snap,
            3,
            [
                96 | 0x0300 | 0x0400 | 0x2000 | 0x4000,
                508 | (3 << 9) | 0x8000,
                0x2C,
            ],
        );
        assert_eq!(
            format_sprite_details(&snap, 3),
            [
                "Sprite 3 · X=-4 Y=96",
                "32×16 · tile 02C · 256 colours",
                "priority 0 · not flipped",
                "rotated/scaled, double size · matrix 3 · semi-transparent",
            ]
        );
        set_sprite(&mut snap, 3, [0x0100 | 0x0800 | 0x8000, 3 << 9, 0]);
        let lines = format_sprite_details(&snap, 3);
        assert_eq!(lines[1], "8×16 · tile 000 · palette 0");
        assert_eq!(lines[3], "rotated/scaled · matrix 3 · window");
        set_sprite(&mut snap, 3, [96, 0x3000, 0]);
        assert_eq!(
            format_sprite_details(&snap, 3)[2],
            "priority 0 · flipped H+V"
        );
        set_sprite(&mut snap, 3, [96, 0x2000, 0]);
        assert_eq!(format_sprite_details(&snap, 3)[2], "priority 0 · flipped V");
        set_sprite(&mut snap, 3, [96, 0, 0]);
        assert_eq!(
            format_sprite_details(&snap, 3)[2],
            "priority 0 · not flipped"
        );
    }

    #[test]
    fn a_hidden_sprite_reads_hidden_and_nothing_more() {
        let snap = all_hidden();
        assert_eq!(format_sprite_details(&snap, 40), ["Sprite 40 · hidden"]);
    }

    #[test]
    fn a_sprite_picture_follows_its_mapping_depth_and_flips() {
        let mut snap = all_hidden();
        set_colour(&mut snap, 256 + 2 * 16 + 5, 0x001F); // Sprites 2 colour 5: red
        set_colour(&mut snap, 256 + 9, 0x03E0); // sprite colour 9: green
        // 16×16, 16 colours, tile 4, palette 2.
        set_sprite(&mut snap, 0, [0, 0x4000, 4 | 0x2000]);
        // 1D: the sprite's second tile row starts at tile 4 + 2.
        snap.dispcnt = 0x40;
        snap.vram[OBJ_VRAM + 6 * 32] = 0x05;
        let image = render_sprite(&snap, 0);
        assert_eq!((image.width, image.height), (16, 16));
        assert_eq!(pixel(&image, 0, 8), RED);
        // 2D: it starts 32 tiles further on.
        snap.dispcnt = 0;
        snap.vram[OBJ_VRAM + 6 * 32] = 0;
        snap.vram[OBJ_VRAM + (4 + 32) * 32 + 4] = 0x50; // pixel (1, 1)
        assert_eq!(pixel(&render_sprite(&snap, 0), 1, 9), RED);
        // Flipped both ways, pixel (1, 9) lands on (14, 6).
        set_sprite(&mut snap, 0, [0, 0x4000 | 0x3000, 4 | 0x2000]);
        assert_eq!(pixel(&render_sprite(&snap, 0), 14, 6), RED);
        // 256 colours, 8×8, tile 2: 64 bytes a tile.
        set_sprite(&mut snap, 1, [0x2000, 0, 2]);
        snap.vram[OBJ_VRAM + 2 * 32 + 8 + 3] = 9; // pixel (3, 1)
        assert_eq!(pixel(&render_sprite(&snap, 1), 3, 1), GREEN);
    }

    #[test]
    fn a_256_colour_sprite_in_2d_mapping_ignores_the_tiles_low_bit() {
        let mut snap = all_hidden();
        set_colour(&mut snap, 256 + 9, 0x03E0);
        snap.dispcnt = 0; // 2D
        set_sprite(&mut snap, 0, [0x2000, 0, 3]); // 8×8, 256 colours, tile 3
        snap.vram[OBJ_VRAM + 2 * 32] = 9; // tile 2's first pixel
        assert_eq!(
            pixel(&render_sprite(&snap, 0), 0, 0),
            GREEN,
            "drawn from tile 2"
        );
        snap.dispcnt = 0x40; // 1D keeps the number as written
        assert_ne!(pixel(&render_sprite(&snap, 0), 0, 0), GREEN);
    }

    #[test]
    fn a_sprite_cell_is_scaled_whole_or_dark_when_hidden() {
        let mut snap = all_hidden();
        set_colour(&mut snap, 256 + 5, 0x001F);
        set_sprite(&mut snap, 0, [0, 0x4000, 0]); // 16×16 on screen
        snap.vram[OBJ_VRAM] = 0x05;
        let cell = render_sprite_cell(&snap, 0, 64);
        assert_eq!((cell.width, cell.height), (64, 64));
        assert_eq!(pixel(&cell, 0, 0), RED);
        assert_eq!(pixel(&cell, 3, 3), RED, "×4");
        set_sprite(&mut snap, 2, [0x4000, 0x4000, 0]); // 32×8: ×2, centred vertically
        let wide = render_sprite_cell(&snap, 2, 64);
        assert_eq!(pixel(&wide, 0, 0)[3], 0, "padding is clear");
        assert_eq!(pixel(&wide, 0, 24), RED);
        let hidden = render_sprite_cell(&snap, 40, 64);
        assert_eq!(pixel(&hidden, 10, 10), HIDDEN_SPRITE_RGBA);
        assert_eq!(pixel(&hidden, 63, 63), HIDDEN_SPRITE_RGBA);
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;

    #[test]
    fn colour_readout_names_palette_index_value_and_channels() {
        let mut snap = GbaPpuViewerSnapshot::default();
        let at = (2 * 16 + 5) * 2;
        snap.pram[at..at + 2].copy_from_slice(&0x7FE0u16.to_le_bytes());
        let at = 0x200 + (15 * 16 + 1) * 2;
        snap.pram[at..at + 2].copy_from_slice(&0x001Fu16.to_le_bytes());
        assert_eq!(
            format_colour_readout(&snap, Some((PaletteBank::Backgrounds, 2, 5))),
            "Backgrounds palette 2, colour 5 · 7FE0 · R=0 G=31 B=31"
        );
        assert_eq!(
            format_colour_readout(&snap, Some((PaletteBank::Sprites, 15, 1))),
            "Sprites palette 15, colour 1 · 001F · R=31 G=0 B=0"
        );
        assert_eq!(
            format_colour_readout(&snap, None),
            "Point at a colour to read its value."
        );
        assert_eq!(PaletteBank::Backgrounds.name(), "Backgrounds");
        assert_eq!(PaletteBank::Sprites.name(), "Sprites");
        assert_eq!(
            palette_colour(&snap, PaletteBank::Backgrounds, 2, 5),
            [0, 255, 255, 255]
        );
    }
}
