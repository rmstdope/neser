//! Which keyboard key drives which console input: the one table both shells read.
//!
//! The native shell looks every key up here (`frontends::native::keyboard`), and the web
//! shell reads the same rows through the wasm binding `key_binding_table`. A binding is
//! therefore one row, and a binding that only one shell has says so in its row
//! ([`Shells::DesktopOnly`] / [`Shells::WebOnly`]); the tests below pin the full list of
//! those, so a one-shell binding is always a decision someone wrote down.
//!
//! For one key on one console, rows apply in table order: a shell tries each row and stops
//! at the first one the plugged device accepts (a Power Pad, then an SNES pad on the NES
//! port, then the joypad; a Super Scope before the SNES pad's Select/Start). Which port a
//! [`Player`] is, and gamepad, Four Score, Zapper and Mouse routing, stay with each shell.

use crate::nes::input::{PowerPadButton, SnesButton as NesSnesButton};
use crate::platform::emulator::SystemType;

/// A key, named as the W3C `KeyboardEvent.code` (and winit's `KeyCode`) names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Minus,
    Comma,
    Period,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
}

impl Key {
    /// The lower-cased `KeyboardEvent.key` the web shell matches for this key on a US
    /// layout: the web reads the character typed, the desktop the physical key.
    pub const fn web_key(self) -> &'static str {
        match self {
            Key::Digit0 => "0",
            Key::Digit1 => "1",
            Key::Digit2 => "2",
            Key::Digit3 => "3",
            Key::Digit4 => "4",
            Key::Digit5 => "5",
            Key::Digit6 => "6",
            Key::Digit7 => "7",
            Key::Digit8 => "8",
            Key::Digit9 => "9",
            Key::KeyA => "a",
            Key::KeyB => "b",
            Key::KeyC => "c",
            Key::KeyD => "d",
            Key::KeyE => "e",
            Key::KeyF => "f",
            Key::KeyG => "g",
            Key::KeyI => "i",
            Key::KeyJ => "j",
            Key::KeyK => "k",
            Key::KeyL => "l",
            Key::KeyM => "m",
            Key::KeyO => "o",
            Key::KeyP => "p",
            Key::KeyQ => "q",
            Key::KeyR => "r",
            Key::KeyS => "s",
            Key::KeyT => "t",
            Key::KeyU => "u",
            Key::KeyV => "v",
            Key::KeyW => "w",
            Key::KeyX => "x",
            Key::KeyY => "y",
            Key::KeyZ => "z",
            Key::Minus => "-",
            Key::Comma => ",",
            Key::Period => ".",
            Key::ArrowUp => "arrowup",
            Key::ArrowDown => "arrowdown",
            Key::ArrowLeft => "arrowleft",
            Key::ArrowRight => "arrowright",
        }
    }
}

/// A joypad button of any console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadButton {
    A,
    B,
    Select,
    Start,
    Up,
    Down,
    Left,
    Right,
    L,
    R,
    X,
    Y,
}

impl PadButton {
    /// The platform button id every console's `button_from_id` and `Console::set_button`
    /// take: `0=A, 1=B, 2=Select, 3=Start, 4=Up, 5=Down, 6=Left, 7=Right, 8=L, 9=R, 10=X, 11=Y`.
    pub const fn id(self) -> u8 {
        match self {
            PadButton::A => 0,
            PadButton::B => 1,
            PadButton::Select => 2,
            PadButton::Start => 3,
            PadButton::Up => 4,
            PadButton::Down => 5,
            PadButton::Left => 6,
            PadButton::Right => 7,
            PadButton::L => 8,
            PadButton::R => 9,
            PadButton::X => 10,
            PadButton::Y => 11,
        }
    }

    /// The button of an SNES controller in an NES port, whose discriminant is also the id
    /// the wasm binding `WasmNes::set_snes_button` takes.
    pub const fn on_nes_snes_pad(self) -> NesSnesButton {
        match self {
            PadButton::A => NesSnesButton::A,
            PadButton::B => NesSnesButton::B,
            PadButton::Select => NesSnesButton::Select,
            PadButton::Start => NesSnesButton::Start,
            PadButton::Up => NesSnesButton::Up,
            PadButton::Down => NesSnesButton::Down,
            PadButton::Left => NesSnesButton::Left,
            PadButton::Right => NesSnesButton::Right,
            PadButton::L => NesSnesButton::L,
            PadButton::R => NesSnesButton::R,
            PadButton::X => NesSnesButton::X,
            PadButton::Y => NesSnesButton::Y,
        }
    }
}

/// An input of the Nintendo 64 controller: a button, or the analog stick pushed all the way
/// in a direction, which is what a key does to the stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum N64Button {
    StickUp,
    StickDown,
    StickLeft,
    StickRight,
    DUp,
    DDown,
    DLeft,
    DRight,
    A,
    B,
    CUp,
    CDown,
    CLeft,
    CRight,
    Z,
    L,
    R,
    Start,
}

