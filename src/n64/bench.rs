//! The N64 speed benchmark's scenes (nr-99pa.1): fixed stretches of play, with the same presses
//! every time, that `n64_bench` measures natively and in the browser.
//!
//! Nothing here reads a clock. A scene is played a console second at a time ([`SceneRun`]) and
//! whoever plays it times each second with its own clock (`Instant` natively,
//! `performance.now()` in the browser); [`Speed`] turns those times into the two figures the
//! report shows, so both places share one formula. [`Block`] sorts the browser profiler's
//! functions into the parts of the console the report names.

pub mod idle;
pub mod report;
pub mod rsp;

use crate::n64::cartridge::Cartridge;
use crate::n64::console::N64Console;
use crate::n64::headless::Press;
use crate::n64::si::{ControllerState, button};
use crate::n64::system::N64;
use crate::platform::app_context::AppContext;
use crate::platform::emulator::Emulator;
use idle::{IdleLoops, is_store};
use std::cell::RefCell;
use std::rc::Rc;

/// CPU cycles in a second of console time.
pub const CPU_HZ: u64 = 93_750_000;

/// One of the two fixed scenes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    /// The N64brew Game Jam 2024: the test path to 64Beats, then playing it.
    Beats64,
    /// Super Mario 64 (USA): title, file select, Lakitu's intro, the camera over the castle grounds.
    MarioCastleGrounds,
}

impl Scene {
    pub const ALL: [Scene; 2] = [Scene::Beats64, Scene::MarioCastleGrounds];

    /// The scene's name, as the report prints it.
    pub fn name(self) -> &'static str {
        match self {
            Scene::Beats64 => "64Beats",
            Scene::MarioCastleGrounds => "Mario, castle grounds",
        }
    }

    pub fn from_name(text: &str) -> Option<Scene> {
        Scene::ALL.into_iter().find(|s| s.name() == text)
    }

    /// How much console time the scene plays.
    pub fn console_seconds(self) -> u64 {
        80
    }

    /// What the controller does, by step (one step is one instruction).
    pub fn presses(self) -> Vec<Press> {
        match self {
            Scene::Beats64 => beats64_presses(),
            Scene::MarioCastleGrounds => mario_presses(),
        }
    }
}

const MILLION: u64 = 1_000_000;
/// A scene's presses are read every this many steps.
const PRESS_GRID: u64 = 1024;

fn held(buttons: u16, from: u64, to: u64) -> Press {
    Press {
        from,
        to,
        state: ControllerState {
            buttons,
            ..ControllerState::default()
        },
    }
}

/// The presses of `the_game_jam_plays_a_minigame_with_picture_sound_and_controls`, whose `wait`
/// and `hold` count millions of steps, laid end to end.
fn beats64_presses() -> Vec<Press> {
    let script: [(u64, u16, u64); 7] = [
        // (wait first, then hold these buttons, for this long), in millions of steps
        (1600, button::START, 50), // the logos, to the title
        (400, button::A, 30),      // "I want to play": For fun!
        (500, button::START, 30),  // "Press START to join"
        (300, button::A, 300),     // hold A when everyone is ready
        (300, button::A, 30),      // AI difficulty: Medium
        (500, button::START, 300), // Game Setup: hold START to finish
        (300, button::A, 30),      // the minigames, 64Beats first
    ];
    let mut presses = Vec::new();
    let mut at = 0;
    for (wait, buttons, hold) in script {
        at += wait * MILLION;
        presses.push(held(buttons, at, at + hold * MILLION));
        at += hold * MILLION;
    }
    at += 600 * MILLION; // 64Beats starts
    for _ in 0..10 {
        for buttons in [
            button::C_LEFT,
            button::C_UP,
            button::C_DOWN,
            button::C_RIGHT,
        ] {
            presses.push(held(buttons, at, at + 8 * MILLION));
            at += 13 * MILLION;
        }
    }
    presses
}

