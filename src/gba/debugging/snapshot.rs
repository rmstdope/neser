//! What the GBA debugger window shows, gathered once per frame, and the
//! exact strings it shows it with.
//!
//! [`GbaDebuggerViewState`] holds what the person chose to look at (the
//! memory view's address and region, the watch list); [`GbaDebuggerSnapshot`]
//! is the machine state read for one frame. Every line of text the window
//! draws comes from a `format_*` function here, so the words are tested
//! without drawing anything.

use super::disasm::{disasm_arm, disasm_thumb_with_next};
use super::trace::CpuTrace;
use crate::gba::Gba;
use crate::gba::cpu::CpuMode;
use crate::gba::cpu::registers::{
    BankedRegisters, FLAG_C, FLAG_F, FLAG_I, FLAG_N, FLAG_T, FLAG_V, FLAG_Z,
};

/// Disassembly lines shown: 10 before the PC, the PC and 9 after.
const DISASM_LINES: u32 = 20;
const DISASM_LINES_BEFORE_PC: u32 = 10;
/// CPU Trace lines shown, newest last.
const TRACE_LINES: usize = 32;
/// The memory view: 16 lines of 16 bytes.
pub const MEMORY_VIEW_BYTES: u32 = 256;

/// A Memory Watch row's read width.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WatchSize {
    #[default]
    Byte,
    Half,
    Word,
}

impl WatchSize {
    pub const ALL: [WatchSize; 3] = [WatchSize::Byte, WatchSize::Half, WatchSize::Word];

    /// The size picker's label, in bits.
    pub fn label(self) -> &'static str {
        match self {
            WatchSize::Byte => "8",
            WatchSize::Half => "16",
            WatchSize::Word => "32",
        }
    }

    pub fn bytes(self) -> u32 {
        match self {
            WatchSize::Byte => 1,
            WatchSize::Half => 2,
            WatchSize::Word => 4,
        }
    }

    /// Parse a label (`8`, `16`, `32`), as the `.debug` file stores it.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.label() == label)
    }

    /// A size picker's bits (8, 16, 32) as a watch size; anything else reads a byte.
    pub fn from_bits(bits: u8) -> Self {
        Self::from_label(&bits.to_string()).unwrap_or_default()
    }
}

/// One Memory Watch row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watch {
    pub address: u32,
    pub size: WatchSize,
}

/// The Memory view's region picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryRegion {
    Bios,
    Ewram,
    Iwram,
    Io,
    Palette,
    Vram,
    Oam,
    Cartridge,
}

impl MemoryRegion {
    pub const ALL: [MemoryRegion; 8] = [
        MemoryRegion::Bios,
        MemoryRegion::Ewram,
        MemoryRegion::Iwram,
        MemoryRegion::Io,
        MemoryRegion::Palette,
        MemoryRegion::Vram,
        MemoryRegion::Oam,
        MemoryRegion::Cartridge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MemoryRegion::Bios => "BIOS",
            MemoryRegion::Ewram => "EWRAM",
            MemoryRegion::Iwram => "IWRAM",
            MemoryRegion::Io => "I/O",
            MemoryRegion::Palette => "Palette",
            MemoryRegion::Vram => "VRAM",
            MemoryRegion::Oam => "OAM",
            MemoryRegion::Cartridge => "Cartridge",
        }
    }

    pub fn start(self) -> u32 {
        match self {
            MemoryRegion::Bios => 0x0000_0000,
            MemoryRegion::Ewram => 0x0200_0000,
            MemoryRegion::Iwram => 0x0300_0000,
            MemoryRegion::Io => 0x0400_0000,
            MemoryRegion::Palette => 0x0500_0000,
            MemoryRegion::Vram => 0x0600_0000,
            MemoryRegion::Oam => 0x0700_0000,
            MemoryRegion::Cartridge => 0x0800_0000,
        }
    }

    /// The region an address falls in (its mirrors included); the gaps of
    /// the memory map fall in none.
    pub fn containing(addr: u32) -> Option<Self> {
        match addr >> 24 {
            0x00 if addr < 0x4000 => Some(MemoryRegion::Bios),
            0x02 => Some(MemoryRegion::Ewram),
            0x03 => Some(MemoryRegion::Iwram),
            0x04 => Some(MemoryRegion::Io),
            0x05 => Some(MemoryRegion::Palette),
            0x06 => Some(MemoryRegion::Vram),
            0x07 => Some(MemoryRegion::Oam),
            0x08..=0x0D => Some(MemoryRegion::Cartridge),
            _ => None,
        }
    }
}