impl N64Button {
    /// The id `N64Console::set_button` takes (`n64::console::button_id`).
    pub const fn id(self) -> u8 {
        use crate::n64::console::button_id as id;
        match self {
            N64Button::StickUp => id::STICK_UP,
            N64Button::StickDown => id::STICK_DOWN,
            N64Button::StickLeft => id::STICK_LEFT,
            N64Button::StickRight => id::STICK_RIGHT,
            N64Button::DUp => id::D_UP,
            N64Button::DDown => id::D_DOWN,
            N64Button::DLeft => id::D_LEFT,
            N64Button::DRight => id::D_RIGHT,
            N64Button::A => id::A,
            N64Button::B => id::B,
            N64Button::CUp => id::C_UP,
            N64Button::CDown => id::C_DOWN,
            N64Button::CLeft => id::C_LEFT,
            N64Button::CRight => id::C_RIGHT,
            N64Button::Z => id::Z,
            N64Button::L => id::L,
            N64Button::R => id::R,
            N64Button::Start => id::START,
        }
    }
}

/// The keyboard player a key belongs to; each shell decides which port that player is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Player {
    One,
    Two,
}

/// What a key does to the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// The joypad (NES, GB, GBA, SNES console).
    Pad(Player, PadButton),
    /// A Power Pad on the NES.
    PowerPad(Player, PowerPadButton),
    /// An SNES controller in an NES port.
    SnesPadOnNes(Player, PadButton),
    /// The Nintendo 64 controller: one player.
    N64Pad(N64Button),
    /// One Vs. System coin into slot 1, on the press; the core times the pulse.
    VsCoin,
    /// The Vs. System service button, held while the key is.
    VsService,
    /// A plugged Super Scope's Turbo switch, flipped on the press.
    SuperScopeTurbo,
    /// A plugged Super Scope's Pause button.
    SuperScopePause,
}

/// Which shells honour a binding. A one-shell binding is a difference somebody declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shells {
    Both,
    DesktopOnly,
    WebOnly,
}

/// One of the two shells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Desktop,
    Web,
}

impl Shells {
    /// Whether `shell` honours a binding declared for these shells.
    pub const fn include(self, shell: Shell) -> bool {
        matches!(
            (self, shell),
            (Shells::Both, _)
                | (Shells::DesktopOnly, Shell::Desktop)
                | (Shells::WebOnly, Shell::Web)
        )
    }
}

/// One key bound to one console input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBinding {
    pub console: SystemType,
    pub key: Key,
    pub input: Input,
    pub shells: Shells,
}

