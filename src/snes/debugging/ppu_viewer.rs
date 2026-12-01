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
const TILES_PER_ROW: usize = 32;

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

/// The width and height of the Tiles picture: 32 tiles to a row.
pub fn tiles_size(format: TileFormat) -> (usize, usize) {
    (TILES_PER_ROW * 8, format.count() / TILES_PER_ROW * 8)
}

/// All of video memory as tiles in `format`, 32 to a row; colour 0 is the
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
    fn tiles_cover_all_of_video_memory_32_to_a_row() {
        assert_eq!(tiles_size(TileFormat::Four), (256, 1024));
        assert_eq!(tiles_size(TileFormat::Sixteen), (256, 512));
        assert_eq!(tiles_size(TileFormat::TwoFiftySix), (256, 256));
        assert_eq!(tiles_size(TileFormat::Mode7), (256, 64));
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
        let tile = tile_at(TileFormat::Sixteen, 2 * 8 + 3, 2 * 8 + 1).unwrap();
        assert_eq!((tile.number, tile.word), (0x42, 0x420));
        assert_eq!(format_tile_readout(Some(tile)), "Tile 042 · VRAM 0420");
        let tile = tile_at(TileFormat::Four, 0, 1023).unwrap();
        assert_eq!((tile.number, tile.word), (0xFE0, 0x7F00));
        assert_eq!(tile_at(TileFormat::Mode7, 8, 0).unwrap().word, 0x40);
        assert_eq!(tile_at(TileFormat::Mode7, 0, 64), None);
        assert_eq!(tile_at(TileFormat::Sixteen, 256, 0), None);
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