/// What the person chose to look at; kept across frames by the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaDebuggerViewState {
    memory_base: u32,
    picked_region: MemoryRegion,
    watches: Vec<Watch>,
}

impl Default for GbaDebuggerViewState {
    fn default() -> Self {
        Self {
            memory_base: MemoryRegion::Iwram.start(),
            picked_region: MemoryRegion::Iwram,
            watches: Vec::new(),
        }
    }
}

impl GbaDebuggerViewState {
    pub fn memory_base(&self) -> u32 {
        self.memory_base
    }

    /// The picker's region: the one the view's address is in, or the last
    /// one picked when the address is in a gap of the memory map.
    pub fn memory_region(&self) -> MemoryRegion {
        MemoryRegion::containing(self.memory_base).unwrap_or(self.picked_region)
    }

    pub fn set_memory_base(&mut self, addr: u32) {
        self.memory_base = addr;
    }

    pub fn nudge_memory_base(&mut self, delta: i32) {
        self.memory_base = self.memory_base.wrapping_add_signed(delta);
    }

    pub fn pick_region(&mut self, region: MemoryRegion) {
        self.picked_region = region;
        self.memory_base = region.start();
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

    /// Read everything the window shows for this frame.
    pub fn snapshot(&self, gba: &mut Gba, trace: &CpuTrace) -> GbaDebuggerSnapshot {
        let cpu = gba.cpu();
        let regs = cpu.regs.r;
        let cpsr = cpu.regs.cpsr;
        let thumb = cpu.thumb();
        let banked = cpu.regs.banked();
        let spsr = cpu.regs.spsr();
        let cycles = cpu.cycles;
        let halted = cpu.is_halted();
        let bus = gba.bus();
        let frame = bus.ppu.frame_count();
        let scanline = bus.ppu.read_vcount();
        let dot = bus.ppu.line_cycle() / 4;
        let (ime, ie, if_flags) = (bus.ic.ime, bus.ic.ie, bus.ic.if_flags);

        let disasm = disassembly_window(gba, regs[15], thumb);
        let skip = trace.len().saturating_sub(TRACE_LINES);
        let trace = trace
            .iter()
            .skip(skip)
            .map(|e| CodeLine {
                addr: e.pc,
                thumb: e.thumb,
                raw: e.instr,
                text: e.disasm.clone(),
                is_current: false,
            })
            .collect();
        let bus = gba.bus_mut();
        let memory = (0..MEMORY_VIEW_BYTES)
            .map(|i| bus.debug_read8(self.memory_base.wrapping_add(i)))
            .collect();
        let watch_values = self.watches.iter().map(|w| read_watch(gba, *w)).collect();

        GbaDebuggerSnapshot {
            regs,
            cpsr,
            spsr,
            mode: CpuMode::from_bits(cpsr),
            thumb,
            banked,
            cycles,
            frame,
            scanline,
            dot,
            ime,
            ie,
            if_flags,
            halted,
            disasm,
            trace,
            memory_base: self.memory_base,
            memory_region: self.memory_region(),
            memory,
            watches: self.watches.clone(),
            watch_values,
        }
    }
}

/// One line of Disassembly or CPU Trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLine {
    pub addr: u32,
    pub thumb: bool,
    /// The instruction word (ARM) or halfword (Thumb).
    pub raw: u32,
    /// The disassembler's text, before [`mnemonic_case`].
    pub text: String,
    pub is_current: bool,
}

