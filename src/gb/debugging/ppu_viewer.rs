//! Game Boy PPU viewer for debugging.
//!
//! Provides snapshots and rendering functions for visualizing VRAM tiles,
//! background maps, OAM, and palettes.

use crate::gb::bus::GbBus;

// ── Constants ──────────────────────────────────────────────────────────────

/// VRAM size per bank (8KB)
const VRAM_SIZE: usize = 0x2000;
/// OAM size (160 bytes for 40 sprites)
const OAM_SIZE: usize = 0xA0;
/// CGB palette RAM size per type (64 bytes for 8 palettes × 4 colors × 2 bytes)
const PALETTE_RAM_SIZE: usize = 64;

/// Bytes per tile (8×8 pixels, 2 bits per pixel, 2 bytes per row)
const BYTES_PER_TILE: usize = 16;
/// Tile size in pixels
const TILE_SIZE: usize = 8;

/// Tiles per VRAM bank
const TILES_PER_BANK: usize = 512;
/// Tiles per row in tile viewer (32 tiles for DMG, 64 for CGB with both banks)
const TILES_PER_ROW_DMG: usize = 32;
const TILES_PER_ROW_CGB: usize = 64;
/// Tile viewer dimensions
const TILE_VIEWER_ROWS: usize = 16;
const TILE_VIEWER_WIDTH_DMG: usize = TILES_PER_ROW_DMG * TILE_SIZE; // 256
const TILE_VIEWER_HEIGHT: usize = TILE_VIEWER_ROWS * TILE_SIZE; // 128
const TILE_VIEWER_WIDTH_CGB: usize = TILES_PER_ROW_CGB * TILE_SIZE; // 512

/// BG map dimensions (32×32 tiles = 256×256 pixels)
const BG_MAP_TILE_COLS: usize = 32;
const BG_MAP_TILE_ROWS: usize = 32;
const BG_MAP_WIDTH: usize = BG_MAP_TILE_COLS * TILE_SIZE; // 256
const BG_MAP_HEIGHT: usize = BG_MAP_TILE_ROWS * TILE_SIZE; // 256
/// BG map viewer output (two maps side-by-side)
const BG_MAP_VIEWER_WIDTH: usize = BG_MAP_WIDTH * 2; // 512
const BG_MAP_VIEWER_HEIGHT: usize = BG_MAP_HEIGHT; // 256

/// BG map addresses in VRAM
const BG_MAP_0_OFFSET: usize = 0x1800;
const BG_MAP_1_OFFSET: usize = 0x1C00;

/// OAM entry size (4 bytes per sprite)
const OAM_ENTRY_SIZE: usize = 4;
/// Number of OAM entries
const OAM_ENTRIES: usize = 40;

/// DMG grayscale palette (4 shades)
const DMG_PALETTE: [(u8, u8, u8); 4] = [
    (0xFF, 0xFF, 0xFF), // White
    (0xAA, 0xAA, 0xAA), // Light gray
    (0x55, 0x55, 0x55), // Dark gray
    (0x00, 0x00, 0x00), // Black
];

// ── Snapshot ───────────────────────────────────────────────────────────────

/// Snapshot of GB PPU state for the debugger viewer.
#[derive(Debug, Clone)]
pub struct GbPpuViewerSnapshot {
    /// VRAM bank 0 ($8000–$9FFF)
    pub vram: [u8; VRAM_SIZE],
    /// VRAM bank 1 (CGB only, $8000–$9FFF)
    pub vram_bank1: [u8; VRAM_SIZE],
    /// Object Attribute Memory (160 bytes)
    pub oam: [u8; OAM_SIZE],
    /// CGB BG palette RAM (64 bytes)
    pub bg_palette_ram: [u8; PALETTE_RAM_SIZE],
    /// CGB OBJ palette RAM (64 bytes)
    pub obj_palette_ram: [u8; PALETTE_RAM_SIZE],
    /// LCDC register ($FF40)
    pub lcdc: u8,
    /// Scroll X register ($FF43)
    pub scx: u8,
    /// Scroll Y register ($FF42)
    pub scy: u8,
    /// Window X position register ($FF4B), the screen column plus 7
    pub wx: u8,
    /// Window Y position register ($FF4A)
    pub wy: u8,
    /// DMG BG palette register ($FF47)
    pub bgp: u8,
    /// DMG OBJ palette 0 register ($FF48)
    pub obp0: u8,
    /// DMG OBJ palette 1 register ($FF49)
    pub obp1: u8,
    /// True if running in CGB mode
    pub cgb_mode: bool,
    /// True when the CGB runs an original Game Boy game (its compatibility mode)
    pub dmg_compat: bool,
}

impl GbPpuViewerSnapshot {
    /// Capture a snapshot from the current GB console state.
    pub fn from_gb<B: GbBus>(gb: &crate::gb::console::Gb<B>) -> Self {
        let ppu = gb.cpu.bus.ppu();
        let (lcdc, scx, scy, bgp, obp0, obp1) = ppu.registers_snapshot_for_debugger();
        let (wx, wy) = ppu.window_position_for_debugger();

        Self {
            vram: ppu.vram_snapshot_for_debugger(),
            vram_bank1: ppu.vram_bank1_snapshot_for_debugger(),
            oam: ppu.oam_snapshot_for_debugger(),
            bg_palette_ram: ppu.bg_palette_ram_snapshot_for_debugger(),
            obj_palette_ram: ppu.obj_palette_ram_snapshot_for_debugger(),
            lcdc,
            scx,
            scy,
            wx,
            wy,
            bgp,
            obp0,
            obp1,
            cgb_mode: ppu.cgb_mode,
            dmg_compat: ppu.dmg_compat,
        }
    }

    /// Whether the game runs as a Game Boy Color game: two VRAM banks and palette RAM. An
    /// original Game Boy game the Game Boy Color colourises is a plain game here.
    pub fn is_color_game(&self) -> bool {
        self.cgb_mode && !self.dmg_compat
    }
}

// ── The web viewer ─────────────────────────────────────────────────────────

