//! SNES PPU (Picture Processing Unit) emulation.
//!
//! The PPU is owned by [`crate::snes::bus::SnesSystemBus`], which advances it one master clock
//! per `tick()` and routes the `$2100-$213F` register file plus the PPU-owned CPU I/O ports
//! (`$4200` NMITIMEN, `$4201` WRIO, `$4210` RDNMI, `$4211` TIMEUP, `$4212` HVBJOY) to it.
//!
//! This module is organized into focused submodules:
//! - [`registers`] — register read/write dispatch and VRAM/CGRAM/OAM access.
//! - [`timing`] — dot/scanline counters, VBlank/NMI, and H/V counter latching.
//! - [`framebuffer`] — backdrop rendering and BGR555 -> RGB888 output.
//! - [`sprites`] — OBJ (sprite) evaluation, line buffer, and over-limit flags.
//! - [`save_state`] — PPU save-state capture/restore.
//! - [`viewer`] — the video state copied out for the debugger's PPU Viewer.

mod background;
mod framebuffer;
mod irq;
mod mode7;
mod mosaic;
mod registers;
mod save_state;
mod sprites;
mod timing;
pub mod viewer;

pub(super) use background::{BgColumnFetch, PixelSource, ScreenPixel, ScreenTarget, WindowLayer};

use crate::platform::config::RamInitMode;
use crate::platform::ram_init::initialize_ram;

pub(super) const VRAM_SIZE: usize = 0x10_000;
pub(super) const CGRAM_SIZE: usize = 0x200;
pub(super) const OAM_SIZE: usize = 0x220;

/// Visible framebuffer width in the common non-hires case.
pub(super) const SCREEN_WIDTH: usize = 256;
/// Visible framebuffer height in the common 224-line case.
pub(super) const SCREEN_HEIGHT: usize = 224;
/// Visible framebuffer height in tall-screen (239-line) mode.
pub(super) const SCREEN_HEIGHT_TALL: usize = 239;
/// Maximum framebuffer width supported by the SNES PPU.
pub(super) const SCREEN_WIDTH_MAX: usize = 512;
/// Maximum framebuffer height supported by the SNES PPU.
pub(super) const SCREEN_HEIGHT_MAX: usize = 478;
/// Lines cropped from the top of a 239-line overscan frame to produce the
/// Mesen2-compatible 224-line output window (NESER rows 7..231, Rust-exclusive).
/// Mesen2 centres the 224-line window inside the 239-line region, cutting 7 lines
/// from the top and 8 from the bottom (#3001, verified in #2879).
pub(super) const OVERSCAN_CROP_TOP: usize = 7;
/// First visible dot within a scanline (active display is dots 22..=277).
pub(super) const VISIBLE_DOT_START: u16 = 22;
/// First visible scanline (active display is lines 1..=224).
pub(super) const VISIBLE_LINE_START: u16 = 1;
/// Tile columns a BG fetches per line: 32 on screen plus one for the fine horizontal
/// scroll (Mesen2 `FetchTileData` runs to H=263, column `263 >> 3 = 32`).
pub(super) const BG_FETCH_COLUMNS: usize = 33;
/// Last dot of a line at which BG tile data is fetched (Mesen2 `RenderScanline`).
pub(super) const BG_FETCH_LAST_DOT: u16 = 263;

/// PPU1 (5C77) version number reported in STAT77 ($213E).
pub(super) const PPU1_VERSION: u8 = 1;
/// PPU2 (5C78) version number reported in STAT78 ($213F). Real consoles
/// overwhelmingly ship 5C78 revision 3; Mesen2 hardcodes 3 and ares
/// defaults to 3 (fixed from 1 while baselining byuu's test_oam, #2879).
pub(super) const PPU2_VERSION: u8 = 3;
/// CPU (5A22) version number reported in RDNMI ($4210).
pub(super) const CPU_VERSION: u8 = 2;

/// First VBlank scanline (NTSC, 224-line mode): the visible region is lines 1-224.
pub(super) const VBLANK_START_LINE: u16 = 225;
/// Dot at which the HBlank flag (HVBJOY bit 6) goes high (approximate; leading edge is a TODO).
pub(super) const HBLANK_START_DOT: u16 = 274;
/// Intra-line clock of H=32.5, the earliest point of the first VBlank scanline at which the
/// auto-joypad busy flag can rise (fullsnes: the read "begins between H=32.5 and H=95.5").
pub(super) const AUTO_JOYPAD_EARLIEST_BUSY_CLOCK: u64 = 130;
/// The auto-joypad read starts on a grid of this many absolute master clocks (fullsnes: "some
/// multiple of 256 cycles after the start of the previous read").
pub(super) const AUTO_JOYPAD_START_GRID: u64 = 256;
/// Master clocks between the auto-joypad latch strobe and the busy flag's rise: one step of the
/// sequencer in `crate::snes::input`, whose step 1 raises the flag.
pub(super) const AUTO_JOYPAD_STROBE_LEAD: u64 = crate::snes::input::AUTO_JOYPAD_STEP_CLOCKS as u64;

/// Master clocks per dot (normal-speed dots).
pub(super) const MASTER_CYCLES_PER_DOT: u32 = 4;
/// Dots per scanline.
pub(super) const DOTS_PER_SCANLINE: u16 = 341;
/// NTSC scanlines per frame.
pub(super) const NTSC_SCANLINES_PER_FRAME: u16 = 262;
/// PAL scanlines per frame.
pub(super) const PAL_SCANLINES_PER_FRAME: u16 = 312;

/// DRAM refresh: once per scanline the CPU is transparently paused for 40 master clocks so
/// WRAM can be refreshed. The base trigger clock (5A22 CPU version 2, matching
/// [`CPU_VERSION`]) is 538, jittered by `-(total master clocks mod 8)` each scanline to track
/// the refresh circuit's phase relationship with the CPU's own cycle counter -- see
/// `Ppu::recompute_dram_refresh_position`. Confirmed against fullsnes ("SNES Timing H/V
/// Counters": "Refresh (per scanline) 40 master cycles (10 dot cycles)") and Mesen2
/// (`Core/SNES/SnesMemoryManager.cpp`, `_dramRefreshPosition = 538 - (_masterClock & 0x07)`).
pub(super) const DRAM_REFRESH_BASE_POSITION: u16 = 538;
/// Master clocks stolen from the CPU for each DRAM refresh.
pub(super) const DRAM_REFRESH_STOLEN_CLOCKS: u32 = 40;