/// The machine state the debugger window shows, read once per frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaDebuggerSnapshot {
    /// r0–r15 as the current mode sees them.
    pub regs: [u32; 16],
    pub cpsr: u32,
    /// The current mode's SPSR (CPSR itself in User and System).
    pub spsr: u32,
    pub mode: Option<CpuMode>,
    pub thumb: bool,
    pub banked: BankedRegisters,
    pub cycles: u64,
    pub frame: u64,
    pub scanline: u16,
    pub dot: u32,
    pub ime: bool,
    pub ie: u16,
    pub if_flags: u16,
    pub halted: bool,
    pub disasm: Vec<CodeLine>,
    pub trace: Vec<CodeLine>,
    pub memory_base: u32,
    pub memory_region: MemoryRegion,
    /// [`MEMORY_VIEW_BYTES`] bytes from `memory_base`; `None` where nothing is.
    pub memory: Vec<Option<u8>>,
    pub watches: Vec<Watch>,
    pub watch_values: Vec<Option<u32>>,
}

fn disassembly_window(gba: &mut Gba, pc: u32, thumb: bool) -> Vec<CodeLine> {
    let step = if thumb { 2 } else { 4 };
    let first = pc.wrapping_sub(DISASM_LINES_BEFORE_PC * step);
    let bus = gba.bus_mut();
    (0..DISASM_LINES)
        .map(|i| {
            let addr = first.wrapping_add(i * step);
            let (raw, text) = if thumb {
                let hw = bus.peek16(addr);
                let next = bus.peek16(addr.wrapping_add(2));
                (u32::from(hw), disasm_thumb_with_next(hw, next, addr))
            } else {
                let word = bus.peek32(addr);
                (word, disasm_arm(word, addr))
            };
            CodeLine {
                addr,
                thumb,
                raw,
                text,
                is_current: addr == pc,
            }
        })
        .collect()
}

/// A watch's value: the address rounded down to the size, read in the GBA's
/// little-endian order; `None` if any byte of it is missing.
pub fn read_watch(gba: &mut Gba, watch: Watch) -> Option<u32> {
    let n = watch.size.bytes();
    let base = watch.address & !(n - 1);
    let bus = gba.bus_mut();
    (0..n).try_fold(0u32, |acc, i| {
        let byte = bus.debug_read8(base.wrapping_add(i))?;
        Some(acc | (u32::from(byte) << (8 * i)))
    })
}

// ── The words ──────────────────────────────────────────────────────────

/// The disassembler's text as the window shows it: lowercase, with hex
/// literals after `0x` kept uppercase (`b #0x0800012A`).
pub fn mnemonic_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '0' && matches!(chars.peek(), Some('x' | 'X')) {
            out.push('0');
            out.push('x');
            chars.next();
            while let Some(&h) = chars.peek().filter(|h| h.is_ascii_hexdigit()) {
                out.push(h.to_ascii_uppercase());
                chars.next();
            }
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

/// `T 08000124: 4802      ldr r0, …`: tag, address, raw bytes padded to 8.
pub fn format_code_line(line: &CodeLine) -> String {
    let (tag, raw) = if line.thumb {
        ("T", format!("{:04X}", line.raw & 0xFFFF))
    } else {
        ("A", format!("{:08X}", line.raw))
    };
    format!(
        "{tag} {:08X}: {raw:<8}  {}",
        line.addr,
        mnemonic_case(&line.text)
    )
}

pub fn disassembly_heading(thumb: bool) -> &'static str {
    if thumb {
        "Disassembly — Thumb"
    } else {
        "Disassembly — ARM"
    }
}

/// `r0: 03000F10` … `sp: …`, `lr: …`, `pc: …`.
pub fn format_register_cells(regs: &[u32; 16]) -> Vec<String> {
    regs.iter()
        .enumerate()
        .map(|(i, v)| {
            let name = match i {
                13 => "sp".to_string(),
                14 => "lr".to_string(),
                15 => "pc".to_string(),
                _ => format!("r{i}"),
            };
            format!("{name}: {v:08X}")
        })
        .collect()
}

fn flag(cpsr: u32, bit: u32, letter: char) -> char {
    if cpsr & bit != 0 {
        letter
    } else {
        letter.to_ascii_lowercase()
    }
}

/// `CPSR: 6000001F  Flags: nZCv  i f t`: each letter uppercase when set.
pub fn format_cpsr_line(cpsr: u32) -> String {
    format!(
        "CPSR: {cpsr:08X}  Flags: {}{}{}{}  {} {} {}",
        flag(cpsr, FLAG_N, 'N'),
        flag(cpsr, FLAG_Z, 'Z'),
        flag(cpsr, FLAG_C, 'C'),
        flag(cpsr, FLAG_V, 'V'),
        flag(cpsr, FLAG_I, 'I'),
        flag(cpsr, FLAG_F, 'F'),
        flag(cpsr, FLAG_T, 'T'),
    )
}