/// The presses of performance-architecture.md section 2.1: START at the title, then A every
/// 400 M steps through the file select and Lakitu's intro to the castle grounds.
fn mario_presses() -> Vec<Press> {
    let mut presses = vec![
        held(button::START, 560 * MILLION, 580 * MILLION),
        held(button::A, 1000 * MILLION, 1020 * MILLION),
    ];
    for from in (1500..=3900).step_by(400) {
        presses.push(held(button::A, from * MILLION, (from + 20) * MILLION));
    }
    presses
}

/// A scene being played, a stretch of console time at a time, the way the desktop runs a game:
/// in batches of instructions, the picture taken each frame and the sound drained.
pub struct SceneRun {
    console: N64Console,
    presses: Vec<Press>,
    steps: u64,
    cycles: u64,
    held: ControllerState,
}

impl SceneRun {
    /// Loads `image` and boots it, ready to play `presses`. The boot is not part of the scene.
    pub fn new(image: &[u8], presses: Vec<Press>) -> Result<SceneRun, String> {
        let context = Rc::new(RefCell::new(
            AppContext::new_with_config(Default::default()),
        ));
        let mut console = N64Console::new(context);
        console.load_rom(image, "scene")?;
        Ok(SceneRun {
            console,
            presses,
            steps: 0,
            cycles: 0,
            held: ControllerState::default(),
        })
    }

    /// Runs until `cycles` more CPU cycles have passed (an instruction can overshoot a little),
    /// in batches (nr-99pa.6), the way the desktop and the page now run a game. A batch ends where
    /// the presses are read, so they land on the steps they did a step at a time.
    pub fn run_cycles(&mut self, cycles: u64) {
        let until = self.cycles + cycles;
        while self.cycles < until {
            self.hold_presses();
            // A step runs at least one cycle, so this many steps never pass `until` by more
            // than the last instruction.
            let mut steps = until - self.cycles;
            if !self.presses.is_empty() {
                steps = steps.min(PRESS_GRID - self.steps % PRESS_GRID);
            }
            let batch = self.console.run_batch(steps);
            self.cycles += batch.cycles;
            self.steps += batch.steps;
            self.take_frame();
        }
    }

    /// Runs the steps [`SceneRun::run_cycles`] runs, but one at a time, feeding every step to
    /// `idle` (`n64_bench --idle-loops`).
    pub fn count_idle_cycles(&mut self, cycles: u64, idle: &mut IdleLoops) {
        self.play(
            cycles,
            |console| {
                console
                    .machine()
                    .map_or((0, false), |n64| (n64.cpu.pc(), stores(n64)))
            },
            |console, (pc, store)| {
                let next = console.machine().map_or(pc, |n64| n64.cpu.pc());
                idle.step(pc, store, next);
            },
        );
    }

    /// Runs the next second of console time as [`SceneRun::count_idle_cycles`] does.
    pub fn count_idle_second(&mut self, idle: &mut IdleLoops) {
        self.count_idle_cycles(self.to_next_second(), idle);
    }

    /// The cycles left until the next whole second of console time.
    fn to_next_second(&self) -> u64 {
        (self.cycles / CPU_HZ + 1) * CPU_HZ - self.cycles
    }

    /// The loop an instruction at a time, for runs that look at every step: `before` sees the
    /// console before each step and `after` after it, with what `before` returned.
    fn play<T>(
        &mut self,
        cycles: u64,
        mut before: impl FnMut(&N64Console) -> T,
        mut after: impl FnMut(&N64Console, T),
    ) {
        let until = self.cycles + cycles;
        while self.cycles < until {
            self.hold_presses();
            let seen = before(&self.console);
            self.cycles += u64::from(self.console.run_tick());
            after(&self.console, seen);
            self.steps += 1;
            self.take_frame();
        }
    }