/// HDMA channel reload ("init"): latched once per frame, at the start of scanline 0, jittered
/// by `+(total master clocks mod 8)` the same way DRAM refresh is. Matches Mesen2
/// (`Core/SNES/SnesMemoryManager.cpp`, `_nextEventClock = 12 + (_masterClock & 0x07)` scheduled
/// when entering scanline 0).
pub(super) const HDMA_INIT_BASE_POSITION: u16 = 12;
/// HDMA per-scanline transfer: fires once per active (non-vblank) scanline at a fixed clock
/// (no jitter). Matches Mesen2 (`_nextEventClock = 276 * 4`, i.e. dot 276).
///
/// fullsnes ("DMA and HDMA Transfers") gives the schedule as `H=6, V=0 reload HDMA registers`
/// and `H=278, V=0..224 perform HDMA transfers`. The V range matches exactly -- `hdma_init_due`
/// fires on scanline 0 and `hdma_transfer_due` on 0..=224 (0..=239 with overscan). The H figures
/// look 2-3 dots later than the constants here, but they are not describing the same instant:
/// this clock only *arms* the transfer (Mesen2 `BeginHdmaTransfer` + `_dmaStartDelay`), and the
/// first B-bus write does not land until the start delay, `SyncStartDma` pad, 8-clock overhead
/// and the slot's first 4 clocks have been paid -- i.e. around dot 280, just past fullsnes's
/// nominal H=278. Read that way the spec and the implementation agree rather than conflict.
///
/// Note what the vectors do and do not settle: all 29 undisbeliever ROMs are a 0-pixel match
/// against Mesen2 with this value, but moving it to 277 leaves every one of them unchanged
/// (checked by mutation in #3083), because the write still lands in hblank ahead of the next
/// line's first visible pixel. They pin the scanline the transfer belongs to, not its exact
/// dot; the dot follows Mesen2, whose own event clock is the only source that states one.
pub(super) const HDMA_TRANSFER_POSITION: u16 = 276 * (MASTER_CYCLES_PER_DOT as u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnesVideoRegion {
    #[default]
    Ntsc,
    Pal,
}

impl SnesVideoRegion {
    /// Save-state encoding. Kept next to its decoder so the two can't drift;
    /// the console restore path reads the region out of the PPU state to
    /// retune the APU, so this mapping has more than one consumer.
    pub fn to_state_byte(self) -> u8 {
        match self {
            Self::Ntsc => 0,
            Self::Pal => 1,
        }
    }

    /// Decodes [`Self::to_state_byte`]. Unknown values fall back to NTSC, so a
    /// state written by a future format never fails the restore outright.
    pub fn from_state_byte(value: u8) -> Self {
        match value {
            1 => Self::Pal,
            _ => Self::Ntsc,
        }
    }
}

/// Current scan position (scanline + dot within the scanline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanPosition {
    pub scanline: u16,
    pub dot: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PpuLineTimingProfile {
    #[default]
    Normal,
    Short,
    Long,
}

impl PpuLineTimingProfile {
    pub(crate) fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Short,
            2 => Self::Long,
            _ => Self::Normal,
        }
    }

    pub(crate) fn as_u8(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Short => 1,
            Self::Long => 2,
        }
    }
}

/// VMAIN ($2115) bits 3-2 address translation: a thrice left-rotate of the
/// lower 8, 9, or 10 bits of the VRAM word address, applied temporarily upon
/// each CPU data-port access (it never affects the address in $2116/17 or
/// its auto-increment). Intended for uploading bitmap graphics row by row
/// (fullsnes "2115h - VMAIN"; Mesen2 `SnesPpu::GetVramAddress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum VramAddressTranslation {
    #[default]
    None,
    EightBit,
    NineBit,
    TenBit,
}

impl VramAddressTranslation {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::EightBit,
            2 => Self::NineBit,
            3 => Self::TenBit,
            _ => Self::None,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::EightBit => 1,
            Self::NineBit => 2,
            Self::TenBit => 3,
        }
    }
}

/// Number of independently-windowable layers: BG1-BG4, OBJ, and the colour
/// window, in that order (Mesen2 `SnesPpu::ColorWindowIndex` = 5).
pub(crate) const WINDOW_LAYERS: usize = 6;

/// One of the two hardware windows, decoded from W12SEL/W34SEL/WOBJSEL and
/// WH0-WH3.
///
/// Each of those three registers holds two `EIei` nibbles; within every 2-bit
/// pair the HIGH bit enables the window for that layer and the LOW bit inverts
/// it (Mesen2 `ProcessWindowMaskSettings`, ares `sfc/ppu/io.cpp`, and the
/// vendored hardware header's `WSEL` constants -- `win1.enable = %0010`,
/// `win1.outside = %0001`). Reading those two bits the other way round is what
/// made every windowed NESER vector render inverted (#3011).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowConfig {
    /// Per-layer "this window participates" flag.
    pub active_layers: [bool; WINDOW_LAYERS],
    /// Per-layer "the masked area is OUTSIDE [left, right]" flag.
    pub inverted_layers: [bool; WINDOW_LAYERS],
    /// Inclusive left edge (WH0 / WH2).
    pub left: u8,
    /// Inclusive right edge (WH1 / WH3). `left > right` is an empty window.
    pub right: u8,
}

impl WindowConfig {
    /// Whether `x` falls in this window's masked area for `layer`, before the
    /// two-window combination (Mesen2 `WindowConfig::PixelNeedsMasking`). An
    /// empty window (`left > right`) is never "inside", so inverting it covers
    /// the whole line.
    pub(crate) fn pixel_in_area(&self, layer: usize, x: u8) -> bool {
        let inside = self.left <= self.right && x >= self.left && x <= self.right;
        inside != self.inverted_layers[layer]
    }
}

