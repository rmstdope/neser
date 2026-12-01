//! The PPU's video state, copied out for the desktop debugger's SNES PPU
//! Viewer: video memory, colour memory, OAM and the registers that say how
//! they are drawn, plus (on request) the main and sub screens composed by the
//! PPU's own resolver. Nothing here changes the game's PPU.
//!
//! Decoding of what is copied lives in `crate::snes::debugging::ppu_viewer`.

use super::{Ppu, SCREEN_WIDTH, ScanPosition, VISIBLE_DOT_START, VISIBLE_LINE_START};

/// The main and sub screen as the PPU composes them, 15-bit BGR555, row by
/// row, `width` × `height`. Main is the main screen's layers before colour
/// math; sub is the sub screen's layers over the fixed colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedScreens {
    pub width: usize,
    pub height: usize,
    pub main: Vec<u16>,
    pub sub: Vec<u16>,
}

/// The PPU's video state, copied for the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PpuVideoState {
    /// 64 KiB of video memory (32K words, little-endian).
    pub vram: Vec<u8>,
    /// 512 bytes of colour memory (256 BGR555 words).
    pub cgram: Vec<u8>,
    /// 544 bytes of OAM: the 512-byte low table, then the 32-byte high table.
    pub oam: Vec<u8>,
    /// BGMODE bits 0–2.
    pub bg_mode: u8,
    /// BGMODE bit 3: BG3 in front in mode 1.
    pub bg3_priority: bool,
    /// BGMODE bits 4–7: 16×16 tiles per layer.
    pub bg_tile_size_16: [bool; 4],
    /// BGnSC: map base in words.
    pub bg_tilemap_base: [u16; 4],
    /// BGnSC bits 0–1: 0 = 32×32, 1 = 64×32, 2 = 32×64, 3 = 64×64 tiles.
    pub bg_screen_size: [u8; 4],
    /// BG12NBA/BG34NBA: character base in words.
    pub bg_char_base: [u16; 4],
    /// BGnHOFS, BGnVOFS (10 bits).
    pub bg_hofs: [u16; 4],
    pub bg_vofs: [u16; 4],
    pub tm: u8,
    pub ts: u8,
    pub tmw: u8,
    pub tsw: u8,
    pub w12sel: u8,
    pub w34sel: u8,
    pub wobjsel: u8,
    pub cgwsel: u8,
    pub cgadsub: u8,
    /// COLDATA's fixed colour, BGR555.
    pub coldata: u16,
    pub inidisp: u8,
    pub obsel: u8,
    pub setini: u8,
    /// M7A–M7D, signed 8.8.
    pub m7: [i16; 4],
    /// M7X, M7Y, M7HOFS, M7VOFS, sign-extended from 13 bits.
    pub m7_centre: (i16, i16),
    pub m7_scroll: (i16, i16),
    pub m7sel: u8,
    /// The first sprite in priority order (OAMADD with rotation on, else 0).
    pub first_sprite: u8,
    /// Visible lines: 224, or 239 with overscan.
    pub screen_height: usize,
    /// The composed screens, when asked for.
    pub screens: Option<ComposedScreens>,
}

