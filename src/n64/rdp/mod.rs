//! The RDP (Reality Display Processor): the command interface and the rectangles of FILL and COPY
//! mode (nr-qwhh.7).
//!
//! Specification: n64brew `Reality Display Processor`, `/Interface` (the DPC registers, 0x04100000)
//! and `/Commands`. A program writes DPC_START and DPC_END; the RDP fetches the 64-bit commands
//! between them from RDRAM (or the RSP's DMEM through XBUS) and runs them. Commands run to
//! completion when fetched: nothing in the drawing depends on the pipeline's timing. Triangles
//! (`triangle.rs`) and the pixel pipeline of 1-cycle and 2-cycle mode (`pipeline.rs`: texture
//! fetch, combiner, blender, Z buffer) are nr-qwhh.8's. Texture Rectangle Flip is fetched and
//! ignored: no test pins its step axes down.

mod capture;
mod coverage;
mod lod;
mod pipeline;
mod plan;
mod raster;
mod tmem;
mod triangle;

pub use capture::ListCapture;

use crate::n64::rdram::Rdram;
use tmem::Tmem;

/// The cycle types of Set Other Modes (bits 53:52).
const CYCLE_COPY: u32 = 2;
const CYCLE_FILL: u32 = 3;

const STATUS_XBUS: u32 = 1;
const STATUS_FREEZE: u32 = 2;
const STATUS_FLUSH: u32 = 4;
const STATUS_PIPE_BUSY: u32 = 1 << 5;
const STATUS_GCLK: u32 = 1 << 3;
const STATUS_CBUF_READY: u32 = 1 << 7;
const STATUS_START_PENDING: u32 = 1 << 10;

/// A colour or texture image: where it is, its pixel size (0 = 4 bit .. 3 = 32 bit) and width in
/// pixels.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Image {
    pub size: u32,
    pub width: u32,
    pub addr: u32,
}

/// One of the eight tile descriptors (Set Tile, Set Tile Size and the load commands).
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Tile {
    pub format: u32,
    pub size: u32,
    /// Row length in 64-bit TMEM words.
    pub line: u32,
    /// Start in 64-bit TMEM words.
    pub tmem: u32,
    pub palette: u32,
    pub clamp: [bool; 2],
    pub mirror: [bool; 2],
    pub mask: [u32; 2],
    pub shift: [u32; 2],
    /// Upper-left and lower-right in u10.2 texels.
    pub sl: u32,
    pub tl: u32,
    pub sh: u32,
    pub th: u32,
}

/// The RDP.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Rdp {
    start: u32,
    end: u32,
    current: u32,
    status: u32,
    start_pending: bool,
    pipe_busy: bool,
    scissor: [u32; 4],
    cycle_type: u32,
    tlut_en: bool,
    alpha_compare: bool,
    /// The RCP's time at this moment, in thirds of an RDP cycle (two per CPU cycle). The owner sets
    /// it before a read: the RDP's clock counter, DPC_CLOCK, is this over three, in 24 bits.
    #[serde(default)]
    pub(crate) clock3: u64,
    color_image: Image,
    texture_image: Image,
    fill_color: u32,
    regs: pipeline::Regs,
    tiles: [Tile; 8],
    tmem: Tmem,
    /// RDRAM's hidden ninth bits, which hold the low two coverage bits of 16-bit pixels and the
    /// low two dz code bits of Z buffer words, by halfword. A CPU write does not change them; see
    /// `pipeline::z_hidden` for one the RDP never wrote.
    hidden: std::cell::RefCell<Vec<u8>>,
    /// The blender's memory colour register (see `pipeline::Target::last_memory`); a primitive's
    /// first pixel sees what the one before it left.
    last_memory: std::cell::Cell<([u8; 3], u32)>,
    /// The stored dz code of the pixel drawn last (see `pipeline::Target::last_dz`). Left out of
    /// save states, whose layout it would change: the first pixel after a load sees 0.
    #[serde(skip)]
    last_dz: std::cell::Cell<u8>,
    /// The command list being recorded, if one was asked for.
    #[serde(skip)]
    capture: Option<Box<ListCapture>>,
}

impl Default for Rdp {
    fn default() -> Self {
        Self::new()
    }
}

/// How many 64-bit words the command starting with `first` takes.
fn command_words(first: u64) -> usize {
    let op = (first >> 56) as u32 & 0x3F;
    match op {
        // Fill Triangle: the 4-word base, then 8 words of shade, 8 of texture and 2 of depth.
        0x08..=0x0F => {
            4 + if op & 4 != 0 { 8 } else { 0 }
                + if op & 2 != 0 { 8 } else { 0 }
                + if op & 1 != 0 { 2 } else { 0 }
        }
        0x24 | 0x25 => 2,
        _ => 1,
    }
}

