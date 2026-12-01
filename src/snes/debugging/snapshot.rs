//! What the SNES debugger window shows, gathered once per frame, and the
//! exact strings it shows it with.
//!
//! [`SnesDebuggerViewState`] holds what the person chose to look at (the
//! memory view's address and region, the watch list); [`SnesDebuggerSnapshot`]
//! is the machine state read for one frame. Every line of text the window
//! draws comes from a `format_*` function here, so the words are tested
//! without drawing anything. Watches are the GBA debugger's ([`Watch`],
//! [`WatchSize`]: 8, 16 or 32 bits, little-endian).

use super::controller::widths;
use super::disasm::{CodeLine, window};
use super::trace::CpuTrace;
pub use crate::gba::debugging::snapshot::{Watch, WatchSize, format_watch_value};
use crate::snes::console::{Snes, SnesDebugProbe};

/// CPU Trace lines shown, newest last.
const TRACE_LINES: usize = 32;
/// The memory view: 16 lines of 16 bytes.
pub const MEMORY_VIEW_BYTES: u32 = 256;
/// Where Save RAM is looked for in a game without any (LoROM's place).
const DEFAULT_SAVE_RAM: u32 = 0x70_0000;

/// The Memory view's region picker: memory at a processor address only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryRegion {
    Wram,
    Cartridge,
    SaveRam,
    Io,
}

impl MemoryRegion {
    pub const ALL: [MemoryRegion; 4] = [
        MemoryRegion::Wram,
        MemoryRegion::Cartridge,
        MemoryRegion::SaveRam,
        MemoryRegion::Io,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MemoryRegion::Wram => "WRAM",
            MemoryRegion::Cartridge => "Cartridge",
            MemoryRegion::SaveRam => "Save RAM",
            MemoryRegion::Io => "I/O",
        }
    }

    /// Where picking the region goes; `save_ram` is the game's first Save RAM
    /// address, if it has one.
    pub fn start(self, save_ram: Option<u32>) -> u32 {
        match self {
            MemoryRegion::Wram => 0x7E_0000,
            MemoryRegion::Cartridge => 0x00_8000,
            MemoryRegion::SaveRam => save_ram.unwrap_or(DEFAULT_SAVE_RAM),
            MemoryRegion::Io => 0x00_2100,
        }
    }

    /// The region an address plainly falls in: WRAM (with its low mirror),
    /// the I/O registers, and the cartridge's ROM half of a bank. Save RAM
    /// sits where the cartridge puts it, so it is never guessed.
    fn containing(addr: u32) -> Option<Self> {
        let bank = addr >> 16;
        let offset = addr & 0xFFFF;
        let system = matches!(bank, 0x00..=0x3F | 0x80..=0xBF);
        match (bank, offset) {
            (0x7E | 0x7F, _) => Some(MemoryRegion::Wram),
            (_, 0x0000..=0x1FFF) if system => Some(MemoryRegion::Wram),
            (_, 0x2000..=0x5FFF) if system => Some(MemoryRegion::Io),
            (_, 0x8000..) => Some(MemoryRegion::Cartridge),
            _ => None,
        }
    }
}

/// What the person chose to look at; kept across frames by the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnesDebuggerViewState {
    memory_base: u32,
    picked_region: MemoryRegion,
    watches: Vec<Watch>,
}

impl Default for SnesDebuggerViewState {
    fn default() -> Self {
        Self {
            memory_base: MemoryRegion::Wram.start(None),
            picked_region: MemoryRegion::Wram,
            watches: Vec::new(),
        }
    }
}

impl SnesDebuggerViewState {
    pub fn memory_base(&self) -> u32 {
        self.memory_base
    }

    /// The picker's region: the one the view's address is plainly in, or the
    /// last one picked.
    pub fn memory_region(&self) -> MemoryRegion {
        MemoryRegion::containing(self.memory_base).unwrap_or(self.picked_region)
    }

    pub fn set_memory_base(&mut self, addr: u32) {
        self.memory_base = addr & 0xFF_FFFF;
    }

