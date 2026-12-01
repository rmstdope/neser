//! The SNES PPU Viewer's model: the PPU's video state as copied by
//! [`crate::snes::ppu::viewer`], the choices the viewer remembers, the
//! pictures drawn from them and every string the window shows. No egui here;
//! the window is [`super::ppu_viewer_ui`].
//!
//! Decoding follows fullsnes: "SNES PPU Video Memory (VRAM)" (BG map entries,
//! 2/4/8bpp tiles, the Mode 7 interleave), "SNES PPU BG Control", "SNES PPU
//! Rotation/Scaling", "SNES PPU Sprites (OBJs)", "SNES PPU Color-Math" and
//! "SNES PPU Window".

pub use crate::gba::debugging::ppu_viewer::RgbaImage;
pub use crate::snes::ppu::viewer::PpuVideoState as SnesPpuViewerSnapshot;

use crate::snes::console::Snes;

/// Copy the game's video state now, or `None` with no game loaded. The
/// screens are composed only when `with_screens` (the Screen tab is shown).
pub fn capture(snes: &Snes, with_screens: bool) -> Option<SnesPpuViewerSnapshot> {
    snes.ppu_video_state(with_screens)
}

impl SnesPpuViewerSnapshot {
    /// The video memory word at `word` (wrapping at 32K words).
    pub fn vram_word(&self, word: usize) -> u16 {
        let i = (word & 0x7FFF) * 2;
        u16::from_le_bytes([self.vram[i], self.vram[i + 1]])
    }

    /// Colour memory entry `index`, BGR555.
    pub fn cgram_word(&self, index: usize) -> u16 {
        let i = (index & 0xFF) * 2;
        u16::from_le_bytes([self.cgram[i], self.cgram[i + 1]]) & 0x7FFF
    }
}

/// A BGR555 colour as opaque RGBA at full brightness.
pub fn colour_rgba(bgr555: u16) -> [u8; 4] {
    colour_rgba_at(bgr555, 15)
}

/// A BGR555 colour as opaque RGBA at master brightness `n` (0–15), scaled
/// as the console does: each 5-bit channel first, then expanded.
pub fn colour_rgba_at(bgr555: u16, brightness: u8) -> [u8; 4] {
    let n = u32::from(brightness.min(15));
    let channel = |shift: u16| {
        let c5 = (u32::from(bgr555 >> shift) & 0x1F) * n / 15;
        ((c5 << 3) | (c5 >> 2)) as u8
    };
    [channel(0), channel(5), channel(10), 255]
}

/// Colour memory entry 0: what shows through a transparent pixel.
fn backdrop(snap: &SnesPpuViewerSnapshot) -> [u8; 4] {
    colour_rgba(snap.cgram_word(0))
}

// ---------------------------------------------------------------------------
// The viewer's choices.

/// The viewer's tabs, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Tiles,
    Backgrounds,
    Sprites,
    Palettes,
    Screen,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Tiles,
        Tab::Backgrounds,
        Tab::Sprites,
        Tab::Palettes,
        Tab::Screen,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Tiles => "Tiles",
            Tab::Backgrounds => "Backgrounds",
            Tab::Sprites => "Sprites",
            Tab::Palettes => "Palettes",
            Tab::Screen => "Screen",
        }
    }
}

/// How the Tiles tab reads video memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TileFormat {
    /// 2 bits a pixel.
    Four,
    /// 4 bits a pixel.
    #[default]
    Sixteen,
    /// 8 bits a pixel.
    TwoFiftySix,
    /// Mode 7's characters: one pixel in the high byte of each word.
    Mode7,
}

impl TileFormat {
    pub const ALL: [TileFormat; 4] = [
        TileFormat::Four,
        TileFormat::Sixteen,
        TileFormat::TwoFiftySix,
        TileFormat::Mode7,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TileFormat::Four => "4",
            TileFormat::Sixteen => "16",
            TileFormat::TwoFiftySix => "256",
            TileFormat::Mode7 => "Mode 7",
        }
    }

    /// The palettes the stepper walks, or 0 where it is greyed out.
    pub fn palette_choices(self) -> u8 {
        match self {
            TileFormat::Four => 32,
            TileFormat::Sixteen => 16,
            TileFormat::TwoFiftySix | TileFormat::Mode7 => 0,
        }
    }

    /// Video memory words one tile takes.
    fn words(self) -> usize {
        match self {
            TileFormat::Four => 8,
            TileFormat::Sixteen => 16,
            TileFormat::TwoFiftySix => 32,
            TileFormat::Mode7 => 64,
        }
    }

    /// Tiles the picture shows: all of video memory, or Mode 7's 256.
    fn count(self) -> usize {
        match self {
            TileFormat::Mode7 => 256,
            _ => 0x8000 / self.words(),
        }
    }
}

/// What the viewer remembers while the app runs: whether it is open, and
/// every choice made in it. Nothing is saved to disk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SnesPpuViewerState {
    visible: bool,
    pub tab: Tab,
    /// The Tiles tab's colour format.
    pub format: TileFormat,
    /// The four-colour palette, 0–31.
    pub palette_4: u8,
    /// The sixteen-colour palette: 0–7 backgrounds, 8–15 sprites.
    pub palette_16: u8,
    /// The layer chosen on the Backgrounds tab, 0–3 (BG1–BG4).
    pub layer: usize,
    /// The sprite picked on the Sprites tab, 0–127.
    pub picked_sprite: usize,
}

impl SnesPpuViewerState {
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The PPU Viewer button: open it, or close it.
    pub fn toggle(&mut self) {
        self.visible = !self.visible;
    }

    /// Whether the Screen tab is on show, so the screens must be composed.
    pub fn wants_screens(&self) -> bool {
        self.visible && self.tab == Tab::Screen
    }

    /// The palette the chosen format uses (0 where it has none).
    pub fn palette(&self) -> u8 {
        match self.format {
            TileFormat::Four => self.palette_4,
            TileFormat::Sixteen => self.palette_16,
            _ => 0,
        }
    }

    /// ◀ (−1) or ▶ (+1) through the chosen format's palettes, wrapping.
    pub fn step_palette(&mut self, delta: i8) {
        let choices = self.format.palette_choices();
        if choices == 0 {
            return;
        }
        let step = |p: u8| (i16::from(p) + i16::from(delta)).rem_euclid(i16::from(choices)) as u8;
        match self.format {
            TileFormat::Four => self.palette_4 = step(self.palette_4),
            _ => self.palette_16 = step(self.palette_16),
        }
    }
}

// ---------------------------------------------------------------------------
// Tiles.

pub const TILES_CAPTION: &str = "Video memory 0000–7FFF";
pub const TILES_POINT_AT: &str = "Point at a tile to read its address.";
/// 64 tiles to a row keeps the picture wider than tall at 16 colours, as
/// agreed, so the readout under it stays in sight.
const TILES_PER_ROW: usize = 64;

/// "Backgrounds palette 3", "Sprites palette 0".
pub fn palette_name(format: TileFormat, palette: u8) -> String {
    match format {
        TileFormat::Sixteen if palette >= 8 => format!("Sprites palette {}", palette - 8),
        _ => format!("Backgrounds palette {palette}"),
    }
}

/// The first colour memory entry of `palette` in `format`.
fn palette_base(format: TileFormat, palette: u8) -> usize {
    let p = palette as usize;
    match format {
        TileFormat::Four => p * 4,
        TileFormat::Sixteen if p >= 8 => 128 + (p - 8) * 16,
        TileFormat::Sixteen => p * 16,
        _ => 0,
    }
}

/// Bit planes of a 2/4/8bpp character: (plane pair offset in words).
const PLANE_PAIRS: [usize; 4] = [0, 8, 16, 24];

/// Colour index of pixel (x, y) of the character at word `word`, `bpp` 2, 4
/// or 8 bits a pixel (planar, two planes to a word, bit 7 leftmost).
pub(crate) fn tile_pixel(
    snap: &SnesPpuViewerSnapshot,
    word: usize,
    bpp: u8,
    x: usize,
    y: usize,
) -> u8 {
    let bit = 7 - (x & 7);
    let mut index = 0u8;
    for (pair, offset) in PLANE_PAIRS.iter().take(bpp as usize / 2).enumerate() {
        let w = snap.vram_word(word + offset + (y & 7));
        index |= (((w >> bit) & 1) as u8) << (pair * 2);
        index |= (((w >> (8 + bit)) & 1) as u8) << (pair * 2 + 1);
    }
    index
}

/// Colour index of pixel (x, y) of Mode 7 character `tile`: the high byte
/// of word `tile × 64 + y × 8 + x`.
pub(crate) fn mode7_pixel(snap: &SnesPpuViewerSnapshot, tile: usize, x: usize, y: usize) -> u8 {
    (snap.vram_word((tile & 0xFF) * 64 + (y & 7) * 8 + (x & 7)) >> 8) as u8
}

/// The width and height of the Tiles picture: 64 tiles to a row.
pub fn tiles_size(format: TileFormat) -> (usize, usize) {
    (TILES_PER_ROW * 8, format.count() / TILES_PER_ROW * 8)
}