    /// On the steps the presses are read on, holds what they say.
    fn hold_presses(&mut self) {
        if self.steps.is_multiple_of(PRESS_GRID) && !self.presses.is_empty() {
            let wanted = held_at(&self.presses, self.steps);
            if wanted != self.held {
                self.held = wanted;
                self.console.set_controller_state(wanted);
            }
        }
    }

    /// Takes a finished frame and drains its sound, as a frontend does.
    fn take_frame(&mut self) {
        if self.console.is_ready_to_render() {
            self.console.clear_ready_to_render();
            while self.console.get_stereo_sample().is_some() {}
        }
    }

    /// Starts recording every task the RSP runs, for `n64_bench --rsp`.
    pub fn record_rsp_tasks(&mut self) {
        self.console.record_rsp_tasks();
    }

    /// Stops recording and hands over the RSP tasks that ended.
    pub fn take_rsp_recording(&mut self) -> crate::n64::rsp::tape::Recording {
        self.console.take_rsp_recording()
    }

    /// Runs the next second of console time.
    pub fn run_second(&mut self) {
        self.run_cycles(self.to_next_second());
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Fields the video interface drew.
    pub fn fields(&self) -> u64 {
        self.console.fields()
    }

    pub fn controller(&self) -> ControllerState {
        self.held
    }
}

/// Whether the instruction at the CPU's pc stores to memory. It is read straight from RDRAM, with
/// no bus access, so nothing changes; an instruction outside RDRAM counts as no store.
fn stores(n64: &N64) -> bool {
    let Ok((paddr, _)) = n64.cpu.translate(n64.cpu.pc(), false) else {
        return false;
    };
    let at = paddr as usize;
    n64.bus.rdram.get32(at).is_some_and(is_store)
}

/// What the controller is doing at `step`.
pub(crate) fn held_at(presses: &[Press], step: u64) -> ControllerState {
    presses
        .iter()
        .find(|p| (p.from..p.to).contains(&step))
        .map_or_else(ControllerState::default, |p| p.state)
}

/// The two figures of a measured scene, in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    /// Console time over the time it took: 100 is the real console's pace.
    pub percent: f64,
    /// The speed over the slowest whole second of console time.
    pub slowest: f64,
}

impl Speed {
    /// From the host time, in seconds, each whole second of console time took; `None` for none.
    pub fn from_second_times(seconds: &[f64]) -> Option<Speed> {
        let total: f64 = seconds.iter().sum();
        let longest = seconds.iter().copied().fold(f64::NAN, f64::max);
        if seconds.is_empty() || total <= 0.0 || longest <= 0.0 {
            return None;
        }
        Some(Speed {
            percent: 100.0 * seconds.len() as f64 / total,
            slowest: 100.0 / longest,
        })
    }
}

/// Whether `image` is Super Mario 64 (USA), the only cartridge whose scene is fixed: its header's
/// game code is `NSME`. Any byte order is read.
pub fn is_super_mario_64_usa(image: &[u8]) -> bool {
    Cartridge::from_bytes(image).is_ok_and(|cartridge| {
        let header = cartridge.header();
        header.category == b'N' && header.cartridge_id == *b"SM" && header.region == b'E'
    })
}

/// The functions that must keep a frame of their own in the browser build, each with the block
/// its samples count as. Binaryen does not honour `#[inline(never)]`, so `n64_bench` tells
/// wasm-opt to leave these out of line and fails the build if one has no frame all the same
/// ([`without_frame`]); inlined, its time would be counted as its caller's.
pub const FRAMED: [(&str, Block); 5] = [
    // The CPU's loop.
    ("run_steps", Block::Cpu),
    // The bus's ways into the RSP, with the RSP's step inlined into them.
    ("run_rsp", Block::Rsp),
    ("run_rsp_step", Block::Rsp),
    ("run_rsp_lag", Block::Rsp),
    ("run_rsp_stretch", Block::Rsp),
];

/// The names in [`FRAMED`] with no function of their own in `function_map`, the output of
/// `wasm-opt --print-function-map` (a line `index:name` for each function).
pub fn without_frame(function_map: &str) -> Vec<&'static str> {
    FRAMED
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !function_map.lines().any(|line| is_function(line, name)))
        .collect()
}

