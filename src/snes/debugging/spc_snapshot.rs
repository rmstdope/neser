//! What the SPC700 window shows (nr-hhfy.5), gathered once per frame, and the
//! exact strings it shows it with.
//!
//! [`SpcDebuggerViewState`] holds what the person chose to look at (the
//! Memory fold's region and address, the watch list); [`SpcDebuggerSnapshot`]
//! is the machine state read for one frame. Every line of text the window
//! draws comes from a `format_*` function or a method here, so the words are
//! tested without drawing anything. Addresses are four hex digits.

use super::disasm::CodeLine;
use super::snapshot::{Watch, format_code_line_with_digits};
use super::spc_disasm::spc_window;
use super::trace::CpuTrace;
use crate::snes::apu::debug::{SpcDebugView, SpcRunState, SpcTimerView};
use crate::snes::console::Snes;

/// CPU Trace lines shown, newest last.
const TRACE_LINES: usize = 32;
/// Audio RAM shown at once: 16 lines of 16 bytes.
const AUDIO_RAM_VIEW_BYTES: u16 = 256;
/// The DSP's registers: all of them are shown at once.
const DSP_REGISTERS: u16 = 0x80;

/// The Memory fold's region picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpcMemoryRegion {
    AudioRam,
    DspRegisters,
}

impl SpcMemoryRegion {
    pub const ALL: [SpcMemoryRegion; 2] =
        [SpcMemoryRegion::AudioRam, SpcMemoryRegion::DspRegisters];

    pub fn name(self) -> &'static str {
        match self {
            SpcMemoryRegion::AudioRam => "Audio RAM",
            SpcMemoryRegion::DspRegisters => "Sound registers (DSP)",
        }
    }

    /// How many addresses the region has; addresses wrap at it.
    fn size(self) -> u32 {
        match self {
            SpcMemoryRegion::AudioRam => 0x1_0000,
            SpcMemoryRegion::DspRegisters => u32::from(DSP_REGISTERS),
        }
    }

    /// An address typed for this region: up to four hex digits, with or
    /// without `0x`, and within the region (a DSP register is 00-7F).
    pub fn parse_address(self, text: &str) -> Option<u16> {
        let addr = super::input::parse_spc_address(text)?;
        (u32::from(addr) < self.size()).then_some(addr)
    }
}

/// What the person chose to look at; kept across frames by the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpcDebuggerViewState {
    memory_base: u16,
    region: SpcMemoryRegion,
    watches: Vec<Watch>,
}

impl Default for SpcDebuggerViewState {
    fn default() -> Self {
        Self {
            memory_base: 0,
            region: SpcMemoryRegion::AudioRam,
            watches: Vec::new(),
        }
    }
}

impl SpcDebuggerViewState {
    pub fn memory_base(&self) -> u16 {
        self.memory_base
    }

    pub fn memory_region(&self) -> SpcMemoryRegion {
        self.region
    }

    /// Show the region from its first address.
    pub fn pick_region(&mut self, region: SpcMemoryRegion) {
        self.region = region;
        self.memory_base = 0;
    }

    /// Show from `addr`, wrapped into the region.
    pub fn set_memory_base(&mut self, addr: u16) {
        self.memory_base = (u32::from(addr) % self.region.size()) as u16;
    }

    /// `-16` and `+16`: move within the region, wrapping at its end.
    pub fn nudge_memory_base(&mut self, delta: i32) {
        let size = self.region.size() as i64;
        self.memory_base = (i64::from(self.memory_base) + i64::from(delta)).rem_euclid(size) as u16;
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
            watch.address = address & 0xFFFF;
        }
    }

    pub fn set_watch_size(&mut self, index: usize, size: super::snapshot::WatchSize) {
        if let Some(watch) = self.watches.get_mut(index) {
            watch.size = size;
        }
    }

    /// Read everything the window shows for this frame; `None` with no game.
    pub fn snapshot(&self, snes: &Snes, trace: &CpuTrace) -> Option<SpcDebuggerSnapshot> {
        let view = snes.spc_debug_view()?;
        let frame = snes.debug_probe().map_or(0, |p| p.frame);
        let code = |addr: u16| snes.spc_peek_code(addr).unwrap_or(0);
        let disasm = spc_window(code, shown_pc(&view));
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
        let (count, size) = match self.region {
            SpcMemoryRegion::AudioRam => (AUDIO_RAM_VIEW_BYTES, 0x1_0000),
            SpcMemoryRegion::DspRegisters => (DSP_REGISTERS, u32::from(DSP_REGISTERS)),
        };
        let memory = (0..count)
            .map(|i| {
                let addr = ((u32::from(self.memory_base) + u32::from(i)) % size) as u16;
                match self.region {
                    SpcMemoryRegion::AudioRam => snes.spc_ram(addr),
                    SpcMemoryRegion::DspRegisters => snes.dsp_register(addr as u8),
                }
                .unwrap_or(0)
            })
            .collect();
        let watch_values = self
            .watches
            .iter()
            .map(|w| read_spc_watch(snes, *w))
            .collect();
        Some(SpcDebuggerSnapshot {
            view,
            frame,
            disasm,
            trace,
            memory_base: self.memory_base,
            memory_region: self.region,
            memory,
            watches: self.watches.clone(),
            watch_values,
        })
    }
}