fn mode_name(cpsr: u32) -> String {
    match CpuMode::from_bits(cpsr) {
        Some(CpuMode::User) => "User".to_string(),
        Some(CpuMode::Fiq) => "FIQ".to_string(),
        Some(CpuMode::Irq) => "IRQ".to_string(),
        Some(CpuMode::Supervisor) => "Supervisor".to_string(),
        Some(CpuMode::Abort) => "Abort".to_string(),
        Some(CpuMode::Undefined) => "Undefined".to_string(),
        Some(CpuMode::System) => "System".to_string(),
        None => format!("Invalid ({:02X})", cpsr & 0x1F),
    }
}

/// `Mode: System  State: Thumb`.
pub fn format_mode_line(cpsr: u32) -> String {
    let state = if cpsr & FLAG_T != 0 { "Thumb" } else { "ARM" };
    format!("Mode: {}  State: {state}", mode_name(cpsr))
}

/// `SPSR: 0000001F`, or `SPSR: — (System has none)` in User and System.
pub fn format_spsr_line(cpsr: u32, spsr: u32) -> String {
    match CpuMode::from_bits(cpsr) {
        Some(mode) if !mode.has_spsr() => format!("SPSR: — ({} has none)", mode_name(cpsr)),
        _ => format!("SPSR: {spsr:08X}"),
    }
}

pub fn format_cycles_line(cycles: u64, frame: u64) -> String {
    format!("Cycles: {cycles}  Frame: {frame}")
}

pub fn format_scanline_line(scanline: u16, dot: u32) -> String {
    format!("Scanline: {scanline}  Dot: {dot}")
}

pub fn format_interrupt_line(ime: bool, ie: u16, if_flags: u16, halted: bool) -> String {
    let state = if halted { "Halted" } else { "Running" };
    format!(
        "IME: {}  IE: {ie:04X}  IF: {if_flags:04X}  State: {state}",
        u8::from(ime)
    )
}

/// The Banked registers fold: FIQ, SVC, ABT, IRQ, UND, one line each.
pub fn format_banked_lines(banked: &BankedRegisters) -> [String; 5] {
    let rest = |b: &crate::gba::cpu::registers::ModeBank| {
        format!("sp: {:08X}  lr: {:08X}  SPSR: {:08X}", b.sp, b.lr, b.spsr)
    };
    let r8_r12 = banked
        .fiq_r8_r12
        .iter()
        .map(|v| format!("{v:08X}"))
        .collect::<Vec<_>>()
        .join(" ");
    [
        format!("FIQ  r8–r12: {r8_r12}  {}", rest(&banked.fiq)),
        format!("SVC  {}", rest(&banked.svc)),
        format!("ABT  {}", rest(&banked.abt)),
        format!("IRQ  {}", rest(&banked.irq)),
        format!("UND  {}", rest(&banked.und)),
    ]
}

/// `= 1F`, `= 03FF`, `= 0000001F`; `--` per missing byte.
pub fn format_watch_value(size: WatchSize, value: Option<u32>) -> String {
    let digits = 2 * size.bytes() as usize;
    match value {
        Some(v) => format!("= {v:0digits$X}"),
        None => format!("= {}", "-".repeat(digits)),
    }
}

/// A memory view byte: two hex digits, or `--` where nothing is.
pub fn format_memory_byte(byte: Option<u8>) -> String {
    byte.map_or_else(|| "--".to_string(), |b| format!("{b:02X}"))
}

