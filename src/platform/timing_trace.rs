//! Timing traces that line up with Mesen2's (nr-ggx).
//!
//! Finding where NESER's CPU timing first leaves Mesen2's takes two traces from each
//! emulator, written in the same format so `scripts/diff_timing_traces.py` can compare them
//! line by line:
//!
//! - **NMI clock log** ([`TraceMode::NmiClock`]): one line per NMI entry, stamped with the
//!   clock before the handler's first opcode fetch. A CPU-timing drift moves the next NMI
//!   entry, so this one line per frame finds the frame to look at in seconds (nr-4lq).
//! - **Exec trace** ([`TraceMode::Exec`]): one line per executed instruction between two
//!   NMI entries, the window the NMI log pointed at.
//!
//! - **I/O log** ([`TraceMode::Io`], NES): every register and mapper read or write with its
//!   value and clock, over the same NMI window, so a drift that runs through a value read from
//!   hardware shows which value differed (nr-bxlv).
//! - **RAM dump** ([`TraceMode::Ram`], NES): CPU RAM at each NMI entry, the first frame whose
//!   game state differs.
//!
//! The Mesen2 halves are `scripts/reference_capture/mesen2_nmi_clock.lua`,
//! `mesen2_exec_trace.lua`, `mesen2_io_trace.lua` and `mesen2_ram_dump.lua`. Both sides stamp an instruction with the clock *before its
//! opcode fetch*, which is what a Mesen2 `exec` callback reports (nr-4cl). The clock is the
//! CPU cycle count on the NES and the master clock on the SNES, Mesen2's `masterClock` on
//! each. One known exception: an SNES WAI woken with the interrupt masked runs its two wake
//! cycles and the next instruction in one tick, so that instruction is stamped 2 CPU cycles
//! before its fetch (a one-line stamp difference in the diff). A sample is written only when
//! the tick that follows it executes an instruction: a tick that only dispatches an interrupt,
//! waits in WAI, or runs OAM DMA leaves the PC on an instruction Mesen2 has not reached yet.

use crate::nes::console::CLI_FLAGS;
use crate::platform::app_context::AppContext;
use crate::platform::config::{
    Config, FrontendConfig, RamInitMode, is_optional_bool_flag, parse_bool,
};
use crate::platform::emulator::{Console, Emulator};
use crate::platform::rom_loader::load_console;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

/// Ticks allowed between two NMI entries before the trace is declared stuck: a ROM that never
/// enables NMI would otherwise spin forever. The tick-hungriest case is an SNES CPU idling in
/// WAI, one tick per 6-master-clock cycle, about 60,000 ticks a frame, so this is about
/// 1,700 frames (half a minute of NTSC play): longer than any load with NMI off.
const MAX_TICKS_BETWEEN_NMIS: u64 = 100_000_000;

/// One CPU bus access, as the NES core's access log records it (nr-bxlv).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusAccess {
    /// A write; a read otherwise.
    pub write: bool,
    pub addr: u16,
    pub value: u8,
    /// The CPU cycle count at the access, this cycle included: what Mesen2's memory callback
    /// reads (its cycle count is bumped before the bus access).
    pub clk: u64,
}

/// What a console exposes so its timing can be traced against Mesen2.
pub trait TimingProbe {
    /// The address of the next instruction: the PC on the NES, `PBR << 16 | PC` on the SNES.
    fn trace_pc(&self) -> u32;
    /// The clock now: CPU cycles on the NES, master clocks on the SNES.
    fn trace_clock(&self) -> u64;
    /// NMIs the CPU has entered since power-on.
    fn nmis_taken(&self) -> u64;
    /// Instructions the CPU has executed since power-on.
    fn instructions_executed(&self) -> u64;
    /// Switch the CPU's bus-access log on or off (NES only; the others have none).
    fn set_access_trace(&mut self, _on: bool) {}
    /// Drain the bus accesses logged since the last call.
    fn take_accesses(&mut self) -> Vec<BusAccess> {
        Vec::new()
    }
    /// The 2 KiB of CPU RAM (NES only).
    fn trace_ram(&self) -> Option<Vec<u8>> {
        None
    }
}

/// The slice of a console the trace loop drives; narrow so it can be tested with a double.
pub(crate) trait TraceStepper: TimingProbe {
    fn run_tick(&mut self) -> u8;
}

impl<T: TimingProbe + Emulator> TraceStepper for T {
    fn run_tick(&mut self) -> u8 {
        Emulator::run_tick(self)
    }
}