/// SNES Picture Processing Unit.
#[derive(Debug, Clone)]
pub struct Ppu {
    vram: Vec<u8>,
    cgram: Vec<u8>,
    oam: Vec<u8>,
    position: ScanPosition,
    /// Accumulated master clocks not yet converted into dots.
    master_cycle_accumulator: u32,
    /// Master clocks elapsed since the current scanline started (bsnes "hcounter").
    /// Reset to 0 at each scanline boundary; used for cycle-accurate H/V IRQ timing.
    line_clock: u16,
    /// Cumulative master clocks since power-on/reset. Used only for the DRAM-refresh
    /// position jitter formula (see [`DRAM_REFRESH_BASE_POSITION`]).
    total_master_clocks: u64,
    /// This scanline's DRAM-refresh trigger clock, recomputed at each scanline boundary.
    dram_refresh_position: u16,
    /// This scanline's HDMA-init trigger clock (only meaningful on scanline 0), recomputed at
    /// each scanline boundary. See [`HDMA_INIT_BASE_POSITION`].
    hdma_init_position: u16,
    /// Latched timing profile for the active scanline.
    line_timing_profile: PpuLineTimingProfile,
    inidisp: u8,
    nmi_enable: bool,
    /// RDNMI ($4210) bit 7: VBlank NMI flag (set at VBlank start, cleared at VBlank end / read).
    nmi_flag: bool,
    /// True during the VBlank period (scanlines >= [`VBLANK_START_LINE`]).
    vblank_active: bool,
    /// Previous level of the NMI line (`nmi_enable && nmi_flag`) for rising-edge detection.
    nmi_line_prev: bool,
    /// Latched NMI rising edge awaiting delivery to the CPU (consumed by `poll_nmi`).
    nmi_edge: bool,
    /// Recognition-arm delay (CPU cycles) the pending `nmi_edge` carries: 1 for edges
    /// raised by the PPU's own vblank event, 2 for edges raised by an NMITIMEN write
    /// enabling NMI mid-vblank (Mesen2 `SetNmiFlag(1)` vs `SetNmiFlag(2)`; byuu's
    /// test_nmi v1.1 test 27, #3081). Meaningful only while `nmi_edge` is set.
    nmi_edge_arm: u8,
    vram_increment_after_high: bool,
    vram_increment_step: u16,
    vram_address_translation: VramAddressTranslation,
    vram_address: u16,
    vram_prefetch: u16,
    cgram_address: u16,
    cgram_latch: u8,
    /// Palette word index of the renderer's most recent CGRAM fetch. CPU/DMA CGRAM writes
    /// during active rendering land here instead of at the CPU-facing address (Mesen2's
    /// `InternalCgramAddress`). A `Cell` because color fetches happen on `&self` render paths.
    cgram_render_index: std::cell::Cell<u8>,
    oam_address: u16,
    oam_latch: u8,
    /// Latched horizontal counter (OPHCT, $213C).
    ophct_latch: u16,
    /// Latched vertical counter (OPVCT, $213D).
    opvct_latch: u16,
    /// STAT78 ($213F) bit 6: set when H/V counters are latched, cleared on STAT78 read.
    counter_latch_flag: bool,
    /// OPHCT read-twice flipflop (false = next read is the low byte).
    ophct_read_high: bool,
    /// OPVCT read-twice flipflop (false = next read is the low byte).
    opvct_read_high: bool,
    /// Super Scope aim latch: a pending request to latch OPHCT/OPVCT at a
    /// specific (x, y) once the beam sweeps past it (Mesen2 `_latchRequest`).
    /// The latched values are the requested coordinates, not the live counter.
    location_latch_request: bool,
    location_latch_x: u16,
    location_latch_y: u16,
    /// One-shot edge raised at the top of each frame (start of scanline 0).
    /// The bus consumes it once per frame to re-arm the Super Scope aim latch.
    frame_start_edge: bool,
    /// PPU2 open bus: bits 1-7 of the OPHCT/OPVCT high-byte read (and the RDCGRAM/STAT78
    /// reads) are not real data -- they reflect whatever byte the PPU2 data bus last drove.
    /// Updated by every $213B/$213C/$213D/$213F read to that read's own return value.
    ppu2_open_bus: u8,
    /// Current WRIO ($4201) value; bit 7 gates counter latching.
    wrio: u8,
    /// NMITIMEN ($4200) IRQ mode (bits 5-4): 0=off, 1=H, 2=V, 3=H+V.
    irq_mode: u8,
    /// H timer target from HTIME ($4207/$4208), 9-bit.
    htime: u16,
    /// V timer target from VTIME ($4209/$420A), 9-bit.
    vtime: u16,
    /// TIMEUP ($4211) bit 7 latch (Mesen2 `_irqFlag`). Raised by the IRQ counter
    /// circuit's countdown one 4-clock tick before the CPU-facing line -- see
    /// `Ppu::process_irq_counters` in `ppu/irq.rs`.
    timeup_flag: bool,
    /// How many timer matches have set TIMEUP, the flag already raised or not,
    /// for the debugger's Run to IRQ. Only ever compared for change, so it is
    /// not part of a save state.
    timer_irq_matches: u64,
    /// CPU-facing H/V-IRQ line (Mesen2 `SetIrqSource(SnesIrqSource::Ppu)`),
    /// raised one circuit tick after [`Ppu::timeup_flag`] by the `need_irq`
    /// countdown and sampled by the CPU via [`Ppu::poll_irq_dispatch`].
    irq_line: bool,
    /// IRQ counter circuit's H counter (Mesen2 `_hCounter`): reset at intra-line
    /// clocks 6 and 10, incremented at clock 2 and every 4-clock tick past 10.
    /// Compared against HTIME by `Ppu::update_irq_level`.
    hv_h_counter: u16,
    /// IRQ counter circuit's V counter (Mesen2 `_vCounter`): incremented at
    /// clock 6 of every scanline but 0, reset at clock 2 of scanline 0.
    hv_v_counter: u16,
    /// Continuous H/V-IRQ compare level (Mesen2 `_irqLevel`): true while the
    /// enabled timer targets match the circuit's counters. `need_irq` arms on
    /// its rising edge.
    irq_level: bool,
    /// Rising-edge countdown (Mesen2 `_needIrq`), decremented each 4-clock
    /// circuit tick: at 1 the TIMEUP flag sets, at 0 the flag propagates to the
    /// CPU line. Armed at 2 (3 for an H-enabled edge on the clock-6 tick, the
    /// HTIME=0 case). While non-zero, a $4211 read does not acknowledge --
    /// hardware forces the flag set for at least 4 clocks (byuu `test_irq.asm`
    /// sub-tests 6-7).
    need_irq: u8,
    /// STAT78 ($213F) bit 7: interlace field flag.
    interlace_field: bool,
    /// Latched once per frame at the wrap, after the field toggle (Mesen2
    /// UpdateNmiScanline): the even field of an interlaced frame runs one extra
    /// scanline (263 NTSC / 313 PAL). Mid-frame SETINI writes don't retime the
    /// frame in progress.
    frame_has_extra_scanline: bool,
    video_region: SnesVideoRegion,
    /// Visible framebuffer in 15-bit BGR555 (converted to RGB888 at snapshot time).
    framebuffer: Vec<u16>,
    /// Mesen2 `_useHighResOutput`: whether *this frame's* framebuffer rows use the
    /// 512-column, row-doubled hires layout. Latched once per frame at the top of the
    /// first visible scanline from `hires_output_enabled() || interlace_enabled()`, and
    /// from there only ever upgraded -- never cleared -- by [`Ppu::convert_to_hires`].
    ///
    /// Keeping the *layout* frame-sticky while the *content* decision stays per dot is
    /// what makes a mid-frame or mid-line BGMODE/SETINI switch well defined (#3034): a
    /// frame can never end up with some rows in 512 layout and others in 256, which no
    /// output geometry can represent.
    ///
    /// Serialized, unlike the transient framebuffer it describes, because it is not a
    /// function of the registers: after a mid-frame hires -> native switch it is still
    /// set while the registers read native, so a state captured there would resume in
    /// the wrong (narrower) layout if restore tried to derive it. States predating the
    /// field fall back to deriving -- see [`Ppu::restore_state`].
    use_high_res_output: bool,
    /// Main-screen resolve results for the scanline in progress, indexed by native x.
    /// Filled per dot by [`Ppu::render_dot`]; entries at indices >= the current dot hold
    /// the previous line's values (dots render left-to-right, so reads never see them).
    line_main: [ScreenPixel; SCREEN_WIDTH],
    /// Sub-screen resolve results for the scanline in progress, indexed by native x.
    line_sub: [ScreenPixel; SCREEN_WIDTH],
    /// Finalized (post-color-math) main-screen output for the scanline in progress,
    /// indexed by native x — the composed pixel on the non-hires path, the odd/main
    /// half-pixel on the hires path. Kept so hires color math can read the finalized
    /// main pixel one dot to the left when composing the even/sub half.
    line_main_final: [u16; SCREEN_WIDTH],
    /// INIDISP ($2100) as it was when each [`Self::framebuffer`] entry was drawn, same
    /// indexing. Forced blank and brightness take effect from the next pixel after a
    /// write, mid-line included (Mesen2 `RenderScanline`; nr-2wn), and are applied at
    /// snapshot time.
    pixel_inidisp: Vec<u8>,
    /// Count of VBlank entries (completed visible frames) not yet drained via
    /// [`Ppu::take_completed_frames`]. A counter rather than a bool so that
    /// vblanks elapsing while the CPU is stalled inside one instruction-length
    /// span (e.g. a 64KB DMA, ~1.5 frames) are all observable -- collapsing
    /// them desynchronizes frame numbering from Mesen2's per-vblank count
    /// (issue #2990).
    pending_completed_frames: u32,
    /// One-shot flag set on the first VBlank scanline's auto-joypad strobe clock (see
    /// `Ppu::auto_joypad_strobe_clock`), signalling the bus to start an auto-joypad read.
    auto_joypad_latch: bool,
    /// BGMODE ($2105) bits 0-2: BG screen mode (0-7).
    bg_mode: u8,
    /// BGMODE ($2105) bit 3: BG3 high-priority option (Mode 1 only).
    bg3_priority: bool,
    /// Per-BG tile size (BGMODE bits 4-7): true = 16x16, false = 8x8.
    bg_tile_size_16: [bool; 4],
    /// Per-BG tilemap base address in VRAM words (BGnSC bits 2-7, 1K-word steps).
    bg_tilemap_base: [u16; 4],
    /// Per-BG tilemap size (BGnSC bits 0-1): 0=32x32,1=64x32,2=32x64,3=64x64.
    bg_screen_size: [u8; 4],
    /// Per-BG character/tile base address in VRAM words (BGxxNBA, 4K-word steps).
    bg_char_base: [u16; 4],
    /// Per-BG horizontal scroll (10-bit), built via the shared BG_old write-twice latch.
    bg_hofs: [u16; 4],
    /// Per-BG vertical scroll (10-bit), built via the shared BG_old write-twice latch.
    bg_vofs: [u16; 4],
    /// The line and `bg_vofs` each tile column was last fetched with: the renderer reads a
    /// column's vertical position from here, so a mid-line VOFS write reaches only the
    /// columns fetched after it ([`Ppu::write_bg_vofs`]), and a column whose fetch slot
    /// passed during forced blank keeps an older line's tile ([`Ppu::start_bg_fetch_line`]).
    /// Not part of save states: restore rebuilds it from `bg_vofs` as if every column had
    /// just been fetched. A record left stale by forced blank is therefore lost across a
    /// save and load, and a display enabled mid-line on the next visible line shows that
    /// line's tiles instead of the stale ones. That divergence (a few pixels on one line)
    /// is accepted rather than adding a save-state version for it (nr-g1d).
    bg_fetched: [[BgColumnFetch; BG_FETCH_COLUMNS]; 4],
    /// `bg_fetched` as it stood when the current line began, which forced blank set
    /// mid-line restores to the columns it stops from being fetched.
    bg_fetched_at_line_start: [[BgColumnFetch; BG_FETCH_COLUMNS]; 4],
    /// Shared write-twice latch (BG_old) for the BGnHOFS/BGnVOFS registers.
    bg_old: u8,
    /// The last byte written to any BGnHOFS register, whose bits 0-2 become the next HOFS
    /// write's bits 0-2 (ares `latch.bgofsPPU2`, Mesen2 `_hScrollLatchValue`). VOFS writes
    /// leave it alone.
    bg_old_hofs: u8,
    /// TM ($212C): main-screen layer enable (bits 0-3 = BG1-4, bit 4 = OBJ).
    tm: u8,
    /// TS ($212D): sub-screen layer enable (bits 0-3 = BG1-4, bit 4 = OBJ).
    ts: u8,
    /// TMW ($212E): main-screen window disable mask.
    tmw: u8,
    /// TSW ($212F): sub-screen window disable mask.
    tsw: u8,
    /// CGWSEL ($2130): color math control A (direct-color bit 0, sub BG/OBJ enable bit 1,
    /// color math enable region bits 5-4, force-main-black bits 7-6).
    cgwsel: u8,
    /// CGADSUB ($2131): color math control bits.
    cgadsub: u8,
    /// COLDATA ($2132): decoded sub-screen backdrop fixed color (BGR555).
    coldata: u16,
    /// W12SEL ($2123), W34SEL ($2124), WOBJSEL ($2125): window enable/area selectors.
    w12sel: u8,
    w34sel: u8,
    wobjsel: u8,
    /// WH0-WH3 ($2126-$2129): window coordinates.
    wh: [u8; 4],
    /// WBGLOG ($212A): window logic for BG1-BG4.
    wbglog: u8,
    /// WOBJLOG ($212B): window logic for OBJ/MATH.
    wobjlog: u8,
    /// Windows 1 and 2 decoded from the raw registers above (see
    /// [`Ppu::decode_window_registers`]). Derived state: the raw registers stay
    /// the save-state source of truth and this cache is rebuilt on restore.
    pub(crate) windows: [WindowConfig; 2],
    /// Per-layer two-window combination operator (0 = OR, 1 = AND, 2 = XOR,
    /// 3 = XNOR), indexed like [`WindowConfig::active_layers`]. Decoded from
    /// WBGLOG/WOBJLOG.
    pub(crate) mask_logic: [u8; WINDOW_LAYERS],
    /// SETINI ($2133): implemented bits are bit 6 (EXTBG), bit 3 (pseudo-hires),
    /// bit 1 (OBJ interlace), and bit 0 (interlace enable).
    setini: u8,
    /// Mode 7 matrix parameters A-D ($211B-$211E), signed 1.7.8 fixed point (raw 16-bit).
    m7a: u16,
    m7b: u16,
    m7c: u16,
    m7d: u16,
    /// Mode 7 center coordinates X/Y ($211F/$2120), signed 13-bit (raw, sign-extended at use).
    m7x: u16,
    m7y: u16,
    /// Mode 7 scroll offsets ($210D/$210E), signed 13-bit (shared with BG1HOFS/VOFS addresses).
    m7hofs: u16,
    m7vofs: u16,
    /// M7SEL ($211A): screen-over (bits 6-7), V-flip (bit 1), H-flip (bit 0).
    m7sel: u8,
    /// Shared write-twice latch (M7_old) for the $210D/$210E and $211B-$2120 registers.
    m7_old: u8,
    /// OBSEL ($2101) raw value: OBJ size pair (bits 7-5), name gap (bits 4-3, 4K-word steps),
    /// OBJ tile name base (bits 2-0, 8K-word steps).
    obsel: u8,
    /// OAMADD ($2102/$2103) 9-bit reload value (bit 8 = high-table select, bits 7-0 = low byte).
    /// Bits 7-1 select the first OBJ (#N) for priority rotation.
    oam_addr_reload: u16,
    /// OAMADDH ($2103) bit 7: OBJ priority rotation (0 = OBJ #0 first, 1 = OBJ #N first).
    oam_priority_rotation: bool,
    /// STAT77 ($213E) bit 6: OBJ range over-limit (>32 OBJ on a line). Cleared at end of VBlank
    /// (not during forced blank).
    stat77_range_over: bool,
    /// STAT77 ($213E) bit 7: OBJ time over-limit (>34 8x8 tiles on a line).
    stat77_time_over: bool,
    /// Dot-incremental OBJ evaluation/fetch pipeline (transient across save states; the next
    /// scanline rebuilds it).
    obj_pipeline: sprites::ObjPipeline,
    /// MOSAIC ($2106) raw register: bits 7-4 = pending vertical block size (0..=15), bits 3-0 =
    /// per-BG enable (bit 0 = BG1 ... bit 3 = BG4). Horizontal mosaic and bg-enable bits take
    /// effect immediately; vertical size change only applies at the start of the next block.
    mosaic: u8,
    /// Active vertical mosaic block size (0..=15, meaning 1..=16 scanlines). Updated at block
    /// boundaries from `mosaic >> 4` to implement the "finish current block" hardware behavior.
    mosaic_vblock_size: u8,
    /// Number of scanlines elapsed into the current vertical mosaic block (0 = top of block).
    /// Subtracted from BGnVOFS to produce the effective vertical scroll for mosaic-enabled BGs.
    mosaic_vcount: u8,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    /// Create a new PPU in its power-on state.
    pub fn new() -> Self {
        Self::new_with_region(SnesVideoRegion::Ntsc)
    }