/// All of video memory as tiles in `format`, 64 to a row; colour 0 is the
/// backdrop. With 4 or 16 colours every tile uses `palette`; with 256 and
/// Mode 7 the whole of colour memory.
pub fn render_tiles(snap: &SnesPpuViewerSnapshot, format: TileFormat, palette: u8) -> RgbaImage {
    let (width, height) = tiles_size(format);
    let mut image = RgbaImage::new(width, height);
    let base = palette_base(format, palette);
    let backdrop = backdrop(snap);
    for tile in 0..format.count() {
        let (tx, ty) = (tile % TILES_PER_ROW * 8, tile / TILES_PER_ROW * 8);
        for y in 0..8 {
            for x in 0..8 {
                let index = match format {
                    TileFormat::Four => tile_pixel(snap, tile * 8, 2, x, y),
                    TileFormat::Sixteen => tile_pixel(snap, tile * 16, 4, x, y),
                    TileFormat::TwoFiftySix => tile_pixel(snap, tile * 32, 8, x, y),
                    TileFormat::Mode7 => mode7_pixel(snap, tile, x, y),
                };
                let rgba = if index == 0 {
                    backdrop
                } else {
                    colour_rgba(snap.cgram_word(base + index as usize))
                };
                image.put(tx + x, ty + y, rgba);
            }
        }
    }
    image
}

/// A tile under the mouse on the Tiles tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRef {
    /// Counted from video memory 0000 in the chosen format.
    pub number: usize,
    /// The tile's first word in video memory.
    pub word: usize,
}

/// The tile at pixel (x, y) of the Tiles picture.
pub fn tile_at(format: TileFormat, x: usize, y: usize) -> Option<TileRef> {
    if x >= TILES_PER_ROW * 8 {
        return None;
    }
    let number = (y / 8) * TILES_PER_ROW + x / 8;
    (number < format.count()).then(|| TileRef {
        number,
        word: number * format.words(),
    })
}

/// "Tile 042 · VRAM 0420", or the line asking to point at one.
pub fn format_tile_readout(tile: Option<TileRef>) -> String {
    match tile {
        Some(t) => format!("Tile {:03X} · VRAM {:04X}", t.number, t.word),
        None => TILES_POINT_AT.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Backgrounds.

pub const OUTLINE_CAPTION: &str = "Yellow outline: the part on screen now.";

/// Bits a pixel of layer `bg` (0–3, BG1–BG4) in `mode`, or `None` where the
/// mode has no such layer (fullsnes "BG Modes"; Mode 7 offers BG1 only).
pub fn layer_bpp(mode: u8, bg: usize) -> Option<u8> {
    const TABLE: [[u8; 4]; 8] = [
        [2, 2, 2, 2],
        [4, 4, 2, 0],
        [4, 4, 0, 0],
        [8, 4, 0, 0],
        [8, 2, 0, 0],
        [4, 2, 0, 0],
        [4, 0, 0, 0],
        [8, 0, 0, 0],
    ];
    let bpp = *TABLE.get(mode as usize)?.get(bg)?;
    (bpp != 0).then_some(bpp)
}

/// The layer the Backgrounds tab shows: the chosen one, or the first the
/// mode has when it has not that one.
pub fn shown_layer(mode: u8, chosen: usize) -> usize {
    if layer_bpp(mode, chosen).is_some() {
        chosen
    } else {
        0
    }
}

/// "BG1" … "BG4".
pub fn layer_name(bg: usize) -> String {
    format!("BG{}", bg + 1)
}

/// The mode beside the layer buttons.
pub fn format_mode(mode: u8) -> String {
    format!("· Mode {mode}")
}

/// Hovering a greyed layer button.
pub fn format_layer_missing(mode: u8, bg: usize) -> String {
    format!("Mode {mode} has no {}", layer_name(bg))
}

/// Whether the game puts layer `bg` on the main or the sub screen.
pub fn layer_on(snap: &SnesPpuViewerSnapshot, bg: usize) -> bool {
    (snap.tm | snap.ts) & (1 << bg) != 0
}

/// The orange note over a layer on neither screen.
pub fn format_layer_off(bg: usize) -> String {
    format!(
        "{} is turned off: not on the main or sub screen.",
        layer_name(bg)
    )
}

/// Modes 5 and 6 draw 512 dots across.
pub fn is_hires(mode: u8) -> bool {
    matches!(mode, 5 | 6)
}

/// A tile layer's tile width and height in its map's pixels.
fn tile_dims(snap: &SnesPpuViewerSnapshot, bg: usize) -> (usize, usize) {
    let big = snap.bg_tile_size_16[bg];
    let height = if big { 16 } else { 8 };
    let width = if big || is_hires(snap.bg_mode) { 16 } else { 8 };
    (width, height)
}

/// A tile layer's map in tiles: 32 or 64 each way (BGnSC bits 0–1).
fn map_tiles(snap: &SnesPpuViewerSnapshot, bg: usize) -> (usize, usize) {
    let size = snap.bg_screen_size[bg];
    (
        if size & 1 != 0 { 64 } else { 32 },
        if size & 2 != 0 { 64 } else { 32 },
    )
}

const MODE7_SIZE: usize = 1024;

/// The width and height of a layer's whole map, in its own pixels.
pub fn layer_size(snap: &SnesPpuViewerSnapshot, bg: usize) -> Option<(usize, usize)> {
    layer_bpp(snap.bg_mode, bg)?;
    if snap.bg_mode == 7 {
        return Some((MODE7_SIZE, MODE7_SIZE));
    }
    let (tw, th) = tile_dims(snap, bg);
    let (cols, rows) = map_tiles(snap, bg);
    Some((cols * tw, rows * th))
}

/// The map entry of tile (tx, ty): 32×32 screens laid out left to right,
/// then top to bottom.
fn map_entry(snap: &SnesPpuViewerSnapshot, bg: usize, tx: usize, ty: usize) -> u16 {
    let (cols, _) = map_tiles(snap, bg);
    let screen = tx / 32 + (ty / 32) * (cols / 32);
    let word = snap.bg_tilemap_base[bg] as usize + screen * 0x400 + (ty % 32) * 32 + tx % 32;
    snap.vram_word(word)
}

/// The first colour memory entry of a map entry's palette on layer `bg`.
fn layer_palette_base(snap: &SnesPpuViewerSnapshot, bg: usize, bpp: u8, palette: usize) -> usize {
    match bpp {
        2 if snap.bg_mode == 0 => bg * 32 + palette * 4,
        2 => palette * 4,
        4 => palette * 16,
        _ => 0,
    }
}

/// A layer's whole map, colour 0 the backdrop; `None` where the mode has no
/// such layer.
pub fn render_layer(snap: &SnesPpuViewerSnapshot, bg: usize) -> Option<RgbaImage> {
    let bpp = layer_bpp(snap.bg_mode, bg)?;
    let (w, h) = layer_size(snap, bg)?;
    let mut image = RgbaImage::new(w, h);
    let backdrop = backdrop(snap);
    if snap.bg_mode == 7 {
        for y in 0..h {
            for x in 0..w {
                let tile = (snap.vram_word((y / 8) * 128 + x / 8) & 0xFF) as usize;
                let rgba = match mode7_pixel(snap, tile, x, y) {
                    0 => backdrop,
                    i => colour_rgba(snap.cgram_word(i as usize)),
                };
                image.put(x, y, rgba);
            }
        }
        return Some(image);
    }
    let (tw, th) = tile_dims(snap, bg);
    let char_words = bpp as usize * 4;
    let char_base = snap.bg_char_base[bg] as usize;
    for y in 0..h {
        for x in 0..w {
            let entry = map_entry(snap, bg, x / tw, y / th);
            let (hflip, vflip) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
            let mut fx = x % tw;
            let mut fy = y % th;
            if hflip {
                fx = tw - 1 - fx;
            }
            if vflip {
                fy = th - 1 - fy;
            }
            let tile = (entry & 0x3FF) as usize + fx / 8 + (fy / 8) * 16;
            let word = char_base + (tile & 0x3FF) * char_words;
            let index = tile_pixel(snap, word, bpp, fx, fy);
            let rgba = if index == 0 {
                backdrop
            } else {
                let palette = ((entry >> 10) & 7) as usize;
                let base = layer_palette_base(snap, bg, bpp, palette);
                colour_rgba(snap.cgram_word(base + index as usize))
            };
            image.put(x, y, rgba);
        }
    }
    Some(image)
}

/// " · main screen", " · sub screen", " · main and sub screen", or nothing.
fn screens_part(snap: &SnesPpuViewerSnapshot, bit: u8) -> &'static str {
    match (snap.tm & bit != 0, snap.ts & bit != 0) {
        (true, true) => " · main and sub screen",
        (true, false) => " · main screen",
        (false, true) => " · sub screen",
        (false, false) => "",
    }
}

/// Mode 7 wraps unless M7SEL bit 7 says the plane ends.
fn mode7_wraps(snap: &SnesPpuViewerSnapshot) -> bool {
    snap.m7sel & 0x80 == 0
}

/// The info line under the layer buttons.
pub fn format_layer_info(snap: &SnesPpuViewerSnapshot, bg: usize) -> Option<String> {
    let bpp = layer_bpp(snap.bg_mode, bg)?;
    let (w, h) = layer_size(snap, bg)?;
    let name = layer_name(bg);
    let screens = screens_part(snap, 1 << bg);
    if snap.bg_mode == 7 {
        let wrap = if mode7_wraps(snap) {
            "wraps"
        } else {
            "doesn't wrap"
        };
        return Some(format!(
            "{name}: {w}×{h} · Mode 7 · rotated/scaled · {wrap}{screens}"
        ));
    }
    let colours = 1u32 << bpp;
    let (tw, th) = tile_dims(snap, bg);
    let tiles = if is_hires(snap.bg_mode) {
        format!("{tw}×{th} tiles (hi-res)")
    } else {
        format!("{tw}×{th} tiles")
    };
    Some(format!(
        "{name}: {w}×{h} · {colours} colours · {tiles} · scroll X={} Y={}{screens}",
        snap.bg_hofs[bg], snap.bg_vofs[bg]
    ))
}

/// The yellow outline: the screen's edges as segments in the layer's map
/// pixels, cut and wrapped (or clipped where Mode 7 does not wrap). A tile
/// layer's outline is the screen at its scroll (512 dots wide in hi-res,
/// the scroll counted twice, one line down since screen row y shows line
/// VOFS + y + 1); Mode 7's is each screen corner taken through
/// the matrix about M7X/M7Y (fullsnes "Rotation/Scaling").
pub fn screen_outline(snap: &SnesPpuViewerSnapshot, bg: usize) -> Vec<[(f32, f32); 2]> {
    let Some((w, h)) = layer_size(snap, bg) else {
        return Vec::new();
    };
    let sh = snap.screen_height as f32;
    let size = (w as f32, h as f32);
    if snap.bg_mode == 7 {
        let [a, b, c, d] = snap.m7.map(|v| f32::from(v) / 256.0);
        let (cx, cy) = (f32::from(snap.m7_centre.0), f32::from(snap.m7_centre.1));
        let (hofs, vofs) = (f32::from(snap.m7_scroll.0), f32::from(snap.m7_scroll.1));
        // Screen row y is display line y + 1, and a V flip reads plane row
        // 255 − line (mode7.rs), so the rows' edges run 1…sh+1, or 255…255−sh.
        let at = |sx: f32, row: f32| {
            let sx = if snap.m7sel & 1 != 0 { 256.0 - sx } else { sx };
            let sy = if snap.m7sel & 2 != 0 {
                255.0 - row
            } else {
                row + 1.0
            };
            let (u, v) = (sx + hofs - cx, sy + vofs - cy);
            (a * u + b * v + cx, c * u + d * v + cy)
        };
        let corners = [at(0.0, 0.0), at(256.0, 0.0), at(256.0, sh), at(0.0, sh)];
        return crate::gba::debugging::ppu_viewer::wrap_outline(corners, size, mode7_wraps(snap));
    }
    let k = if is_hires(snap.bg_mode) { 2.0 } else { 1.0 };
    // Screen row y shows the layer's line VOFS + y + 1 (background.rs
    // `effective_offsets`: display line 0 is never drawn).
    let (x, y) = (
        f32::from(snap.bg_hofs[bg]) * k,
        f32::from(snap.bg_vofs[bg]) + 1.0,
    );
    let sw = 256.0 * k;
    let corners = [(x, y), (x + sw, y), (x + sw, y + sh), (x, y + sh)];
    crate::gba::debugging::ppu_viewer::wrap_outline(corners, size, true)
}

// ---------------------------------------------------------------------------
// Sprites.

pub const SPRITE_COUNT: usize = 128;
/// The Sprites tab's grid: 16 columns of squares room for a 64×64 sprite.
pub const SPRITE_COLUMNS: usize = 16;
pub const SPRITE_CELL: usize = 64;
/// An off-screen sprite's square.
pub const OFF_SCREEN_RGBA: [u8; 4] = [0x20, 0x20, 0x20, 255];
/// Follows the header in orange.
pub const TOO_MANY: &str = "· too many on a line";

/// One sprite's OAM entry, decoded (fullsnes "OAM").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteInfo {
    pub index: usize,
    /// −256 … 255.
    pub x: i32,
    pub y: u8,
    pub large: bool,
    pub width: usize,
    pub height: usize,
    /// 0–1FF, the name-table bit included.
    pub tile: usize,
    pub palette: usize,
    pub priority: u8,
    pub hflip: bool,
    pub vflip: bool,
}