/// Tiles in one bank's tile data (8000–97FF).
const TILE_DATA_TILES: usize = 384;
/// Tiles per row of a bank's picture.
const TILE_BANK_COLS: usize = 16;
/// A bank's picture: 16 × 24 tiles.
pub const TILE_BANK_WIDTH: usize = TILE_BANK_COLS * TILE_SIZE; // 128
pub const TILE_BANK_HEIGHT: usize = (TILE_DATA_TILES / TILE_BANK_COLS) * TILE_SIZE; // 192
/// One background map's picture.
pub const MAP_SIZE: usize = BG_MAP_WIDTH; // 256

const LCDC_BG_ON: u8 = 0x01;
const LCDC_OBJ_ON: u8 = 0x02;
const LCDC_OBJ_TALL: u8 = 0x04;
const LCDC_BG_MAP: u8 = 0x08;
const LCDC_TILES_8000: u8 = 0x10;
const LCDC_WINDOW_ON: u8 = 0x20;
const LCDC_WINDOW_MAP: u8 = 0x40;
const LCDC_LCD_ON: u8 = 0x80;

/// One sprite's OAM entry, as the viewer reads it.
struct ViewerSprite {
    y: u8,
    x: u8,
    tile: u8,
    /// CGB palette 0–7, or 0/1 for OBP0/OBP1.
    palette: u8,
    bank: u8,
    behind: bool,
    flip_h: bool,
    flip_v: bool,
}

impl GbPpuViewerSnapshot {
    fn sprite(&self, index: usize) -> ViewerSprite {
        let entry = &self.oam[index * OAM_ENTRY_SIZE..(index + 1) * OAM_ENTRY_SIZE];
        let attr = entry[3];
        let color = self.is_color_game();
        ViewerSprite {
            y: entry[0],
            x: entry[1],
            tile: entry[2],
            palette: if color { attr & 0x07 } else { (attr >> 4) & 1 },
            bank: if color { (attr >> 3) & 1 } else { 0 },
            behind: attr & 0x80 != 0,
            flip_h: attr & 0x20 != 0,
            flip_v: attr & 0x40 != 0,
        }
    }

    fn sprite_height(&self) -> usize {
        if self.lcdc & LCDC_OBJ_TALL != 0 {
            16
        } else {
            8
        }
    }

    fn lcd_on(&self) -> bool {
        self.lcdc & LCDC_LCD_ON != 0
    }

    /// On a plain game LCDC bit 0 blanks the background and the window; a Color game's
    /// background is always drawn.
    fn bg_on(&self) -> bool {
        self.lcd_on() && (self.is_color_game() || self.lcdc & LCDC_BG_ON != 0)
    }

    fn window_on(&self) -> bool {
        self.bg_on() && self.lcdc & LCDC_WINDOW_ON != 0
    }

    fn sprite_on_screen(&self, sprite: &ViewerSprite) -> bool {
        let height = self.sprite_height() as i32;
        self.lcd_on()
            && self.lcdc & LCDC_OBJ_ON != 0
            && sprite.x > 0
            && sprite.x < 168
            && i32::from(sprite.y) > 16 - height
            && sprite.y < 160
    }
}

/// The 8-bit colour of an RGB555 word, scaled as the desktop's palette text does.
fn rgb555_to_rgb(word: u16) -> (u8, u8, u8) {
    let scale = |v: u16| {
        let v = (v & 0x1F) as u8;
        v * 8 + v / 4
    };
    (scale(word), scale(word >> 5), scale(word >> 10))
}

fn palette_word(ram: &[u8; PALETTE_RAM_SIZE], palette: usize, colour: usize) -> u16 {
    let at = (palette * 4 + colour) * 2;
    u16::from_le_bytes([ram[at], ram[at + 1]])
}

fn cgb_colours(ram: &[u8; PALETTE_RAM_SIZE], palette: usize) -> [(u8, u8, u8); 4] {
    std::array::from_fn(|colour| rgb555_to_rgb(palette_word(ram, palette & 7, colour)))
}

/// The four greys a plain game's palette register maps colours 0–3 to.
fn grey_shades(register: u8) -> [(u8, u8, u8); 4] {
    std::array::from_fn(|colour| DMG_PALETTE[usize::from((register >> (colour * 2)) & 0x03)])
}

/// The palette the Tiles arrows name by `index`: 0–7 BG and 8–15 sprites on a Color game,
/// 0 BGP, 1 OBP0 and 2 OBP1 on a plain game. Out of range is the first.
fn viewer_palette(snap: &GbPpuViewerSnapshot, index: usize) -> [(u8, u8, u8); 4] {
    if snap.is_color_game() {
        match index {
            8..=15 => cgb_colours(&snap.obj_palette_ram, index - 8),
            0..=7 => cgb_colours(&snap.bg_palette_ram, index),
            _ => cgb_colours(&snap.bg_palette_ram, 0),
        }
    } else {
        grey_shades(match index {
            1 => snap.obp0,
            2 => snap.obp1,
            _ => snap.bgp,
        })
    }
}

/// Write one 8×8 tile row by row into `pixels`, flipped as asked; with `transparent`, colour 0
/// is left clear.
#[allow(clippy::too_many_arguments)]
fn draw_tile(
    tile_data: &[u8],
    palette: &[(u8, u8, u8); 4],
    pixels: &mut [u8],
    (px, py): (usize, usize),
    stride: usize,
    flip_h: bool,
    flip_v: bool,
    transparent: bool,
) {
    for row in 0..TILE_SIZE {
        let src_row = if flip_v { TILE_SIZE - 1 - row } else { row };
        let lo = tile_data[src_row * 2];
        let hi = tile_data[src_row * 2 + 1];
        for col in 0..TILE_SIZE {
            let bit = if flip_h { col } else { 7 - col };
            let colour = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
            if transparent && colour == 0 {
                continue;
            }
            let (r, g, b) = palette[usize::from(colour)];
            let at = ((py + row) * stride + px + col) * 4;
            pixels[at..at + 4].copy_from_slice(&[r, g, b, 0xFF]);
        }
    }
}

fn bank_data(snap: &GbPpuViewerSnapshot, bank: usize) -> &[u8; VRAM_SIZE] {
    if bank == 1 && snap.is_color_game() {
        &snap.vram_bank1
    } else {
        &snap.vram
    }
}