/// Which trace to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceMode {
    /// One `nmi=<n> pc=<hex> clk=<dec>` line for each of the first `nmis` NMI entries.
    NmiClock { nmis: u64 },
    /// One `pc=<hex> clk=<dec>` line per instruction, from the first instruction of NMI entry
    /// `from_nmi` (0: from power-on) up to, not including, the first instruction of entry
    /// `to_nmi`.
    Exec { from_nmi: u64, to_nmi: u64 },
    /// One `R|W <addr> <value> clk=<dec>` line per register or mapper access (NES only, nr-bxlv)
    /// in the same window as [`TraceMode::Exec`]: reads of $2000-$401F, writes to $2000-$5FFF
    /// and $8000-$FFFF (see [`is_io_access`]).
    Io { from_nmi: u64, to_nmi: u64 },
    /// One `nmi=<n> clk=<dec> ram=<hex>` line for each of the first `nmis` NMI entries: the
    /// 2 KiB of CPU RAM as the handler's first opcode fetch is about to see it (NES only).
    Ram { nmis: u64 },
}

/// The `timing_trace` binary's command line: which ROM, and which trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceArgs {
    pub rom_path: String,
    /// Where the trace goes. A file rather than stdout, which also carries the cores'
    /// load messages.
    pub out: String,
    pub mode: TraceMode,
    /// The NES flags given, with their values, as `neser`'s command line spells them.
    pub nes_args: Vec<String>,
}

/// NMI entries an NMI-clock log covers by default: a minute of NTSC play.
pub const DEFAULT_NMIS: u64 = 3600;

/// The usage line `timing_trace` prints with every argument error.
pub const USAGE: &str = "usage: timing_trace nmi <rom> --out <path> [--nmis N]\n       timing_trace exec <rom> --out <path> --from-nmi A [--to-nmi B]\n       timing_trace io <rom> --out <path> --from-nmi A [--to-nmi B]   (NES)\n       timing_trace ram <rom> --out <path> [--nmis N]                  (NES)\n       any also takes neser's NES flags (--nes-...), see neser --help";