    pub fn new_with_region(video_region: SnesVideoRegion) -> Self {
        Self {
            vram: vec![0; VRAM_SIZE],
            cgram: vec![0; CGRAM_SIZE],
            oam: vec![0; OAM_SIZE],
            position: ScanPosition::default(),
            master_cycle_accumulator: 0,
            line_clock: 0,
            total_master_clocks: 0,
            dram_refresh_position: DRAM_REFRESH_BASE_POSITION,
            hdma_init_position: HDMA_INIT_BASE_POSITION,
            line_timing_profile: PpuLineTimingProfile::Normal,
            // Power-on state is force-blanked (Mesen2 `SnesPpu::PowerOn` and ares
            // `PPU::power` both start with forced blank set); this also keeps VRAM/CGRAM/OAM
            // CPU-writable from reset until a game clears INIDISP.7.
            inidisp: 0x80,
            nmi_enable: false,
            nmi_flag: false,
            vblank_active: false,
            nmi_line_prev: false,
            nmi_edge: false,
            nmi_edge_arm: 1,
            vram_increment_after_high: false,
            vram_increment_step: 1,
            vram_address_translation: VramAddressTranslation::None,
            vram_address: 0,
            vram_prefetch: 0,
            cgram_address: 0,
            cgram_latch: 0,
            cgram_render_index: std::cell::Cell::new(0),
            oam_address: 0,
            oam_latch: 0,
            ophct_latch: 0,
            opvct_latch: 0,
            counter_latch_flag: false,
            ophct_read_high: false,
            opvct_read_high: false,
            location_latch_request: false,
            location_latch_x: 0,
            location_latch_y: 0,
            frame_start_edge: false,
            ppu2_open_bus: 0,
            wrio: 0xFF,
            irq_mode: 0,
            htime: 0x01FF,
            vtime: 0x01FF,
            timeup_flag: false,
            timer_irq_matches: 0,
            irq_line: false,
            hv_h_counter: 0,
            hv_v_counter: 0,
            irq_level: false,
            need_irq: 0,
            interlace_field: false,
            frame_has_extra_scanline: false,
            video_region,
            framebuffer: vec![0; SCREEN_WIDTH_MAX * SCREEN_HEIGHT_MAX],
            use_high_res_output: false,
            line_main: [ScreenPixel::default(); SCREEN_WIDTH],
            line_sub: [ScreenPixel::default(); SCREEN_WIDTH],
            line_main_final: [0; SCREEN_WIDTH],
            pixel_inidisp: vec![0; SCREEN_WIDTH_MAX * SCREEN_HEIGHT_MAX],
            pending_completed_frames: 0,
            auto_joypad_latch: false,
            bg_mode: 0,
            bg3_priority: false,
            bg_tile_size_16: [false; 4],
            bg_tilemap_base: [0; 4],
            bg_screen_size: [0; 4],
            bg_char_base: [0; 4],
            bg_hofs: [0; 4],
            bg_vofs: [0; 4],
            bg_fetched: [[BgColumnFetch::default(); BG_FETCH_COLUMNS]; 4],
            bg_fetched_at_line_start: [[BgColumnFetch::default(); BG_FETCH_COLUMNS]; 4],
            bg_old: 0,
            bg_old_hofs: 0,
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            cgwsel: 0,
            cgadsub: 0,
            coldata: 0,
            w12sel: 0,
            w34sel: 0,
            wobjsel: 0,
            wh: [0; 4],
            wbglog: 0,
            wobjlog: 0,
            windows: [WindowConfig::default(); 2],
            mask_logic: [0; WINDOW_LAYERS],
            setini: 0,
            m7a: 0,
            m7b: 0,
            m7c: 0,
            m7d: 0,
            m7x: 0,
            m7y: 0,
            m7hofs: 0,
            m7vofs: 0,
            m7sel: 0,
            m7_old: 0,
            obsel: 0,
            oam_addr_reload: 0,
            oam_priority_rotation: false,
            stat77_range_over: false,
            stat77_time_over: false,
            obj_pipeline: sprites::ObjPipeline::default(),
            mosaic: 0,
            mosaic_vblock_size: 0,
            mosaic_vcount: 0,
        }
    }