impl Rdp {
    pub fn new() -> Self {
        Self {
            start: 0,
            end: 0,
            current: 0,
            status: 0,
            start_pending: false,
            pipe_busy: false,
            scissor: [0; 4],
            cycle_type: 0,
            tlut_en: false,
            alpha_compare: false,
            clock3: 0,
            color_image: Image::default(),
            texture_image: Image::default(),
            fill_color: 0,
            regs: pipeline::Regs::default(),
            tiles: [Tile::default(); 8],
            tmem: Tmem::new(),
            hidden: Default::default(),
            last_memory: Default::default(),
            last_dz: Default::default(),
            capture: None,
        }
    }

    /// Records the commands from the next one up to the next Sync Full.
    pub(crate) fn capture_first_list(&mut self) {
        self.capture = Some(Box::default());
    }

    /// The recorded list, once its Sync Full has run.
    pub(crate) fn take_capture(&mut self) -> Option<ListCapture> {
        if !self.capture.as_ref()?.is_complete() {
            return None;
        }
        self.capture.take().map(|c| *c)
    }

    /// The hidden bits by halfword, which the video interface scans out with the frame
    /// buffer; a halfword past the end, or never written, reads 3 in its low two bits.
    pub(crate) fn hidden_bits(&self) -> std::cell::Ref<'_, Vec<u8>> {
        self.hidden.borrow()
    }

    /// A DPC register read; the window mirrors every 0x20 bytes.
    pub fn read(&self, addr: u32) -> u32 {
        match (addr >> 2) & 7 {
            0 => self.start,
            1 => self.end,
            2 => self.current,
            3 => {
                self.status
                    | STATUS_CBUF_READY
                    | if self.pipe_busy {
                        STATUS_PIPE_BUSY | STATUS_GCLK
                    } else {
                        0
                    }
                    | if self.start_pending {
                        STATUS_START_PENDING
                    } else {
                        0
                    }
            }
            // DPC_CLOCK counts RDP cycles, 3 per 2 CPU cycles, and wraps at 24 bits.
            4 => ((self.clock3 / 3) & 0x00FF_FFFF) as u32,
            _ => 0,
        }
    }

    /// A DPC register write. Writing DPC_END (or clearing FREEZE) runs what the RDP can fetch;
    /// the result is true when a Sync Full ran, which raises the DP interrupt.
    pub fn write(&mut self, addr: u32, value: u32, rdram: &mut Rdram, dmem: &[u8]) -> bool {
        match (addr >> 2) & 7 {
            // A second START write is ignored until END has been written (nemu64-test).
            0 => {
                if !self.start_pending {
                    self.start = value & 0x00FF_FFF8;
                    self.start_pending = true;
                }
                false
            }
            1 => {
                self.end = value & 0x00FF_FFF8;
                if self.start_pending {
                    self.current = self.start;
                    self.start_pending = false;
                }
                // Even a transfer of no commands starts the pipeline: PIPE_BUSY until a Sync Full.
                self.pipe_busy = true;
                self.process(rdram, dmem)
            }
            3 => {
                let was_frozen = self.status & STATUS_FREEZE != 0;
                for (set, clear, bit) in [
                    (2, 1, STATUS_XBUS),
                    (8, 4, STATUS_FREEZE),
                    (32, 16, STATUS_FLUSH),
                ] {
                    if value & set != 0 && value & clear == 0 {
                        self.status |= bit;
                    } else if value & clear != 0 && value & set == 0 {
                        self.status &= !bit;
                    }
                }
                // Clearing FLUSH does not resume a transfer: only a new DPC_END (or the end of a
                // freeze) does.
                if value & (1 << 7) != 0 {
                    self.pipe_busy = false;
                }
                was_frozen && self.status & STATUS_FREEZE == 0 && self.process(rdram, dmem)
            }
            _ => false,
        }
    }

    /// Fetches and runs the commands from DPC_CURRENT up to DPC_END. A command that is not yet
    /// complete up to DPC_END waits for a later write of DPC_END.
    fn process(&mut self, rdram: &mut Rdram, dmem: &[u8]) -> bool {
        let mut synced = false;
        if self.status & (STATUS_FREEZE | STATUS_FLUSH) != 0 {
            return false;
        }
        let xbus = self.status & STATUS_XBUS != 0;
        let fetch = |rdram: &Rdram, addr: u32| -> Option<u64> {
            if xbus {
                let a = addr as usize & 0xFFF;
                return Some(u64::from_be_bytes(dmem.get(a..a + 8)?.try_into().ok()?));
            }
            let a = addr as usize;
            Some(u64::from(rdram.get32(a)?) << 32 | u64::from(rdram.get32(a + 4)?))
        };
        while self.current < self.end {
            let Some(first) = fetch(rdram, self.current) else {
                break;
            };
            let words = command_words(first);
            if self.current + 8 * words as u32 > self.end {
                break;
            }
            let mut cmd = [0u64; 22];
            cmd[0] = first;
            for (i, w) in cmd.iter_mut().enumerate().take(words).skip(1) {
                *w = fetch(rdram, self.current + 8 * i as u32).unwrap_or(0);
            }
            self.current += 8 * words as u32;
            self.pipe_busy = true;
            if let Some(capture) = &mut self.capture {
                capture.before_command(&cmd[..words], rdram);
            }
            let sync_full = self.execute(&cmd[..words], rdram);
            if sync_full && let Some(capture) = &mut self.capture {
                capture.sync_full(rdram);
            }
            synced |= sync_full;
        }
        synced
    }

    /// Runs one command; true for Sync Full.
    fn execute(&mut self, cmd: &[u64], rdram: &mut Rdram) -> bool {
        let (w0, w1) = (cmd[0], cmd.get(1).copied().unwrap_or(0));
        let field = |hi: u32, lo: u32| ((w0 >> lo) & ((1u64 << (hi - lo + 1)) - 1)) as u32;
        match field(61, 56) {
            0x08..=0x0F => self.triangle(cmd, rdram),
            0x24 | 0x25 => self.texture_rectangle(w0, w1, rdram),
            0x2C => {
                let k = |lo: u32| {
                    let v = ((w0 >> lo) & 0x1FF) as i32;
                    ((v << 23) >> 23) * 2 + 1
                };
                self.regs.convert = [k(45), k(36), k(27), k(18)];
                self.regs.k4 = field(17, 9) as i32;
                self.regs.k5 = field(8, 0) as i32;
            }
            0x2B => {
                self.regs.key_center[0] = field(15, 8) as i32;
                self.regs.key_scale[0] = field(7, 0) as i32;
            }
            0x2A => {
                self.regs.key_center[1] = field(31, 24) as i32;
                self.regs.key_scale[1] = field(23, 16) as i32;
                self.regs.key_center[2] = field(15, 8) as i32;
                self.regs.key_scale[2] = field(7, 0) as i32;
            }
            0x2E => {
                self.regs.prim_z = field(31, 16);
                self.regs.prim_dz = field(15, 0);
            }
            0x38 => self.regs.fog = (w0 as u32).to_be_bytes(),
            0x39 => self.regs.blend = (w0 as u32).to_be_bytes(),
            0x3A => {
                self.regs.prim = (w0 as u32).to_be_bytes();
                self.regs.prim_lod_frac = field(39, 32) as u8;
                self.regs.prim_min_level = field(44, 40) as u8;
            }
            0x3B => self.regs.env = (w0 as u32).to_be_bytes(),
            0x3C => self.regs.combine = w0,
            0x3E => self.regs.z_image = field(23, 0),
            0x29 => {
                self.pipe_busy = false;
                return true;
            }
            0x2D => self.scissor = [field(55, 44), field(43, 32), field(23, 12), field(11, 0)],
            0x2F => {
                self.regs.modes = w0;
                self.cycle_type = field(53, 52);
                self.tlut_en = field(47, 47) == 1;
                self.alpha_compare = field(0, 0) == 1;
            }
            0x30 => {
                let (t, sl, tl, sh, th) = self.load_args(w0);
                self.tmem
                    .load_tlut(&self.texture_image, rdram, sl, tl, sh, self.tiles[t]);
                self.set_tile_size(t, sl, tl, sh, th);
            }
            0x32 => {
                let (t, sl, tl, sh, th) = self.load_args(w0);
                self.set_tile_size(t, sl, tl, sh, th);
            }
            0x33 => {
                let (t, sl, tl, sh, dxt) = self.load_args(w0);
                self.tmem
                    .load_block(&self.texture_image, rdram, self.tiles[t], (sl, tl, sh), dxt);
                self.set_tile_size(t, sl, tl, sh, dxt);
            }
            0x34 => {
                let (t, sl, tl, sh, th) = self.load_args(w0);
                self.tmem.load_tile(
                    &self.texture_image,
                    rdram,
                    self.tiles[t],
                    [sl >> 2, tl >> 2, sh >> 2, th >> 2],
                );
                self.set_tile_size(t, sl, tl, sh, th);
            }
            0x35 => {
                let t = &mut self.tiles[field(26, 24) as usize];
                t.format = field(55, 53);
                t.size = field(52, 51);
                t.line = field(49, 41);
                t.tmem = field(40, 32);
                t.palette = field(23, 20);
                t.clamp = [field(9, 9) == 1, field(19, 19) == 1];
                t.mirror = [field(8, 8) == 1, field(18, 18) == 1];
                t.mask = [field(7, 4), field(17, 14)];
                t.shift = [field(3, 0), field(13, 10)];
            }
            0x36 => {
                if self.cycle_type == CYCLE_FILL {
                    self.fill_rectangle(
                        field(55, 44),
                        field(43, 32),
                        field(23, 12),
                        field(11, 0),
                        rdram,
                    );
                } else if self.cycle_type < 2 {
                    let target = self.target();
                    pipeline::draw_rect(
                        &target,
                        [field(23, 12), field(11, 0), field(55, 44), field(43, 32)],
                        0,
                        None,
                        rdram,
                    );
                }
            }
            0x37 => self.fill_color = w0 as u32,
            0x3D => self.texture_image = Self::image(w0),
            0x3F => self.color_image = Self::image(w0),
            _ => {}
        }
        false
    }

    fn image(w0: u64) -> Image {
        Image {
            size: (w0 >> 51) as u32 & 3,
            width: ((w0 >> 32) as u32 & 0x3FF) + 1,
            addr: w0 as u32 & 0x00FF_FFFF,
        }
    }

    /// The (tile, sl, tl, sh, th) of the load and tile-size commands.
    fn load_args(&self, w0: u64) -> (usize, u32, u32, u32, u32) {
        let f = |hi: u32, lo: u32| ((w0 >> lo) & ((1u64 << (hi - lo + 1)) - 1)) as u32;
        (
            f(26, 24) as usize,
            f(55, 44),
            f(43, 32),
            f(23, 12),
            f(11, 0),
        )
    }

    fn set_tile_size(&mut self, tile: usize, sl: u32, tl: u32, sh: u32, th: u32) {
        let t = &mut self.tiles[tile];
        (t.sl, t.tl, t.sh, t.th) = (sl, tl, sh, th);
    }

    fn fill_rectangle(&mut self, xl: u32, yl: u32, xh: u32, yh: u32, rdram: &mut Rdram) {
        raster::fill_rectangle(
            &self.color_image,
            self.fill_color,
            self.scissor,
            [xh, yh, xl, yl],
            rdram,
            &self.hidden,
        );
    }

    fn triangle(&mut self, cmd: &[u64], rdram: &mut Rdram) {
        let tri = triangle::Triangle::decode(cmd);
        if self.cycle_type == CYCLE_COPY {
            pipeline::draw_copy(&tri, &self.target(), rdram);
            return;
        }
        if self.cycle_type == CYCLE_FILL {
            raster::fill_triangle(
                &tri,
                &self.color_image,
                self.fill_color,
                self.scissor,
                rdram,
                &self.hidden,
            );
            return;
        }
        pipeline::draw(&tri, &self.target(), rdram);
    }

    fn texture_rectangle(&mut self, w0: u64, w1: u64, rdram: &mut Rdram) {
        let f = |hi: u32, lo: u32| ((w0 >> lo) & ((1u64 << (hi - lo + 1)) - 1)) as u32;
        let rect = [f(23, 12), f(11, 0), f(55, 44), f(43, 32)];
        match self.cycle_type {
            CYCLE_FILL => self.fill_rectangle(rect[2], rect[3], rect[0], rect[1], rdram),
            CYCLE_COPY if (w0 >> 56) & 0x3F == 0x24 => raster::copy_rectangle(
                &raster::CopyArgs {
                    color_image: self.color_image,
                    tile: self.tiles[f(26, 24) as usize],
                    tmem: &self.tmem,
                    tlut: self.tlut_en,
                    alpha_compare: self.alpha_compare,
                    scissor: self.scissor,
                    hidden: &self.hidden,
                    rect,
                    st: [(w1 >> 48) as i16, (w1 >> 32) as i16],
                    delta: [(w1 >> 16) as i16, w1 as i16],
                },
                rdram,
            ),
            _ if self.cycle_type < 2 && (w0 >> 56) & 0x3F == 0x24 => {
                let target = self.target();
                let delta = [(w1 >> 16) as i16 as i32, w1 as i16 as i32];
                pipeline::draw_rect(
                    &target,
                    rect,
                    f(26, 24) as usize,
                    Some(([(w1 >> 48) as i16 as i32, (w1 >> 32) as i16 as i32], delta)),
                    rdram,
                );
            }
            _ => {}
        }
    }

    fn target(&self) -> pipeline::Target<'_> {
        pipeline::Target {
            regs: &self.regs,
            color_image: self.color_image,
            tiles: &self.tiles,
            tmem: &self.tmem,
            scissor: self.scissor,
            hidden: &self.hidden,
            last_memory: &self.last_memory,
            last_dz: &self.last_dz,
        }
    }
}

#[cfg(test)]
mod pinned_tests;
#[cfg(test)]
mod tests;