/// Every keyboard binding of both shells.
pub const KEY_BINDINGS: &[KeyBinding] = &[
    // ── NES, player 1 ─────────────────────────────────────────────────────────────
    desktop(NES, Digit1, PowerPad(One, PP::One)),
    desktop(NES, Digit2, PowerPad(One, PP::Two)),
    desktop(NES, Digit3, PowerPad(One, PP::Three)),
    desktop(NES, KeyQ, PowerPad(One, PP::Four)),
    both(NES, KeyQ, SnesPadOnNes(One, L)),
    desktop(NES, KeyW, PowerPad(One, PP::Five)),
    both(NES, KeyW, SnesPadOnNes(One, Up)),
    both(NES, KeyW, Pad(One, Up)),
    desktop(NES, KeyE, PowerPad(One, PP::Six)),
    both(NES, KeyE, SnesPadOnNes(One, R)),
    desktop(NES, KeyA, PowerPad(One, PP::Seven)),
    both(NES, KeyA, SnesPadOnNes(One, Left)),
    both(NES, KeyA, Pad(One, Left)),
    desktop(NES, KeyS, PowerPad(One, PP::Eight)),
    both(NES, KeyS, SnesPadOnNes(One, Down)),
    both(NES, KeyS, Pad(One, Down)),
    desktop(NES, KeyD, PowerPad(One, PP::Nine)),
    both(NES, KeyD, SnesPadOnNes(One, Right)),
    both(NES, KeyD, Pad(One, Right)),
    desktop(NES, KeyZ, PowerPad(One, PP::Ten)),
    desktop(NES, KeyX, PowerPad(One, PP::Eleven)),
    desktop(NES, KeyC, PowerPad(One, PP::Twelve)),
    desktop(NES, KeyT, SnesPadOnNes(One, Y)),
    web(NES, KeyT, SnesPadOnNes(One, A)),
    both(NES, KeyT, Pad(One, A)),
    desktop(NES, KeyR, SnesPadOnNes(One, X)),
    web(NES, KeyR, SnesPadOnNes(One, B)),
    both(NES, KeyR, Pad(One, B)),
    desktop(NES, KeyF, SnesPadOnNes(One, B)),
    web(NES, KeyY, SnesPadOnNes(One, X)),
    desktop(NES, KeyG, SnesPadOnNes(One, A)),
    web(NES, KeyG, SnesPadOnNes(One, Y)),
    both(NES, Digit4, SnesPadOnNes(One, Select)),
    both(NES, Digit4, Pad(One, Select)),
    both(NES, Digit5, SnesPadOnNes(One, Start)),
    both(NES, Digit5, Pad(One, Start)),
    // ── NES, player 2 ─────────────────────────────────────────────────────────────
    desktop(NES, Digit7, PowerPad(Two, PP::One)),
    desktop(NES, Digit8, PowerPad(Two, PP::Two)),
    desktop(NES, Digit9, PowerPad(Two, PP::Three)),
    both(NES, Digit9, Pad(Two, Select)),
    both(NES, Digit0, Pad(Two, Start)),
    desktop(NES, KeyU, PowerPad(Two, PP::Four)),
    desktop(NES, KeyI, PowerPad(Two, PP::Five)),
    both(NES, KeyI, Pad(Two, Up)),
    desktop(NES, KeyO, PowerPad(Two, PP::Six)),
    both(NES, KeyO, Pad(Two, B)),
    desktop(NES, KeyJ, PowerPad(Two, PP::Seven)),
    both(NES, KeyJ, Pad(Two, Left)),
    desktop(NES, KeyK, PowerPad(Two, PP::Eight)),
    both(NES, KeyK, Pad(Two, Down)),
    desktop(NES, KeyL, PowerPad(Two, PP::Nine)),
    both(NES, KeyL, Pad(Two, Right)),
    desktop(NES, KeyM, PowerPad(Two, PP::Ten)),
    desktop(NES, Comma, PowerPad(Two, PP::Eleven)),
    desktop(NES, Period, PowerPad(Two, PP::Twelve)),
    both(NES, KeyP, Pad(Two, A)),
    // ── NES, Vs. System ───────────────────────────────────────────────────────────
    both(NES, Digit6, VsCoin),
    desktop(NES, Minus, VsService),
    // ── Game Boy ──────────────────────────────────────────────────────────────────
    both(GB, KeyT, Pad(One, A)),
    both(GB, KeyR, Pad(One, B)),
    both(GB, Digit4, Pad(One, Select)),
    both(GB, Digit5, Pad(One, Start)),
    both(GB, KeyW, Pad(One, Up)),
    desktop(GB, ArrowUp, Pad(One, Up)),
    both(GB, KeyS, Pad(One, Down)),
    desktop(GB, ArrowDown, Pad(One, Down)),
    both(GB, KeyA, Pad(One, Left)),
    desktop(GB, ArrowLeft, Pad(One, Left)),
    both(GB, KeyD, Pad(One, Right)),
    desktop(GB, ArrowRight, Pad(One, Right)),
    // ── Game Boy Advance ──────────────────────────────────────────────────────────
    both(GBA, KeyT, Pad(One, A)),
    both(GBA, KeyR, Pad(One, B)),
    both(GBA, KeyQ, Pad(One, L)),
    both(GBA, KeyE, Pad(One, R)),
    both(GBA, Digit4, Pad(One, Select)),
    both(GBA, Digit5, Pad(One, Start)),
    both(GBA, KeyW, Pad(One, Up)),
    desktop(GBA, ArrowUp, Pad(One, Up)),
    both(GBA, KeyS, Pad(One, Down)),
    desktop(GBA, ArrowDown, Pad(One, Down)),
    both(GBA, KeyA, Pad(One, Left)),
    desktop(GBA, ArrowLeft, Pad(One, Left)),
    both(GBA, KeyD, Pad(One, Right)),
    desktop(GBA, ArrowRight, Pad(One, Right)),
    // ── SNES, player 1 ────────────────────────────────────────────────────────────
    both(SNES, KeyT, Pad(One, A)),
    both(SNES, KeyR, Pad(One, B)),
    both(SNES, KeyY, Pad(One, X)),
    both(SNES, KeyG, Pad(One, Y)),
    both(SNES, KeyQ, Pad(One, L)),
    both(SNES, KeyE, Pad(One, R)),
    both(SNES, Digit4, SuperScopeTurbo),
    both(SNES, Digit4, Pad(One, Select)),
    both(SNES, Digit5, SuperScopePause),
    both(SNES, Digit5, Pad(One, Start)),
    both(SNES, KeyW, Pad(One, Up)),
    desktop(SNES, ArrowUp, Pad(One, Up)),
    both(SNES, KeyS, Pad(One, Down)),
    desktop(SNES, ArrowDown, Pad(One, Down)),
    both(SNES, KeyA, Pad(One, Left)),
    desktop(SNES, ArrowLeft, Pad(One, Left)),
    both(SNES, KeyD, Pad(One, Right)),
    desktop(SNES, ArrowRight, Pad(One, Right)),
    // ── SNES, player 2 ────────────────────────────────────────────────────────────
    web(SNES, KeyI, Pad(Two, Up)),
    web(SNES, KeyK, Pad(Two, Down)),
    web(SNES, KeyJ, Pad(Two, Left)),
    web(SNES, KeyL, Pad(Two, Right)),
    web(SNES, KeyP, Pad(Two, B)),
    web(SNES, KeyO, Pad(Two, A)),
    web(SNES, Digit9, Pad(Two, Select)),
    web(SNES, Digit0, Pad(Two, Start)),
    // ── Nintendo 64 ───────────────────────────────────────────────────────────────
    both(N64, KeyW, N64Pad(NB::StickUp)),
    both(N64, KeyS, N64Pad(NB::StickDown)),
    both(N64, KeyA, N64Pad(NB::StickLeft)),
    both(N64, KeyD, N64Pad(NB::StickRight)),
    both(N64, ArrowUp, N64Pad(NB::DUp)),
    both(N64, ArrowDown, N64Pad(NB::DDown)),
    both(N64, ArrowLeft, N64Pad(NB::DLeft)),
    both(N64, ArrowRight, N64Pad(NB::DRight)),
    both(N64, KeyT, N64Pad(NB::A)),
    both(N64, KeyR, N64Pad(NB::B)),
    both(N64, KeyI, N64Pad(NB::CUp)),
    both(N64, KeyJ, N64Pad(NB::CLeft)),
    both(N64, KeyK, N64Pad(NB::CDown)),
    both(N64, KeyL, N64Pad(NB::CRight)),
    both(N64, KeyQ, N64Pad(NB::Z)),
    both(N64, Digit1, N64Pad(NB::L)),
    both(N64, KeyE, N64Pad(NB::R)),
    both(N64, Digit5, N64Pad(NB::Start)),
];