/// A Memory view line: `03000000: 00 1F -- …`, the address and its bytes.
pub fn format_memory_line(addr: u32, bytes: &[Option<u8>]) -> String {
    let bytes: Vec<String> = bytes.iter().map(|b| format_memory_byte(*b)).collect();
    format!("{addr:08X}: {}", bytes.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::gba::cpu::CpuMode;
    use crate::gba::cpu::registers::{BankedRegisters, ModeBank};
    use crate::gba::debugging::controller::GbaDebuggerController;
    use crate::gba::debugging::test_support::{
        CODE, LOOP, MOV_R0_0, gba_running_arm, gba_running_thumb,
    };

    #[test]
    fn memory_line_shows_the_address_and_dashes_where_nothing_is() {
        assert_eq!(
            format_memory_line(0x0300_0000, &[Some(0x00), Some(0x1F), None]),
            "03000000: 00 1F --"
        );
    }

    #[test]
    fn cpsr_line_writes_set_flags_uppercase() {
        assert_eq!(
            format_cpsr_line(0x6000_001F),
            "CPSR: 6000001F  Flags: nZCv  i f t"
        );
        assert_eq!(
            format_cpsr_line(0x9000_00FF),
            "CPSR: 900000FF  Flags: NzcV  I F T"
        );
    }

    #[test]
    fn mode_line_names_the_mode_and_state() {
        assert_eq!(format_mode_line(0x6000_003F), "Mode: System  State: Thumb");
        assert_eq!(format_mode_line(0x0000_0010), "Mode: User  State: ARM");
        assert_eq!(format_mode_line(0x0000_0011), "Mode: FIQ  State: ARM");
        assert_eq!(format_mode_line(0x0000_0012), "Mode: IRQ  State: ARM");
        assert_eq!(
            format_mode_line(0x0000_0013),
            "Mode: Supervisor  State: ARM"
        );
        assert_eq!(format_mode_line(0x0000_0017), "Mode: Abort  State: ARM");
        assert_eq!(format_mode_line(0x0000_001B), "Mode: Undefined  State: ARM");
    }

    #[test]
    fn spsr_line_says_user_and_system_have_none() {
        assert_eq!(format_spsr_line(0x1F, 0), "SPSR: — (System has none)");
        assert_eq!(format_spsr_line(0x10, 0), "SPSR: — (User has none)");
        assert_eq!(format_spsr_line(0x12, 0x0000_001F), "SPSR: 0000001F");
    }

    #[test]
    fn timing_and_interrupt_lines() {
        assert_eq!(
            format_cycles_line(1_823_344, 61),
            "Cycles: 1823344  Frame: 61"
        );
        assert_eq!(format_scanline_line(112, 210), "Scanline: 112  Dot: 210");
        assert_eq!(
            format_interrupt_line(true, 0x0001, 0x0000, false),
            "IME: 1  IE: 0001  IF: 0000  State: Running"
        );
        assert_eq!(
            format_interrupt_line(false, 0x2000, 0x0003, true),
            "IME: 0  IE: 2000  IF: 0003  State: Halted"
        );
    }

    #[test]
    fn register_cells_are_named_and_eight_digits() {
        let mut regs = [0u32; 16];
        regs[0] = 0x0300_0F10;
        regs[13] = 0x0300_7F00;
        regs[15] = 0x0800_0128;
        let cells = format_register_cells(&regs);
        assert_eq!(cells.len(), 16);
        assert_eq!(cells[0], "r0: 03000F10");
        assert_eq!(cells[12], "r12: 00000000");
        assert_eq!(cells[13], "sp: 03007F00");
        assert_eq!(cells[14], "lr: 00000000");
        assert_eq!(cells[15], "pc: 08000128");
    }

    #[test]
    fn banked_lines_one_per_mode() {
        let bank = |sp, lr, spsr| ModeBank { sp, lr, spsr };
        let banked = BankedRegisters {
            fiq_r8_r12: [1, 2, 3, 4, 5],
            fiq: bank(0, 0, 0x10),
            svc: bank(0x0300_7FE0, 0, 0x10),
            abt: bank(0, 0, 0x10),
            irq: bank(0x0300_7FA0, 0x0800_0300, 0x1F),
            und: bank(0, 0, 0x10),
        };
        assert_eq!(
            format_banked_lines(&banked),
            [
                "FIQ  r8–r12: 00000001 00000002 00000003 00000004 00000005  sp: 00000000  lr: 00000000  SPSR: 00000010",
                "SVC  sp: 03007FE0  lr: 00000000  SPSR: 00000010",
                "ABT  sp: 00000000  lr: 00000000  SPSR: 00000010",
                "IRQ  sp: 03007FA0  lr: 08000300  SPSR: 0000001F",
                "UND  sp: 00000000  lr: 00000000  SPSR: 00000010",
            ]
        );
    }

    #[test]
    fn code_line_tags_thumb_and_pads_bytes() {
        let thumb = CodeLine {
            addr: 0x0800_0124,
            thumb: true,
            raw: 0x4802,
            text: "LDR R0, [PC, #0x8] ; =0x08000130".to_string(),
            is_current: true,
        };
        assert_eq!(
            format_code_line(&thumb),
            "T 08000124: 4802      ldr r0, [pc, #0x8] ; =0x08000130"
        );
        let arm = CodeLine {
            addr: 0x0800_0120,
            thumb: false,
            raw: 0xE12F_FF10,
            text: "BX R0".to_string(),
            is_current: false,
        };
        assert_eq!(format_code_line(&arm), "A 08000120: E12FFF10  bx r0");
    }

    #[test]
    fn mnemonic_case_keeps_hex_literals_uppercase() {
        assert_eq!(mnemonic_case("B #0x0800012A"), "b #0x0800012A");
        assert_eq!(mnemonic_case("MSR CPSR_fc, R0"), "msr cpsr_fc, r0");
        assert_eq!(
            mnemonic_case("LDMIA R13!, {R0, R15}"),
            "ldmia r13!, {r0, r15}"
        );
        assert_eq!(mnemonic_case("BL (prefix)"), "bl (prefix)");
    }

    #[test]
    fn disassembly_heading_names_the_state() {
        assert_eq!(disassembly_heading(true), "Disassembly — Thumb");
        assert_eq!(disassembly_heading(false), "Disassembly — ARM");
    }

    #[test]
    fn watch_value_pads_to_size_and_dashes_missing_bytes() {
        assert_eq!(format_watch_value(WatchSize::Byte, Some(0x1F)), "= 1F");
        assert_eq!(format_watch_value(WatchSize::Half, Some(0x3FF)), "= 03FF");
        assert_eq!(
            format_watch_value(WatchSize::Word, Some(0x1F)),
            "= 0000001F"
        );
        assert_eq!(format_watch_value(WatchSize::Byte, None), "= --");
        assert_eq!(format_watch_value(WatchSize::Half, None), "= ----");
        assert_eq!(format_watch_value(WatchSize::Word, None), "= --------");
    }

    #[test]
    fn watch_sizes_are_8_16_and_32() {
        let labels: Vec<_> = WatchSize::ALL.iter().map(|s| s.label()).collect();
        assert_eq!(labels, ["8", "16", "32"]);
        assert_eq!(WatchSize::default(), WatchSize::Byte);
    }

    #[test]
    fn a_size_pickers_bits_are_a_watch_size_and_anything_else_a_byte() {
        assert_eq!(WatchSize::from_bits(8), WatchSize::Byte);
        assert_eq!(WatchSize::from_bits(16), WatchSize::Half);
        assert_eq!(WatchSize::from_bits(32), WatchSize::Word);
        assert_eq!(WatchSize::from_bits(12), WatchSize::Byte);
    }

    #[test]
    fn watch_reads_round_down_and_read_little_endian() {
        use crate::gba::cpu::Bus;
        let mut gba = gba_running_thumb(&[LOOP]);
        gba.bus_mut().write32(0x0300_0000, 0x1122_3344);
        let read =
            |gba: &mut crate::gba::Gba, address, size| read_watch(gba, Watch { address, size });
        assert_eq!(read(&mut gba, 0x0300_0003, WatchSize::Byte), Some(0x11));
        assert_eq!(read(&mut gba, 0x0300_0003, WatchSize::Half), Some(0x1122));
        assert_eq!(
            read(&mut gba, 0x0300_0003, WatchSize::Word),
            Some(0x1122_3344)
        );
        assert_eq!(read(&mut gba, 0x0000_4000, WatchSize::Word), None);
    }

    #[test]
    fn regions_start_where_the_memory_map_does() {
        let starts: Vec<_> = MemoryRegion::ALL
            .iter()
            .map(|r| (r.name(), r.start()))
            .collect();
        assert_eq!(
            starts,
            [
                ("BIOS", 0x0000_0000),
                ("EWRAM", 0x0200_0000),
                ("IWRAM", 0x0300_0000),
                ("I/O", 0x0400_0000),
                ("Palette", 0x0500_0000),
                ("VRAM", 0x0600_0000),
                ("OAM", 0x0700_0000),
                ("Cartridge", 0x0800_0000),
            ]
        );
    }

    #[test]
    fn view_opens_on_iwram_and_picking_a_region_jumps_to_its_start() {
        let mut view = GbaDebuggerViewState::default();
        assert_eq!(view.memory_base(), 0x0300_0000);
        assert_eq!(view.memory_region(), MemoryRegion::Iwram);
        view.pick_region(MemoryRegion::Palette);
        assert_eq!(view.memory_base(), 0x0500_0000);
        view.set_memory_base(0x0800_1234);
        assert_eq!(view.memory_region(), MemoryRegion::Cartridge);
        view.set_memory_base(0x0000_4000);
        assert_eq!(
            view.memory_region(),
            MemoryRegion::Palette,
            "none: keeps the last picked"
        );
    }

    #[test]
    fn nudging_the_view_wraps_at_the_ends_of_the_address_space() {
        let mut view = GbaDebuggerViewState::default();
        view.set_memory_base(0);
        view.nudge_memory_base(-16);
        assert_eq!(view.memory_base(), 0xFFFF_FFF0);
        view.nudge_memory_base(16);
        assert_eq!(view.memory_base(), 0);
    }

    #[test]
    fn watch_list_adds_edits_resizes_and_removes() {
        let mut view = GbaDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x0300_0000,
            size: WatchSize::Word,
        });
        view.add_watch(Watch {
            address: 0x0200_0000,
            size: WatchSize::Byte,
        });
        view.update_watch_address(1, 0x0200_0010);
        view.set_watch_size(1, WatchSize::Half);
        view.remove_watch(0);
        assert_eq!(
            view.watches(),
            &[Watch {
                address: 0x0200_0010,
                size: WatchSize::Half
            }]
        );
    }

    #[test]
    fn snapshot_reads_registers_code_memory_and_watches() {
        use crate::gba::cpu::Bus;
        let mut gba = gba_running_thumb(&[MOV_R0_0, LOOP]);
        gba.bus_mut().write8(0x0300_0001, 0xAB);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        let mut view = GbaDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x0300_0000,
            size: WatchSize::Half,
        });

        let snap = view.snapshot(&mut gba, dbg.trace());
        assert!(snap.thumb);
        assert_eq!(snap.regs[15], CODE);
        assert_eq!(snap.disasm.len(), 20);
        let current: Vec<_> = snap.disasm.iter().filter(|l| l.is_current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].addr, CODE);
        assert_eq!(current[0].text, "MOV R0, #0");
        assert!(snap.trace.is_empty());
        assert_eq!(snap.memory_base, 0x0300_0000);
        assert_eq!(snap.memory.len(), 256);
        assert_eq!(snap.memory[1], Some(0xAB));
        assert_eq!(snap.watch_values, vec![Some(0xAB00)]);
        assert_eq!(snap.mode, Some(CpuMode::System));
    }

    #[test]
    fn snapshot_trace_holds_the_last_32_instructions_newest_last() {
        let mut gba = gba_running_thumb(&[LOOP]);
        let mut dbg = GbaDebuggerController::new(false);
        dbg.enter_debugger(&gba);
        for _ in 0..40 {
            dbg.step_into(&mut gba);
        }
        let snap = GbaDebuggerViewState::default().snapshot(&mut gba, dbg.trace());
        assert_eq!(snap.trace.len(), 32);
        assert!(snap.trace.iter().all(|l| l.thumb && l.addr == CODE));
    }

    #[test]
    fn snapshot_of_arm_code_steps_by_four() {
        let mut gba = gba_running_arm(&[0xE3A0_0001, 0xEAFF_FFFE]);
        let snap = GbaDebuggerViewState::default().snapshot(&mut gba, &Default::default());
        assert!(!snap.thumb);
        let current = snap.disasm.iter().position(|l| l.is_current).unwrap();
        assert_eq!(snap.disasm[current].text, "MOV R0, #0x1");
        assert_eq!(snap.disasm[current + 1].addr, CODE + 4);
    }
}