impl Ppu {
    /// Copy the video state now; with `with_screens`, also compose the main
    /// and sub screens (a whole frame of work, so only when shown).
    pub fn video_state(&self, with_screens: bool) -> PpuVideoState {
        let s13 = |v: u16| (((v & 0x1FFF) << 3) as i16) >> 3;
        PpuVideoState {
            vram: self.vram.clone(),
            cgram: self.cgram.clone(),
            oam: self.oam.clone(),
            bg_mode: self.bg_mode,
            bg3_priority: self.bg3_priority,
            bg_tile_size_16: self.bg_tile_size_16,
            bg_tilemap_base: self.bg_tilemap_base,
            bg_screen_size: self.bg_screen_size,
            bg_char_base: self.bg_char_base,
            bg_hofs: self.bg_hofs.map(|v| v & 0x3FF),
            bg_vofs: self.bg_vofs.map(|v| v & 0x3FF),
            tm: self.tm,
            ts: self.ts,
            tmw: self.tmw,
            tsw: self.tsw,
            w12sel: self.w12sel,
            w34sel: self.w34sel,
            wobjsel: self.wobjsel,
            cgwsel: self.cgwsel,
            cgadsub: self.cgadsub,
            coldata: self.coldata & 0x7FFF,
            inidisp: self.inidisp,
            obsel: self.obsel,
            setini: self.setini,
            m7: [self.m7a, self.m7b, self.m7c, self.m7d].map(|v| v as i16),
            m7_centre: (s13(self.m7x), s13(self.m7y)),
            m7_scroll: (s13(self.m7hofs), s13(self.m7vofs)),
            m7sel: self.m7sel,
            first_sprite: self.obj_first_sprite_index(),
            screen_height: self.active_screen_height(),
            screens: with_screens.then(|| self.compose_screens()),
        }
    }