use Input::{
    N64Pad, Pad, PowerPad, SnesPadOnNes, SuperScopePause, SuperScopeTurbo, VsCoin, VsService,
};
use Key::*;
use N64Button as NB;
use PadButton::{A, B, Down, L, Left, R, Right, Select, Start, Up, X, Y};
use Player::{One, Two};
use PowerPadButton as PP;
const NES: SystemType = SystemType::Nes;
const GB: SystemType = SystemType::GameBoy;
const GBA: SystemType = SystemType::Gba;
const SNES: SystemType = SystemType::Snes;
const N64: SystemType = SystemType::N64;

const fn row(console: SystemType, key: Key, input: Input, shells: Shells) -> KeyBinding {
    KeyBinding {
        console,
        key,
        input,
        shells,
    }
}

const fn both(console: SystemType, key: Key, input: Input) -> KeyBinding {
    row(console, key, input, Shells::Both)
}

const fn desktop(console: SystemType, key: Key, input: Input) -> KeyBinding {
    row(console, key, input, Shells::DesktopOnly)
}

const fn web(console: SystemType, key: Key, input: Input) -> KeyBinding {
    row(console, key, input, Shells::WebOnly)
}

/// The rows `shell` applies when `key` is pressed or released on `console`, in the order
/// it tries them.
pub fn bindings_for(
    shell: Shell,
    console: SystemType,
    key: Key,
) -> impl Iterator<Item = &'static KeyBinding> {
    KEY_BINDINGS
        .iter()
        .filter(move |b| b.console == console && b.key == key && b.shells.include(shell))
}

/// Every row `shell` honours, in table order.
pub fn bindings_of(shell: Shell) -> impl Iterator<Item = &'static KeyBinding> {
    KEY_BINDINGS.iter().filter(move |b| b.shells.include(shell))
}

impl Key {
    /// The key as the help names it on its own: the letter or digit it types ("W", "4"),
    /// or an arrow's direction. A full set of the four arrows reads "Arrow keys" instead.
    fn label(self) -> String {
        match self {
            Key::ArrowUp => "Up".to_string(),
            Key::ArrowDown => "Down".to_string(),
            Key::ArrowLeft => "Left".to_string(),
            Key::ArrowRight => "Right".to_string(),
            key => key.web_key().to_uppercase(),
        }
    }
}

impl PadButton {
    /// The button's name in the help text.
    const fn label(self) -> &'static str {
        match self {
            PadButton::A => "A",
            PadButton::B => "B",
            PadButton::Select => "Select",
            PadButton::Start => "Start",
            PadButton::Up => "Up",
            PadButton::Down => "Down",
            PadButton::Left => "Left",
            PadButton::Right => "Right",
            PadButton::L => "L",
            PadButton::R => "R",
            PadButton::X => "X",
            PadButton::Y => "Y",
        }
    }
}

/// The joypad keys of `player` on `console` that `shell` honours, as (key, button), in
/// table order.
fn pad_keys(
    shell: Shell,
    console: SystemType,
    player: Player,
) -> impl Iterator<Item = (Key, PadButton)> {
    bindings_of(shell).filter_map(move |b| match b.input {
        Input::Pad(p, button) if b.console == console && p == player => Some((b.key, button)),
        _ => None,
    })
}

/// The players `shell` binds joypad keys for on `console`, in order.
pub fn pad_players(shell: Shell, console: SystemType) -> Vec<Player> {
    [Player::One, Player::Two]
        .into_iter()
        .filter(|&player| pad_keys(shell, console, player).next().is_some())
        .collect()
}