/// OBSEL's small and large sizes (fullsnes "2101h - OBSEL").
pub fn sprite_sizes(snap: &SnesPpuViewerSnapshot) -> ((usize, usize), (usize, usize)) {
    match snap.obsel >> 5 {
        0 => ((8, 8), (16, 16)),
        1 => ((8, 8), (32, 32)),
        2 => ((8, 8), (64, 64)),
        3 => ((16, 16), (32, 32)),
        4 => ((16, 16), (64, 64)),
        5 => ((32, 32), (64, 64)),
        6 => ((16, 32), (32, 64)),
        _ => ((16, 32), (32, 32)),
    }
}

pub fn sprite_info(snap: &SnesPpuViewerSnapshot, index: usize) -> SpriteInfo {
    let i = index % SPRITE_COUNT;
    let [x_low, y, name, attr] = [0, 1, 2, 3].map(|k| snap.oam[i * 4 + k]);
    let high = snap.oam[0x200 + i / 4] >> ((i % 4) * 2);
    let x = i32::from(x_low) | (i32::from(high & 1) << 8);
    let large = high & 2 != 0;
    let (small, big) = sprite_sizes(snap);
    let (width, height) = if large { big } else { small };
    SpriteInfo {
        index: i,
        x: if x >= 256 { x - 512 } else { x },
        y,
        large,
        width,
        height,
        tile: usize::from(name) | (usize::from(attr & 1) << 8),
        palette: usize::from((attr >> 1) & 7),
        priority: (attr >> 4) & 3,
        hflip: attr & 0x40 != 0,
        vflip: attr & 0x80 != 0,
    }
}

/// Whether the sprite covers screen line `line`, Y wrapping at 256.
fn covers_line(s: &SpriteInfo, line: usize) -> bool {
    (line + 256 - usize::from(s.y)) % 256 < s.height
}

/// Whether some of the sprite's columns are on the 256 dots across.
fn on_screen_across(s: &SpriteInfo) -> bool {
    s.x + s.width as i32 > 0 && s.x < 256
}

pub fn sprite_on_screen(snap: &SnesPpuViewerSnapshot, index: usize) -> bool {
    let s = sprite_info(snap, index);
    on_screen_across(&s) && (0..snap.screen_height).any(|line| covers_line(&s, line))
}

/// Whether some visible line has more sprites, or more 8-dot slivers, than
/// the console draws (32 and 34; fullsnes "range over" and "time over").
/// Sprites wholly off the screen across count for neither.
pub fn too_many_on_a_line(snap: &SnesPpuViewerSnapshot) -> bool {
    let sprites: Vec<SpriteInfo> = (0..SPRITE_COUNT)
        .map(|i| sprite_info(snap, i))
        .filter(on_screen_across)
        .collect();
    (0..snap.screen_height).any(|line| {
        let on_line: Vec<&SpriteInfo> = sprites.iter().filter(|s| covers_line(s, line)).collect();
        let slivers: usize = on_line
            .iter()
            .map(|s| {
                (0..s.width / 8)
                    .filter(|c| {
                        let x = s.x + (*c as i32) * 8;
                        x > -8 && x < 256
                    })
                    .count()
            })
            .sum();
        on_line.len() > 32 || slivers > 34
    })
}

/// "128 sprites · 23 on screen · small 8×8, large 16×16".
pub fn format_sprite_header(snap: &SnesPpuViewerSnapshot) -> String {
    let on = (0..SPRITE_COUNT)
        .filter(|&i| sprite_on_screen(snap, i))
        .count();
    let ((sw, sh), (lw, lh)) = sprite_sizes(snap);
    format!("{SPRITE_COUNT} sprites · {on} on screen · small {sw}×{sh}, large {lw}×{lh}")
}

/// The picked sprite's detail lines; an off-screen one has one.
pub fn format_sprite_details(snap: &SnesPpuViewerSnapshot, index: usize) -> Vec<String> {
    let s = sprite_info(snap, index);
    if !sprite_on_screen(snap, index) {
        return vec![format!("Sprite {} · off screen", s.index)];
    }
    let size = if s.large { "large" } else { "small" };
    let flip = match (s.hflip, s.vflip) {
        (false, false) => "not flipped",
        (true, false) => "flipped H",
        (false, true) => "flipped V",
        (true, true) => "flipped H+V",
    };
    vec![
        format!("Sprite {} · X={} Y={}", s.index, s.x, s.y),
        format!(
            "{}×{} ({size}) · tile {:03X} · palette {}",
            s.width, s.height, s.tile, s.palette
        ),
        format!("priority {} · {flip}", s.priority),
    ]
}

/// The first word of sprite character `tile` (0–1FF): the name base, and
/// for the second table the name gap on top (fullsnes "OBJ Tile Address").
fn sprite_char_word(snap: &SnesPpuViewerSnapshot, tile: usize) -> usize {
    let base = usize::from(snap.obsel & 7) << 13;
    let gap = if tile & 0x100 != 0 {
        (usize::from((snap.obsel >> 3) & 3) + 1) << 12
    } else {
        0
    };
    (base + gap + (tile & 0xFF) * 16) & 0x7FFF
}

/// The sprite as stored, flips applied; colour 0 the backdrop. The
/// character of column c, row r adds c to the low nibble and r to the high
/// nibble of the tile number, neither carrying (fullsnes).
pub fn render_sprite(snap: &SnesPpuViewerSnapshot, index: usize) -> RgbaImage {
    let s = sprite_info(snap, index);
    let mut image = RgbaImage::new(s.width, s.height);
    let backdrop = backdrop(snap);
    for y in 0..s.height {
        for x in 0..s.width {
            let (c, r) = (x / 8, y / 8);
            let low = ((s.tile & 0x0F) + c) & 0x0F;
            let high = ((s.tile & 0xF0) + r * 16) & 0xF0;
            let tile = (s.tile & 0x100) | high | low;
            let index = tile_pixel(snap, sprite_char_word(snap, tile), 4, x, y);
            let rgba = if index == 0 {
                backdrop
            } else {
                colour_rgba(snap.cgram_word(128 + s.palette * 16 + index as usize))
            };
            let px = if s.hflip { s.width - 1 - x } else { x };
            // V flip mirrors within width-high squares, so a tall 16×32 or
            // 32×64 sprite flips as two squares in place (sprites.rs, #3003).
            let py = if s.vflip { y ^ (s.width - 1) } else { y };
            image.put(px, py, rgba);
        }
    }
    image
}

