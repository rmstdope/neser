# Nintendo 64 support in NESER

This file covers Nintendo 64-specific usage. For installation, generic build/run commands, configuration file locations, and development setup, see [README.md](README.md). It is also the one place that says what the Nintendo 64 does today; the other documents link here.

The Nintendo 64 is emulated low-level on the native desktop frontend: the VR4300 processor, the RSP running each game's own microcode, the RDP, and the video, audio and serial interfaces. NESER boots a game without a PIF (boot) file. The web frontend opens Nintendo 64 games (`.z64`, `.v64`, `.n64`) and shows their picture and plays their sound (the sound keeps the game's pitch, in short pieces with quiet gaps while the game runs behind); it is played with the keyboard and a gamepad as on the desktop; save states work and the game's own save is kept in the browser, and the page says the support is experimental and games may slow down in places.

## Running Nintendo 64 games

Open a `.z64`, `.n64` or `.v64` file as for every other console, from the command line or by picking its card (marked **N64**) in the game browser:

```bash
neser path/to/game.z64
cargo run --release --bin neser -- path/to/game.z64
```

If a game cannot start, the game browser shows **\<game\> can't start.** and the reason; from the command line the same two lines are printed.

The debugger (`F5`) and palettes (`F8`) are not available for the N64 yet: their keys show a short notice in the game window. A game that saves to its cartridge keeps that save as `<rom name>.sav` beside the ROM, written when NESER quits and read when the game opens: a 4 or 16 Kbit EEPROM declared in a libdragon header, a 256 Kbit SRAM, declared there or known by the game's id (Ocarina of Time, F-Zero X, Super Smash Bros. and the other commercial SRAM games), or a 1 Mbit Flash, declared there or known by the game's id (Majora's Mask, Paper Mario, Pokémon Snap and the other commercial Flash games). The larger SRAMs are not emulated yet. Save states (`F6` saves, `F7` loads, kept as `<rom name>.state` beside the ROM) and every other common hotkey (pause, reset, fullscreen, FPS, volume, shader, quit) work as on every other console.

## The homebrew game

The Nintendo 64 game NESER is built to play is [N64brew Game Jam 2024](https://github.com/n64brew/N64brew-GameJam2024) (release 1.2.1, MIT, built with libdragon). Its ROM is not in the repository (11.9 MB, minigame assets under mixed licences); fetch it, with its hash checked, into `roms/n64/homebrew/`:

```bash
./scripts/fetch_n64_homebrew.sh
neser roms/n64/homebrew/gamejam2024.z64
```

The game's program is compressed by libdragon's `n64elfcompress` (lz4, aPLib or Shrinkler); the simulated boot decompresses it as libdragon's IPL3 does, by running the decompression function the ROM carries. The game saves to a 4 Kbit EEPROM, which NESER provides and keeps (a reset keeps it; see above for where). A release-only test plays a "For glory!" round, which the game marks in its EEPROM, and boots again with that save: the game asks whether to restore it (`cargo test --release --lib the_game_jams_eeprom_save`). Tests that need the ROM skip when it is absent.

The game plays: its first minigame, 64Beats, has picture, sound and controls (the others have not been tried). It may slow down in places. From the title to a minigame, with the default keys:

1. `5` (Start) on "Press START".
2. `T` (A) on "For fun!".
3. `5` to join, then hold `T` until the AI difficulty appears; `T` picks it.
4. On "Game Setup", hold `5` until the list of minigames appears.
5. `T` starts the highlighted minigame. The first, 64Beats, is played with the C-buttons (`I`/`J`/`K`/`L`).

A test walks the same way and plays 64Beats. It runs only in a release build and skips without the ROM: `cargo test --release --lib the_game_jam_plays_a_minigame`.

## N64 input

Default keyboard and gamepad mapping, the same on the desktop and in the browser (where the Keys and controls panel, `H`, draws it):

| N64 button | Keyboard | Gamepad |
| --- | --- | --- |
| Analog stick | `W`/`A`/`S`/`D` | Left stick |
| D-pad | Arrow keys | D-pad |
| A | `T` | Bottom face button |
| B | `R` | Left face button |
| C-up / C-left / C-down / C-right | `I`/`J`/`K`/`L` | Right stick |
| Z | `Q` | Left trigger |
| L | `1` | Left bumper |
| R | `E` | Right bumper |
| Start | `5` | Start |

On the keyboard the stick always moves all the way; a gamepad's left stick moves it by any amount.
Top and right face buttons and the right trigger do nothing.

## Headless runs

`n64_run` runs an image with no window and prints what the game wrote through ISViewer:

```bash
cargo run --release --bin n64_run -- path/to/game.z64 --screenshot frame.png
```

`--steps N` sets how many CPU cycles to run (the run reports the console time that is), and `--press BUTTONS@FROM-TO` holds the controller between two steps, for example `--press START@6000000000-6050000000` (buttons joined by `+`: `A`, `B`, `Z`, `START`, `L`, `R`, `UP`, `DOWN`, `LEFT`, `RIGHT`, `C-UP`, `C-DOWN`, `C-LEFT`, `C-RIGHT`, and the stick as `X=-128..127`, `Y=-128..127`). The controller is changed every 1024 steps. `--every N` also writes the picture every N steps, beside `--screenshot frame.png` as `frame-<step>.png`.