/// The 384 tiles of one VRAM bank (8000–97FF) in the palette the Tiles arrows name, 16 tiles
/// wide: `TILE_BANK_WIDTH` × `TILE_BANK_HEIGHT` RGBA. A plain game has bank 0 only.
pub fn render_tile_bank_rgba(snap: &GbPpuViewerSnapshot, bank: usize, palette: usize) -> Vec<u8> {
    let colours = viewer_palette(snap, palette);
    let data = bank_data(snap, bank);
    let mut pixels = vec![0u8; TILE_BANK_WIDTH * TILE_BANK_HEIGHT * 4];
    for tile in 0..TILE_DATA_TILES {
        let at = tile * BYTES_PER_TILE;
        let origin = (
            (tile % TILE_BANK_COLS) * TILE_SIZE,
            (tile / TILE_BANK_COLS) * TILE_SIZE,
        );
        draw_tile(
            &data[at..at + BYTES_PER_TILE],
            &colours,
            &mut pixels,
            origin,
            TILE_BANK_WIDTH,
            false,
            false,
            false,
        );
    }
    pixels
}

/// Background map `map` (0 = 9800, 1 = 9C00) as the game would draw it: `MAP_SIZE` square RGBA.
/// A Color game's entries take their palette, bank and flips from the attribute map in bank 1;
/// a plain game's are drawn in BGP's greys.
pub fn render_map_rgba(snap: &GbPpuViewerSnapshot, map: usize) -> Vec<u8> {
    let offset = if map == 1 {
        BG_MAP_1_OFFSET
    } else {
        BG_MAP_0_OFFSET
    };
    let color = snap.is_color_game();
    let unsigned = snap.lcdc & LCDC_TILES_8000 != 0;
    let mut pixels = vec![0u8; MAP_SIZE * MAP_SIZE * 4];
    for ty in 0..BG_MAP_TILE_ROWS {
        for tx in 0..BG_MAP_TILE_COLS {
            let entry = offset + ty * BG_MAP_TILE_COLS + tx;
            let index = snap.vram[entry];
            let tile_at = if unsigned {
                usize::from(index) * BYTES_PER_TILE
            } else {
                (0x1000 + isize::from(index as i8) * BYTES_PER_TILE as isize) as usize
            };
            let (colours, data, flip_h, flip_v) = if color {
                let attr = snap.vram_bank1[entry];
                (
                    cgb_colours(&snap.bg_palette_ram, usize::from(attr & 0x07)),
                    bank_data(snap, usize::from((attr >> 3) & 1)),
                    attr & 0x20 != 0,
                    attr & 0x40 != 0,
                )
            } else {
                (grey_shades(snap.bgp), &snap.vram, false, false)
            };
            draw_tile(
                &data[tile_at..tile_at + BYTES_PER_TILE],
                &colours,
                &mut pixels,
                (tx * TILE_SIZE, ty * TILE_SIZE),
                MAP_SIZE,
                flip_h,
                flip_v,
                false,
            );
        }
    }
    pixels
}

/// Sprite `index` (0–39) on its own, 8 wide and 8 or 16 high as LCDC asks, in its palette and
/// flipped as it is drawn; colour 0 is clear.
pub fn render_sprite_rgba(snap: &GbPpuViewerSnapshot, index: usize) -> Vec<u8> {
    let sprite = snap.sprite(index.min(OAM_ENTRIES - 1));
    let height = snap.sprite_height();
    let colours = if snap.is_color_game() {
        cgb_colours(&snap.obj_palette_ram, usize::from(sprite.palette))
    } else {
        grey_shades(if sprite.palette == 1 {
            snap.obp1
        } else {
            snap.obp0
        })
    };
    let data = bank_data(snap, usize::from(sprite.bank));
    let first = if height == 16 {
        sprite.tile & 0xFE
    } else {
        sprite.tile
    };
    let mut pixels = vec![0u8; TILE_SIZE * height * 4];
    for half in 0..height / TILE_SIZE {
        // An 8×16 sprite flipped vertically swaps its two tiles too.
        let tile = usize::from(first)
            + if sprite.flip_v {
                height / TILE_SIZE - 1 - half
            } else {
                half
            };
        let at = tile * BYTES_PER_TILE;
        draw_tile(
            &data[at..at + BYTES_PER_TILE],
            &colours,
            &mut pixels,
            (0, half * TILE_SIZE),
            TILE_SIZE,
            sprite.flip_h,
            sprite.flip_v,
            true,
        );
    }
    pixels
}