    pub fn nudge_memory_base(&mut self, delta: i32) {
        self.memory_base = self.memory_base.wrapping_add_signed(delta) & 0xFF_FFFF;
    }

    pub fn pick_region(&mut self, region: MemoryRegion, save_ram: Option<u32>) {
        self.picked_region = region;
        self.memory_base = region.start(save_ram);
    }

    pub fn watches(&self) -> &[Watch] {
        &self.watches
    }

    pub fn set_watches(&mut self, watches: Vec<Watch>) {
        self.watches = watches;
    }

    pub fn add_watch(&mut self, watch: Watch) {
        self.watches.push(watch);
    }

    pub fn remove_watch(&mut self, index: usize) {
        if index < self.watches.len() {
            self.watches.remove(index);
        }
    }

    pub fn update_watch_address(&mut self, index: usize, address: u32) {
        if let Some(watch) = self.watches.get_mut(index) {
            watch.address = address;
        }
    }

    pub fn set_watch_size(&mut self, index: usize, size: WatchSize) {
        if let Some(watch) = self.watches.get_mut(index) {
            watch.size = size;
        }
    }

    /// Read everything the window shows for this frame; `None` with no game.
    pub fn snapshot(&self, snes: &Snes, trace: &CpuTrace) -> Option<SnesDebuggerSnapshot> {
        let probe = snes.debug_probe()?;
        let (m8, x8) = widths(&probe);
        let read = |addr: u32| snes.debug_peek(addr).unwrap_or(0);
        let disasm = window(read, probe.pc24(), m8, x8);
        let skip = trace.len().saturating_sub(TRACE_LINES);
        let trace = trace
            .iter()
            .skip(skip)
            .map(|e| CodeLine {
                addr: e.pc,
                bytes: e.bytes.clone(),
                text: e.text.clone(),
                is_current: false,
            })
            .collect();
        let memory = (0..MEMORY_VIEW_BYTES)
            .map(|i| snes.debug_peek(self.memory_base.wrapping_add(i) & 0xFF_FFFF))
            .collect();
        let watch_values = self.watches.iter().map(|w| read_watch(snes, *w)).collect();
        Some(SnesDebuggerSnapshot {
            probe,
            m8,
            x8,
            disasm,
            trace,
            memory_base: self.memory_base,
            memory_region: self.memory_region(),
            save_ram: snes.sram_cpu_address(),
            memory,
            watches: self.watches.clone(),
            watch_values,
        })
    }
}

/// The machine state the debugger window shows, read once per frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnesDebuggerSnapshot {
    pub probe: SnesDebugProbe,
    /// The accumulator and index registers are 8 bits wide.
    pub m8: bool,
    pub x8: bool,
    pub disasm: Vec<CodeLine>,
    pub trace: Vec<CodeLine>,
    pub memory_base: u32,
    pub memory_region: MemoryRegion,
    /// The game's first Save RAM address, for the region picker.
    pub save_ram: Option<u32>,
    /// [`MEMORY_VIEW_BYTES`] bytes from `memory_base`; `None` where nothing is.
    pub memory: Vec<Option<u8>>,
    pub watches: Vec<Watch>,
    pub watch_values: Vec<Option<u32>>,
}

impl SnesDebuggerSnapshot {
    pub fn heading(&self) -> String {
        disassembly_heading(self.probe.emulation, self.m8, self.x8)
    }

    /// The Registers panel, line by line; empty strings are the blank lines.
    pub fn register_lines(&self) -> [String; 10] {
        let p = &self.probe;
        [
            format_axy_line(p.a, p.x, p.y),
            format_sdb_line(p.s, p.d, p.db),
            format_pc_line(p.pb, p.pc),
            String::new(),
            format_p_line(p.p, p.emulation),
            format_widths_line(self.m8, self.x8),
            String::new(),
            format_cycles_line(p.master_clock, p.frame),
            format_scanline_line(p.scanline, p.dot),
            format_interrupt_line(p.nmi_enabled, p.irq_mode, p.timeup, p.waiting, p.stopped),
        ]
    }
}