/// The address the green bar marks: the PC, or the `sleep`/`stop` that
/// halted the SPC700 (the PC has moved past it).
fn shown_pc(view: &SpcDebugView) -> u16 {
    match view.state {
        SpcRunState::Running => view.pc,
        SpcRunState::Sleeping | SpcRunState::Stopped => view.pc.wrapping_sub(1),
    }
}

/// A watch's value: `size` bytes of audio RAM from its address,
/// little-endian, wrapping at FFFF; `None` with no game.
pub fn read_spc_watch(snes: &Snes, watch: Watch) -> Option<u32> {
    (0..watch.size.bytes()).try_fold(0u32, |acc, i| {
        let byte = snes.spc_ram((watch.address as u16).wrapping_add(i as u16))?;
        Some(acc | (u32::from(byte) << (8 * i)))
    })
}

/// The machine state the SPC700 window shows, read once per frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpcDebuggerSnapshot {
    pub view: SpcDebugView,
    /// The console's frame count.
    pub frame: u64,
    pub disasm: Vec<CodeLine>,
    pub trace: Vec<CodeLine>,
    pub memory_base: u16,
    pub memory_region: SpcMemoryRegion,
    /// The bytes the Memory fold shows, from `memory_base`.
    pub memory: Vec<u8>,
    pub watches: Vec<Watch>,
    pub watch_values: Vec<Option<u32>>,
}

impl SpcDebuggerSnapshot {
    /// The address the green bar marks, which the disassembly scrolls to.
    pub fn current_pc(&self) -> u16 {
        shown_pc(&self.view)
    }

    /// The Registers panel, line by line; empty strings are the blank lines.
    pub fn register_lines(&self) -> [String; 10] {
        let v = &self.view;
        [
            format_spc_axy_line(v.a, v.x, v.y, v.sp),
            format_spc_ya_pc_line(v.y, v.a, v.pc),
            String::new(),
            format_psw_line(v.psw),
            String::new(),
            format_spc_cycles_line(v.cycles, self.frame),
            format_ports_in_line(v.ports_in),
            format_ports_out_line(v.ports_out),
            format_timers_line(&v.timers),
            format_state_line(v.state),
        ]
    }

    /// The Memory fold's lines: 16 bytes each, addressed by the region's width.
    pub fn memory_lines(&self) -> Vec<String> {
        let size = self.memory_region.size();
        self.memory
            .chunks(16)
            .enumerate()
            .map(|(row, chunk)| {
                let addr = ((u32::from(self.memory_base) + row as u32 * 16) % size) as u16;
                format_spc_memory_line(self.memory_region, addr, chunk)
            })
            .collect()
    }
}

// ── The words ──────────────────────────────────────────────────────────

/// `0813: 68 01     cmp a,#$01`: address, bytes padded to 8, instruction.
pub fn format_spc_code_line(line: &CodeLine) -> String {
    format_code_line_with_digits(line, 4)
}

/// `A: 01    X: 00    Y: 02    SP: EF`.
pub fn format_spc_axy_line(a: u8, x: u8, y: u8, sp: u8) -> String {
    format!("A: {a:02X}    X: {x:02X}    Y: {y:02X}    SP: {sp:02X}")
}

/// `YA: 0201         PC: 0813`.
pub fn format_spc_ya_pc_line(y: u8, a: u8, pc: u16) -> String {
    format!("YA: {y:02X}{a:02X}         PC: {pc:04X}")
}

/// `PSW: 02  Flags: nvpbhiZc`: each flag uppercase when set.
pub fn format_psw_line(psw: u8) -> String {
    let flags: String = "NVPBHIZC"
        .chars()
        .enumerate()
        .map(|(i, letter)| {
            if psw & (0x80 >> i) != 0 {
                letter
            } else {
                letter.to_ascii_lowercase()
            }
        })
        .collect();
    format!("PSW: {psw:02X}  Flags: {flags}")
}