    /// Current scan position (scanline + dot).
    pub fn position(&self) -> ScanPosition {
        self.position
    }

    /// Cumulative master clocks since power-on; the bus keys deferred HDMA B-bus
    /// write deadlines off this counter (absolute, so deadlines survive line wraps).
    pub(crate) fn total_master_clocks(&self) -> u64 {
        self.total_master_clocks
    }

    /// The intra-line master clock (0 at the start of each scanline).
    #[cfg(test)]
    pub(crate) fn line_clock_for_tests(&self) -> u16 {
        self.line_clock
    }

    /// Whether VBlank NMI generation is enabled (NMITIMEN bit 7).
    pub fn nmi_enabled(&self) -> bool {
        self.nmi_enable
    }

    /// Poll for and consume a pending NMI rising edge (for delivery to the CPU),
    /// returning the recognition-arm delay it carries (0 = no edge). See
    /// [`crate::snes::bus::SnesBus::poll_nmi`] for the delay semantics.
    pub fn poll_nmi(&mut self) -> u8 {
        if self.nmi_edge {
            self.nmi_edge = false;
            self.nmi_edge_arm
        } else {
            0
        }
    }

    /// Poll whether the H/V IRQ is visible to the CPU for dispatch/WAI-wake purposes.
    ///
    /// [`Ppu::irq_line`] already carries the hardware pipeline delay: the IRQ
    /// counter circuit raises it one 4-clock tick *after* the TIMEUP flag (the
    /// `need_irq` countdown in `Ppu::process_irq_counters`), so a fresh IRQ
    /// becomes dispatch-visible 4 master clocks after a $4211 read first sees
    /// it -- the same one-dot delay the removed `irq_edge_age` gate modelled.
    pub fn poll_irq_dispatch(&self) -> bool {
        self.irq_line
    }