/// All 128 sprites, 16 × 8 squares, each scaled by a whole factor and
/// centred; an off-screen sprite's square is dark.
pub fn render_sprite_grid(snap: &SnesPpuViewerSnapshot) -> RgbaImage {
    let rows = SPRITE_COUNT / SPRITE_COLUMNS;
    let mut grid = RgbaImage::new(SPRITE_COLUMNS * SPRITE_CELL, rows * SPRITE_CELL);
    for i in 0..SPRITE_COUNT {
        let (cx, cy) = (
            i % SPRITE_COLUMNS * SPRITE_CELL,
            i / SPRITE_COLUMNS * SPRITE_CELL,
        );
        if !sprite_on_screen(snap, i) {
            for y in 0..SPRITE_CELL {
                for x in 0..SPRITE_CELL {
                    grid.put(cx + x, cy + y, OFF_SCREEN_RGBA);
                }
            }
            continue;
        }
        let sprite = render_sprite(snap, i);
        let scale = (SPRITE_CELL / sprite.width.max(sprite.height)).max(1);
        let ox = SPRITE_CELL.saturating_sub(sprite.width * scale) / 2;
        let oy = SPRITE_CELL.saturating_sub(sprite.height * scale) / 2;
        for y in 0..sprite.height * scale {
            for x in 0..sprite.width * scale {
                let k = ((y / scale) * sprite.width + x / scale) * 4;
                let rgba: [u8; 4] = sprite.pixels[k..k + 4].try_into().unwrap_or([0; 4]);
                grid.put(cx + ox + x, cy + oy + y, rgba);
            }
        }
    }
    grid
}

// ---------------------------------------------------------------------------
// Palettes.

pub const COLOUR_POINT_AT: &str = "Point at a colour to read its value.";
/// The labels beside the two halves of the grid.
pub const PALETTE_HALVES: [(&str, &str); 2] =
    [("Backgrounds", "palettes 0–7"), ("Sprites", "palettes 0–7")];

/// A square on the Palettes tab: colour memory entry `index`.
pub fn palette_colour(snap: &SnesPpuViewerSnapshot, index: usize) -> [u8; 4] {
    colour_rgba(snap.cgram_word(index))
}

/// The Palettes tab's read-out line for the square under the mouse.
pub fn format_colour_readout(snap: &SnesPpuViewerSnapshot, index: Option<usize>) -> String {
    let Some(i) = index.map(|i| i & 0xFF) else {
        return COLOUR_POINT_AT.to_string();
    };
    let (half, palette) = if i < 128 {
        ("Backgrounds", i / 16)
    } else {
        ("Sprites", (i - 128) / 16)
    };
    let v = snap.cgram_word(i);
    format!(
        "{half} palette {palette}, colour {} · CGRAM {i:02X} · {v:04X} · R={} G={} B={}",
        i % 16,
        v & 0x1F,
        (v >> 5) & 0x1F,
        (v >> 10) & 0x1F
    )
}

// ---------------------------------------------------------------------------
// Screen.

pub const BLANKED_NOTE: &str = "The game has blanked the screen: the TV shows black.";
/// The ticks under each screen, in order.
pub const SCREEN_LAYERS: [&str; 5] = ["BG1", "BG2", "BG3", "BG4", "Sprites"];

/// The two pictures on the Screen tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenSide {
    Main,
    Sub,
}

impl ScreenSide {
    pub fn name(self) -> &'static str {
        match self {
            ScreenSide::Main => "Main screen",
            ScreenSide::Sub => "Sub screen",
        }
    }
}

/// Which of BG1–BG4 and Sprites the game puts on that screen.
pub fn screen_layers(snap: &SnesPpuViewerSnapshot, side: ScreenSide) -> [bool; 5] {
    let mask = match side {
        ScreenSide::Main => snap.tm,
        ScreenSide::Sub => snap.ts,
    };
    std::array::from_fn(|i| mask & (1 << i) != 0)
}

/// Whether the game has forced the screen blank (INIDISP bit 7).
pub fn blanked(snap: &SnesPpuViewerSnapshot) -> bool {
    snap.inidisp & 0x80 != 0
}

/// The layer names colour math and windows list, by bit (CGADSUB, TMW).
const MATH_LAYERS: [&str; 6] = ["BG1", "BG2", "BG3", "BG4", "Sprites", "backdrop"];

/// "Colour math: add sub screen, halved · on BG1, BG2, backdrop", or
/// "Colour math: off" when CGADSUB blends no layer or CGWSEL never allows
/// it (fullsnes "2130h - CGWSEL", "2131h - CGADSUB").
pub fn format_colour_math(snap: &SnesPpuViewerSnapshot) -> String {
    let on: Vec<&str> = MATH_LAYERS
        .iter()
        .enumerate()
        .filter(|(bit, _)| snap.cgadsub & (1 << bit) != 0)
        .map(|(_, name)| *name)
        .collect();
    if on.is_empty() || (snap.cgwsel >> 4) & 3 == 3 {
        return "Colour math: off".to_string();
    }
    let op = if snap.cgadsub & 0x80 != 0 {
        "subtract"
    } else {
        "add"
    };
    let with = if snap.cgwsel & 0x02 != 0 {
        "sub screen".to_string()
    } else {
        let c = snap.coldata;
        format!(
            "fixed colour R={} G={} B={}",
            c & 0x1F,
            (c >> 5) & 0x1F,
            (c >> 10) & 0x1F
        )
    };
    let halved = if snap.cgadsub & 0x40 != 0 {
        ", halved"
    } else {
        ""
    };
    format!("Colour math: {op} {with}{halved} · on {}", on.join(", "))
}

/// Whether window 1 or 2 is enabled for the layer whose `EIei` nibble this
/// is (the high bit of each pair enables; fullsnes "2123h-2125h").
fn window_enabled(nibble: u8) -> bool {
    nibble & 0b1010 != 0
}

/// "Windows: on BG1, Sprites, colour math", or `None` when the windows mask
/// nothing: a layer is named when a window is enabled for it and TMW or TSW
/// lets it mask that layer; colour math when the colour window is enabled
/// and CGWSEL uses it to prevent the math or force black.
pub fn format_windows(snap: &SnesPpuViewerSnapshot) -> Option<String> {
    let nibbles = [
        snap.w12sel,
        snap.w12sel >> 4,
        snap.w34sel,
        snap.w34sel >> 4,
        snap.wobjsel,
    ];
    let masks = snap.tmw | snap.tsw;
    let mut on: Vec<&str> = nibbles
        .iter()
        .enumerate()
        .filter(|&(bit, &n)| window_enabled(n & 0xF) && masks & (1 << bit) != 0)
        .map(|(bit, _)| MATH_LAYERS[bit])
        .collect();
    let region_uses_window = |r: u8| matches!(r & 3, 1 | 2);
    if window_enabled(snap.wobjsel >> 4)
        && (region_uses_window(snap.cgwsel >> 4) || region_uses_window(snap.cgwsel >> 6))
    {
        on.push("colour math");
    }
    (!on.is_empty()).then(|| format!("Windows: on {}", on.join(", ")))
}

/// "Brightness: 15 of 15".
pub fn format_brightness(snap: &SnesPpuViewerSnapshot) -> String {
    format!("Brightness: {} of 15", snap.inidisp & 0x0F)
}

/// A screen as composed, drawn as dark as the game's brightness makes it;
/// `None` when the snapshot carries no screens.
pub fn render_screen(snap: &SnesPpuViewerSnapshot, side: ScreenSide) -> Option<RgbaImage> {
    let screens = snap.screens.as_ref()?;
    let colours = match side {
        ScreenSide::Main => &screens.main,
        ScreenSide::Sub => &screens.sub,
    };
    let brightness = snap.inidisp & 0x0F;
    let mut image = RgbaImage::new(screens.width, screens.height);
    for (i, &c) in colours.iter().enumerate() {
        image.put(
            i % screens.width,
            i / screens.width,
            colour_rgba_at(c, brightness),
        );
    }
    Some(image)
}

/// The last composed screens and the master clock they were composed at:
/// composing is a whole frame of PPU work, so a paused game is composed once
/// and the copy reused until the game moves.
#[derive(Debug, Default)]
pub struct ScreenCache {
    at: Option<u64>,
    screens: Option<crate::snes::ppu::viewer::ComposedScreens>,
}

impl ScreenCache {
    /// Whether the game has moved since the screens were last composed.
    pub fn needs_compose(&self, clock: u64) -> bool {
        self.at != Some(clock)
    }

