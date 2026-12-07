# Nintendo 64 support in NESER

This file covers Nintendo 64-specific usage. For installation, generic build/run commands, configuration file locations, and development setup, see [README.md](README.md).

The Nintendo 64 is emulated low-level on the native desktop frontend: the VR4300 processor, the RSP running each game's own microcode, the RDP, and the video, audio and serial interfaces. NESER boots a game without a PIF (boot) file. The web frontend does not play the Nintendo 64 yet.

## Running Nintendo 64 games

Open a `.z64`, `.n64` or `.v64` file as for every other console, from the command line or by picking its card (marked **N64**) in the game browser:

```bash
neser path/to/game.z64
cargo run --release --bin neser -- path/to/game.z64
```

If a game cannot start, the game browser shows **\<game\> can't start.** and the reason; from the command line the same two lines are printed.

Save states (`F6`/`F7`), the debugger (`F5`) and palettes (`F8`) are not available for the N64 yet: their keys show a short notice in the game window. Every other common hotkey (pause, reset, fullscreen, FPS, volume, shader, quit) works as on every other console.

## N64 input

Default keyboard and gamepad mapping (native frontend):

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