    /// NMITIMEN bits 4–5 (bit 0 H, bit 1 V), for the debugger.
    pub fn irq_mode(&self) -> u8 {
        self.irq_mode
    }

    /// TIMEUP ($4211 bit 7), read without acknowledging it, for the debugger.
    pub fn timeup_flag(&self) -> bool {
        self.timeup_flag
    }

    /// Timer matches so far, counted whether or not TIMEUP was still raised,
    /// for the debugger.
    pub fn timer_irq_matches(&self) -> u64 {
        self.timer_irq_matches
    }

    /// Whether the PPU is in HBlank, as HVBJOY ($4212 bit 6) reports it.
    pub fn in_hblank(&self) -> bool {
        self.hblank_active()
    }

    /// Whether the PPU is currently in the VBlank period.
    pub fn in_vblank(&self) -> bool {
        self.vblank_active
    }

    /// Returns and clears the count of VBlank entries since the last drain.
    /// Usually 0 or 1, but can be higher when vblanks elapsed while the CPU
    /// was stalled inside a single instruction span (e.g. a multi-frame DMA);
    /// every vblank must be counted so frame numbering matches hardware and
    /// Mesen2 (issue #2990).
    pub fn take_completed_frames(&mut self) -> u32 {
        let done = self.pending_completed_frames;
        self.pending_completed_frames = 0;
        done
    }

    /// Poll for and consume the one-shot auto-joypad latch signal (set on the first VBlank
    /// scanline's auto-joypad strobe clock).
    pub fn poll_auto_joypad_latch(&mut self) -> bool {
        let latch = self.auto_joypad_latch;
        self.auto_joypad_latch = false;
        latch
    }

    /// Applies the configured power-on pattern to the PPU's volatile memories.
    ///
    /// Mesen2 initialises VRAM, CGRAM and OAM from `RamPowerOnState`
    /// (`SnesPpu::SnesPpu` calls `InitializeRam` for all three), and its SNES
    /// default is `RamState::Random`. Only those three buffers are hardware RAM:
    /// the framebuffer is an output surface, not memory the console powers up
    /// with, so it stays cleared.
    ///
    /// The PPU powers on force-blanked (`inidisp = 0x80`), so a non-zero fill is
    /// not displayed until a game clears INIDISP.7.
    pub fn initialize_power_on_ram(&mut self, mode: RamInitMode) {
        initialize_ram(&mut self.vram, mode);
        initialize_ram(&mut self.cgram, mode);
        initialize_ram(&mut self.oam, mode);
    }

    /// Read a raw VRAM byte (test/inspection helper).
    pub fn vram_byte(&self, index: usize) -> u8 {
        self.vram[index]
    }

    /// Read a raw CGRAM byte (test/inspection helper).
    pub fn cgram_byte(&self, index: usize) -> u8 {
        self.cgram[index]
    }

    /// Read a raw OAM byte (test/inspection helper).
    pub fn oam_byte(&self, index: usize) -> u8 {
        self.oam[index]
    }

    /// Active output geometry for the frame just rendered.
    ///
    /// Both dimensions key off the single frame-sticky [`Ppu::use_high_res_output`]
    /// latch, exactly like Mesen2's `SendFrame` (`width = flag ? 512 : 256`,
    /// `height = flag ? 478 : 239`, the latter cropped to the 448/224 window here).
    /// A hires or interlaced frame is therefore always 512x448, whether the extra
    /// columns/rows carry true half-pixels or duplicates (#3034).
    ///
    /// 239-line overscan is cropped to the standard 224-line window to match Mesen2's
    /// output geometry (#3001). Internal rendering still covers all 239 lines; only
    /// the snapshot clips.
    pub fn frame_dimensions(&self) -> (u32, u32) {
        if self.use_high_res_output {
            (SCREEN_WIDTH_MAX as u32, (SCREEN_HEIGHT * 2) as u32)
        } else {
            (SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32)
        }
    }

    /// Write a raw OAM byte (test helper, bypassing the OAMADD/OAMDATA write path).
    #[cfg(test)]
    pub(super) fn set_oam_byte(&mut self, index: usize, value: u8) {
        self.oam[index] = value;
    }

    /// Write a raw VRAM byte (test helper, bypassing the VMADD/VMDATA write path).
    #[cfg(test)]
    pub(super) fn set_vram_byte(&mut self, index: usize, value: u8) {
        self.vram[index] = value;
    }