/// One line per joypad control of `player` on `console`, as `shell` shows it to players:
/// a line per set of D-pad keys first, naming up, left, down and right (`W/A/S/D: D-Pad`;
/// the four arrows read `Arrow keys: D-Pad`), then `<keys>: <button>` for every other
/// button in the shell's order. Each shell keeps the order its help has always had.
pub fn pad_key_lines(shell: Shell, console: SystemType, player: Player) -> Vec<String> {
    let keys_of = |button: PadButton| -> Vec<Key> {
        pad_keys(shell, console, player)
            .filter(|&(_, b)| b == button)
            .map(|(key, _)| key)
            .collect()
    };
    let directions = [Up, Left, Down, Right].map(keys_of);
    let sets = directions.iter().map(Vec::len).min().unwrap_or(0);
    let mut lines: Vec<String> = (0..sets)
        .map(|set| {
            let keys = directions.each_ref().map(|keys| keys[set]);
            let names = if keys
                == [
                    Key::ArrowUp,
                    Key::ArrowLeft,
                    Key::ArrowDown,
                    Key::ArrowRight,
                ] {
                "Arrow keys".to_string()
            } else {
                keys.map(Key::label).join("/")
            };
            format!("{names}: D-Pad")
        })
        .collect();
    let order = match shell {
        Shell::Web => [B, A, X, Y, L, R, Select, Start],
        Shell::Desktop => [L, R, B, A, Y, X, Select, Start],
    };
    for button in order {
        let keys = keys_of(button);
        if !keys.is_empty() {
            let names: Vec<String> = keys.into_iter().map(Key::label).collect();
            lines.push(format!("{}: {}", names.join("/"), button.label()));
        }
    }
    lines
}