    /// Run a copy of the PPU through one frame from the top, with forced
    /// blank lifted (the picture as it will show once the game lets go) and
    /// the sub screen always resolved, keeping each visible line's main and
    /// sub pixels as the renderer resolved them.
    fn compose_screens(&self) -> ComposedScreens {
        let mut ppu = self.clone();
        ppu.inidisp &= 0x7F;
        // CGWSEL bit 1: resolve the sub screen's layers even when the game
        // blends with the fixed colour (the resolver skips them otherwise).
        ppu.cgwsel |= 0x02;
        ppu.position = ScanPosition {
            scanline: ppu.effective_scanlines_per_frame() - 1,
            dot: 0,
        };
        ppu.master_cycle_accumulator = 0;
        let height = ppu.active_screen_height();
        let mut main = vec![0; SCREEN_WIDTH * height];
        let mut sub = vec![0; SCREEN_WIDTH * height];
        let line_done = VISIBLE_DOT_START + SCREEN_WIDTH as u16;
        let mut y = 0;
        // Two frames' worth of clocks bounds the loop whatever the timing.
        let mut budget = 2 * 1368 * 313;
        while y < height && budget > 0 {
            ppu.tick();
            budget -= 1;
            let at = ppu.position;
            if at.scanline == VISIBLE_LINE_START + y as u16 && at.dot == line_done {
                let row = y * SCREEN_WIDTH;
                for x in 0..SCREEN_WIDTH {
                    main[row + x] = ppu.line_main[x].color;
                    sub[row + x] = ppu.line_sub[x].color;
                }
                y += 1;
            }
        }
        ComposedScreens {
            width: SCREEN_WIDTH,
            height,
            main,
            sub,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DOTS_PER_SCANLINE, MASTER_CYCLES_PER_DOT, NTSC_SCANLINES_PER_FRAME};
    use super::*;

    fn render_full_frame(ppu: &mut Ppu) {
        let ticks =
            DOTS_PER_SCANLINE as u32 * NTSC_SCANLINES_PER_FRAME as u32 * MASTER_CYCLES_PER_DOT;
        for _ in 0..ticks {
            ppu.tick();
        }
    }

    fn set_cgram(ppu: &mut Ppu, index: u8, bgr: u16) {
        ppu.write_register(0x2121, index);
        ppu.write_register(0x2122, (bgr & 0xFF) as u8);
        ppu.write_register(0x2122, (bgr >> 8) as u8);
    }

    fn set_obj(ppu: &mut Ppu, i: usize, x: u16, y: u8, tile: u8, attr: u8) {
        ppu.set_oam_byte(i * 4, (x & 0xFF) as u8);
        ppu.set_oam_byte(i * 4 + 1, y);
        ppu.set_oam_byte(i * 4 + 2, tile);
        ppu.set_oam_byte(i * 4 + 3, attr);
        let hi = 0x200 + (i >> 2);
        let shift = (i & 3) * 2;
        let byte = ppu.oam_byte(hi) & !(0b11 << shift);
        ppu.set_oam_byte(hi, byte | ((((x >> 8) & 1) as u8) << shift));
    }

    /// Fill an 8×8 4bpp tile at word `word` with one colour index.
    fn solid_4bpp(ppu: &mut Ppu, word: u16, colour: u8) {
        let base = (word as usize) << 1;
        for row in 0..8 {
            let r = base + row * 2;
            for (plane, off) in [(0, 0), (1, 1), (2, 16), (3, 17)] {
                let v = if colour & (1 << plane) != 0 { 0xFF } else { 0 };
                ppu.set_vram_byte(r + off, v);
            }
        }
    }

    /// Mode 1: BG1 tile 1 (colour 2 = 0x0BBB) at map (0,0) and (3,2), on the
    /// main screen; BG2 tile 1 everywhere on the sub screen (colour 0x0222
    /// through palette 1); sprite 0 at (40, 30) in 0x0CCC; backdrop 0x0111.
    fn scene() -> Ppu {
        let mut ppu = Ppu::new();
        ppu.write_register(0x2100, 0x0F); // display on, full brightness
        ppu.write_register(0x2105, 0x01); // mode 1
        ppu.write_register(0x2107, 0x10); // BG1SC: map at word 0x1000
        ppu.write_register(0x2108, 0x14); // BG2SC: map at word 0x1400
        ppu.write_register(0x210B, 0x00); // BG1/BG2 characters at word 0
        ppu.write_register(0x2101, 0x02); // OBSEL: 8×8/16×16, names at word 0x4000
        for i in 0..128 {
            set_obj(&mut ppu, i, 0, 240, 0, 0);
        }
        set_cgram(&mut ppu, 0, 0x0111);
        set_cgram(&mut ppu, 2, 0x0BBB);
        set_cgram(&mut ppu, 16 + 3, 0x0222);
        set_cgram(&mut ppu, 128 + 1, 0x0CCC);
        solid_4bpp(&mut ppu, 16, 2); // BG tile 1, colour 2
        solid_4bpp(&mut ppu, 32, 3); // BG tile 2, colour 3
        solid_4bpp(&mut ppu, 0x4000, 1); // sprite tile 0, colour 1
        let entry = |ppu: &mut Ppu, word: usize, value: u16| {
            ppu.set_vram_byte(word * 2, value as u8);
            ppu.set_vram_byte(word * 2 + 1, (value >> 8) as u8);
        };
        entry(&mut ppu, 0x1000, 1);
        entry(&mut ppu, 0x1000 + 2 * 32 + 3, 1);
        for i in 0..32 * 32 {
            entry(&mut ppu, 0x1400 + i, 2 | (1 << 10)); // tile 2, palette 1
        }
        set_obj(&mut ppu, 0, 40, 30, 0, 0x30);
        ppu.write_register(0x212C, 0x11); // main: BG1 + sprites
        ppu.write_register(0x212D, 0x02); // sub: BG2
        ppu
    }

    fn pixel(screen: &[u16], width: usize, x: usize, y: usize) -> u16 {
        screen[y * width + x]
    }

    #[test]
    fn video_state_copies_memory_and_registers() {
        let mut ppu = scene();
        ppu.write_register(0x210F, 0x60); // BG2HOFS = 0x160 & 0x3FF
        ppu.write_register(0x210F, 0x01);
        ppu.write_register(0x2130, 0x02);
        ppu.write_register(0x2131, 0x43);
        ppu.write_register(0x2132, 0x24); // red 4
        ppu.write_register(0x2132, 0x48); // green 8
        ppu.write_register(0x211A, 0xC1);
        ppu.write_register(0x211B, 0x00); // M7A = 0x0100
        ppu.write_register(0x211B, 0x01);

        let state = ppu.video_state(false);

        assert_eq!(state.vram.len(), 0x10000);
        assert_eq!(state.cgram.len(), 0x200);
        assert_eq!(state.oam.len(), 0x220);
        assert_eq!(state.vram[0x2000], 1);
        assert_eq!(state.cgram[4], 0xBB);
        assert_eq!(state.oam[0], 40);
        assert_eq!(state.bg_mode, 1);
        assert_eq!(state.bg_tilemap_base[0], 0x1000);
        assert_eq!(state.bg_tilemap_base[1], 0x1400);
        assert_eq!(state.bg_hofs[1], 0x160);
        assert_eq!((state.tm, state.ts), (0x11, 0x02));
        assert_eq!((state.cgwsel, state.cgadsub), (0x02, 0x43));
        assert_eq!(state.coldata, 4 | (8 << 5));
        assert_eq!(state.inidisp, 0x0F);
        assert_eq!(state.obsel, 0x02);
        assert_eq!(state.m7sel, 0xC1);
        assert_eq!(state.m7[0], 0x100);
        assert_eq!(state.screen_height, 224);
        assert!(state.screens.is_none(), "screens only when asked for");
    }

    #[test]
    fn composed_main_screen_is_the_frame_the_ppu_draws() {
        let mut ppu = scene();
        let screens = ppu.video_state(true).screens.expect("asked for");
        assert_eq!((screens.width, screens.height), (256, 224));
        render_full_frame(&mut ppu);
        render_full_frame(&mut ppu);
        let rgb = ppu.screen_snapshot_rgb();
        let expand = |c: u16| {
            let e = |v: u16| ((v << 3) | (v >> 2)) as u8;
            [e(c & 0x1F), e((c >> 5) & 0x1F), e((c >> 10) & 0x1F)]
        };
        for y in 0..224 {
            for x in 0..256 {
                let i = (y * 256 + x) * 3;
                assert_eq!(
                    expand(pixel(&screens.main, 256, x, y)),
                    [rgb[i], rgb[i + 1], rgb[i + 2]],
                    "at ({x}, {y})"
                );
            }
        }
        assert_eq!(pixel(&screens.main, 256, 0, 0), 0x0BBB);
        assert_eq!(pixel(&screens.main, 256, 44, 34), 0x0CCC, "the sprite");
        assert_eq!(pixel(&screens.main, 256, 100, 100), 0x0111, "backdrop");
    }

    #[test]
    fn the_sub_screen_is_composed_even_when_the_game_blends_the_fixed_colour() {
        let mut ppu = scene();
        ppu.write_register(0x2130, 0x00); // CGWSEL: math with the fixed colour
        ppu.write_register(0x2132, 0x3F); // fixed colour: red 31
        let screens = ppu.video_state(true).screens.unwrap();
        assert_eq!(pixel(&screens.sub, 256, 100, 100), 0x0222, "BG2 drawn");
        ppu.write_register(0x212D, 0x00); // nothing on the sub screen
        let screens = ppu.video_state(true).screens.unwrap();
        assert_eq!(pixel(&screens.sub, 256, 100, 100), 0x001F, "fixed colour");
    }

    #[test]
    fn forced_blank_is_composed_as_it_will_show() {
        let mut ppu = scene();
        ppu.write_register(0x2100, 0x80);
        let state = ppu.video_state(true);
        assert_eq!(state.inidisp, 0x80);
        let screens = state.screens.unwrap();
        assert_eq!(pixel(&screens.main, 256, 0, 0), 0x0BBB);
        assert_eq!(pixel(&screens.main, 256, 44, 34), 0x0CCC);
    }

    #[test]
    fn composing_leaves_the_games_ppu_as_it_was() {
        let mut ppu = scene();
        for _ in 0..5000 {
            ppu.tick();
        }
        let before = ppu.video_state(false);
        let position = ppu.position();
        let rgb = ppu.screen_snapshot_rgb();
        let _ = ppu.video_state(true);
        assert_eq!(ppu.video_state(false), before);
        assert_eq!(ppu.position(), position);
        assert_eq!(ppu.screen_snapshot_rgb(), rgb);
    }

    #[test]
    fn an_overscan_frame_has_239_lines() {
        let mut ppu = scene();
        ppu.write_register(0x2133, 0x04);
        let state = ppu.video_state(true);
        assert_eq!(state.screen_height, 239);
        assert_eq!(state.screens.unwrap().height, 239);
    }
}