    pub(super) fn true_hires_enabled(&self) -> bool {
        self.bg_mode == 5 || self.bg_mode == 6
    }

    pub(super) fn pseudo_hires_enabled(&self) -> bool {
        self.setini & 0x08 != 0
    }

    pub(super) fn hires_output_enabled(&self) -> bool {
        self.true_hires_enabled() || self.pseudo_hires_enabled()
    }

    pub(super) fn interlace_enabled(&self) -> bool {
        self.setini & 0x01 != 0
    }

    pub(super) fn overscan_239_enabled(&self) -> bool {
        self.setini & 0x04 != 0
    }

    pub(super) fn active_screen_height(&self) -> usize {
        if self.overscan_239_enabled() {
            SCREEN_HEIGHT_TALL
        } else {
            SCREEN_HEIGHT
        }
    }

    pub(super) fn vblank_start_line(&self) -> u16 {
        if self.overscan_239_enabled() {
            (VISIBLE_LINE_START as usize + SCREEN_HEIGHT_TALL) as u16
        } else {
            VBLANK_START_LINE
        }
    }

    /// The console region this PPU is timing to. Also the authority the bus
    /// uses to retune the APU's clock ratio after a save-state restore.
    pub fn video_region(&self) -> SnesVideoRegion {
        self.video_region
    }

    pub(super) fn scanlines_per_frame(&self) -> u16 {
        match self.video_region {
            SnesVideoRegion::Ntsc => NTSC_SCANLINES_PER_FRAME,
            SnesVideoRegion::Pal => PAL_SCANLINES_PER_FRAME,
        }
    }

    /// The current frame's actual scanline count, including the latched interlace
    /// extra scanline on even fields.
    pub(super) fn effective_scanlines_per_frame(&self) -> u16 {
        self.scanlines_per_frame() + u16::from(self.frame_has_extra_scanline)
    }

    pub(super) fn obj_interlace_enabled(&self) -> bool {
        self.setini & 0x02 != 0
    }

    pub(super) fn framebuffer_stride(&self) -> usize {
        SCREEN_WIDTH_MAX
    }

    /// The framebuffer row display line `y` renders into.
    ///
    /// In the hires layout every display line owns a *pair* of rows (Mesen2's 478-row
    /// buffer): interlace writes only its own field's row of the pair and leaves the
    /// other holding the previous field, while a progressive hires frame writes both
    /// (see [`Ppu::duplicates_row`]).
    pub(super) fn framebuffer_row(&self, y: usize) -> usize {
        if self.use_high_res_output {
            y * 2
                + if self.interlace_enabled() {
                    self.interlace_field as usize
                } else {
                    0
                }
        } else {
            y
        }
    }

    /// Whether a rendered line is copied into the following framebuffer row.
    ///
    /// Mesen2 `ApplyHiResMode` ends every non-interlaced chunk of a hires frame with a
    /// memcpy to `baseAddr + 512`, so a progressive hires frame fills all 448 output
    /// rows with 224 distinct lines. Interlace instead weaves the two fields.
    pub(super) fn duplicates_row(&self) -> bool {
        self.use_high_res_output && !self.interlace_enabled()
    }

    pub(super) fn framebuffer_x(&self, x: usize) -> usize {
        if self.use_high_res_output { x * 2 } else { x }
    }