    /// Keep freshly composed screens, or give a snapshot taken without them
    /// the ones composed at the same clock.
    pub fn keep(&mut self, snap: &mut SnesPpuViewerSnapshot, clock: u64) {
        if let Some(screens) = &snap.screens {
            self.at = Some(clock);
            self.screens = Some(screens.clone());
        } else if self.at == Some(clock) {
            snap.screens = self.screens.clone();
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// A snapshot of an all-zero PPU in mode 0.
    pub fn blank() -> SnesPpuViewerSnapshot {
        SnesPpuViewerSnapshot {
            vram: vec![0; 0x10000],
            cgram: vec![0; 0x200],
            oam: vec![0; 0x220],
            bg_mode: 0,
            bg3_priority: false,
            bg_tile_size_16: [false; 4],
            bg_tilemap_base: [0; 4],
            bg_screen_size: [0; 4],
            bg_char_base: [0; 4],
            bg_hofs: [0; 4],
            bg_vofs: [0; 4],
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            w12sel: 0,
            w34sel: 0,
            wobjsel: 0,
            cgwsel: 0,
            cgadsub: 0,
            coldata: 0,
            inidisp: 0x0F,
            obsel: 0,
            setini: 0,
            m7: [0x100, 0, 0, 0x100],
            m7_centre: (0, 0),
            m7_scroll: (0, 0),
            m7sel: 0,
            first_sprite: 0,
            screen_height: 224,
            screens: None,
        }
    }

    pub fn set_word(snap: &mut SnesPpuViewerSnapshot, word: usize, value: u16) {
        snap.vram[word * 2..word * 2 + 2].copy_from_slice(&value.to_le_bytes());
    }

    pub fn set_colour(snap: &mut SnesPpuViewerSnapshot, index: usize, bgr: u16) {
        snap.cgram[index * 2..index * 2 + 2].copy_from_slice(&bgr.to_le_bytes());
    }

    pub fn pixel(image: &RgbaImage, x: usize, y: usize) -> [u8; 4] {
        let i = (y * image.width + x) * 4;
        image.pixels[i..i + 4].try_into().unwrap()
    }

    pub const RED: [u8; 4] = [255, 0, 0, 255];
    pub const GREEN: [u8; 4] = [0, 255, 0, 255];
    pub const BLUE: [u8; 4] = [0, 0, 255, 255];
    pub const WHITE: [u8; 4] = [255, 255, 255, 255];
}

#[cfg(test)]
mod tiles_tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn a_fresh_viewer_opens_on_tiles_with_16_colours_and_backgrounds_palette_0() {
        let state = SnesPpuViewerState::default();
        assert!(!state.is_visible());
        assert_eq!(state.tab, Tab::Tiles);
        assert_eq!(state.format, TileFormat::Sixteen);
        assert_eq!(
            palette_name(state.format, state.palette()),
            "Backgrounds palette 0"
        );
        assert!(!state.wants_screens());
    }

    #[test]
    fn tabs_and_formats_in_order() {
        let tabs: Vec<_> = Tab::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(
            tabs,
            ["Tiles", "Backgrounds", "Sprites", "Palettes", "Screen"]
        );
        let formats: Vec<_> = TileFormat::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(formats, ["4", "16", "256", "Mode 7"]);
    }

    #[test]
    fn the_toggle_opens_and_closes_and_screens_are_wanted_on_the_screen_tab() {
        let mut state = SnesPpuViewerState::default();
        state.toggle();
        assert!(state.is_visible());
        state.tab = Tab::Screen;
        assert!(state.wants_screens());
        state.toggle();
        assert!(!state.wants_screens());
    }

    #[test]
    fn the_16_colour_stepper_walks_backgrounds_then_sprites_and_wraps() {
        let mut state = SnesPpuViewerState::default();
        let name = |s: &SnesPpuViewerState| palette_name(s.format, s.palette());
        state.step_palette(-1);
        assert_eq!(name(&state), "Sprites palette 7");
        state.step_palette(1);
        for _ in 0..7 {
            state.step_palette(1);
        }
        assert_eq!(name(&state), "Backgrounds palette 7");
        state.step_palette(1);
        assert_eq!(name(&state), "Sprites palette 0");
    }

    #[test]
    fn the_4_colour_stepper_walks_32_background_palettes_and_keeps_its_own_place() {
        let mut state = SnesPpuViewerState::default();
        state.step_palette(1); // 16 colours: Backgrounds palette 1
        state.format = TileFormat::Four;
        assert_eq!(state.palette(), 0, "its own place");
        state.step_palette(-1);
        assert_eq!(
            palette_name(state.format, state.palette()),
            "Backgrounds palette 31"
        );
        state.format = TileFormat::Sixteen;
        assert_eq!(state.palette(), 1);
        state.format = TileFormat::TwoFiftySix;
        state.step_palette(1);
        assert_eq!(
            (state.palette_4, state.palette_16),
            (31, 1),
            "greyed: no step"
        );
        assert_eq!(TileFormat::Mode7.palette_choices(), 0);
    }

    #[test]
    fn tiles_cover_all_of_video_memory_64_to_a_row() {
        assert_eq!(tiles_size(TileFormat::Four), (512, 512));
        assert_eq!(tiles_size(TileFormat::Sixteen), (512, 256));
        assert_eq!(tiles_size(TileFormat::TwoFiftySix), (512, 128));
        assert_eq!(tiles_size(TileFormat::Mode7), (512, 32));
        let snap = blank();
        for format in TileFormat::ALL {
            let image = render_tiles(&snap, format, 0);
            assert_eq!((image.width, image.height), tiles_size(format));
        }
    }

    #[test]
    fn a_2bpp_tile_uses_the_chosen_four_colour_palette() {
        let mut snap = blank();
        set_colour(&mut snap, 0, 0x7C00); // backdrop blue
        set_colour(&mut snap, 3 * 4 + 3, 0x001F); // palette 3 colour 3 red
        // Tile 1 (word 8), row 0: pixel 0 colour 3 (both planes), pixel 1 colour 0.
        set_word(&mut snap, 8, 0x8080);
        let image = render_tiles(&snap, TileFormat::Four, 3);
        assert_eq!(pixel(&image, 8, 0), RED);
        assert_eq!(pixel(&image, 9, 0), BLUE, "colour 0 is the backdrop");
    }

    #[test]
    fn a_4bpp_tile_reads_its_upper_planes_8_words_on() {
        let mut snap = blank();
        set_colour(&mut snap, 128 + 2 * 16 + 4, 0x03E0); // Sprites palette 2, colour 4
        // Tile 0 row 1: plane 2 set at pixel 0 (word 8 + 1, low byte).
        set_word(&mut snap, 9, 0x0080);
        let image = render_tiles(&snap, TileFormat::Sixteen, 8 + 2);
        assert_eq!(pixel(&image, 0, 1), GREEN);
    }

    #[test]
    fn an_8bpp_tile_uses_all_of_colour_memory() {
        let mut snap = blank();
        set_colour(&mut snap, 0x80, 0x7FFF);
        // Tile 2 (word 64), row 0, pixel 7: plane 7 only (word 64 + 24, high byte bit 0).
        set_word(&mut snap, 64 + 24, 0x0100);
        let image = render_tiles(&snap, TileFormat::TwoFiftySix, 5);
        assert_eq!(pixel(&image, 16 + 7, 0), WHITE);
    }

    #[test]
    fn mode_7_characters_are_the_high_bytes_of_their_64_words() {
        let mut snap = blank();
        set_colour(&mut snap, 0x42, 0x001F);
        // Character 1, pixel (2, 3): word 64 + 3 × 8 + 2; the low byte is map data.
        set_word(&mut snap, 64 + 26, 0x42FF);
        let image = render_tiles(&snap, TileFormat::Mode7, 0);
        assert_eq!(pixel(&image, 8 + 2, 3), RED);
        assert_ne!(pixel(&image, 8 + 3, 3), RED);
    }

    #[test]
    fn the_tile_under_the_mouse_reads_its_number_and_word_address() {
        // 0x42 = row 1, column 2.
        let tile = tile_at(TileFormat::Sixteen, 2 * 8 + 3, 8 + 1).unwrap();
        assert_eq!((tile.number, tile.word), (0x42, 0x420));
        assert_eq!(format_tile_readout(Some(tile)), "Tile 042 · VRAM 0420");
        let tile = tile_at(TileFormat::Four, 0, 511).unwrap();
        assert_eq!((tile.number, tile.word), (0xFC0, 0x7E00));
        assert_eq!(tile_at(TileFormat::Mode7, 8, 0).unwrap().word, 0x40);
        assert_eq!(tile_at(TileFormat::Mode7, 0, 32), None);
        assert_eq!(tile_at(TileFormat::Sixteen, 512, 0), None);
        assert_eq!(
            format_tile_readout(None),
            "Point at a tile to read its address."
        );
    }

    #[test]
    fn brightness_scales_each_channel_before_it_is_expanded() {
        assert_eq!(colour_rgba(0x7FFF), WHITE);
        assert_eq!(colour_rgba_at(0x7FFF, 0), [0, 0, 0, 255]);
        // 31 × 6 / 15 = 12 → (12 << 3) | (12 >> 2) = 99.
        assert_eq!(colour_rgba_at(0x001F, 6), [99, 0, 0, 255]);
    }
}

#[cfg(test)]
mod backgrounds_tests {
    use super::test_support::*;
    use super::*;

    type Seg = [(f32, f32); 2];

    fn close(a: Seg, b: Seg) -> bool {
        let near =
            |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01;
        (near(a[0], b[0]) && near(a[1], b[1])) || (near(a[0], b[1]) && near(a[1], b[0]))
    }

    fn has(segments: &[Seg], want: Seg) -> bool {
        segments.iter().any(|&s| close(s, want))
    }

    fn mode(mode: u8) -> SnesPpuViewerSnapshot {
        let mut snap = blank();
        snap.bg_mode = mode;
        snap
    }