/// A watch's value: `size` bytes from its address, little-endian; `None` if
/// any byte of it is not there.
pub fn read_watch(snes: &Snes, watch: Watch) -> Option<u32> {
    (0..watch.size.bytes()).try_fold(0u32, |acc, i| {
        let byte = snes.debug_peek(watch.address.wrapping_add(i) & 0xFF_FFFF)?;
        Some(acc | (u32::from(byte) << (8 * i)))
    })
}

// ── The words ──────────────────────────────────────────────────────────

fn bits(eight: bool) -> &'static str {
    if eight { "8-bit" } else { "16-bit" }
}

/// `Disassembly — native · A 8-bit · X/Y 16-bit`.
pub fn disassembly_heading(emulation: bool, m8: bool, x8: bool) -> String {
    let mode = if emulation { "emulation" } else { "native" };
    format!("Disassembly — {mode} · A {} · X/Y {}", bits(m8), bits(x8))
}

/// `008122: A9 00     lda #$00`: address, bytes padded to 8, instruction.
pub fn format_code_line(line: &CodeLine) -> String {
    format_code_line_with_digits(line, 6)
}

/// A code line with an address of `digits` hex digits: the 65816's six, the
/// SPC700's four.
pub fn format_code_line_with_digits(line: &CodeLine, digits: usize) -> String {
    let bytes: Vec<String> = line.bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{:0digits$X}: {:<8}  {}",
        line.addr,
        bytes.join(" "),
        line.text
    )
}

/// `A: 1234    X: 0010    Y: 0200`: always four digits.
pub fn format_axy_line(a: u16, x: u16, y: u16) -> String {
    format!("A: {a:04X}    X: {x:04X}    Y: {y:04X}")
}

/// `S: 1FF0    D: 0000    DB: 7E`.
pub fn format_sdb_line(s: u16, d: u16, db: u8) -> String {
    format!("S: {s:04X}    D: {d:04X}    DB: {db:02X}")
}

/// `PC: 008122 (PB 00)`.
pub fn format_pc_line(pb: u8, pc: u16) -> String {
    format!("PC: {pb:02X}{pc:04X} (PB {pb:02X})")
}

/// `P: 25  Flags: nvMxdIzC  E: native`: each flag uppercase when set.
pub fn format_p_line(p: u8, emulation: bool) -> String {
    let flags: String = "NVMXDIZC"
        .chars()
        .enumerate()
        .map(|(i, letter)| {
            if p & (0x80 >> i) != 0 {
                letter
            } else {
                letter.to_ascii_lowercase()
            }
        })
        .collect();
    let mode = if emulation { "emulation" } else { "native" };
    format!("P: {p:02X}  Flags: {flags}  E: {mode}")
}

/// `Widths: A 8-bit · X/Y 16-bit`.
pub fn format_widths_line(m8: bool, x8: bool) -> String {
    format!("Widths: A {} · X/Y {}", bits(m8), bits(x8))
}

pub fn format_cycles_line(cycles: u64, frame: u64) -> String {
    format!("Cycles: {cycles}  Frame: {frame}")
}

pub fn format_scanline_line(scanline: u16, dot: u16) -> String {
    format!("Scanline: {scanline}  Dot: {dot}")
}

/// `NMI: on  IRQ: H+V  TIMEUP: raised  State: Waiting`: NMITIMEN in words, the
/// H/V timer flag ($4211 bit 7) and the CPU's state.
pub fn format_interrupt_line(
    nmi: bool,
    irq_mode: u8,
    timeup: bool,
    waiting: bool,
    stopped: bool,
) -> String {
    let nmi = if nmi { "on" } else { "off" };
    let irq = match irq_mode & 0x03 {
        0 => "off",
        1 => "H",
        2 => "V",
        _ => "H+V",
    };
    let state = if stopped {
        "Stopped (until reset)"
    } else if waiting {
        "Waiting"
    } else {
        "Running"
    };
    let timeup = if timeup { "raised" } else { "clear" };
    format!("NMI: {nmi}  IRQ: {irq}  TIMEUP: {timeup}  State: {state}")
}