/// `Cycles: 1048576  Frame: 60`.
pub fn format_spc_cycles_line(cycles: u64, frame: u64) -> String {
    format!("Cycles: {cycles}  Frame: {frame}")
}

fn port_bytes(ports: [u8; 4]) -> String {
    ports.map(|b| format!("{b:02X}")).join(" ")
}

/// `Ports in:  01 00 00 00   (from 65816)`.
pub fn format_ports_in_line(ports: [u8; 4]) -> String {
    format!("Ports in:  {}   (from 65816)", port_bytes(ports))
}

/// `Ports out: AA BB 00 00   (to 65816)`.
pub fn format_ports_out_line(ports: [u8; 4]) -> String {
    format!("Ports out: {}   (to 65816)", port_bytes(ports))
}

/// `Timers: T0 on 1F/20 · T1 off · T2 off`.
pub fn format_timers_line(timers: &[SpcTimerView; 3]) -> String {
    let parts: Vec<String> = timers
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if t.enabled {
                format!("T{i} on {:02X}/{:02X}", t.counter, t.target)
            } else {
                format!("T{i} off")
            }
        })
        .collect();
    format!("Timers: {}", parts.join(" · "))
}

/// `State: Running`, `State: Sleeping` or `State: Stopped (until reset)`.
pub fn format_state_line(state: SpcRunState) -> String {
    let state = match state {
        SpcRunState::Running => "Running",
        SpcRunState::Sleeping => "Sleeping",
        SpcRunState::Stopped => "Stopped (until reset)",
    };
    format!("State: {state}")
}

/// An address as every box and row shows it: four hex digits.
pub fn format_spc_address(address: u32) -> String {
    format!("{:04X}", address & 0xFFFF)
}