/// Whether `neser`'s flag `name` is one of the NES configuration's, which leaves out the
/// `--trace-*` switches that share its table.
fn is_nes_flag(name: &str) -> bool {
    ["--nes-", "--no-nes-", "--disable-nes-"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Parse `timing_trace`'s arguments (without the program name).
pub fn parse_args(args: &[String]) -> Result<TraceArgs, String> {
    let fail = |problem: String| format!("{problem}\n{USAGE}");
    let [kind, rom_path, options @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let (is_window, takes_nmis) = match kind.as_str() {
        "nmi" | "ram" => (false, true),
        "exec" | "io" => (true, false),
        other => return Err(fail(format!("unknown trace '{other}'"))),
    };

    let (mut nmis, mut from_nmi, mut to_nmi, mut out) = (None, None, None, None);
    let mut nes_args = Vec::new();
    let mut options = options.iter().peekable();
    while let Some(option) = options.next() {
        if option == "--out" {
            let path = options
                .next()
                .ok_or_else(|| fail("--out needs a path".to_string()))?;
            out = Some(path.clone());
            continue;
        }
        let slot = match option.as_str() {
            "--nmis" if takes_nmis => &mut nmis,
            "--from-nmi" if is_window => &mut from_nmi,
            "--to-nmi" if is_window => &mut to_nmi,
            other => {
                let (name, inline_value) = match other.split_once('=') {
                    Some((name, _)) => (name, true),
                    None => (other, false),
                };
                // `neser`'s own table, so a NES flag added there needs nothing here.
                let flag = CLI_FLAGS
                    .iter()
                    .find(|flag| flag.flag == name && is_nes_flag(name))
                    .ok_or_else(|| fail(format!("unknown option '{other}'")))?;
                nes_args.push(option.clone());
                if inline_value {
                    continue;
                }
                if flag.has_value {
                    let value = options
                        .next()
                        .ok_or_else(|| fail(format!("{other} needs a value")))?;
                    nes_args.push(value.clone());
                } else if is_optional_bool_flag(other) {
                    nes_args.extend(options.next_if(|next| parse_bool(next).is_ok()).cloned());
                }
                continue;
            }
        };
        let value = options
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| fail(format!("{option} needs a number")))?;
        *slot = Some(value);
    }

    let out = out.ok_or_else(|| fail("needs --out <path>".to_string()))?;
    let mode = if is_window {
        let from_nmi = from_nmi.ok_or_else(|| fail(format!("{kind} needs --from-nmi")))?;
        let to_nmi = to_nmi.unwrap_or(from_nmi.saturating_add(1));
        if to_nmi <= from_nmi {
            return Err(fail("--to-nmi must be after --from-nmi".to_string()));
        }
        if kind == "io" {
            TraceMode::Io { from_nmi, to_nmi }
        } else {
            TraceMode::Exec { from_nmi, to_nmi }
        }
    } else {
        let nmis = nmis.unwrap_or(DEFAULT_NMIS);
        if nmis == 0 {
            return Err(fail("--nmis must be at least 1".to_string()));
        }
        if kind == "ram" {
            TraceMode::Ram { nmis }
        } else {
            TraceMode::NmiClock { nmis }
        }
    };
    Ok(TraceArgs {
        rom_path: rom_path.clone(),
        out,
        mode,
        nes_args,
    })
}

/// Load `rom_path` for a trace: default settings, never `neser.conf`, and zero-filled RAM as
/// `--headless` uses and the Mesen2 recipe pins (`RamPowerOnState=AllZeros`). `nes_args` are
/// applied on top, parsed and validated as `neser` does.
pub fn load_for_trace(rom_path: &str, nes_args: &[String]) -> Result<Console, String> {
    let mut config = Config {
        frontend: FrontendConfig {
            ram_init_mode: RamInitMode::Zero,
            ..Default::default()
        },
        ..Default::default()
    };
    config.nes.apply_args(nes_args)?;
    config.nes.validate()?;
    load_console(
        &Rc::new(RefCell::new(AppContext::new_with_config(config))),
        rom_path,
    )
}

/// Write the trace `mode` asks for, for the console's loaded game, to `out`.
pub fn run_trace(
    console: &mut Console,
    mode: &TraceMode,
    out: &mut impl Write,
) -> Result<(), String> {
    match console {
        Console::Nes(nes) => trace(nes.as_mut(), mode, out),
        Console::Snes(_) if matches!(mode, TraceMode::Io { .. } | TraceMode::Ram { .. }) => {
            Err("the io and ram traces support the NES only".to_string())
        }
        Console::Snes(snes) => trace(snes.as_mut(), mode, out),
        Console::GameBoy(_) | Console::GameBoyAdvance(_) | Console::N64(_) => {
            Err("timing traces support NES and SNES only".to_string())
        }
    }
}

/// Whether an access belongs in the I/O log: the PPU, APU and controller registers (reads and
/// writes), and the writes that reach a mapper's registers. PRG RAM at $6000-$7FFF is left
/// out, since a game writes it constantly. The cycles a DMA halts the CPU for re-read the
/// halted address without being logged (they are dummy reads: a register read twice by a halt
/// shows once); the DMA's own transfers are logged.
pub fn is_io_access(access: &BusAccess) -> bool {
    match access.addr {
        0x2000..=0x401F => true,
        0x4020..=0x5FFF | 0x8000..=0xFFFF => access.write,
        _ => false,
    }
}

pub(crate) fn trace<S: TraceStepper + ?Sized>(
    stepper: &mut S,
    mode: &TraceMode,
    out: &mut impl Write,
) -> Result<(), String> {
    let target = match *mode {
        TraceMode::NmiClock { nmis } | TraceMode::Ram { nmis } => nmis,
        TraceMode::Exec { to_nmi, .. } | TraceMode::Io { to_nmi, .. } => to_nmi,
    };
    let write_err = |err: std::io::Error| format!("cannot write the trace: {err}");
    if matches!(mode, TraceMode::Io { .. }) {
        stepper.set_access_trace(true);
    }
    let mut logged_nmis = 0u64;
    let mut last_nmis = stepper.nmis_taken();
    let mut ticks_since_entry = 0u64;
    loop {
        let (pc, clk, nmis) = (
            stepper.trace_pc(),
            stepper.trace_clock(),
            stepper.nmis_taken(),
        );
        if nmis != last_nmis {
            last_nmis = nmis;
            ticks_since_entry = 0;
        }
        let done = match *mode {
            TraceMode::NmiClock { nmis: wanted } | TraceMode::Ram { nmis: wanted } => {
                logged_nmis >= wanted
            }
            TraceMode::Exec { to_nmi, .. } | TraceMode::Io { to_nmi, .. } => nmis >= to_nmi,
        };
        if done {
            return Ok(());
        }
        if ticks_since_entry >= MAX_TICKS_BETWEEN_NMIS {
            return Err(stall_message(target, nmis));
        }

        // The RAM a handler's first instruction will see is the RAM before this tick runs it.
        let ram = match mode {
            TraceMode::Ram { .. } if nmis > logged_nmis => stepper.trace_ram(),
            _ => None,
        };
        let executed_before = stepper.instructions_executed();
        stepper.run_tick();
        ticks_since_entry += 1;
        if let TraceMode::Io { from_nmi, .. } = *mode {
            let accesses = stepper.take_accesses();
            if nmis >= from_nmi {
                for access in accesses.iter().filter(|access| is_io_access(access)) {
                    let kind = if access.write { 'W' } else { 'R' };
                    writeln!(
                        out,
                        "{kind} {:04X} {:02X} clk={}",
                        access.addr, access.value, access.clk
                    )
                    .map_err(write_err)?;
                }
            }
            continue;
        }
        if stepper.instructions_executed() == executed_before {
            continue;
        }
        let line = match *mode {
            TraceMode::NmiClock { .. } if nmis > logged_nmis => {
                logged_nmis = nmis;
                format!("nmi={nmis} pc={pc:06X} clk={clk}")
            }
            TraceMode::Ram { .. } if nmis > logged_nmis => {
                logged_nmis = nmis;
                let ram = ram.ok_or("the ram trace needs a console with CPU RAM")?;
                let hex: String = ram.iter().map(|byte| format!("{byte:02X}")).collect();
                format!("nmi={nmis} clk={clk} ram={hex}")
            }
            TraceMode::Exec { from_nmi, .. } if nmis >= from_nmi => {
                format!("pc={pc:06X} clk={clk}")
            }
            _ => continue,
        };
        writeln!(out, "{line}").map_err(write_err)?;
    }
}

fn stall_message(wanted: u64, seen: u64) -> String {
    format!(
        "no NMI entry within {MAX_TICKS_BETWEEN_NMIS} ticks; the trace wanted entry {wanted} and saw {seen}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::cpu::BranchNmiRule;

    /// One point a scripted CPU passes through: the state a sample sees, and whether the
    /// tick from it executes an instruction.
    #[derive(Clone, Copy)]
    struct Point {
        pc: u32,
        clk: u64,
        nmis: u64,
        executes: bool,
    }

    fn at(pc: u32, clk: u64, nmis: u64) -> Point {
        Point {
            pc,
            clk,
            nmis,
            executes: true,
        }
    }

    fn idle(pc: u32, clk: u64, nmis: u64) -> Point {
        Point {
            executes: false,
            ..at(pc, clk, nmis)
        }
    }

    /// A CPU that walks through `points`, then repeats the last one forever without
    /// executing (so a trace that wants more stalls rather than panics).
    struct Scripted {
        points: Vec<Point>,
        index: usize,
        executed: u64,
        /// The accesses the tick from point `.0` makes.
        accesses: Vec<(usize, BusAccess)>,
        last_tick: Option<usize>,
        ram: Vec<u8>,
    }

    impl Scripted {
        fn new(points: Vec<Point>) -> Self {
            Self {
                points,
                index: 0,
                executed: 0,
                accesses: Vec::new(),
                last_tick: None,
                ram: vec![0; 4],
            }
        }

        fn now(&self) -> Point {
            self.points[self.index.min(self.points.len() - 1)]
        }
    }

    impl TimingProbe for Scripted {
        fn trace_pc(&self) -> u32 {
            self.now().pc
        }
        fn trace_clock(&self) -> u64 {
            self.now().clk
        }
        fn nmis_taken(&self) -> u64 {
            self.now().nmis
        }
        fn instructions_executed(&self) -> u64 {
            self.executed
        }
        fn take_accesses(&mut self) -> Vec<BusAccess> {
            let tick = self.last_tick.take();
            self.accesses
                .iter()
                .filter(|(at, _)| Some(*at) == tick)
                .map(|(_, access)| *access)
                .collect()
        }
        fn trace_ram(&self) -> Option<Vec<u8>> {
            Some(self.ram.clone())
        }
    }

    impl TraceStepper for Scripted {
        fn run_tick(&mut self) -> u8 {
            self.last_tick = Some(self.index);
            if self.index < self.points.len() {
                if self.points[self.index].executes {
                    self.executed += 1;
                }
                self.index += 1;
            }
            1
        }
    }

    fn run(points: Vec<Point>, mode: TraceMode) -> Result<String, String> {
        let mut cpu = Scripted::new(points);
        let mut out = Vec::new();
        trace(&mut cpu, &mode, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn access(write: bool, addr: u16, value: u8, clk: u64) -> BusAccess {
        BusAccess {
            write,
            addr,
            value,
            clk,
        }
    }

    #[test]
    fn io_logs_registers_and_mapper_writes_inside_the_window_only() {
        let mut cpu = Scripted::new(vec![
            at(0x8000, 7, 0),
            at(0x8003, 10, 0), // before the window
            at(0x9000, 30, 1),
            at(0x9003, 34, 1),
            at(0x9006, 40, 1),
            at(0x9000, 70, 2), // entry 2 ends the window
        ]);
        cpu.accesses = vec![
            (1, access(true, 0x2000, 0x80, 12)),  // outside the window
            (2, access(false, 0x9000, 0xAD, 31)), // an opcode fetch from ROM: not I/O
            (2, access(false, 0x2002, 0xE0, 33)),
            (3, access(true, 0x2001, 0x1E, 37)),
            (3, access(true, 0x0300, 0x01, 38)),  // RAM
            (3, access(true, 0x6000, 0x01, 38)),  // PRG RAM
            (4, access(true, 0x8000, 0x03, 41)),  // a mapper register
            (4, access(false, 0x8000, 0x03, 42)), // a ROM read, not a register
            (4, access(false, 0x4016, 0x41, 43)),
        ];
        let mut out = Vec::new();
        trace(
            &mut cpu,
            &TraceMode::Io {
                from_nmi: 1,
                to_nmi: 2,
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "R 2002 E0 clk=33\nW 2001 1E clk=37\nW 8000 03 clk=41\nR 4016 41 clk=43\n"
        );
    }

    #[test]
    fn ram_dumps_the_ram_before_each_entrys_first_instruction() {
        let mut cpu = Scripted::new(vec![
            at(0x8000, 7, 0),
            at(0x9000, 30, 1),
            at(0x9001, 32, 1),
            at(0x9000, 70, 2),
        ]);
        cpu.ram = vec![0xDE, 0xAD, 0x00, 0x0F];
        let mut out = Vec::new();
        trace(&mut cpu, &TraceMode::Ram { nmis: 2 }, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "nmi=1 clk=30 ram=DEAD000F\nnmi=2 clk=70 ram=DEAD000F\n"
        );
    }

    #[test]
    fn parse_io_and_ram_take_the_windows_of_exec_and_nmi() {
        assert_eq!(
            parse(&["io", "g.nes", "--out", "o", "--from-nmi", "4"])
                .unwrap()
                .mode,
            TraceMode::Io {
                from_nmi: 4,
                to_nmi: 5
            }
        );
        assert_eq!(
            parse(&["ram", "g.nes", "--out", "o", "--nmis", "9"])
                .unwrap()
                .mode,
            TraceMode::Ram { nmis: 9 }
        );
        assert_eq!(
            parse(&["ram", "g.nes", "--out", "o"]).unwrap().mode,
            TraceMode::Ram { nmis: DEFAULT_NMIS }
        );
        assert!(parse(&["io", "g.nes", "--out", "o"]).is_err());
        assert!(parse(&["ram", "g.nes", "--out", "o", "--from-nmi", "1"]).is_err());
    }

    #[test]
    fn nmi_clock_logs_the_first_instruction_after_each_entry() {
        let points = vec![
            at(0x8000, 7, 0),
            at(0x8001, 9, 0),
            at(0x9000, 30, 1), // entry 1: the handler's first instruction
            at(0x9001, 32, 1),
            at(0x8001, 40, 1),
            at(0x9000, 70, 2), // entry 2
        ];
        assert_eq!(
            run(points, TraceMode::NmiClock { nmis: 2 }).unwrap(),
            "nmi=1 pc=009000 clk=30\nnmi=2 pc=009000 clk=70\n"
        );
    }

    #[test]
    fn a_sample_whose_tick_executes_nothing_is_skipped() {
        // SNES: a dispatch-only step leaves the counter at its old value and the PC on an
        // instruction that does not run; WAI keeps the PC still for several ticks. Only the
        // sample before an executing tick may be stamped.
        let points = vec![
            at(0x808000, 100, 0),
            idle(0x808001, 106, 0), // dispatch-only step
            idle(0x009000, 190, 1), // e.g. a DMA tick before the handler's first fetch
            at(0x009000, 220, 1),
            at(0x009002, 236, 1),
        ];
        assert_eq!(
            run(points.clone(), TraceMode::NmiClock { nmis: 1 }).unwrap(),
            "nmi=1 pc=009000 clk=220\n"
        );
        assert_eq!(
            run(
                points,
                TraceMode::Exec {
                    from_nmi: 0,
                    to_nmi: 5
                }
            )
            .unwrap_err(),
            "no NMI entry within 100000000 ticks; the trace wanted entry 5 and saw 1"
        );
    }

    #[test]
    fn exec_writes_every_instruction_from_one_entry_up_to_the_next() {
        let points = vec![
            at(0x8000, 7, 0),
            at(0x9000, 30, 1),
            at(0x9001, 32, 1),
            at(0x9001, 35, 1), // a self-loop executes the same PC again: both lines stay
            at(0x8001, 40, 1),
            at(0x9000, 70, 2),
            at(0x9001, 72, 2),
        ];
        assert_eq!(
            run(
                points,
                TraceMode::Exec {
                    from_nmi: 1,
                    to_nmi: 2
                }
            )
            .unwrap(),
            "pc=009000 clk=30\npc=009001 clk=32\npc=009001 clk=35\npc=008001 clk=40\n"
        );
    }

    #[test]
    fn exec_from_entry_zero_starts_at_power_on() {
        let points = vec![at(0x8000, 7, 0), at(0x8001, 9, 0), at(0x9000, 30, 1)];
        assert_eq!(
            run(
                points,
                TraceMode::Exec {
                    from_nmi: 0,
                    to_nmi: 1
                }
            )
            .unwrap(),
            "pc=008000 clk=7\npc=008001 clk=9\n"
        );
    }

    #[test]
    fn a_rom_that_never_takes_an_nmi_fails_instead_of_spinning() {
        let points = vec![at(0x8000, 7, 0)];
        assert_eq!(
            run(points, TraceMode::NmiClock { nmis: 1 }).unwrap_err(),
            "no NMI entry within 100000000 ticks; the trace wanted entry 1 and saw 0"
        );
    }

    #[test]
    fn a_game_boy_is_refused() {
        let context = crate::platform::app_context::AppContext::new_with_config(
            crate::nes::console::Config::default(),
        );
        let mut console = Console::new_gameboy(std::rc::Rc::new(std::cell::RefCell::new(context)));
        let mut out = Vec::new();
        assert_eq!(
            run_trace(&mut console, &TraceMode::NmiClock { nmis: 1 }, &mut out).unwrap_err(),
            "timing traces support NES and SNES only"
        );
    }

    fn parse(items: &[&str]) -> Result<TraceArgs, String> {
        parse_args(&items.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parse_nmi_defaults_to_a_minute_of_entries() {
        assert_eq!(
            parse(&["nmi", "game.sfc", "--out", "n.txt"]).unwrap(),
            TraceArgs {
                rom_path: "game.sfc".to_string(),
                out: "n.txt".to_string(),
                mode: TraceMode::NmiClock { nmis: DEFAULT_NMIS },
                nes_args: vec![]
            }
        );
        assert_eq!(
            parse(&["nmi", "game.nes", "--nmis", "50", "--out", "n.txt"])
                .unwrap()
                .mode,
            TraceMode::NmiClock { nmis: 50 }
        );
    }

    #[test]
    fn parse_exec_defaults_to_the_one_frame_after_from() {
        assert_eq!(
            parse(&["exec", "game.nes", "--from-nmi", "41", "--out", "e.txt"])
                .unwrap()
                .mode,
            TraceMode::Exec {
                from_nmi: 41,
                to_nmi: 42
            }
        );
        assert_eq!(
            parse(&[
                "exec",
                "g.nes",
                "--out",
                "e.txt",
                "--to-nmi",
                "9",
                "--from-nmi",
                "7"
            ])
            .unwrap()
            .mode,
            TraceMode::Exec {
                from_nmi: 7,
                to_nmi: 9
            }
        );
    }

    #[test]
    fn parse_rejects_what_cannot_be_run() {
        let o = ["--out", "t.txt"];
        let with_out = |items: &[&'static str]| [items, &o[..]].concat();
        for (items, problem) in [
            (vec![], USAGE.to_string()),
            (vec!["nmi"], USAGE.to_string()),
            (vec!["nmi", "g.nes"], format!("needs --out <path>\n{USAGE}")),
            (
                vec!["nmi", "g.nes", "--out"],
                format!("--out needs a path\n{USAGE}"),
            ),
            (
                with_out(&["frames", "g.nes"]),
                format!("unknown trace 'frames'\n{USAGE}"),
            ),
            (
                with_out(&["exec", "g.nes"]),
                format!("exec needs --from-nmi\n{USAGE}"),
            ),
            (
                vec!["nmi", "g.nes", "--out", "t.txt", "--nmis"],
                format!("--nmis needs a number\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--nmis", "x"]),
                format!("--nmis needs a number\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--nmis", "0"]),
                format!("--nmis must be at least 1\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--from-nmi", "1"]),
                format!("unknown option '--from-nmi'\n{USAGE}"),
            ),
            (
                with_out(&["exec", "g.nes", "--from-nmi", "5", "--to-nmi", "5"]),
                format!("--to-nmi must be after --from-nmi\n{USAGE}"),
            ),
            (
                with_out(&["exec", "g.nes", "--from-nmi", "1", "extra"]),
                format!("unknown option 'extra'\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--fullscreen"]),
                format!("unknown option '--fullscreen'\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--trace-ppu"]),
                format!("unknown option '--trace-ppu'\n{USAGE}"),
            ),
            (
                with_out(&["nmi", "g.nes", "--nes-bogus=1"]),
                format!("unknown option '--nes-bogus=1'\n{USAGE}"),
            ),
            (
                vec!["nmi", "g.nes", "--out", "t.txt", "--nes-debug-nmi-rule"],
                format!("--nes-debug-nmi-rule needs a value\n{USAGE}"),
            ),
        ] {
            assert_eq!(parse(&items).unwrap_err(), problem, "{items:?}");
        }
    }

    const NES_ROM: &str = "roms/nes/automated_tests/nmi_sync/demo_ntsc.nes";

    /// The NMI rule of the CPU a trace run with `options` would drive.
    fn traced_nmi_rule(options: &[&str]) -> BranchNmiRule {
        let args = parse(&[&["nmi", NES_ROM, "--out", "n.txt"], options].concat()).unwrap();
        let mut console = load_for_trace(&args.rom_path, &args.nes_args).unwrap();
        console.as_nes_mut().unwrap().cpu_ref().branch_nmi_rule()
    }

    #[test]
    fn a_nes_flag_reaches_the_traces_cpu() {
        assert_eq!(traced_nmi_rule(&[]), BranchNmiRule::Nesdev);
        assert_eq!(
            traced_nmi_rule(&["--nes-debug-nmi-rule", "mesen2"]),
            BranchNmiRule::Mesen2
        );
        assert_eq!(
            traced_nmi_rule(&["--nes-debug-nmi-rule=mesen2"]),
            BranchNmiRule::Mesen2
        );
    }

    #[test]
    fn parse_keeps_nes_flags_apart_from_its_own_options() {
        // An optional boolean takes a following boolean and nothing else.
        let args = parse(&[
            "exec",
            "g.nes",
            "--nes-dmc",
            "false",
            "--from-nmi",
            "3",
            "--nes-pulse1",
            "--out",
            "e.txt",
            "--no-nes-noise",
            "--nes-hardware=nes-pal",
        ])
        .unwrap();
        assert_eq!(
            args.nes_args,
            [
                "--nes-dmc",
                "false",
                "--nes-pulse1",
                "--no-nes-noise",
                "--nes-hardware=nes-pal"
            ]
        );
        assert_eq!(args.out, "e.txt");
        assert_eq!(
            args.mode,
            TraceMode::Exec {
                from_nmi: 3,
                to_nmi: 4
            }
        );
    }

    #[test]
    fn parse_takes_every_nes_flag_neser_declares() {
        let flags = CLI_FLAGS.iter().filter(|flag| is_nes_flag(flag.flag));
        for flag in flags {
            let mut given = vec![flag.flag];
            if flag.has_value {
                given.push("value");
            }
            let args = parse(&[&["nmi", "g.nes"], &given[..], &["--out", "n.txt"]].concat());
            assert_eq!(args.unwrap().nes_args, given, "{}", flag.flag);
        }
    }

    #[test]
    fn a_nes_flag_neser_would_refuse_is_refused() {
        let refusal = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            load_for_trace(NES_ROM, &args).err().unwrap()
        };
        assert_eq!(
            refusal(&["--nes-debug-nmi-rule", "bogus"]),
            "Invalid --nes-debug-nmi-rule value: 'bogus'. Valid options are: nesdev, mesen2"
        );
        assert_eq!(
            refusal(&["--nes-expansion-port", "famicom-four-players"]),
            "famicom expansion_port requires hardware=famicom"
        );
    }

    fn nmi_log(rom: &str, nmis: u64) -> String {
        let mut console = load_for_trace(rom, &[]).unwrap();
        let mut out = Vec::new();
        run_trace(&mut console, &TraceMode::NmiClock { nmis }, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_real_nes_rom_logs_its_nmi_entries_at_mesen2s_clocks() {
        // Mesen2 2.1.1's mesen2_nmi_clock.lua on the same ROM wrote exactly these lines
        // (2026-10-04); NESER's NES CPU cycle count starts where Mesen2's masterClock does.
        assert_eq!(
            nmi_log("roms/nes/automated_tests/nmi_sync/demo_ntsc.nes", 3),
            "nmi=1 pc=008100 clk=652795\nnmi=2 pc=008100 clk=682575\nnmi=3 pc=008100 clk=712358\n"
        );
    }

    #[test]
    fn a_real_nes_rom_logs_its_io_accesses_as_mesen2s_memory_callbacks_report_them() {
        // Mesen2 2.1.1's mesen2_io_trace.lua on this ROM, entry 2 up to entry 3, wrote 263 lines
        // (2026-12-06) and diff_timing_traces found them identical at offset 0 to NESER's: the
        // OAM DMA's 256 $2004 writes come from the DMA, so they are logged too.
        let mut console =
            load_for_trace("roms/nes/automated_tests/nmi_sync/demo_ntsc.nes", &[]).unwrap();
        let mut out = Vec::new();
        let mode = TraceMode::Io {
            from_nmi: 2,
            to_nmi: 3,
        };
        run_trace(&mut console, &mode, &mut out).unwrap();
        let log = String::from_utf8(out).unwrap();
        assert_eq!(log.lines().count(), 263);
        assert!(
            log.starts_with("W 2003 00 clk=682606\nW 4014 82 clk=682612\nW 2004 76 clk=682616\n")
        );
    }

    #[test]
    fn io_and_ram_traces_are_refused_for_the_snes() {
        let mut console = load_for_trace(
            "roms/snes/automated_tests/snes_test_roms/undisbeliever-ppu-window/window-precalculated-single.sfc",
            &[],
        )
        .unwrap();
        for mode in [
            TraceMode::Io {
                from_nmi: 0,
                to_nmi: 1,
            },
            TraceMode::Ram { nmis: 1 },
        ] {
            assert_eq!(
                run_trace(&mut console, &mode, &mut Vec::new()).unwrap_err(),
                "the io and ram traces support the NES only"
            );
        }
    }

    #[test]
    fn a_real_nes_rom_dumps_its_ram_at_each_nmi_entry() {
        let mut console =
            load_for_trace("roms/nes/automated_tests/nmi_sync/demo_ntsc.nes", &[]).unwrap();
        let mut out = Vec::new();
        run_trace(&mut console, &TraceMode::Ram { nmis: 2 }, &mut out).unwrap();
        let log = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("nmi=1 clk=652795 ram="));
        assert!(lines[1].starts_with("nmi=2 clk=682575 ram="));
        let ram = lines[1].split("ram=").nth(1).unwrap();
        assert_eq!(ram.len(), 2 * 0x800, "2 KiB as hex");
    }

    #[test]
    fn a_real_snes_rom_logs_its_nmi_entries_at_mesen2s_clocks() {
        // Mesen2 2.1.1 wrote these clocks for these entries (2026-10-04). Each entry is
        // woken from WAI, and NESER used to enter it 6 master clocks (one fast idle) later:
        // it spent two wake idles where Mesen2 and ares spend one after the idle in which
        // the NMI resolves. fullsnes gives no WAI wake latency, so the two implementation
        // references decided it (nr-7pk; `nmi_wake_from_wai_spends_one_idle_before_dispatch`).
        assert_eq!(
            nmi_log(
                "roms/snes/automated_tests/snes_test_roms/undisbeliever-ppu-window/window-precalculated-single.sfc",
                3
            ),
            "nmi=1 pc=0087A4 clk=2451178\nnmi=2 pc=0087A4 clk=2808542\nnmi=3 pc=0087A4 clk=3165908\n"
        );
    }
}