/// Everything the web viewer reads besides its pictures, as JSON: the layers and their maps,
/// the scroll and window registers, the 40 sprites and the palettes.
pub fn viewer_info_json(snap: &GbPpuViewerSnapshot) -> String {
    let palettes = |ram: &[u8; PALETTE_RAM_SIZE]| {
        (0..8)
            .map(|p| (0..4).map(|c| palette_word(ram, p, c)).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let sprites = (0..OAM_ENTRIES)
        .map(|i| {
            let s = snap.sprite(i);
            serde_json::json!({
                "y": s.y, "x": s.x, "tile": s.tile, "palette": s.palette, "bank": s.bank,
                "behind": s.behind, "flip_h": s.flip_h, "flip_v": s.flip_v,
                "on_screen": snap.sprite_on_screen(&s),
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "color": snap.is_color_game(),
        "lcd_on": snap.lcd_on(),
        "bg_on": snap.bg_on(),
        "window_on": snap.window_on(),
        "bg_map": u8::from(snap.lcdc & LCDC_BG_MAP != 0),
        "window_map": u8::from(snap.lcdc & LCDC_WINDOW_MAP != 0),
        "tiles_8000": snap.lcdc & LCDC_TILES_8000 != 0,
        "scx": snap.scx,
        "scy": snap.scy,
        "wx": snap.wx,
        "wy": snap.wy,
        "tall_sprites": snap.sprite_height() == 16,
        "sprites": sprites,
        "bg_palettes": palettes(&snap.bg_palette_ram),
        "obj_palettes": palettes(&snap.obj_palette_ram),
        "bgp": snap.bgp,
        "obp0": snap.obp0,
        "obp1": snap.obp1,
    })
    .to_string()
}

// ── Rendering Functions ────────────────────────────────────────────────────

/// Render all tiles from VRAM to an RGBA pixel buffer.
///
/// DMG mode: 512 tiles from bank 0, output size 256×128×4 (32×16 grid).
/// CGB mode: 1024 tiles from both banks, output size 512×128×4 (64×16 grid).
pub fn render_tiles_rgba(
    vram: &[u8; VRAM_SIZE],
    vram_bank1: &[u8; VRAM_SIZE],
    bgp: u8,
    _bg_palette_ram: &[u8; PALETTE_RAM_SIZE],
    cgb_mode: bool,
) -> Vec<u8> {
    let width = if cgb_mode {
        TILE_VIEWER_WIDTH_CGB
    } else {
        TILE_VIEWER_WIDTH_DMG
    };
    let tiles_per_row = if cgb_mode {
        TILES_PER_ROW_CGB
    } else {
        TILES_PER_ROW_DMG
    };

    let mut pixels = vec![0u8; width * TILE_VIEWER_HEIGHT * 4];

    // DMG grayscale palette from BGP register
    let dmg_palette = if cgb_mode {
        // CGB uses palette RAM, but we'll use a default grayscale for now
        DMG_PALETTE
    } else {
        [
            DMG_PALETTE[(bgp & 0x03) as usize],
            DMG_PALETTE[((bgp >> 2) & 0x03) as usize],
            DMG_PALETTE[((bgp >> 4) & 0x03) as usize],
            DMG_PALETTE[((bgp >> 6) & 0x03) as usize],
        ]
    };

    // Render bank 0 tiles
    for tile_idx in 0..TILES_PER_BANK {
        let tx = tile_idx % tiles_per_row;
        let ty = tile_idx / tiles_per_row;
        let tile_addr = tile_idx * BYTES_PER_TILE;

        render_tile_into(
            &vram[tile_addr..tile_addr + BYTES_PER_TILE],
            &dmg_palette,
            &mut pixels,
            (tx * TILE_SIZE, ty * TILE_SIZE),
            width,
        );
    }

    // Render bank 1 tiles (CGB only)
    if cgb_mode {
        for tile_idx in 0..TILES_PER_BANK {
            let tx = (tile_idx % TILES_PER_ROW_DMG) + TILES_PER_ROW_DMG; // Offset to right half
            let ty = tile_idx / TILES_PER_ROW_DMG;
            let tile_addr = tile_idx * BYTES_PER_TILE;

            render_tile_into(
                &vram_bank1[tile_addr..tile_addr + BYTES_PER_TILE],
                &dmg_palette,
                &mut pixels,
                (tx * TILE_SIZE, ty * TILE_SIZE),
                width,
            );
        }
    }

    pixels
}

/// Render both background maps to an RGBA pixel buffer.
///
/// Output size: 512×256×4 (two 256×256 maps side-by-side).
/// Left map: $9800, right map: $9C00.
pub fn render_bg_maps_rgba(
    vram: &[u8; VRAM_SIZE],
    _vram_bank1: &[u8; VRAM_SIZE],
    lcdc: u8,
    bgp: u8,
    _bg_palette_ram: &[u8; PALETTE_RAM_SIZE],
    cgb_mode: bool,
) -> Vec<u8> {
    let mut pixels = vec![0u8; BG_MAP_VIEWER_WIDTH * BG_MAP_VIEWER_HEIGHT * 4];

    // DMG grayscale palette from BGP register
    let dmg_palette = if cgb_mode {
        DMG_PALETTE
    } else {
        [
            DMG_PALETTE[(bgp & 0x03) as usize],
            DMG_PALETTE[((bgp >> 2) & 0x03) as usize],
            DMG_PALETTE[((bgp >> 4) & 0x03) as usize],
            DMG_PALETTE[((bgp >> 6) & 0x03) as usize],
        ]
    };

    // LCDC bit 4: BG tile data select (0=$8800-97FF signed, 1=$8000-8FFF unsigned)
    let tile_data_unsigned = (lcdc & 0x10) != 0;

    // Render both maps
    for map_idx in 0..2 {
        let map_offset = if map_idx == 0 {
            BG_MAP_0_OFFSET
        } else {
            BG_MAP_1_OFFSET
        };
        let map_x_offset = map_idx * BG_MAP_WIDTH;

        for ty in 0..BG_MAP_TILE_ROWS {
            for tx in 0..BG_MAP_TILE_COLS {
                let tile_map_idx = vram[map_offset + ty * BG_MAP_TILE_COLS + tx];

                // Calculate tile address based on addressing mode
                let tile_addr = if tile_data_unsigned {
                    // Unsigned mode: $8000 + tile_idx * 16
                    (tile_map_idx as usize) * BYTES_PER_TILE
                } else {
                    // Signed mode: $9000 + (tile_idx as i8) * 16
                    let offset = (tile_map_idx as i8 as isize) * BYTES_PER_TILE as isize;
                    (0x1000isize + offset) as usize
                };

                render_tile_into(
                    &vram[tile_addr..tile_addr + BYTES_PER_TILE],
                    &dmg_palette,
                    &mut pixels,
                    (map_x_offset + tx * TILE_SIZE, ty * TILE_SIZE),
                    BG_MAP_VIEWER_WIDTH,
                );
            }
        }
    }

    pixels
}

/// Format OAM entries as human-readable text.
///
/// Returns a vector of strings, one per sprite (40 total).
/// Format: "# Y X tile attr [pal]" where pal is only shown in CGB mode.
pub fn format_oam_entries(oam: &[u8; OAM_SIZE], cgb_mode: bool) -> Vec<String> {
    let mut entries = Vec::with_capacity(OAM_ENTRIES);

    for i in 0..OAM_ENTRIES {
        let offset = i * OAM_ENTRY_SIZE;
        let y = oam[offset];
        let x = oam[offset + 1];
        let tile = oam[offset + 2];
        let attr = oam[offset + 3];

        let entry = if cgb_mode {
            let pal = attr & 0x07; // CGB palette number is bits 0-2
            format!(
                "{} Y={} X={} tile={:02X} attr={:02X} pal={}",
                i, y, x, tile, attr, pal
            )
        } else {
            format!("{} Y={} X={} tile={:02X} attr={:02X}", i, y, x, tile, attr)
        };

        entries.push(entry);
    }

    entries
}

/// Format palette information as human-readable text.
///
/// DMG mode: Returns BGP, OBP0, OBP1 register values.
/// CGB mode: Returns RGB values for all 8 BG and 8 OBJ palettes.
pub fn format_palette_info(
    bgp: u8,
    obp0: u8,
    obp1: u8,
    bg_palette_ram: &[u8; PALETTE_RAM_SIZE],
    obj_palette_ram: &[u8; PALETTE_RAM_SIZE],
    cgb_mode: bool,
) -> Vec<String> {
    let mut info = Vec::new();

    if cgb_mode {
        // CGB mode: show RGB values for all palettes
        info.push("BG Palettes:".to_string());
        for pal_idx in 0..8 {
            let mut colors = Vec::new();
            for color_idx in 0..4 {
                let offset = (pal_idx * 4 + color_idx) * 2;
                let lo = bg_palette_ram[offset];
                let hi = bg_palette_ram[offset + 1];
                let rgb555 = (hi as u16) << 8 | lo as u16;

                // Convert 5-bit to 8-bit (0-31 → 0-255): val * 8 + val / 4
                let r = {
                    let val = (rgb555 & 0x001F) as u8;
                    val * 8 + val / 4
                };
                let g = {
                    let val = ((rgb555 & 0x03E0) >> 5) as u8;
                    val * 8 + val / 4
                };
                let b = {
                    let val = ((rgb555 & 0x7C00) >> 10) as u8;
                    val * 8 + val / 4
                };

                colors.push(format!("({},{},{})", r, g, b));
            }
            info.push(format!("  Pal{}: {}", pal_idx, colors.join(" ")));
        }

        info.push("OBJ Palettes:".to_string());
        for pal_idx in 0..8 {
            let mut colors = Vec::new();
            for color_idx in 0..4 {
                let offset = (pal_idx * 4 + color_idx) * 2;
                let lo = obj_palette_ram[offset];
                let hi = obj_palette_ram[offset + 1];
                let rgb555 = (hi as u16) << 8 | lo as u16;

                // Convert 5-bit to 8-bit (0-31 → 0-255): val * 8 + val / 4
                let r = {
                    let val = (rgb555 & 0x001F) as u8;
                    val * 8 + val / 4
                };
                let g = {
                    let val = ((rgb555 & 0x03E0) >> 5) as u8;
                    val * 8 + val / 4
                };
                let b = {
                    let val = ((rgb555 & 0x7C00) >> 10) as u8;
                    val * 8 + val / 4
                };

                colors.push(format!("({},{},{})", r, g, b));
            }
            info.push(format!("  Pal{}: {}", pal_idx, colors.join(" ")));
        }
    } else {
        // DMG mode: show register values
        info.push(format!("BGP:  ${:02X}", bgp));
        info.push(format!("OBP0: ${:02X}", obp0));
        info.push(format!("OBP1: ${:02X}", obp1));
    }

    info
}

/// Render a single 8×8 tile into the pixel buffer.
///
/// Helper function used by tile and BG map renderers.
fn render_tile_into(
    tile_data: &[u8],
    palette: &[(u8, u8, u8)],
    pixels: &mut [u8],
    position: (usize, usize),
    stride: usize,
) {
    let (px, py) = position;

    for row in 0..TILE_SIZE {
        let lo = tile_data[row * 2];
        let hi = tile_data[row * 2 + 1];

        for col in 0..TILE_SIZE {
            let lo_bit = (lo >> (7 - col)) & 1;
            let hi_bit = (hi >> (7 - col)) & 1;
            let color_idx = (hi_bit << 1) | lo_bit;

            let (r, g, b) = palette[color_idx as usize];

            let offset = ((py + row) * stride + (px + col)) * 4;
            pixels[offset] = r;
            pixels[offset + 1] = g;
            pixels[offset + 2] = b;
            pixels[offset + 3] = 255;
        }
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── Tile Rendering Tests ───────────────────────────────────────────────

    #[test]
    fn test_render_tiles_rgba_dmg_has_correct_dimensions() {
        let vram = [0u8; VRAM_SIZE];
        let vram_bank1 = [0u8; VRAM_SIZE];
        let bgp = 0xE4; // Standard grayscale palette
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let pixels = render_tiles_rgba(&vram, &vram_bank1, bgp, &bg_palette_ram, false);

        // DMG: 256×128×4 = 131,072 bytes
        assert_eq!(pixels.len(), TILE_VIEWER_WIDTH_DMG * TILE_VIEWER_HEIGHT * 4);
    }

    #[test]
    fn test_render_tiles_rgba_cgb_has_correct_dimensions() {
        let vram = [0u8; VRAM_SIZE];
        let vram_bank1 = [0u8; VRAM_SIZE];
        let bgp = 0xE4;
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let pixels = render_tiles_rgba(&vram, &vram_bank1, bgp, &bg_palette_ram, true);

        // CGB: 512×128×4 = 262,144 bytes
        assert_eq!(pixels.len(), TILE_VIEWER_WIDTH_CGB * TILE_VIEWER_HEIGHT * 4);
    }

    #[test]
    fn test_render_tiles_rgba_dmg_grayscale_colors() {
        // Create a tile with all four grayscale shades
        let mut vram = [0u8; VRAM_SIZE];
        // Tile 0: first row has pixels with colors 3,1,0,0...
        // GB format: lo byte, hi byte for each row
        vram[0] = 0b11000000; // lo bits: pixel 0=1, pixel 1=1, rest=0
        vram[1] = 0b10000000; // hi bits: pixel 0=1, pixel 1=0, rest=0
        // → pixel 0: hi=1,lo=1 → color 3
        // → pixel 1: hi=0,lo=1 → color 1

        let vram_bank1 = [0u8; VRAM_SIZE];
        let bgp = 0xE4; // 11 10 01 00 = color 3→black, 2→dark_gray, 1→light_gray, 0→white
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let pixels = render_tiles_rgba(&vram, &vram_bank1, bgp, &bg_palette_ram, false);

        // Check first pixel (0,0) should be color 3 (black)
        assert_eq!(pixels[0], 0x00, "Pixel (0,0) R should be black");
        assert_eq!(pixels[1], 0x00, "Pixel (0,0) G should be black");
        assert_eq!(pixels[2], 0x00, "Pixel (0,0) B should be black");
        assert_eq!(pixels[3], 255, "Alpha should be 255");
    }

    // ── BG Map Rendering Tests ─────────────────────────────────────────────

    #[test]
    fn test_render_bg_maps_rgba_has_correct_dimensions() {
        let vram = [0u8; VRAM_SIZE];
        let vram_bank1 = [0u8; VRAM_SIZE];
        let lcdc = 0x91;
        let bgp = 0xE4;
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let pixels = render_bg_maps_rgba(&vram, &vram_bank1, lcdc, bgp, &bg_palette_ram, false);

        // 512×256×4 = 524,288 bytes
        assert_eq!(pixels.len(), BG_MAP_VIEWER_WIDTH * BG_MAP_VIEWER_HEIGHT * 4);
    }

    #[test]
    fn test_render_bg_maps_renders_tile_from_map() {
        // Set up tile 1 with all white pixels
        let mut vram = [0u8; VRAM_SIZE];
        // Tile 1 at offset 16: all pixels color 0 (white)
        for i in 0..16 {
            vram[16 + i] = 0x00;
        }

        // Set BG map 0 first entry to tile 1
        vram[BG_MAP_0_OFFSET] = 1;

        let vram_bank1 = [0u8; VRAM_SIZE];
        let lcdc = 0x91; // BG tile data at $8000, BG map at $9800
        let bgp = 0xE4;
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let pixels = render_bg_maps_rgba(&vram, &vram_bank1, lcdc, bgp, &bg_palette_ram, false);

        // First pixel of first map should be white (color 0)
        assert_eq!(pixels[0], 0xFF, "Should be white");
        assert_eq!(pixels[1], 0xFF, "Should be white");
        assert_eq!(pixels[2], 0xFF, "Should be white");
        assert_eq!(pixels[3], 255, "Alpha should be 255");
    }

    // ── OAM Formatting Tests ───────────────────────────────────────────────

    #[test]
    fn test_format_oam_entries_returns_40_entries() {
        let oam = [0u8; OAM_SIZE];
        let entries = format_oam_entries(&oam, false);
        assert_eq!(entries.len(), 40, "Should return 40 OAM entries");
    }

    #[test]
    fn test_format_oam_entries_dmg_format() {
        let mut oam = [0u8; OAM_SIZE];
        // Sprite 0: Y=16, X=8, tile=5, attr=0x00
        oam[0] = 16;
        oam[1] = 8;
        oam[2] = 5;
        oam[3] = 0x00;

        let entries = format_oam_entries(&oam, false);

        // Format should be: "0 Y=16 X=8 tile=05 attr=00"
        assert!(entries[0].contains("16"), "Should contain Y value");
        assert!(entries[0].contains("8"), "Should contain X value");
        assert!(
            entries[0].contains("5") || entries[0].contains("05"),
            "Should contain tile"
        );
    }

    // ── Palette Formatting Tests ───────────────────────────────────────────

    #[test]
    fn test_format_palette_info_dmg_includes_registers() {
        let bgp = 0xE4;
        let obp0 = 0xE0;
        let obp1 = 0xE1;
        let bg_palette_ram = [0u8; PALETTE_RAM_SIZE];
        let obj_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let info = format_palette_info(bgp, obp0, obp1, &bg_palette_ram, &obj_palette_ram, false);

        assert!(!info.is_empty(), "Should return palette info");
        let text = info.join("\n");
        assert!(
            text.contains("BGP") || text.contains("E4"),
            "Should contain BGP info"
        );
    }

    #[test]
    fn test_format_palette_info_cgb_includes_rgb() {
        // CGB palette: first color of palette 0 is white (0x7FFF = 31,31,31)
        let mut bg_palette_ram = [0u8; PALETTE_RAM_SIZE];
        bg_palette_ram[0] = 0xFF;
        bg_palette_ram[1] = 0x7F;

        let bgp = 0xE4;
        let obp0 = 0xE0;
        let obp1 = 0xE1;
        let obj_palette_ram = [0u8; PALETTE_RAM_SIZE];

        let info = format_palette_info(bgp, obp0, obp1, &bg_palette_ram, &obj_palette_ram, true);

        assert!(!info.is_empty(), "Should return palette info");
        let text = info.join("\n");
        // Should contain RGB values (255,255,255 for 31,31,31 with improved conversion)
        assert!(
            text.contains("255") || text.contains("RGB"),
            "Should contain RGB values"
        );
    }

    // ── Snapshot Tests ─────────────────────────────────────────────────────

    // Note: Snapshot tests will be added in GREEN phase when from_gb is implemented
}

#[cfg(test)]
mod web_viewer_tests {
    use super::*;
    use serde_json::Value;

    /// A Game Boy with the LCD, background and sprites on, maps at 9800, tiles at 8000.
    fn blank(color: bool) -> GbPpuViewerSnapshot {
        GbPpuViewerSnapshot {
            vram: [0; VRAM_SIZE],
            vram_bank1: [0; VRAM_SIZE],
            oam: [0; OAM_SIZE],
            bg_palette_ram: [0; PALETTE_RAM_SIZE],
            obj_palette_ram: [0; PALETTE_RAM_SIZE],
            lcdc: 0x93,
            scx: 0,
            scy: 0,
            wx: 0,
            wy: 0,
            bgp: 0xE4,
            obp0: 0xE4,
            obp1: 0xE4,
            cgb_mode: color,
            dmg_compat: false,
        }
    }

    fn info(snap: &GbPpuViewerSnapshot) -> Value {
        serde_json::from_str(&viewer_info_json(snap)).unwrap()
    }

    #[test]
    fn a_color_game_is_color_but_a_plain_game_on_the_color_is_plain() {
        assert!(blank(true).is_color_game());
        assert!(!blank(false).is_color_game());
        let mut compat = blank(true);
        compat.dmg_compat = true;
        assert!(!compat.is_color_game());
        assert_eq!(info(&compat)["color"], false);
    }

    #[test]
    fn the_info_names_each_layer_its_map_and_whether_it_is_on() {
        let mut snap = blank(false);
        // LCD on, window map 9C00, window on, tiles 8800, bg map 9800, bg on.
        snap.lcdc = 0x80 | 0x40 | 0x20 | 0x01;
        snap.scx = 48;
        snap.wx = 7;
        snap.wy = 104;
        let i = info(&snap);
        assert_eq!(i["lcd_on"], true);
        assert_eq!(i["bg_on"], true);
        assert_eq!(i["window_on"], true);
        assert_eq!(i["bg_map"], 0);
        assert_eq!(i["window_map"], 1);
        assert_eq!(i["tiles_8000"], false);
        assert_eq!(i["scx"], 48);
        assert_eq!(i["wx"], 7);
        assert_eq!(i["wy"], 104);
        assert_eq!(i["tall_sprites"], false);
    }

    #[test]
    fn a_plain_game_with_the_background_off_has_its_window_off_too() {
        let mut snap = blank(false);
        snap.lcdc = 0x80 | 0x20;
        let i = info(&snap);
        assert_eq!(i["bg_on"], false);
        assert_eq!(i["window_on"], false);
    }

    #[test]
    fn a_color_game_cannot_turn_its_background_off() {
        let mut snap = blank(true);
        snap.lcdc = 0x80 | 0x20;
        let i = info(&snap);
        assert_eq!(i["bg_on"], true);
        assert_eq!(i["window_on"], true);
    }

    #[test]
    fn with_the_lcd_off_nothing_is_on_screen() {
        let mut snap = blank(false);
        snap.lcdc = 0x7F;
        snap.oam[0..4].copy_from_slice(&[80, 80, 0, 0]);
        let i = info(&snap);
        assert_eq!(i["lcd_on"], false);
        assert_eq!(i["bg_on"], false);
        assert_eq!(i["window_on"], false);
        assert_eq!(i["sprites"][0]["on_screen"], false);
    }

    #[test]
    fn a_sprite_is_on_screen_when_any_of_it_is_inside_the_picture() {
        let mut snap = blank(false);
        let place = |snap: &mut GbPpuViewerSnapshot, n: usize, y: u8, x: u8| {
            snap.oam[n * 4] = y;
            snap.oam[n * 4 + 1] = x;
        };
        place(&mut snap, 0, 9, 1); // bottom row of an 8×8 sprite at the top left corner
        place(&mut snap, 1, 8, 80); // just above the top
        place(&mut snap, 2, 159, 167); // top row, at the bottom right corner
        place(&mut snap, 3, 160, 80); // just below
        place(&mut snap, 4, 80, 0); // just left
        place(&mut snap, 5, 80, 168); // just right
        let on = |i: &Value, n: usize| i["sprites"][n]["on_screen"].as_bool().unwrap();
        let i = info(&snap);
        assert!(on(&i, 0));
        assert!(!on(&i, 1));
        assert!(on(&i, 2));
        assert!(!on(&i, 3));
        assert!(!on(&i, 4));
        assert!(!on(&i, 5));
        // An 8×16 sprite at Y=8 reaches the top row.
        snap.lcdc |= 0x04;
        let i = info(&snap);
        assert_eq!(i["tall_sprites"], true);
        assert!(on(&i, 1));
        // Sprites switched off: none on screen.
        snap.lcdc &= !0x02;
        assert!(!on(&info(&snap), 0));
    }

    #[test]
    fn a_sprite_reads_its_attributes_as_its_console_does() {
        let mut snap = blank(true);
        snap.oam[12..16].copy_from_slice(&[96, 88, 0x2C, 0x80 | 0x20 | 0x08 | 0x03]);
        let s = &info(&snap)["sprites"][3];
        assert_eq!(s["y"], 96);
        assert_eq!(s["x"], 88);
        assert_eq!(s["tile"], 0x2C);
        assert_eq!(s["palette"], 3);
        assert_eq!(s["bank"], 1);
        assert_eq!(s["behind"], true);
        assert_eq!(s["flip_h"], true);
        assert_eq!(s["flip_v"], false);

        let mut plain = blank(false);
        plain.oam[0..4].copy_from_slice(&[16, 8, 1, 0x10 | 0x40]);
        let s = &info(&plain)["sprites"][0];
        assert_eq!(s["palette"], 1, "OBP1");
        assert_eq!(s["bank"], 0);
        assert_eq!(s["flip_v"], true);
        assert_eq!(info(&plain)["sprites"].as_array().unwrap().len(), 40);
    }

    #[test]
    fn the_info_carries_the_raw_palettes() {
        let mut snap = blank(true);
        // Background palette 2, colour 2 = 1A05.
        let at = (2 * 4 + 2) * 2;
        snap.bg_palette_ram[at] = 0x05;
        snap.bg_palette_ram[at + 1] = 0x1A;
        snap.obj_palette_ram[0] = 0xFF;
        snap.obj_palette_ram[1] = 0x7F;
        snap.bgp = 0xE4;
        snap.obp1 = 0x1B;
        let i = info(&snap);
        assert_eq!(i["bg_palettes"][2][2], 0x1A05);
        assert_eq!(i["obj_palettes"][0][0], 0x7FFF);
        assert_eq!(i["bgp"], 0xE4);
        assert_eq!(i["obp1"], 0x1B);
    }
    fn pixel(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * width + x) * 4;
        pixels[at..at + 4].try_into().unwrap()
    }

    /// Tile `tile` of `bank` with its first row's pixels 0–3 in colours 3, 2, 1, 0.
    fn mark_tile(bank: &mut [u8; VRAM_SIZE], tile: usize) {
        bank[tile * 16] = 0b1010_0000;
        bank[tile * 16 + 1] = 0b1100_0000;
    }

    #[test]
    fn a_tile_bank_is_384_tiles_sixteen_wide() {
        let pixels = render_tile_bank_rgba(&blank(false), 0, 0);
        assert_eq!(pixels.len(), 128 * 192 * 4);
    }

    #[test]
    fn a_plain_games_tiles_are_drawn_in_the_greys_of_the_chosen_register() {
        let mut snap = blank(false);
        mark_tile(&mut snap.vram, 0x1A);
        snap.obp1 = 0x1B; // colours 0..3 -> shades 3, 2, 1, 0
        let pixels = render_tile_bank_rgba(&snap, 0, 2);
        let (x, y) = (10 * 8, 8); // tile 1A: column 10 of row 1
        assert_eq!(
            pixel(&pixels, 128, x, y),
            [0xFF, 0xFF, 0xFF, 0xFF],
            "colour 3 is shade 0"
        );
        assert_eq!(
            pixel(&pixels, 128, x + 3, y),
            [0, 0, 0, 0xFF],
            "colour 0 is shade 3"
        );
    }

    #[test]
    fn a_color_games_tiles_are_drawn_in_the_chosen_palette_and_bank() {
        let mut snap = blank(true);
        mark_tile(&mut snap.vram_bank1, 0);
        // Sprites 2 (index 10), colour 3 = pure red 001F.
        let at = (2 * 4 + 3) * 2;
        snap.obj_palette_ram[at] = 0x1F;
        let pixels = render_tile_bank_rgba(&snap, 1, 10);
        assert_eq!(pixel(&pixels, 128, 0, 0), [0xFF, 0, 0, 0xFF]);
        // Bank 0's tile 0 is blank: colour 0, black in an empty palette.
        assert_eq!(
            pixel(&render_tile_bank_rgba(&snap, 0, 10), 128, 0, 0),
            [0, 0, 0, 0xFF]
        );
    }

    #[test]
    fn a_map_with_tiles_at_8800_reads_its_entries_as_signed() {
        let mut snap = blank(false);
        snap.lcdc &= !0x10;
        // Entry 0 of 9C00 is tile 0x80 = -128, at 8800.
        snap.vram[BG_MAP_1_OFFSET] = 0x80;
        snap.vram[0x0800] = 0xFF;
        snap.vram[0x0801] = 0xFF;
        let pixels = render_map_rgba(&snap, 1);
        assert_eq!(pixels.len(), 256 * 256 * 4);
        assert_eq!(
            pixel(&pixels, 256, 0, 0),
            [0, 0, 0, 0xFF],
            "colour 3 in BGP E4 is black"
        );
        assert_eq!(
            pixel(&render_map_rgba(&snap, 0), 256, 0, 0)[0],
            0xFF,
            "9800 is untouched"
        );
    }

    #[test]
    fn a_color_games_map_takes_palette_bank_and_flips_from_its_attributes() {
        let mut snap = blank(true);
        mark_tile(&mut snap.vram_bank1, 0);
        // Map 9800 entry 0: tile 0, bank 1, palette 5, flipped H and V.
        snap.vram_bank1[BG_MAP_0_OFFSET] = 0x08 | 0x05 | 0x20 | 0x40;
        let at = (5 * 4 + 3) * 2;
        snap.bg_palette_ram[at] = 0x00;
        snap.bg_palette_ram[at + 1] = 0x7C; // colour 3 = pure blue
        let pixels = render_map_rgba(&snap, 0);
        assert_eq!(
            pixel(&pixels, 256, 7, 7),
            [0, 0, 0xFF, 0xFF],
            "the first pixel lands bottom right"
        );
        assert_eq!(pixel(&pixels, 256, 0, 0), [0, 0, 0, 0xFF]);
    }

    #[test]
    fn a_sprite_is_drawn_alone_flipped_with_colour_0_clear() {
        let mut snap = blank(false);
        mark_tile(&mut snap.vram, 4);
        snap.oam[0..4].copy_from_slice(&[16, 8, 4, 0x20]);
        let pixels = render_sprite_rgba(&snap, 0);
        assert_eq!(pixels.len(), 8 * 8 * 4);
        assert_eq!(
            pixel(&pixels, 8, 7, 0),
            [0, 0, 0, 0xFF],
            "colour 3, flipped to the right"
        );
        assert_eq!(pixel(&pixels, 8, 4, 0)[3], 0, "colour 0 is clear");
    }

    #[test]
    fn a_tall_sprite_is_two_tiles_from_an_even_one() {
        let mut snap = blank(false);
        snap.lcdc |= 0x04;
        mark_tile(&mut snap.vram, 5);
        snap.oam[0..4].copy_from_slice(&[16, 8, 5, 0]);
        let pixels = render_sprite_rgba(&snap, 0);
        assert_eq!(pixels.len(), 8 * 16 * 4);
        assert_eq!(
            pixel(&pixels, 8, 0, 8),
            [0, 0, 0, 0xFF],
            "tile 5 is the lower half"
        );
        // Flipped vertically, tile 5 becomes the upper half, its first row at row 7.
        snap.oam[3] = 0x40;
        let flipped = render_sprite_rgba(&snap, 0);
        assert_eq!(pixel(&flipped, 8, 0, 7), [0, 0, 0, 0xFF]);
    }
    #[test]
    fn a_color_sprite_is_drawn_from_its_bank_in_its_palette() {
        let mut snap = blank(true);
        mark_tile(&mut snap.vram_bank1, 4);
        // Bank 1, palette 6.
        snap.oam[0..4].copy_from_slice(&[16, 8, 4, 0x08 | 0x06]);
        let at = (6 * 4 + 3) * 2;
        snap.obj_palette_ram[at] = 0xE0;
        snap.obj_palette_ram[at + 1] = 0x03; // colour 3 = pure green
        assert_eq!(
            pixel(&render_sprite_rgba(&snap, 0), 8, 0, 0),
            [0, 0xFF, 0, 0xFF]
        );
    }

    #[test]
    fn a_plain_sprite_with_attribute_bit_4_is_drawn_in_obp1() {
        let mut snap = blank(false);
        mark_tile(&mut snap.vram, 4);
        snap.obp0 = 0xE4; // colour 3 -> black
        snap.obp1 = 0x1B; // colour 3 -> white
        snap.oam[0..4].copy_from_slice(&[16, 8, 4, 0x10]);
        assert_eq!(
            pixel(&render_sprite_rgba(&snap, 0), 8, 0, 0),
            [0xFF, 0xFF, 0xFF, 0xFF]
        );
        snap.oam[3] = 0x00;
        assert_eq!(
            pixel(&render_sprite_rgba(&snap, 0), 8, 0, 0),
            [0, 0, 0, 0xFF]
        );
    }
}