/// The Nintendo 64 controller's lines as `shell` shows them to players: `<keys>: <name>` per
/// control, in the order the help lists them (Analog stick, D-pad, A, B, C buttons, Z, L, R,
/// Start). Keys that make up one control read up, left, down, right; the D-pad's are arrows.
pub fn n64_key_lines(shell: Shell) -> Vec<String> {
    let keys_of = |buttons: &[N64Button]| -> Vec<String> {
        buttons
            .iter()
            .flat_map(|&button| {
                bindings_of(shell).filter_map(move |b| match b.input {
                    Input::N64Pad(pressed) if b.console == SystemType::N64 && pressed == button => {
                        Some(match b.key {
                            Key::ArrowUp => "↑".to_string(),
                            Key::ArrowDown => "↓".to_string(),
                            Key::ArrowLeft => "←".to_string(),
                            Key::ArrowRight => "→".to_string(),
                            key => key.label(),
                        })
                    }
                    _ => None,
                })
            })
            .collect()
    };
    use N64Button::*;
    [
        (
            "Analog stick",
            vec![StickUp, StickLeft, StickDown, StickRight],
        ),
        ("D-pad", vec![DUp, DLeft, DDown, DRight]),
        ("A", vec![N64Button::A]),
        ("B", vec![N64Button::B]),
        ("C buttons", vec![CUp, CLeft, CDown, CRight]),
        ("Z", vec![Z]),
        ("L", vec![N64Button::L]),
        ("R", vec![N64Button::R]),
        ("Start", vec![N64Button::Start]),
    ]
    .into_iter()
    .filter_map(|(name, buttons)| {
        let keys = keys_of(&buttons);
        (!keys.is_empty()).then(|| format!("{}: {name}", keys.join("/")))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe(b: &KeyBinding) -> String {
        format!("{:?} {:?} {:?}", b.console, b.key, b.input)
    }

    fn one_shell_rows(shells: Shells) -> Vec<String> {
        KEY_BINDINGS
            .iter()
            .filter(|b| b.shells == shells)
            .map(describe)
            .collect()
    }

    /// The parity test: every binding one shell has and the other lacks. Each line is a
    /// difference that existed when the table was made (nr-tlf) or that somebody declared
    /// since; adding a one-shell row means adding its line here on purpose. Whether to
    /// close any of them is a player-visible decision for the navigator.
    #[test]
    fn one_shell_bindings_are_exactly_the_declared_differences() {
        let desktop_only = [
            // The NES Power Pad has no keys on the web.
            "Nes Digit1 PowerPad(One, One)",
            "Nes Digit2 PowerPad(One, Two)",
            "Nes Digit3 PowerPad(One, Three)",
            "Nes KeyQ PowerPad(One, Four)",
            "Nes KeyW PowerPad(One, Five)",
            "Nes KeyE PowerPad(One, Six)",
            "Nes KeyA PowerPad(One, Seven)",
            "Nes KeyS PowerPad(One, Eight)",
            "Nes KeyD PowerPad(One, Nine)",
            "Nes KeyZ PowerPad(One, Ten)",
            "Nes KeyX PowerPad(One, Eleven)",
            "Nes KeyC PowerPad(One, Twelve)",
            // An SNES pad on the NES port has its own keys per shell (nr-n8gn kept them).
            "Nes KeyT SnesPadOnNes(One, Y)",
            "Nes KeyR SnesPadOnNes(One, X)",
            "Nes KeyF SnesPadOnNes(One, B)",
            "Nes KeyG SnesPadOnNes(One, A)",
            "Nes Digit7 PowerPad(Two, One)",
            "Nes Digit8 PowerPad(Two, Two)",
            "Nes Digit9 PowerPad(Two, Three)",
            "Nes KeyU PowerPad(Two, Four)",
            "Nes KeyI PowerPad(Two, Five)",
            "Nes KeyO PowerPad(Two, Six)",
            "Nes KeyJ PowerPad(Two, Seven)",
            "Nes KeyK PowerPad(Two, Eight)",
            "Nes KeyL PowerPad(Two, Nine)",
            "Nes KeyM PowerPad(Two, Ten)",
            "Nes Comma PowerPad(Two, Eleven)",
            "Nes Period PowerPad(Two, Twelve)",
            // The Vs. System service button is bound on the desktop only.
            "Nes Minus VsService",
            "GameBoy ArrowUp Pad(One, Up)",
            "GameBoy ArrowDown Pad(One, Down)",
            "GameBoy ArrowLeft Pad(One, Left)",
            "GameBoy ArrowRight Pad(One, Right)",
            "Gba ArrowUp Pad(One, Up)",
            "Gba ArrowDown Pad(One, Down)",
            "Gba ArrowLeft Pad(One, Left)",
            "Gba ArrowRight Pad(One, Right)",
            "Snes ArrowUp Pad(One, Up)",
            "Snes ArrowDown Pad(One, Down)",
            "Snes ArrowLeft Pad(One, Left)",
            "Snes ArrowRight Pad(One, Right)",
        ];
        let web_only = [
            "Nes KeyT SnesPadOnNes(One, A)",
            "Nes KeyR SnesPadOnNes(One, B)",
            "Nes KeyY SnesPadOnNes(One, X)",
            "Nes KeyG SnesPadOnNes(One, Y)",
            // The SNES console has a keyboard player 2 on the web only.
            "Snes KeyI Pad(Two, Up)",
            "Snes KeyK Pad(Two, Down)",
            "Snes KeyJ Pad(Two, Left)",
            "Snes KeyL Pad(Two, Right)",
            "Snes KeyP Pad(Two, B)",
            "Snes KeyO Pad(Two, A)",
            "Snes Digit9 Pad(Two, Select)",
            "Snes Digit0 Pad(Two, Start)",
        ];
        assert_eq!(one_shell_rows(Shells::DesktopOnly), desktop_only);
        assert_eq!(one_shell_rows(Shells::WebOnly), web_only);
    }

    /// Every binding both shells share, pinned like the differences, so a shared row
    /// that changes meaning (or moves to one shell) turns this red.
    #[test]
    fn both_shells_share_exactly_these_bindings() {
        let shared = [
            "Nes KeyQ SnesPadOnNes(One, L)",
            "Nes KeyW SnesPadOnNes(One, Up)",
            "Nes KeyW Pad(One, Up)",
            "Nes KeyE SnesPadOnNes(One, R)",
            "Nes KeyA SnesPadOnNes(One, Left)",
            "Nes KeyA Pad(One, Left)",
            "Nes KeyS SnesPadOnNes(One, Down)",
            "Nes KeyS Pad(One, Down)",
            "Nes KeyD SnesPadOnNes(One, Right)",
            "Nes KeyD Pad(One, Right)",
            "Nes KeyT Pad(One, A)",
            "Nes KeyR Pad(One, B)",
            "Nes Digit4 SnesPadOnNes(One, Select)",
            "Nes Digit4 Pad(One, Select)",
            "Nes Digit5 SnesPadOnNes(One, Start)",
            "Nes Digit5 Pad(One, Start)",
            "Nes Digit9 Pad(Two, Select)",
            "Nes Digit0 Pad(Two, Start)",
            "Nes KeyI Pad(Two, Up)",
            "Nes KeyO Pad(Two, B)",
            "Nes KeyJ Pad(Two, Left)",
            "Nes KeyK Pad(Two, Down)",
            "Nes KeyL Pad(Two, Right)",
            "Nes KeyP Pad(Two, A)",
            "Nes Digit6 VsCoin",
            "GameBoy KeyT Pad(One, A)",
            "GameBoy KeyR Pad(One, B)",
            "GameBoy Digit4 Pad(One, Select)",
            "GameBoy Digit5 Pad(One, Start)",
            "GameBoy KeyW Pad(One, Up)",
            "GameBoy KeyS Pad(One, Down)",
            "GameBoy KeyA Pad(One, Left)",
            "GameBoy KeyD Pad(One, Right)",
            "Gba KeyT Pad(One, A)",
            "Gba KeyR Pad(One, B)",
            "Gba KeyQ Pad(One, L)",
            "Gba KeyE Pad(One, R)",
            "Gba Digit4 Pad(One, Select)",
            "Gba Digit5 Pad(One, Start)",
            "Gba KeyW Pad(One, Up)",
            "Gba KeyS Pad(One, Down)",
            "Gba KeyA Pad(One, Left)",
            "Gba KeyD Pad(One, Right)",
            "Snes KeyT Pad(One, A)",
            "Snes KeyR Pad(One, B)",
            "Snes KeyY Pad(One, X)",
            "Snes KeyG Pad(One, Y)",
            "Snes KeyQ Pad(One, L)",
            "Snes KeyE Pad(One, R)",
            "Snes Digit4 SuperScopeTurbo",
            "Snes Digit4 Pad(One, Select)",
            "Snes Digit5 SuperScopePause",
            "Snes Digit5 Pad(One, Start)",
            "Snes KeyW Pad(One, Up)",
            "Snes KeyS Pad(One, Down)",
            "Snes KeyA Pad(One, Left)",
            "Snes KeyD Pad(One, Right)",
            "N64 KeyW N64Pad(StickUp)",
            "N64 KeyS N64Pad(StickDown)",
            "N64 KeyA N64Pad(StickLeft)",
            "N64 KeyD N64Pad(StickRight)",
            "N64 ArrowUp N64Pad(DUp)",
            "N64 ArrowDown N64Pad(DDown)",
            "N64 ArrowLeft N64Pad(DLeft)",
            "N64 ArrowRight N64Pad(DRight)",
            "N64 KeyT N64Pad(A)",
            "N64 KeyR N64Pad(B)",
            "N64 KeyI N64Pad(CUp)",
            "N64 KeyJ N64Pad(CLeft)",
            "N64 KeyK N64Pad(CDown)",
            "N64 KeyL N64Pad(CRight)",
            "N64 KeyQ N64Pad(Z)",
            "N64 Digit1 N64Pad(L)",
            "N64 KeyE N64Pad(R)",
            "N64 Digit5 N64Pad(Start)",
        ];
        assert_eq!(one_shell_rows(Shells::Both), shared);
    }

    /// A shell stops at the first row the device accepts, and a joypad, the Vs. coin and the
    /// Vs. service button always accept, so a row after one of those would never be
    /// reached; nor is the same row declared twice.
    #[test]
    fn every_row_a_shell_honours_is_reachable() {
        for shell in [Shell::Desktop, Shell::Web] {
            for b in bindings_of(shell) {
                let rows: Vec<_> = bindings_for(shell, b.console, b.key).collect();
                let always = |r: &&&KeyBinding| {
                    matches!(r.input, Input::Pad(..) | Input::VsCoin | Input::VsService)
                };
                if let Some(at) = rows.iter().position(|r| always(&r)) {
                    assert_eq!(
                        at,
                        rows.len() - 1,
                        "{shell:?}: a row of {:?} {:?} follows one that always accepts",
                        b.console,
                        b.key
                    );
                }
                let same = rows.iter().filter(|r| r.input == b.input).count();
                assert_eq!(same, 1, "{shell:?} {} is declared twice", describe(b));
            }
        }
    }

    /// The pad's own layout, B left of A (nr-n8gn): R/T for player 1 on the NES, GB and
    /// GBA, O/P for NES player 2, Q/E for the GBA shoulders, the same on both shells.
    #[test]
    fn nes_gb_gba_pads_put_b_left_and_a_right_on_both_shells() {
        let pad = |shell, console, key| {
            bindings_for(shell, console, key)
                .filter_map(|b| match b.input {
                    Input::Pad(player, button) => Some((player, button)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for shell in [Shell::Desktop, Shell::Web] {
            for console in [NES, GB, GBA] {
                assert_eq!(
                    pad(shell, console, KeyR),
                    [(One, B)],
                    "{shell:?} {console:?} R"
                );
                assert_eq!(
                    pad(shell, console, KeyT),
                    [(One, A)],
                    "{shell:?} {console:?} T"
                );
            }
            assert_eq!(pad(shell, NES, KeyO), [(Two, B)], "{shell:?} NES O");
            assert_eq!(pad(shell, NES, KeyP), [(Two, A)], "{shell:?} NES P");
            assert_eq!(pad(shell, GBA, KeyQ), [(One, L)], "{shell:?} GBA Q");
            assert_eq!(pad(shell, GBA, KeyE), [(One, R)], "{shell:?} GBA E");
            for key in [KeyF, KeyG, KeyV, KeyB] {
                assert_eq!(
                    bindings_for(shell, GBA, key).count(),
                    0,
                    "{shell:?} GBA {key:?}"
                );
            }
        }
    }

    #[test]
    fn pad_button_ids_are_each_consoles_button_ids() {
        use crate::nes::input::{Button, button_from_id as nes_button};
        use crate::snes::input::{SnesButton, button_from_id as snes_button};
        assert_eq!(nes_button(PadButton::A.id()), Some(Button::A));
        assert_eq!(nes_button(PadButton::B.id()), Some(Button::B));
        assert_eq!(nes_button(PadButton::Select.id()), Some(Button::Select));
        assert_eq!(nes_button(PadButton::Right.id()), Some(Button::Right));
        assert_eq!(snes_button(PadButton::L.id()), Some(SnesButton::L));
        assert_eq!(snes_button(PadButton::R.id()), Some(SnesButton::R));
        assert_eq!(snes_button(PadButton::X.id()), Some(SnesButton::X));
        assert_eq!(snes_button(PadButton::Y.id()), Some(SnesButton::Y));
    }

    fn lines(shell: Shell, console: SystemType, player: Player) -> String {
        pad_key_lines(shell, console, player).join("\n")
    }

    /// What each shell shows a player, rendered from the rows above: a binding change is
    /// one edit to the table and one expected text here.
    #[test]
    fn pad_key_lines_render_every_console_as_each_shell_shows_it() {
        use Shell::{Desktop, Web};
        let pad = "W/A/S/D: D-Pad\nR: B\nT: A\n4: Select\n5: Start";
        let pad_2 = "I/J/K/L: D-Pad\nO: B\nP: A\n9: Select\n0: Start";
        assert_eq!(lines(Web, NES, One), pad);
        assert_eq!(lines(Web, NES, Two), pad_2);
        assert_eq!(lines(Web, GB, One), pad);
        assert_eq!(
            lines(Web, GBA, One),
            "W/A/S/D: D-Pad\nR: B\nT: A\nQ: L\nE: R\n4: Select\n5: Start"
        );
        assert_eq!(
            lines(Web, SNES, One),
            "W/A/S/D: D-Pad\nR: B\nT: A\nY: X\nG: Y\nQ: L\nE: R\n4: Select\n5: Start"
        );
        assert_eq!(
            lines(Web, SNES, Two),
            "I/J/K/L: D-Pad\nP: B\nO: A\n9: Select\n0: Start"
        );
        assert_eq!(lines(Desktop, NES, One), pad);
        assert_eq!(lines(Desktop, NES, Two), pad_2);
        assert_eq!(
            lines(Desktop, GB, One),
            "W/A/S/D: D-Pad\nArrow keys: D-Pad\nR: B\nT: A\n4: Select\n5: Start"
        );
        assert_eq!(
            lines(Desktop, GBA, One),
            "W/A/S/D: D-Pad\nArrow keys: D-Pad\nQ: L\nE: R\nR: B\nT: A\n4: Select\n5: Start"
        );
        assert_eq!(
            lines(Desktop, SNES, One),
            "W/A/S/D: D-Pad\nArrow keys: D-Pad\nQ: L\nE: R\nR: B\nT: A\nG: Y\nY: X\n4: Select\n5: Start"
        );
    }

    /// The Nintendo 64's keys are the desktop's (nr-yjxh.3), on both shells, and the help
    /// names them in the agreed words.
    #[test]
    fn n64_keys_are_the_desktop_keys_on_both_shells() {
        let expected = "W/A/S/D: Analog stick\n↑/←/↓/→: D-pad\nT: A\nR: B\nI/J/K/L: C buttons\nQ: Z\n1: L\nE: R\n5: Start";
        for shell in [Shell::Desktop, Shell::Web] {
            assert_eq!(n64_key_lines(shell).join("\n"), expected, "{shell:?}");
        }
        assert_eq!(
            bindings_of(Shell::Web).filter(|b| b.console == N64).count(),
            18
        );
    }

    #[test]
    fn pad_players_are_the_players_a_shell_binds_joypad_keys_for() {
        assert_eq!(pad_players(Shell::Web, NES), [One, Two]);
        assert_eq!(pad_players(Shell::Desktop, NES), [One, Two]);
        assert_eq!(pad_players(Shell::Web, GB), [One]);
        assert_eq!(pad_players(Shell::Web, GBA), [One]);
        assert_eq!(pad_players(Shell::Web, SNES), [One, Two]);
        assert_eq!(pad_players(Shell::Desktop, SNES), [One]);
    }

    /// Every joypad key a shell honours is named in its help, once: the D-pad lines take keys
    /// four at a time, so a direction key outside a full set would be left out unseen.
    #[test]
    fn every_joypad_key_a_shell_honours_is_named_in_its_lines() {
        for shell in [Shell::Desktop, Shell::Web] {
            for console in [NES, GB, GBA, SNES] {
                for player in [One, Two] {
                    let bound = pad_keys(shell, console, player).count();
                    let named: usize = pad_key_lines(shell, console, player)
                        .iter()
                        .map(|line| match line.split_once(": ") {
                            Some(("Arrow keys", _)) => 4,
                            Some((keys, _)) => keys.split('/').count(),
                            None => panic!("{shell:?} {console:?} {player:?}: `{line}`"),
                        })
                        .sum();
                    assert_eq!(named, bound, "{shell:?} {console:?} {player:?}");
                }
            }
        }
    }

    #[test]
    fn a_player_without_joypad_keys_is_shown_no_lines() {
        assert!(pad_key_lines(Shell::Desktop, SNES, Two).is_empty());
    }

    #[test]
    fn web_keys_are_the_characters_a_us_layout_types() {
        assert_eq!(Key::KeyW.web_key(), "w");
        assert_eq!(Key::Digit6.web_key(), "6");
        assert_eq!(Key::Minus.web_key(), "-");
        assert_eq!(Key::Comma.web_key(), ",");
        assert_eq!(Key::ArrowUp.web_key(), "arrowup");
    }
}