/// Whether `symbol` is the function `name` itself: the name ends it, but for the function's own
/// generic arguments or hash. A closure inside the function is another function.
fn is_function(symbol: &str, name: &str) -> bool {
    let path = format!("::{name}");
    symbol.match_indices(&path).any(|(at, _)| {
        let rest = &symbol[at + path.len()..];
        rest.is_empty()
            || rest
                .strip_prefix("::h")
                .is_some_and(|hash| !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            || rest.strip_prefix("::").is_some_and(is_one_generic_list)
    })
}

/// Whether `text` is one `<...>` and nothing after it. The `>` of a `->` closes nothing (the
/// function map may write the `-` as it is or the space before it escaped).
fn is_one_generic_list(text: &str) -> bool {
    let mut depth = 0;
    let mut previous = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if previous != '-' => {
                depth -= 1;
                if depth == 0 {
                    return text.starts_with('<') && at + 1 == text.len();
                }
            }
            _ => {}
        }
        previous = c;
    }
    false
}

/// Whether `function`, a profiled name, is `name` or a closure inside it, demangled or mangled.
fn is_within(function: &str, name: &str) -> bool {
    let path = format!("::{name}");
    let demangled = function.match_indices(&path).any(|(at, _)| {
        let rest = &function[at + path.len()..];
        rest.is_empty() || rest.starts_with(':')
    });
    demangled || function.contains(&format!("{}{name}", name.len()))
}

/// A part of the console, as *Where the browser's time goes* names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Cpu,
    /// Everything between the parts: the per-instruction run tick, the bus, the loop that plays
    /// the scene, and the browser's own work.
    Glue,
    Rsp,
    Rdp,
    Vi,
}

impl Block {
    /// In the report's column order.
    pub const ALL: [Block; 5] = [Block::Cpu, Block::Glue, Block::Rsp, Block::Rdp, Block::Vi];

    /// The block a profiled function belongs to, from its name: demangled
    /// (`neser::n64::cpu::Vr4300::step`) or mangled (`_ZN5neser3n643cpu...`). The functions of
    /// [`FRAMED`] count as their block there, so that, as in the native profile
    /// (performance-architecture.md 2.2), the bus's `run_rsp` counts as the RSP.
    pub fn of(function: &str) -> Block {
        if let Some((_, block)) = FRAMED.iter().find(|(name, _)| is_within(function, name)) {
            return *block;
        }
        for (module, block) in [
            ("cpu", Block::Cpu),
            ("rsp", Block::Rsp),
            ("rdp", Block::Rdp),
            ("vi", Block::Vi),
        ] {
            let demangled = format!("n64::{module}::");
            let mangled = format!("3n64{}{module}", module.len());
            if function.contains(&demangled) || function.contains(&mangled) {
                return block;
            }
        }
        Block::Glue
    }
}

