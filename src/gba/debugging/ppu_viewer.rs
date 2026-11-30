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
    /// The CPU's cycle count when copied: the viewer redraws when it moves.
    pub cycles: u64,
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
            cycles: 0,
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
            cycles: gba.cpu().cycles,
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
        Some(if x % 2 == 0 { byte & 0xF } else { byte >> 4 })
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

/// Blocks 0–3 and blocks 4–5, 32 tiles to a row. With 16 colours every tile
/// uses `palette` (0–15 BG, 16–31 Sprites); with 256 colours the background
/// blocks use the background palette and the sprite blocks the sprite
/// palette. Colour 0 is the backdrop.
pub fn render_tiles(snap: &GbaPpuViewerSnapshot, colours_256: bool, palette: u8) -> [RgbaImage; 2] {
    let bytes = tile_bytes(colours_256);
    let backdrop = backdrop(snap);
    [TileHalf::Backgrounds, TileHalf::Sprites].map(|half| {
        let (start, end) = half.range();
        let tiles = (end - start) / bytes;
        let mut image = RgbaImage::new(TILES_PER_ROW * 8, tiles / TILES_PER_ROW * 8);
        let base = if colours_256 {
            if half == TileHalf::Sprites { 256 } else { 0 }
        } else {
            palette as usize * 16
        };
        for tile in 0..tiles {
            let (tx, ty) = (tile % TILES_PER_ROW * 8, tile / TILES_PER_ROW * 8);
            for y in 0..8 {
                for x in 0..8 {
                    let index =
                        tile_pixel(snap, start + tile * bytes, colours_256, x, y).unwrap_or(0);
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
    })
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
        assert_eq!(snap.cycles, gba.cpu().cycles);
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