    #[test]
    fn layers_follow_the_mode() {
        let row = |m| (0..4).map(|bg| layer_bpp(m, bg)).collect::<Vec<_>>();
        assert_eq!(row(0), [Some(2); 4]);
        assert_eq!(row(1), [Some(4), Some(4), Some(2), None]);
        assert_eq!(row(2), [Some(4), Some(4), None, None]);
        assert_eq!(row(3), [Some(8), Some(4), None, None]);
        assert_eq!(row(4), [Some(8), Some(2), None, None]);
        assert_eq!(row(5), [Some(4), Some(2), None, None]);
        assert_eq!(row(6), [Some(4), None, None, None]);
        assert_eq!(row(7), [Some(8), None, None, None]);
        assert_eq!(shown_layer(0, 3), 3);
        assert_eq!(shown_layer(1, 3), 0, "Mode 1 has no BG4: BG1 instead");
        assert_eq!(shown_layer(7, 1), 0);
    }

    #[test]
    fn layer_words() {
        assert_eq!(layer_name(0), "BG1");
        assert_eq!(layer_name(3), "BG4");
        assert_eq!(format_mode(1), "· Mode 1");
        assert_eq!(format_layer_missing(1, 3), "Mode 1 has no BG4");
        assert_eq!(
            format_layer_off(2),
            "BG3 is turned off: not on the main or sub screen."
        );
        assert_eq!(OUTLINE_CAPTION, "Yellow outline: the part on screen now.");
    }

    #[test]
    fn a_layer_is_on_when_either_screen_has_it() {
        let mut snap = mode(1);
        assert!(!layer_on(&snap, 0));
        snap.ts = 0x01;
        assert!(layer_on(&snap, 0));
        snap.ts = 0;
        snap.tm = 0x04;
        assert!(layer_on(&snap, 2) && !layer_on(&snap, 0));
    }

    #[test]
    fn map_sizes_follow_screen_size_tile_size_and_hires() {
        let mut snap = mode(1);
        assert_eq!(layer_size(&snap, 0), Some((256, 256)));
        snap.bg_screen_size[0] = 1;
        assert_eq!(layer_size(&snap, 0), Some((512, 256)));
        snap.bg_screen_size[0] = 3;
        snap.bg_tile_size_16[0] = true;
        assert_eq!(layer_size(&snap, 0), Some((1024, 1024)));
        assert_eq!(layer_size(&snap, 3), None);
        let mut snap = mode(5);
        assert!(is_hires(5) && is_hires(6) && !is_hires(1));
        assert_eq!(layer_size(&snap, 0), Some((512, 256)), "16×8 tiles");
        snap.bg_tile_size_16[0] = true;
        assert_eq!(layer_size(&snap, 0), Some((512, 512)));
        assert_eq!(layer_size(&mode(7), 0), Some((1024, 1024)));
    }

    #[test]
    fn info_line_for_a_tile_layer_ends_with_its_screens() {
        let mut snap = mode(1);
        snap.bg_screen_size[0] = 1;
        snap.bg_hofs[0] = 96;
        snap.tm = 0x01;
        assert_eq!(
            format_layer_info(&snap, 0).unwrap(),
            "BG1: 512×256 · 16 colours · 8×8 tiles · scroll X=96 Y=0 · main screen"
        );
        snap.tm = 0;
        snap.ts = 0x01;
        assert!(
            format_layer_info(&snap, 0)
                .unwrap()
                .ends_with(" · sub screen")
        );
        snap.tm = 0x01;
        assert!(
            format_layer_info(&snap, 0)
                .unwrap()
                .ends_with(" · main and sub screen")
        );
        snap.bg_tile_size_16[2] = true;
        snap.bg_vofs[2] = 7;
        assert_eq!(
            format_layer_info(&snap, 2).unwrap(),
            "BG3: 512×512 · 4 colours · 16×16 tiles · scroll X=0 Y=7",
            "on neither screen: no screen part"
        );
        let mut snap = mode(3);
        snap.tm = 0x01;
        assert!(
            format_layer_info(&snap, 0)
                .unwrap()
                .contains(" · 256 colours · ")
        );
        assert_eq!(format_layer_info(&snap, 2), None);
    }

    #[test]
    fn info_line_in_hires_and_mode_7() {
        let mut snap = mode(5);
        snap.tm = 0x01;
        snap.ts = 0x01;
        assert_eq!(
            format_layer_info(&snap, 0).unwrap(),
            "BG1: 512×256 · 16 colours · 16×8 tiles (hi-res) · scroll X=0 Y=0 · main and sub screen"
        );
        snap.bg_tile_size_16[0] = true;
        assert!(
            format_layer_info(&snap, 0)
                .unwrap()
                .contains(" · 16×16 tiles (hi-res) · ")
        );
        let mut snap = mode(7);
        snap.tm = 0x01;
        assert_eq!(
            format_layer_info(&snap, 0).unwrap(),
            "BG1: 1024×1024 · Mode 7 · rotated/scaled · wraps · main screen"
        );
        snap.m7sel = 0x80;
        assert!(
            format_layer_info(&snap, 0)
                .unwrap()
                .contains(" · doesn't wrap · ")
        );
    }

    /// Mode 1 BG1 at map word 0x1000, characters at word 0: colour 1 of
    /// palette 2 is red, colour 2 of palette 2 green, backdrop blue.
    fn painted() -> SnesPpuViewerSnapshot {
        let mut snap = mode(1);
        snap.bg_tilemap_base[0] = 0x1000;
        set_colour(&mut snap, 0, 0x7C00);
        set_colour(&mut snap, 2 * 16 + 1, 0x001F);
        set_colour(&mut snap, 2 * 16 + 2, 0x03E0);
        // Character 1 (words 16–31), row 0: pixel 0 colour 1, pixel 7 colour 2.
        set_word(&mut snap, 16, 0x0180);
        snap
    }

    #[test]
    fn a_tile_map_reads_entries_tiles_palettes_and_flips() {
        let mut snap = painted();
        set_word(&mut snap, 0x1000 + 1, 1 | (2 << 10)); // (1, 0): tile 1, palette 2
        set_word(&mut snap, 0x1000 + 2, 1 | (2 << 10) | 0x4000); // (2, 0): flipped H
        set_word(&mut snap, 0x1000 + 32, 1 | (2 << 10) | 0x8000); // (0, 1): flipped V
        let image = render_layer(&snap, 0).unwrap();
        assert_eq!((image.width, image.height), (256, 256));
        assert_eq!(pixel(&image, 8, 0), RED);
        assert_eq!(pixel(&image, 15, 0), GREEN);
        assert_eq!(pixel(&image, 9, 0), BLUE, "colour 0 is the backdrop");
        assert_eq!(pixel(&image, 16, 0), GREEN, "flipped H");
        assert_eq!(pixel(&image, 23, 0), RED);
        assert_eq!(pixel(&image, 0, 15), RED, "flipped V: row 0 at the bottom");
        assert!(render_layer(&snap, 3).is_none());
    }

    #[test]
    fn a_wide_map_puts_its_second_screen_to_the_right() {
        let mut snap = painted();
        snap.bg_screen_size[0] = 1;
        set_word(&mut snap, 0x1000 + 0x400, 1 | (2 << 10)); // screen 1, entry (0, 0)
        let image = render_layer(&snap, 0).unwrap();
        assert_eq!(pixel(&image, 256, 0), RED);
    }

    #[test]
    fn a_16_pixel_tile_is_four_characters() {
        let mut snap = painted();
        snap.bg_tile_size_16[0] = true;
        // Characters 0x11 (right-bottom of tile 0 + 0x11) carry the red pixel too.
        set_word(&mut snap, 0x11 * 16 + 1, 0x0080); // row 1 of char 0x11, pixel 0 colour 1
        set_word(&mut snap, 0x1000, 2 << 10); // tile 0, palette 2
        let image = render_layer(&snap, 0).unwrap();
        assert_eq!((image.width, image.height), (512, 512));
        assert_eq!(pixel(&image, 8, 0), RED, "char 1 is the top right");
        assert_eq!(pixel(&image, 8, 9), RED, "char 0x11 is the bottom right");
    }

    #[test]
    fn mode_0_gives_each_layer_its_own_palettes() {
        let mut snap = mode(0);
        snap.bg_tilemap_base[1] = 0x1000;
        set_word(&mut snap, 8, 0x0080); // 2bpp character 1, pixel 0 colour 1
        set_word(&mut snap, 0x1000, 1 | (1 << 10)); // tile 1, palette 1
        set_colour(&mut snap, 32 + 4 + 1, 0x001F); // BG2's palette 1, colour 1
        let image = render_layer(&snap, 1).unwrap();
        assert_eq!(pixel(&image, 0, 0), RED);
    }

    #[test]
    fn a_mode_7_plane_reads_its_byte_map_and_characters() {
        let mut snap = mode(7);
        set_colour(&mut snap, 9, 0x001F);
        set_word(&mut snap, 128 + 2, 0x0003); // map (2, 1) = character 3 (low byte)
        set_word(&mut snap, 3 * 64 + 5, 0x0900); // character 3 pixel (5, 0) = 9 (high byte)
        let image = render_layer(&snap, 0).unwrap();
        assert_eq!((image.width, image.height), (1024, 1024));
        assert_eq!(pixel(&image, 16 + 5, 8), RED);
    }