/// Each block's share of the samples, in percent, in [`Block::ALL`]'s order; `None` for no samples.
pub fn shares(samples: &[(String, u64)]) -> Option<[f64; 5]> {
    let total: u64 = samples.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return None;
    }
    let mut counts = [0u64; 5];
    for (function, n) in samples {
        let block = Block::of(function);
        let index = Block::ALL.iter().position(|b| *b == block).unwrap();
        counts[index] += n;
    }
    Some(counts.map(|n| 100.0 * n as f64 / total as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_console_time_over_host_time_and_the_slowest_second() {
        // Four console seconds taking 1, 2, 1 and 1 host seconds: 4 / 5 = 80%, slowest 50%.
        let speed = Speed::from_second_times(&[1.0, 2.0, 1.0, 1.0]).unwrap();
        assert!((speed.percent - 80.0).abs() < 1e-9);
        assert!((speed.slowest - 50.0).abs() < 1e-9);
    }

    #[test]
    fn no_seconds_is_no_speed() {
        assert_eq!(Speed::from_second_times(&[]), None);
        assert_eq!(Speed::from_second_times(&[0.0]), None);
    }

    #[test]
    fn the_64beats_scene_holds_the_integration_tests_presses() {
        let presses = Scene::Beats64.presses();
        // The first START, 1600 M steps in, for 50 M.
        assert_eq!(presses[0].from, 1_600_000_000);
        assert_eq!(presses[0].to, 1_650_000_000);
        assert_eq!(presses[0].state.buttons, button::START);
        // The A that picks 64Beats ends at 4670 M; it starts 600 M later.
        assert_eq!(presses[6].to, 4_670_000_000);
        assert_eq!(presses[7].from, 5_270_000_000);
        assert_eq!(presses[7].state.buttons, button::C_LEFT);
        assert_eq!(presses.len(), 7 + 40);
        // All of it fits in the scene's 80 s: presses count steps, and every step takes at least
        // one cycle, so a step count under the scene's cycles is inside it.
        let last = presses.last().unwrap().to;
        assert!(last < Scene::Beats64.console_seconds() * CPU_HZ);
    }

    #[test]
    fn the_mario_scene_presses_start_then_a_every_400_million_steps() {
        let presses = Scene::MarioCastleGrounds.presses();
        assert_eq!(presses[0].from, 560_000_000);
        assert_eq!(presses[0].state.buttons, button::START);
        let a: Vec<u64> = presses[1..].iter().map(|p| p.from / MILLION).collect();
        assert_eq!(a, [1000, 1500, 1900, 2300, 2700, 3100, 3500, 3900]);
        assert!(presses[1..].iter().all(|p| p.state.buttons == button::A));
    }

    #[test]
    fn scenes_are_found_by_name() {
        assert_eq!(Scene::from_name("64Beats"), Some(Scene::Beats64));
        assert_eq!(
            Scene::from_name("Mario, castle grounds"),
            Some(Scene::MarioCastleGrounds)
        );
        assert_eq!(Scene::from_name("sm64"), None);
    }

    /// A cartridge header with this game code, padded to a loadable image.
    fn image_with_code(code: &[u8; 4]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x1000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[0x3B..0x3F].copy_from_slice(code);
        rom
    }

    #[test]
    fn super_mario_64_usa_is_recognised_in_every_byte_order() {
        let z64 = image_with_code(b"NSME");
        let v64: Vec<u8> = z64.chunks(2).flat_map(|p| [p[1], p[0]]).collect();
        let n64: Vec<u8> = z64
            .chunks(4)
            .flat_map(|w| w.iter().rev().copied())
            .collect();
        assert!(is_super_mario_64_usa(&z64));
        assert!(is_super_mario_64_usa(&v64));
        assert!(is_super_mario_64_usa(&n64));
    }

    #[test]
    fn another_game_is_not_super_mario_64() {
        assert!(!is_super_mario_64_usa(&image_with_code(b"NSMJ")));
        assert!(!is_super_mario_64_usa(&image_with_code(b"NMKE")));
        assert!(!is_super_mario_64_usa(b"not a cartridge"));
    }

    #[test]
    fn profile_names_fall_into_their_blocks() {
        assert_eq!(
            Block::of("neser::n64::cpu::Vr4300::step::h0123456789abcdef"),
            Block::Cpu
        );
        assert_eq!(Block::of("neser::n64::rsp::run_rsp"), Block::Rsp);
        // The bus's RSP slice, with the RSP's own step inlined into it (as in the native profile).
        assert_eq!(
            Block::of("neser[f6a700df6cf5e7c2]::n64::system::SystemBus::run_rsp"),
            Block::Rsp
        );
        assert_eq!(Block::of("neser::n64::rdp::pixel::combine"), Block::Rdp);
        assert_eq!(Block::of("neser::n64::vi::Fetch::filtered"), Block::Vi);
        assert_eq!(
            Block::of("_ZN5neser3n643cpu6Vr43004step17h0123456789abcdefE"),
            Block::Cpu
        );
        assert_eq!(Block::of("_ZN5neser3n642vi5Fetch8filteredE"), Block::Vi);
        assert_eq!(
            Block::of("<neser::n64::console::N64Console as Emulator>::run_tick"),
            Block::Glue
        );
        assert_eq!(Block::of("neser::n64::system::N64::step"), Block::Glue);
        assert_eq!(Block::of("(garbage collector)"), Block::Glue);
        assert_eq!(Block::of("memcpy"), Block::Glue);
        // A module whose name only starts like a block's is not that block.
        assert_eq!(Block::of("neser::n64::view::draw"), Block::Glue);
    }

    #[test]
    fn every_framed_function_counts_as_its_block_in_either_form_of_name() {
        for (name, block) in FRAMED {
            let demangled = format!("neser[f6a700df]::n64::system::SystemBus::{name}");
            let mangled = format!("_ZN5neser3n646system9SystemBus{}{name}17h01E", name.len());
            assert_eq!(Block::of(&demangled), block, "{demangled}");
            assert_eq!(Block::of(&mangled), block, "{mangled}");
        }
        // Only the whole name: an unlisted function that starts like a listed one is not it.
        assert_eq!(
            Block::of("neser::n64::system::SystemBus::run_rsp_no"),
            Block::Glue
        );
    }

    /// A line of `wasm-opt --print-function-map`, whose names escape some characters.
    fn map_of(names: &[&str]) -> String {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| format!("{i}:{name}\n"))
            .collect()
    }

    const BUS: &str = r"<neser\5bb0\5d::n64::system::SystemBus>::";

    /// The map of a build where every listed function has a frame, but for `without`.
    fn map_without(without: &str) -> Vec<String> {
        FRAMED
            .iter()
            .filter(|(name, _)| *name != without)
            .map(|(name, _)| format!("{BUS}{name}"))
            .collect()
    }

    fn missing_from(names: &[String]) -> Vec<&'static str> {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        without_frame(&map_of(&names))
    }

    #[test]
    fn a_build_with_every_frame_is_missing_none() {
        assert_eq!(missing_from(&map_without("")), Vec::<&str>::new());
    }

    #[test]
    fn a_function_with_no_frame_is_named() {
        assert_eq!(missing_from(&map_without("run_rsp")), ["run_rsp"]);
        assert_eq!(missing_from(&map_without("run_steps")), ["run_steps"]);
        assert_eq!(without_frame("").len(), FRAMED.len());
    }

    #[test]
    fn a_generic_instance_or_a_hashed_name_is_a_frame() {
        for frame in [
            r"<neser::n64::cpu::Vr4300>::run_steps::<neser::Bus\2c\20<neser::N64>::run::\7bclosure#0\7d>",
            r"<neser::n64::cpu::Vr4300>::run_steps::<fn(u64)\20->\20u64>",
            "neser::n64::cpu::Vr4300::run_steps::h0123456789abcdef",
        ] {
            let mut names = map_without("run_steps");
            names.push(frame.to_string());
            assert_eq!(missing_from(&names), Vec::<&str>::new(), "{frame}");
        }
    }

    #[test]
    fn a_closure_inside_a_function_is_not_its_frame() {
        for inside in [
            r"<neser::n64::cpu::Vr4300>::run_steps::\7bclosure#0\7d",
            r"<neser::n64::cpu::Vr4300>::run_steps::<neser::Bus>::\7bclosure#0\7d",
            r"core::ptr::drop_in_place::<neser::Vr4300::run_steps::Guard>",
        ] {
            let mut names = map_without("run_steps");
            names.push(inside.to_string());
            assert_eq!(missing_from(&names), ["run_steps"], "{inside}");
        }
    }

    #[test]
    fn shares_add_up_to_a_hundred() {
        let samples = vec![
            ("neser::n64::cpu::Vr4300::step".to_string(), 55),
            ("neser::n64::system::N64::step".to_string(), 21),
            ("neser::n64::rsp::run_rsp".to_string(), 9),
            ("neser::n64::rdp::pixel".to_string(), 11),
            ("neser::n64::vi::scan_out".to_string(), 4),
        ];
        assert_eq!(shares(&samples), Some([55.0, 21.0, 9.0, 11.0, 4.0]));
        assert_eq!(shares(&[]), None);
    }

    /// A ROM whose boot code loops for ever.
    fn looping_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        rom[0x1000..0x1004].copy_from_slice(&0x0800_0100u32.to_be_bytes()); // j 0x80000400
        rom
    }

    /// A ROM whose boot code stores to RDRAM in a loop for ever.
    fn storing_rom() -> Vec<u8> {
        let mut rom = looping_rom();
        let code: [u32; 4] = [
            0x3C08_8000, // lui t0, 0x8000
            0xAD00_0100, // sw zero, 0x100(t0)
            0x0800_0101, // j 0x80000404
            0x0000_0000, // nop
        ];
        for (i, word) in code.iter().enumerate() {
            rom[0x1000 + 4 * i..0x1004 + 4 * i].copy_from_slice(&word.to_be_bytes());
        }
        rom
    }

    #[test]
    fn a_scene_that_waits_in_a_loop_counts_nearly_every_instruction() {
        let mut run = SceneRun::new(&looping_rom(), Vec::new()).unwrap();
        let mut idle = IdleLoops::default();
        run.count_idle_cycles(100_000, &mut idle);
        assert!(run.cycles() >= 100_000);
        assert_eq!(idle.all(), run.steps());
        assert!(
            idle.idle() + 10 >= idle.all(),
            "{} of {}",
            idle.idle(),
            idle.all()
        );
    }

    #[test]
    fn a_loop_that_stores_is_not_waiting_in_a_scene() {
        let mut run = SceneRun::new(&storing_rom(), Vec::new()).unwrap();
        let mut idle = IdleLoops::default();
        run.count_idle_cycles(100_000, &mut idle);
        assert!(idle.all() > 10_000);
        assert_eq!(idle.idle(), 0);
    }

    #[test]
    fn a_scene_run_counts_console_cycles_and_holds_its_presses() {
        let presses = vec![held(button::A, 0, 2048)];
        let mut run = SceneRun::new(&looping_rom(), presses).unwrap();
        run.run_cycles(1000);
        assert!(run.cycles() >= 1000);
        assert_eq!(run.controller().buttons, button::A);
        run.run_cycles(3000);
        assert_eq!(run.controller().buttons, 0);
    }

    #[test]
    fn a_scene_run_in_batches_plays_exactly_as_one_stepped_an_instruction_at_a_time() {
        // Press edges off the 1024-step grid the presses are read on, and long enough for the
        // blank-screen fallback to make a frame.
        let presses = vec![
            held(button::A, 1500, 5000),
            held(button::B, 70_000, 3_000_000),
        ];
        let mut batched = SceneRun::new(&looping_rom(), presses.clone()).unwrap();
        let mut stepped = SceneRun::new(&looping_rom(), presses).unwrap();
        for cycles in [4_000, 100_000, 3_200_000] {
            batched.run_cycles(cycles);
            stepped.count_idle_cycles(cycles, &mut IdleLoops::default());
            assert_eq!(batched.steps(), stepped.steps());
            assert_eq!(batched.cycles(), stepped.cycles());
            assert_eq!(batched.controller(), stepped.controller());
            let (b, s) = (
                batched.console.machine().unwrap(),
                stepped.console.machine().unwrap(),
            );
            assert_eq!(b.cpu.pc(), s.cpu.pc());
            assert_eq!(b.bus.si.pif.controller(0), s.bus.si.pif.controller(0));
        }
        assert!(batched.console.screen_crc32() == stepped.console.screen_crc32());
    }
}