/// An address as every box and row shows it: six hex digits.
pub fn format_watch_address(address: u32) -> String {
    format!("{address:06X}")
}

/// A Memory view line: `7E0000: 00 01 3F -- …`.
pub fn format_memory_line(addr: u32, bytes: &[Option<u8>]) -> String {
    let bytes: Vec<String> = bytes
        .iter()
        .map(|b| b.map_or_else(|| "--".to_string(), |b| format!("{b:02X}")))
        .collect();
    format!("{:06X}: {}", addr & 0xFF_FFFF, bytes.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::debugging::trace_ring::TraceRing;
    use crate::snes::debugging::controller::SnesDebuggerController;
    use crate::snes::debugging::test_support::{
        CODE, lorom_with_code, snes_running, snes_with_rom,
    };

    fn line(addr: u32, bytes: &[u8], text: &str) -> CodeLine {
        CodeLine {
            addr,
            bytes: bytes.to_vec(),
            text: text.to_string(),
            is_current: false,
        }
    }

    #[test]
    fn code_lines_read_address_bytes_padded_and_instruction() {
        assert_eq!(
            format_code_line(&line(0x00_8122, &[0xA9, 0x00], "lda #$00")),
            "008122: A9 00     lda #$00"
        );
        assert_eq!(
            format_code_line(&line(0x00_8124, &[0x8D, 0x00, 0x21], "sta $2100")),
            "008124: 8D 00 21  sta $2100"
        );
        assert_eq!(
            format_code_line(&line(0x00_812A, &[0x22, 0x00, 0x80, 0x7E], "jsl $7E8000")),
            "00812A: 22 00 80 7E  jsl $7E8000"
        );
        assert_eq!(
            format_code_line(&line(0x00_811C, &[0x18], "clc")),
            "00811C: 18        clc"
        );
    }

    #[test]
    fn heading_names_the_mode_and_widths() {
        assert_eq!(
            disassembly_heading(false, true, false),
            "Disassembly — native · A 8-bit · X/Y 16-bit"
        );
        assert_eq!(
            disassembly_heading(true, true, true),
            "Disassembly — emulation · A 8-bit · X/Y 8-bit"
        );
        assert_eq!(
            disassembly_heading(false, false, false),
            "Disassembly — native · A 16-bit · X/Y 16-bit"
        );
    }

    #[test]
    fn register_lines_read_as_agreed() {
        assert_eq!(
            format_axy_line(0x1234, 0x0010, 0x0200),
            "A: 1234    X: 0010    Y: 0200"
        );
        assert_eq!(
            format_sdb_line(0x1FF0, 0x0000, 0x7E),
            "S: 1FF0    D: 0000    DB: 7E"
        );
        assert_eq!(format_pc_line(0x00, 0x8122), "PC: 008122 (PB 00)");
        assert_eq!(
            format_p_line(0x25, false),
            "P: 25  Flags: nvMxdIzC  E: native"
        );
        assert_eq!(
            format_p_line(0x34, true),
            "P: 34  Flags: nvMXdIzc  E: emulation"
        );
        assert_eq!(
            format_p_line(0xFF, false),
            "P: FF  Flags: NVMXDIZC  E: native"
        );
        assert_eq!(
            format_widths_line(true, false),
            "Widths: A 8-bit · X/Y 16-bit"
        );
        assert_eq!(
            format_widths_line(false, false),
            "Widths: A 16-bit · X/Y 16-bit"
        );
        assert_eq!(
            format_cycles_line(1_834_562, 42),
            "Cycles: 1834562  Frame: 42"
        );
        assert_eq!(format_scanline_line(112, 230), "Scanline: 112  Dot: 230");
    }

    #[test]
    fn interrupt_line_reads_in_words() {
        assert_eq!(
            format_interrupt_line(true, 0, false, false, false),
            "NMI: on  IRQ: off  TIMEUP: clear  State: Running"
        );
        assert_eq!(
            format_interrupt_line(false, 1, false, false, false),
            "NMI: off  IRQ: H  TIMEUP: clear  State: Running"
        );
        assert_eq!(
            format_interrupt_line(false, 2, false, true, false),
            "NMI: off  IRQ: V  TIMEUP: clear  State: Waiting"
        );
        assert_eq!(
            format_interrupt_line(false, 3, true, false, true),
            "NMI: off  IRQ: H+V  TIMEUP: raised  State: Stopped (until reset)"
        );
    }

    #[test]
    fn memory_lines_and_watches_dash_what_is_not_there() {
        assert_eq!(
            format_memory_line(0x7E_0000, &[Some(0x00), Some(0x01), Some(0x3F), None]),
            "7E0000: 00 01 3F --"
        );
        assert_eq!(format_watch_value(WatchSize::Byte, Some(0x3F)), "= 3F");
        assert_eq!(format_watch_value(WatchSize::Half, Some(0x0A41)), "= 0A41");
        assert_eq!(format_watch_value(WatchSize::Half, None), "= ----");
        assert_eq!(format_watch_address(0x7E_0010), "7E0010");
    }

    #[test]
    fn regions_are_wram_cartridge_save_ram_and_io() {
        let names: Vec<&str> = MemoryRegion::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(names, ["WRAM", "Cartridge", "Save RAM", "I/O"]);
        assert_eq!(MemoryRegion::Wram.start(None), 0x7E_0000);
        assert_eq!(MemoryRegion::Cartridge.start(None), 0x00_8000);
        assert_eq!(MemoryRegion::SaveRam.start(Some(0x30_6000)), 0x30_6000);
        assert_eq!(MemoryRegion::SaveRam.start(None), 0x70_0000);
        assert_eq!(MemoryRegion::Io.start(None), 0x00_2100);
    }

    #[test]
    fn the_view_opens_on_wram_and_follows_the_address() {
        let mut view = SnesDebuggerViewState::default();
        assert_eq!(view.memory_base(), 0x7E_0000);
        assert_eq!(view.memory_region(), MemoryRegion::Wram);
        view.pick_region(MemoryRegion::SaveRam, Some(0x70_0000));
        assert_eq!(view.memory_base(), 0x70_0000);
        assert_eq!(view.memory_region(), MemoryRegion::SaveRam, "the last pick");
        view.set_memory_base(0x00_4300);
        assert_eq!(view.memory_region(), MemoryRegion::Io);
        view.set_memory_base(0x00_8000);
        assert_eq!(view.memory_region(), MemoryRegion::Cartridge);
        view.set_memory_base(0x00_0010);
        assert_eq!(view.memory_region(), MemoryRegion::Wram, "the low mirror");
        view.set_memory_base(0xFF_FFF8);
        view.nudge_memory_base(16);
        assert_eq!(view.memory_base(), 0x00_0008, "wraps at 24 bits");
    }

    #[test]
    fn watches_read_little_endian_from_the_address_typed() {
        // lda #$41 ; sta $0010 ; lda #$0A ; sta $0011
        let mut snes = snes_running(&[0xA9, 0x41, 0x8D, 0x10, 0x00, 0xA9, 0x0A, 0x8D, 0x11, 0x00]);
        let mut dbg = SnesDebuggerController::new(true);
        for _ in 0..4 {
            dbg.step_into(&mut snes);
        }
        let watch = |address, size| Watch { address, size };
        assert_eq!(
            read_watch(&snes, watch(0x7E_0010, WatchSize::Half)),
            Some(0x0A41)
        );
        assert_eq!(
            read_watch(&snes, watch(0x7E_0011, WatchSize::Byte)),
            Some(0x0A)
        );
        assert_eq!(
            read_watch(&snes, watch(0x70_0000, WatchSize::Word)),
            None,
            "no save RAM"
        );
    }

    #[test]
    fn snapshot_just_after_reset_is_emulation_mode() {
        let snes = snes_running(&[0x78, 0x18, 0xFB]); // sei ; clc ; xce
        let view = SnesDebuggerViewState::default();
        let s = view.snapshot(&snes, &TraceRing::with_capacity(4)).unwrap();
        assert_eq!(s.heading(), "Disassembly — emulation · A 8-bit · X/Y 8-bit");
        let lines = s.register_lines();
        assert_eq!(lines[0], "A: 0000    X: 0000    Y: 0000");
        assert_eq!(lines[1], "S: 01FF    D: 0000    DB: 00");
        assert_eq!(lines[2], "PC: 008000 (PB 00)");
        assert!(lines[4].ends_with("E: emulation"), "{}", lines[4]);
        assert_eq!(lines[5], "Widths: A 8-bit · X/Y 8-bit");
        assert_eq!(
            lines[9],
            "NMI: off  IRQ: off  TIMEUP: clear  State: Running"
        );
        let current: Vec<_> = s.disasm.iter().filter(|l| l.is_current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(format_code_line(current[0]), "008000: 78        sei");
        assert_eq!(s.memory.len(), MEMORY_VIEW_BYTES as usize);
        assert_eq!(s.memory_base, 0x7E_0000);
    }

    #[test]
    fn snapshot_in_native_mode_reads_the_widths_and_waits() {
        // clc ; xce ; rep #$10 ; sep #$20 ; wai (an NMI-less, IRQ-less wai never wakes)
        let mut snes = snes_running(&[0x18, 0xFB, 0xC2, 0x10, 0xE2, 0x20, 0xCB]);
        let mut dbg = SnesDebuggerController::new(true);
        for _ in 0..4 {
            dbg.step_into(&mut snes);
        }
        let view = SnesDebuggerViewState::default();
        let s = view.snapshot(&snes, dbg.trace()).unwrap();
        assert_eq!(s.heading(), "Disassembly — native · A 8-bit · X/Y 16-bit");
        assert!(
            s.register_lines()[4].contains("Flags: nvMxdIz"),
            "{}",
            s.register_lines()[4]
        );
        assert!(s.register_lines()[4].ends_with("E: native"));
        assert_eq!(s.register_lines()[5], "Widths: A 8-bit · X/Y 16-bit");
        assert_eq!(s.trace.len(), 4);
        assert_eq!(format_code_line(&s.trace[3]), "008004: E2 20     sep #$20");
        dbg.step_into(&mut snes);
        let s = view.snapshot(&snes, dbg.trace()).unwrap();
        assert!(s.register_lines()[9].ends_with("State: Waiting"));
    }

    #[test]
    fn snapshot_after_stp_says_stopped_until_reset() {
        let mut snes = snes_running(&[0xDB]);
        let mut dbg = SnesDebuggerController::new(true);
        dbg.step_into(&mut snes);
        let s = SnesDebuggerViewState::default()
            .snapshot(&snes, dbg.trace())
            .unwrap();
        assert!(s.register_lines()[9].ends_with("State: Stopped (until reset)"));
    }

    #[test]
    fn snapshot_reads_save_ram_as_dashes_when_the_game_has_none() {
        let mut view = SnesDebuggerViewState::default();
        let without = snes_running(&[0xEA]);
        view.pick_region(MemoryRegion::SaveRam, without.sram_cpu_address());
        let s = view
            .snapshot(&without, &TraceRing::with_capacity(1))
            .unwrap();
        assert!(s.memory.iter().all(Option::is_none));
        assert_eq!(s.memory_region, MemoryRegion::SaveRam);
        let with = snes_with_rom(&lorom_with_code(&[0xEA], true));
        let s = view.snapshot(&with, &TraceRing::with_capacity(1)).unwrap();
        assert!(s.memory.iter().all(Option::is_some));
    }

    #[test]
    fn snapshot_trace_holds_the_last_32_instructions_newest_last() {
        let mut snes = snes_running(&[0xEA; 64]);
        let mut dbg = SnesDebuggerController::new(true);
        for _ in 0..40 {
            dbg.step_into(&mut snes);
        }
        let s = SnesDebuggerViewState::default()
            .snapshot(&snes, dbg.trace())
            .unwrap();
        assert_eq!(s.trace.len(), 32);
        assert_eq!(s.trace.last().unwrap().addr, CODE + 39);
    }
}