    #[test]
    fn outline_of_an_unscrolled_layer_is_the_screen_from_line_1() {
        // Screen row y shows the layer's line VOFS + y + 1 (background.rs).
        let snap = mode(1);
        let o = screen_outline(&snap, 0);
        assert_eq!(o.len(), 4, "{o:?}");
        assert!(has(&o, [(0.0, 1.0), (256.0, 1.0)]), "{o:?}");
        assert!(has(&o, [(256.0, 1.0), (256.0, 225.0)]), "{o:?}");
        assert!(has(&o, [(0.0, 225.0), (0.0, 1.0)]), "{o:?}");
        assert!(screen_outline(&snap, 3).is_empty());
    }

    #[test]
    fn a_scroll_of_a_whole_map_draws_the_box_where_it_would_be_unscrolled() {
        let mut snap = mode(1);
        snap.bg_hofs[0] = 256; // the same as 0 on a 256-wide map
        let o = screen_outline(&snap, 0);
        assert_eq!(o, screen_outline(&mode(1), 0));
        // VOFS 255: line 1 is map line 256, which is line 0.
        let mut snap = mode(1);
        snap.bg_vofs[0] = 255;
        let o = screen_outline(&snap, 0);
        assert_eq!(o.len(), 4, "{o:?}");
        assert!(
            has(&o, [(0.0, 0.0), (256.0, 0.0)]),
            "top edge at line 0: {o:?}"
        );
        assert!(has(&o, [(256.0, 0.0), (256.0, 224.0)]), "{o:?}");
        assert!(has(&o, [(0.0, 224.0), (0.0, 0.0)]), "{o:?}");
    }

    #[test]
    fn outline_wraps_a_scrolled_layer() {
        let mut snap = mode(1);
        snap.bg_hofs[0] = 200;
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(200.0, 1.0), (256.0, 1.0)]), "{o:?}");
        assert!(
            has(&o, [(0.0, 1.0), (200.0, 1.0)]),
            "wrapped back on the left: {o:?}"
        );
    }

    #[test]
    fn hires_outline_is_512_dots_wide() {
        let mut snap = mode(5);
        snap.bg_screen_size[0] = 1; // 1024 wide with 16-dot tiles
        snap.bg_hofs[0] = 10; // 20 hi-res dots
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(20.0, 1.0), (532.0, 1.0)]), "{o:?}");
    }

    #[test]
    fn mode_7_outline_is_the_screen_turned_and_scaled() {
        // Screen rows are display lines 1–224 (mode7.rs `screen_y = y + 1`).
        let mut snap = mode(7);
        snap.m7 = [0x200, 0, 0, 0x200]; // scaled ×2
        snap.m7_scroll = (100, 50);
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(200.0, 102.0), (712.0, 102.0)]), "{o:?}");
        assert!(has(&o, [(712.0, 102.0), (712.0, 550.0)]), "{o:?}");
        // Turned a quarter: X = −(sy + vofs), Y = sx. With vofs −300 the
        // top edge (line 1) runs down the plane at x = 299.
        snap.m7 = [0, -0x100, 0x100, 0];
        snap.m7_scroll = (0, -300);
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(299.0, 0.0), (299.0, 256.0)]), "{o:?}");
        // Flipped vertically, line 1 is plane row 254: the top edge sits at
        // 255 and the bottom (line 224) at 31.
        snap.m7 = [0x100, 0, 0, 0x100];
        snap.m7_scroll = (0, 0);
        snap.m7sel = 0x02;
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(0.0, 255.0), (256.0, 255.0)]), "{o:?}");
        assert!(has(&o, [(256.0, 31.0), (0.0, 31.0)]), "{o:?}");
    }

    #[test]
    fn a_mode_7_plane_that_does_not_wrap_clips_its_outline() {
        let mut snap = mode(7);
        snap.m7sel = 0x80;
        snap.m7_scroll = (900, 0);
        let o = screen_outline(&snap, 0);
        assert!(has(&o, [(900.0, 1.0), (1024.0, 1.0)]), "{o:?}");
        assert!(
            !o.iter().any(|s| s[0].0 < 900.0 && s[1].0 < 900.0),
            "nothing wrapped: {o:?}"
        );
    }
}

#[cfg(test)]
mod sprites_tests {
    use super::test_support::*;
    use super::*;

    /// Sprite `i`: low table X/Y/tile/attributes, high table X bit 8 and size.
    fn set_sprite(
        snap: &mut SnesPpuViewerSnapshot,
        i: usize,
        x: i32,
        y: u8,
        tile: u16,
        attr: u8,
        large: bool,
    ) {
        let x = (x & 0x1FF) as u16;
        snap.oam[i * 4] = x as u8;
        snap.oam[i * 4 + 1] = y;
        snap.oam[i * 4 + 2] = tile as u8;
        snap.oam[i * 4 + 3] = attr | (tile >> 8) as u8;
        let hi = 0x200 + i / 4;
        let shift = (i % 4) * 2;
        snap.oam[hi] &= !(3 << shift);
        snap.oam[hi] |= (((x >> 8) as u8) | (u8::from(large) << 1)) << shift;
    }

    /// Every sprite parked below the screen.
    fn parked() -> SnesPpuViewerSnapshot {
        let mut snap = blank();
        for i in 0..SPRITE_COUNT {
            set_sprite(&mut snap, i, 0, 240, 0, 0, false);
        }
        snap
    }

    #[test]
    fn obsel_chooses_the_two_sizes() {
        let mut snap = blank();
        assert_eq!(sprite_sizes(&snap), ((8, 8), (16, 16)));
        snap.obsel = 0xA0; // size pair 5
        assert_eq!(sprite_sizes(&snap), ((32, 32), (64, 64)));
        snap.obsel = 0xC0;
        assert_eq!(sprite_sizes(&snap), ((16, 32), (32, 64)));
    }

    #[test]
    fn oam_decodes_position_size_tile_palette_priority_and_flips() {
        let mut snap = parked();
        set_sprite(
            &mut snap,
            21,
            -8,
            96,
            0x142,
            0xC0 | (3 << 1) | (2 << 4),
            true,
        );
        let s = sprite_info(&snap, 21);
        assert_eq!((s.x, s.y), (-8, 96));
        assert!(s.large);
        assert_eq!((s.width, s.height), (16, 16));
        assert_eq!(s.tile, 0x142);
        assert_eq!((s.palette, s.priority), (3, 2));
        assert!(s.hflip && s.vflip);
    }

    #[test]
    fn on_screen_means_some_of_the_box_meets_the_screen() {
        let mut snap = parked();
        assert!(!sprite_on_screen(&snap, 0), "parked at Y=240");
        set_sprite(&mut snap, 0, 250, 10, 0, 0, false);
        assert!(sprite_on_screen(&snap, 0), "partly on at the right");
        set_sprite(&mut snap, 0, -7, 10, 0, 0, false);
        assert!(sprite_on_screen(&snap, 0), "one column on at the left");
        set_sprite(&mut snap, 0, -8, 10, 0, 0, false);
        assert!(!sprite_on_screen(&snap, 0));
        set_sprite(&mut snap, 0, 10, 252, 0, 0, false);
        assert!(sprite_on_screen(&snap, 0), "wraps onto the top");
        set_sprite(&mut snap, 0, 10, 224, 0, 0, false);
        assert!(!sprite_on_screen(&snap, 0), "below 224 lines");
    }

    #[test]
    fn the_header_counts_sprites_on_screen_and_names_both_sizes() {
        let mut snap = parked();
        assert_eq!(
            format_sprite_header(&snap),
            "128 sprites · 0 on screen · small 8×8, large 16×16"
        );
        for i in 0..23 {
            set_sprite(&mut snap, i, (i * 8) as i32, 20, 0, 0, false);
        }
        snap.obsel = 0x60; // 16×16, 32×32
        assert_eq!(
            format_sprite_header(&snap),
            "128 sprites · 23 on screen · small 16×16, large 32×32"
        );
        assert_eq!(TOO_MANY, "· too many on a line");
    }

    #[test]
    fn too_many_on_a_line_by_count_or_by_slivers() {
        let mut snap = parked();
        for i in 0..32 {
            set_sprite(&mut snap, i, (i % 32 * 8) as i32, 50, 0, 0, false);
        }
        assert!(!too_many_on_a_line(&snap), "32 is what the console draws");
        set_sprite(&mut snap, 32, 0, 55, 0, 0, false);
        assert!(too_many_on_a_line(&snap), "33 on lines 55–57");
        let mut snap = parked();
        for i in 0..9 {
            set_sprite(&mut snap, i, (i * 16) as i32, 100, 0, 0, true); // 2 slivers each
        }
        snap.obsel = 0x00; // large 16×16: 18 slivers
        assert!(!too_many_on_a_line(&snap));
        snap.obsel = 0x20; // large 32×32: 36 slivers
        assert!(too_many_on_a_line(&snap), "more than 34 slivers");
    }

    #[test]
    fn details_read_three_lines() {
        let mut snap = parked();
        set_sprite(
            &mut snap,
            21,
            88,
            96,
            0x042,
            (3 << 1) | (2 << 4) | 0x40,
            true,
        );
        assert_eq!(
            format_sprite_details(&snap, 21),
            [
                "Sprite 21 · X=88 Y=96",
                "16×16 (large) · tile 042 · palette 3",
                "priority 2 · flipped H",
            ]
        );
        for (attr, flip) in [
            (0x00, "not flipped"),
            (0x80, "flipped V"),
            (0xC0, "flipped H+V"),
        ] {
            set_sprite(&mut snap, 1, 0, 0, 0x1FF, attr, false);
            let lines = format_sprite_details(&snap, 1);
            assert_eq!(lines[1], "8×8 (small) · tile 1FF · palette 0");
            assert_eq!(lines[2], format!("priority 0 · {flip}"));
        }
    }

