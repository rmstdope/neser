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