    pub(super) fn format_trace_tick_line(&self) -> String {
        format!(
            "tick y={} x={} inidisp={:02X} nmi={} vblank={} irq={} frame={} mode={} tm={:02X} ts={:02X}",
            self.position.scanline,
            self.position.dot,
            self.inidisp,
            self.nmi_enable as u8,
            self.vblank_active as u8,
            self.irq_line as u8,
            (self.pending_completed_frames > 0) as u8,
            self.bg_mode,
            self.tm,
            self.ts,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CGRAM_SIZE, DOTS_PER_SCANLINE, MASTER_CYCLES_PER_DOT, NTSC_SCANLINES_PER_FRAME, OAM_SIZE,
        Ppu, RamInitMode, VRAM_SIZE,
    };

    /// One PPU-owned memory: display name, size, and a raw byte accessor.
    type PpuMemory = (&'static str, usize, fn(&Ppu, usize) -> u8);

    /// Every PPU-owned memory, so a buffer that `initialize_power_on_ram`
    /// forgets is named in the failure message rather than hidden behind a
    /// combined assertion.
    fn ppu_memories() -> [PpuMemory; 3] {
        [
            ("VRAM", VRAM_SIZE, Ppu::vram_byte),
            ("CGRAM", CGRAM_SIZE, Ppu::cgram_byte),
            ("OAM", OAM_SIZE, Ppu::oam_byte),
        ]
    }

    #[test]
    fn power_on_zero_mode_clears_every_ppu_memory() {
        let mut ppu = Ppu::new();
        // Dirty all three first, so an unimplemented fill cannot pass by luck.
        ppu.initialize_power_on_ram(RamInitMode::SeededRandom(7));

        ppu.initialize_power_on_ram(RamInitMode::Zero);

        for (name, size, byte) in ppu_memories() {
            assert!(
                (0..size).all(|i| byte(&ppu, i) == 0x00),
                "{name} should be all zero after a Zero power-on fill"
            );
        }
    }

    #[test]
    fn power_on_seeded_mode_fills_every_ppu_memory_deterministically() {
        let mut first = Ppu::new();
        let mut same_seed = Ppu::new();
        let mut other_seed = Ppu::new();
        first.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        same_seed.initialize_power_on_ram(RamInitMode::SeededRandom(42));
        other_seed.initialize_power_on_ram(RamInitMode::SeededRandom(43));

        for (name, size, byte) in ppu_memories() {
            assert!(
                (0..size).any(|i| byte(&first, i) != 0x00),
                "{name} was left zeroed -- it is not wired into the power-on fill"
            );
            assert!(
                (0..size).all(|i| byte(&first, i) == byte(&same_seed, i)),
                "{name} must be reproducible for the same seed"
            );
            assert!(
                (0..size).any(|i| byte(&first, i) != byte(&other_seed, i)),
                "{name} must differ for a different seed"
            );
        }
    }

    #[test]
    fn power_on_fill_leaves_the_ppu_force_blanked() {
        // A non-zero fill must not become visible output on its own: the PPU
        // powers on force-blanked (INIDISP.7) and the fill is memory-only, so a
        // randomised VRAM/CGRAM/OAM stays off-screen until a game clears it.
        let mut ppu = Ppu::new();
        let brightness_before = ppu.inidisp;

        ppu.initialize_power_on_ram(RamInitMode::SeededRandom(42));

        assert_eq!(
            ppu.inidisp, brightness_before,
            "the power-on fill must not touch INIDISP"
        );
        assert_eq!(ppu.inidisp & 0x80, 0x80, "the PPU powers on force-blanked");
    }

    fn render_full_frame(ppu: &mut Ppu) {
        let ticks =
            DOTS_PER_SCANLINE as u32 * NTSC_SCANLINES_PER_FRAME as u32 * MASTER_CYCLES_PER_DOT;
        for _ in 0..ticks {
            ppu.tick();
        }
    }

    fn tick_scanlines(ppu: &mut Ppu, lines: u32) {
        let ticks = DOTS_PER_SCANLINE as u32 * MASTER_CYCLES_PER_DOT * lines;
        for _ in 0..ticks {
            ppu.tick();
        }
    }

    /// Super Scope aim latch (Mesen2 `SetLocationLatchRequest` /
    /// `ProcessLocationLatchRequest`): an armed request latches OPHCT/OPVCT to
    /// the *requested* coordinates and sets the STAT78 latch flag only once the
    /// beam sweeps past (scanline, dot) == (y, x) -- not before.
    #[test]
    fn super_scope_aim_latch_latches_requested_coords_when_beam_passes() {
        let mut ppu = Ppu::new();
        ppu.set_location_latch_request(110, 77);

        // Beam is still above the aimed scanline: nothing latched yet.
        tick_scanlines(&mut ppu, 10);
        assert!(
            !ppu.counter_latch_flag,
            "latch must not fire before the beam reaches the aim"
        );

        // Sweep well past the aimed (scanline 77, dot 110).
        tick_scanlines(&mut ppu, 100);
        assert!(
            ppu.counter_latch_flag,
            "latch should fire once the beam passes"
        );
        assert_eq!(ppu.ophct_latch, 110, "OPHCT = requested X");
        assert_eq!(ppu.opvct_latch, 77, "OPVCT = requested Y");
    }

    /// The frame-start edge is a once-per-frame one-shot consumed by the bus to
    /// re-arm the Super Scope latch at the top of each frame.
    #[test]
    fn frame_start_edge_pulses_once_per_frame() {
        let mut ppu = Ppu::new();
        // Consume any startup edge, then confirm it stays clear mid-frame.
        ppu.take_frame_start();
        tick_scanlines(&mut ppu, 5);
        assert!(!ppu.take_frame_start(), "no edge mid-frame");
        // Crossing the frame boundary raises it exactly once.
        render_full_frame(&mut ppu);
        assert!(ppu.take_frame_start(), "edge set at the top of the frame");
        assert!(!ppu.take_frame_start(), "edge is a one-shot");
    }

    #[test]
    fn trace_tick_line_includes_key_ppu_state() {
        let mut ppu = Ppu::new();
        ppu.position.scanline = 240;
        ppu.position.dot = 2;
        ppu.inidisp = 0x8F;
        ppu.nmi_enable = true;
        ppu.vblank_active = true;
        ppu.irq_line = true;
        ppu.pending_completed_frames = 1;
        ppu.bg_mode = 7;
        ppu.tm = 0x1F;
        ppu.ts = 0x10;

        assert_eq!(
            ppu.format_trace_tick_line(),
            "tick y=240 x=2 inidisp=8F nmi=1 vblank=1 irq=1 frame=1 mode=7 tm=1F ts=10"
        );
    }

    /// Apply a register setup and enter the frame far enough for the hires layout
    /// latch to sample it (start of the first visible scanline, #3034).
    fn dimensions_after_latch(setup: &[(u16, u8)]) -> (u32, u32) {
        let mut ppu = Ppu::new();
        for &(addr, value) in setup {
            ppu.write_register(addr, value);
        }
        tick_scanlines(&mut ppu, 2);
        ppu.frame_dimensions()
    }

    #[test]
    fn frame_dimensions_reflect_hires_and_interlace_settings() {
        assert_eq!(dimensions_after_latch(&[]), (256, 224));

        // Mode 5 (hires) + screen interlace: already 512 wide from hires.
        assert_eq!(
            dimensions_after_latch(&[(0x2105, 0x05), (0x2133, 0x01)]),
            (512, 448)
        );

        // Non-hires screen interlace: column-doubled to 512 wide to match Mesen2 (#3001).
        assert_eq!(dimensions_after_latch(&[(0x2133, 0x01)]), (512, 448));
    }

    #[test]
    fn pseudo_hires_enables_512x448_output_outside_modes_5_and_6() {
        // Both dimensions follow the one hires latch, matching Mesen2's 512x478
        // buffer (row-doubled, #3034) rather than the earlier 512x224 convention.
        assert_eq!(dimensions_after_latch(&[(0x2133, 0x08)]), (512, 448));
    }

    #[test]
    fn the_hires_layout_latch_never_clears_mid_frame() {
        // Mesen2's `_useHighResOutput` is reset only at the top of a frame, so
        // leaving a hires mode mid-frame cannot shrink the frame in progress --
        // the rows already written are 512 wide and nothing can un-write them.
        let mut ppu = Ppu::new();
        ppu.write_register(0x2133, 0x08); // pseudo-hires before the frame starts
        tick_scanlines(&mut ppu, 20);
        assert_eq!(ppu.frame_dimensions(), (512, 448));

        ppu.write_register(0x2133, 0x00); // back to native, mid-frame
        tick_scanlines(&mut ppu, 20);
        assert_eq!(
            ppu.frame_dimensions(),
            (512, 448),
            "the layout latch never clears mid-frame"
        );

        // The next frame relatches from the live registers.
        render_full_frame(&mut ppu);
        assert_eq!(ppu.frame_dimensions(), (256, 224));
    }

    #[test]
    fn setini_overscan_mode_clips_output_to_224_lines_to_match_mesen2() {
        // Internal rendering still covers 239 lines, but the snapshot is clipped
        // to the Mesen2-compatible 224-line window (#3001).
        assert_eq!(dimensions_after_latch(&[]), (256, 224));

        // Overscan only: clipped to 256×224.
        assert_eq!(dimensions_after_latch(&[(0x2133, 0x04)]), (256, 224));

        // Overscan + screen interlace: both normalizations applied → 512×448.
        assert_eq!(dimensions_after_latch(&[(0x2133, 0x05)]), (512, 448));
    }

    #[test]
    fn interlace_toggles_the_field_flag_each_frame() {
        let mut ppu = Ppu::new();
        ppu.write_register(0x2133, 0x01);

        assert!(!ppu.interlace_field);
        render_full_frame(&mut ppu);
        assert!(ppu.interlace_field);
        render_full_frame(&mut ppu);
        assert!(!ppu.interlace_field);
    }
}