/// A Memory fold line: `0200: 20 CD EF …` for audio RAM, `00: 7F 7F …` for
/// the DSP's registers.
pub fn format_spc_memory_line(region: SpcMemoryRegion, addr: u16, bytes: &[u8]) -> String {
    let bytes: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    match region {
        SpcMemoryRegion::AudioRam => format!("{addr:04X}: {}", bytes.join(" ")),
        SpcMemoryRegion::DspRegisters => format!("{addr:02X}: {}", bytes.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snes::debugging::controller::SnesDebuggerController;
    use crate::snes::debugging::snapshot::WatchSize;
    use crate::snes::debugging::test_support::snes_running;

    fn line(addr: u32, bytes: &[u8], text: &str) -> CodeLine {
        CodeLine {
            addr,
            bytes: bytes.to_vec(),
            text: text.to_string(),
            is_current: false,
        }
    }

    #[test]
    fn code_lines_read_four_digit_address_bytes_padded_and_instruction() {
        assert_eq!(
            format_spc_code_line(&line(0x0813, &[0x68, 0x01], "cmp a,#$01")),
            "0813: 68 01     cmp a,#$01"
        );
        assert_eq!(
            format_spc_code_line(&line(0x080E, &[0x8F, 0x6C, 0xF2], "mov $f2,#$6c")),
            "080E: 8F 6C F2  mov $f2,#$6c"
        );
        assert_eq!(
            format_spc_code_line(&line(0x0920, &[0xEF], "sleep")),
            "0920: EF        sleep"
        );
    }

    #[test]
    fn register_lines_read_as_agreed() {
        assert_eq!(
            format_spc_axy_line(0x01, 0x00, 0x02, 0xEF),
            "A: 01    X: 00    Y: 02    SP: EF"
        );
        assert_eq!(
            format_spc_ya_pc_line(0x02, 0x01, 0x0813),
            "YA: 0201         PC: 0813"
        );
        assert_eq!(format_psw_line(0x02), "PSW: 02  Flags: nvpbhiZc");
        assert_eq!(format_psw_line(0xFF), "PSW: FF  Flags: NVPBHIZC");
        assert_eq!(format_psw_line(0x00), "PSW: 00  Flags: nvpbhizc");
        assert_eq!(
            format_spc_cycles_line(1_048_576, 60),
            "Cycles: 1048576  Frame: 60"
        );
        assert_eq!(
            format_ports_in_line([0x01, 0, 0, 0]),
            "Ports in:  01 00 00 00   (from 65816)"
        );
        assert_eq!(
            format_ports_out_line([0xAA, 0xBB, 0, 0]),
            "Ports out: AA BB 00 00   (to 65816)"
        );
        let on = SpcTimerView {
            enabled: true,
            counter: 0x1F,
            target: 0x20,
        };
        let off = SpcTimerView::default();
        assert_eq!(
            format_timers_line(&[on, off, off]),
            "Timers: T0 on 1F/20 · T1 off · T2 off"
        );
        assert_eq!(format_state_line(SpcRunState::Running), "State: Running");
        assert_eq!(format_state_line(SpcRunState::Sleeping), "State: Sleeping");
        assert_eq!(
            format_state_line(SpcRunState::Stopped),
            "State: Stopped (until reset)"
        );
    }

    #[test]
    fn memory_lines_are_sixteen_bytes_addressed_by_region() {
        let bytes = [0x20, 0xCD, 0xEF];
        assert_eq!(
            format_spc_memory_line(SpcMemoryRegion::AudioRam, 0x0200, &bytes),
            "0200: 20 CD EF"
        );
        assert_eq!(
            format_spc_memory_line(SpcMemoryRegion::DspRegisters, 0x00, &[0x7F, 0x7F, 0x00]),
            "00: 7F 7F 00"
        );
        assert_eq!(format_spc_address(0x00F5), "00F5");
    }

    #[test]
    fn region_names_and_their_addresses() {
        assert_eq!(SpcMemoryRegion::AudioRam.name(), "Audio RAM");
        assert_eq!(
            SpcMemoryRegion::DspRegisters.name(),
            "Sound registers (DSP)"
        );
        assert_eq!(
            SpcMemoryRegion::AudioRam.parse_address("ffff"),
            Some(0xFFFF)
        );
        assert_eq!(
            SpcMemoryRegion::DspRegisters.parse_address("7F"),
            Some(0x7F)
        );
        assert_eq!(
            SpcMemoryRegion::DspRegisters.parse_address("80"),
            None,
            "above 7F"
        );
        assert_eq!(SpcMemoryRegion::AudioRam.parse_address("10000"), None);
    }

    #[test]
    fn nudging_wraps_within_the_region() {
        let mut view = SpcDebuggerViewState::default();
        view.nudge_memory_base(-16);
        assert_eq!(view.memory_base(), 0xFFF0);
        view.pick_region(SpcMemoryRegion::DspRegisters);
        assert_eq!(view.memory_base(), 0);
        view.nudge_memory_base(-16);
        assert_eq!(view.memory_base(), 0x70);
        view.nudge_memory_base(32);
        assert_eq!(view.memory_base(), 0x10);
    }

    #[test]
    fn a_snapshot_reads_the_spc700_as_it_is() {
        let mut snes = snes_running(&[0x80, 0xFE]);
        snes.load_spc_program_for_test(0x0200, &[0xE8, 0x05, 0xEF]);
        let mut dbg = SnesDebuggerController::new(true);
        dbg.spc_step_into(&mut snes);
        let mut view = SpcDebuggerViewState::default();
        view.add_watch(Watch {
            address: 0x0200,
            size: WatchSize::Half,
        });
        view.set_memory_base(0x0200);
        let snap = view.snapshot(&snes, dbg.spc_trace()).unwrap();
        assert_eq!(snap.view.pc, 0x0202);
        assert_eq!(
            snap.register_lines()[0],
            "A: 05    X: 00    Y: 00    SP: EF"
        );
        let current: Vec<_> = snap.disasm.iter().filter(|l| l.is_current).collect();
        assert_eq!(current[0].text, "sleep");
        assert_eq!(snap.trace.last().unwrap().text, "mov a,#$05");
        assert_eq!(
            snap.memory_lines()[0],
            "0200: E8 05 EF 00 00 00 00 00 00 00 00 00 00 00 00 00"
        );
        assert_eq!(snap.memory_lines().len(), 16);
        assert_eq!(snap.watch_values, vec![Some(0x05E8)]);

        dbg.spc_step_into(&mut snes);
        let snap = view.snapshot(&snes, dbg.spc_trace()).unwrap();
        assert_eq!(snap.register_lines()[9], "State: Sleeping");
        assert_eq!(snap.current_pc(), 0x0202, "the bar stays on the sleep");

        view.pick_region(SpcMemoryRegion::DspRegisters);
        let snap = view.snapshot(&snes, dbg.spc_trace()).unwrap();
        assert_eq!(snap.memory_lines().len(), 8, "all 128 registers");
        assert!(snap.memory_lines()[7].starts_with("70: "));
    }
}