    #[test]
    fn an_off_screen_sprite_has_one_line() {
        let snap = parked();
        assert_eq!(format_sprite_details(&snap, 0), ["Sprite 0 · off screen"]);
    }

    #[test]
    fn a_sprite_picture_follows_the_name_base_gap_and_tile_layout() {
        let mut snap = parked();
        snap.obsel = 0x01 | (1 << 3); // names at word 0x2000, gap 1 → table 1 at +0x2000
        set_colour(&mut snap, 0, 0x7C00);
        set_colour(&mut snap, 128 + 16 + 1, 0x001F); // sprite palette 1 colour 1
        // Large 16×16 sprite of tile 0x0F: columns are 0x0F and 0x00 (no carry), rows +0x10.
        let word = |tile: usize| 0x2000 + tile * 16;
        set_word(&mut snap, word(0x0F), 0x0080); // pixel (0, 0) of the top-left char
        set_word(&mut snap, word(0x00), 0x0080); // top-right char: tile 0x00, not 0x10
        set_word(&mut snap, word(0x1F) + 1, 0x0080); // bottom-left char row 1
        set_sprite(&mut snap, 0, 0, 0, 0x0F, 1 << 1, true);
        let image = render_sprite(&snap, 0);
        assert_eq!((image.width, image.height), (16, 16));
        assert_eq!(pixel(&image, 0, 0), RED);
        assert_eq!(pixel(&image, 8, 0), RED);
        assert_eq!(pixel(&image, 0, 9), RED);
        assert_eq!(pixel(&image, 1, 0), BLUE, "colour 0 is the backdrop");
        // Name table 1: tile 0x100 reads from base + gap.
        set_word(&mut snap, 0x4000, 0x0080);
        set_sprite(&mut snap, 1, 0, 0, 0x100, (1 << 1) | 0x40, false);
        let image = render_sprite(&snap, 1);
        assert_eq!(pixel(&image, 7, 0), RED, "flipped H");
    }

    #[test]
    fn a_tall_sprite_flips_vertically_as_two_squares_as_the_console_does() {
        let mut snap = parked();
        snap.obsel = 0xC0; // small 16×32
        set_colour(&mut snap, 128 + 1, 0x001F);
        set_word(&mut snap, 0, 0x0080); // char 0 (top-left square), row 0, pixel 0
        set_sprite(&mut snap, 0, 0, 0, 0, 0x80, false);
        let image = render_sprite(&snap, 0);
        assert_eq!((image.width, image.height), (16, 32));
        assert_eq!(
            pixel(&image, 0, 15),
            RED,
            "mirrored within its 16-row square"
        );
        assert_ne!(pixel(&image, 0, 31), RED);
    }

    #[test]
    fn the_grid_is_16_by_8_squares_with_off_screen_ones_dark() {
        let mut snap = parked();
        set_colour(&mut snap, 128 + 1, 0x001F);
        set_word(&mut snap, 0, 0x00FF); // tile 0 row 0 all colour 1
        set_sprite(&mut snap, 17, 30, 30, 0, 0, false);
        let grid = render_sprite_grid(&snap);
        assert_eq!((grid.width, grid.height), (16 * 64, 8 * 64));
        assert_eq!(pixel(&grid, 0, 0), OFF_SCREEN_RGBA);
        // Sprite 17: second row, second square; 8×8 scaled ×8 from its corner.
        assert_eq!(pixel(&grid, 64 + 3, 64 + 3), RED);
    }
}

#[cfg(test)]
mod palettes_and_screen_tests {
    use super::test_support::*;
    use super::*;
    use crate::snes::ppu::viewer::ComposedScreens;

    #[test]
    fn the_readout_names_the_half_palette_colour_entry_value_and_channels() {
        let mut snap = blank();
        set_colour(&mut snap, 0x81, 0x7FE0);
        assert_eq!(
            format_colour_readout(&snap, Some(0x81)),
            "Sprites palette 0, colour 1 · CGRAM 81 · 7FE0 · R=0 G=31 B=31"
        );
        set_colour(&mut snap, 0x3A, 0x001F);
        assert_eq!(
            format_colour_readout(&snap, Some(0x3A)),
            "Backgrounds palette 3, colour 10 · CGRAM 3A · 001F · R=31 G=0 B=0"
        );
        assert_eq!(palette_colour(&snap, 0x3A), RED);
        assert_eq!(
            format_colour_readout(&snap, None),
            "Point at a colour to read its value."
        );
        assert_eq!(
            PALETTE_HALVES,
            [("Backgrounds", "palettes 0–7"), ("Sprites", "palettes 0–7")]
        );
    }

    #[test]
    fn colour_math_in_plain_words() {
        let mut snap = blank();
        assert_eq!(format_colour_math(&snap), "Colour math: off");
        snap.cgwsel = 0x02; // the sub screen
        snap.cgadsub = 0x40 | 0x01 | 0x02 | 0x20; // halved, BG1, BG2, backdrop
        assert_eq!(
            format_colour_math(&snap),
            "Colour math: add sub screen, halved · on BG1, BG2, backdrop"
        );
        snap.cgwsel = 0x00; // the fixed colour
        snap.cgadsub = 0x80 | 0x01 | 0x10; // subtract, BG1, Sprites
        snap.coldata = 4 | (4 << 5) | (8 << 10);
        assert_eq!(
            format_colour_math(&snap),
            "Colour math: subtract fixed colour R=4 G=4 B=8 · on BG1, Sprites"
        );
        snap.cgwsel = 0x30; // math never allowed
        assert_eq!(format_colour_math(&snap), "Colour math: off");
    }

    #[test]
    fn the_windows_line_names_only_what_a_window_masks() {
        let mut snap = blank();
        assert_eq!(format_windows(&snap), None);
        snap.w12sel = 0x02; // window 1 on BG1 …
        assert_eq!(
            format_windows(&snap),
            None,
            "… but TMW/TSW let it mask nothing"
        );
        snap.tmw = 0x01;
        assert_eq!(format_windows(&snap).as_deref(), Some("Windows: on BG1"));
        snap.wobjsel = 0x08 | 0x20; // window 2 on sprites, window 1 on colour
        snap.tsw = 0x10;
        snap.cgwsel = 0x10; // colour math prevented outside the colour window
        assert_eq!(
            format_windows(&snap).as_deref(),
            Some("Windows: on BG1, Sprites, colour math")
        );
        snap.w12sel = 0x01; // only the invert bit: no window
        assert_eq!(
            format_windows(&snap).as_deref(),
            Some("Windows: on Sprites, colour math")
        );
    }

    #[test]
    fn brightness_blank_and_ticks() {
        let mut snap = blank();
        assert_eq!(format_brightness(&snap), "Brightness: 15 of 15");
        snap.inidisp = 0x86;
        assert_eq!(format_brightness(&snap), "Brightness: 6 of 15");
        assert!(blanked(&snap));
        assert_eq!(
            BLANKED_NOTE,
            "The game has blanked the screen: the TV shows black."
        );
        snap.tm = 0x13;
        snap.ts = 0x04;
        assert_eq!(
            screen_layers(&snap, ScreenSide::Main),
            [true, true, false, false, true]
        );
        assert_eq!(
            screen_layers(&snap, ScreenSide::Sub),
            [false, false, true, false, false]
        );
        assert_eq!(SCREEN_LAYERS, ["BG1", "BG2", "BG3", "BG4", "Sprites"]);
        assert_eq!(ScreenSide::Main.name(), "Main screen");
        assert_eq!(ScreenSide::Sub.name(), "Sub screen");
    }

    #[test]
    fn screen_pictures_are_drawn_at_the_games_brightness() {
        let mut snap = blank();
        assert!(render_screen(&snap, ScreenSide::Main).is_none());
        snap.screens = Some(ComposedScreens {
            width: 256,
            height: 224,
            main: vec![0x001F; 256 * 224],
            sub: vec![0x03E0; 256 * 224],
        });
        let main = render_screen(&snap, ScreenSide::Main).unwrap();
        assert_eq!((main.width, main.height), (256, 224));
        assert_eq!(pixel(&main, 5, 5), RED);
        assert_eq!(
            pixel(&render_screen(&snap, ScreenSide::Sub).unwrap(), 0, 0),
            GREEN
        );
        snap.inidisp = 0x86; // blanked, brightness 6: drawn, dimmed
        assert_eq!(
            pixel(&render_screen(&snap, ScreenSide::Main).unwrap(), 5, 5),
            [99, 0, 0, 255]
        );
    }
}

#[cfg(test)]
mod screen_cache_tests {
    use super::test_support::*;
    use super::*;
    use crate::snes::ppu::viewer::ComposedScreens;

    fn composed(colour: u16) -> ComposedScreens {
        ComposedScreens {
            width: 256,
            height: 224,
            main: vec![colour; 256 * 224],
            sub: vec![0; 256 * 224],
        }
    }

    #[test]
    fn a_paused_game_is_composed_once_and_reused_until_it_moves() {
        let mut cache = ScreenCache::default();
        assert!(cache.needs_compose(1000));
        let mut first = blank();
        first.screens = Some(composed(7));
        cache.keep(&mut first, 1000);
        assert!(!cache.needs_compose(1000), "paused: nothing moved");
        let mut again = blank();
        cache.keep(&mut again, 1000);
        assert_eq!(again.screens, Some(composed(7)), "the copy is reused");
        assert!(cache.needs_compose(1004), "a step moved the game");
        let mut moved = blank();
        cache.keep(&mut moved, 1004);
        assert_eq!(moved.screens, None, "never another clock's screens");
    }
}
