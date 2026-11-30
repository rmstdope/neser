# Game Boy Advance support in NESER

This file covers Game Boy Advance-specific usage. For installation, generic build/run commands, configuration file locations, and development setup, see [README.md](README.md).

## Supported hardware models

NESER exposes these GBA hardware model settings:

- `agb`
- `sp`
- `micro`

Example:

```bash
neser --gba-hardware sp path/to/game.gba
```

Or in `neser.conf`:

```text
gba-hardware=sp
```

## Running GBA ROMs

```bash
neser path/to/game.gba
cargo run --release --bin neser -- path/to/game.gba
```

Use `neser --help` for the complete current CLI reference.

## BIOS behavior

NESER includes a built-in open-source GBA BIOS, so an external BIOS file is not required.

BIOS selection order:

1. `--gba-bios-path <path>` / `gba-bios-path=<path>` if configured
2. `~/.neser/gba_bios.bin` if it exists
3. Built-in BIOS fallback

The external BIOS must be exactly 16 KiB. Use the special value `embedded` to force the built-in BIOS:

```bash
neser --gba-bios-path embedded path/to/game.gba
```

Skip only the visual/audio BIOS intro while preserving hardware initialization:

```bash
neser --skip-bios-intro path/to/game.gba
```

## Input

Default keyboard mapping:

| GBA button | Keyboard |
| --- | --- |
| D-pad | `W`/`A`/`S`/`D` or arrow keys |
| A | `T` |
| B | `R` |
| L | `Q` |
| R | `E` |
| Select | `4` |
| Start | `5` |

The native frontend also supports gamepads through `gilrs`.

## Video and color

GBA shader presets are selected with `--gba-filter` or `gba-filter`:

```bash
neser --gba-filter agb001 path/to/game.gba
```

Documented presets include:

- `none`
- `agb001`
- `nso-gba-color`
- `sp101-color`
- `gba-lcd-grid`

F4 cycles them in that order. In the web frontend, F4 and the Filter button cycle the same looks
for GBA games as None, AGB-001, Switch Online, GBA SP and LCD Grid; a GBA game starts on None.

GBA LCD color correction can be enabled with:

```bash
neser --gba-color-correction path/to/game.gba
```

Or in `neser.conf`:

```text
gba-color-correction=true
```

It applies to everything the Game Boy Advance shows. F8 switches it while a Game Boy
Advance game is running (desktop and web). In the web frontend, the "Colors"
button in the top bar switches it too.

## Debugger

On the desktop, F5 opens the CPU debugger ("GBA CPU/PPU Data") and pauses the game; F5 again, or
Continue, closes it and the game runs on. F10 steps over (past `BL` and `SWI`) and F11 steps into.
It shows the ARM/Thumb disassembly and trace (each line tagged `A` or `T`), the registers with every
mode's banked copies, sized memory watches and any address of the memory map. PC, Cycle, Write and
Frame breakpoints and the watches are saved beside the game in `<game>.debug` when the app closes,
and come back the next time it is opened. `neser --debugger path/to/game.gba` starts paused in it.

Its PPU Viewer button opens the "GBA PPU Viewer" beside it, shown while the debugger is open and
refreshed at every step or stop. Tiles shows all of video memory (background blocks 0–3 and sprite
blocks 4–5) in 16 or 256 colours with a palette of your choice; Backgrounds shows one layer's whole
map, or BG2's bitmap frame in modes 3–5, with a yellow outline round the part on screen (tilted for
a rotated or scaled layer); Sprites shows all 128 sprites, and the details of the one you click;
Palettes shows the 512 colours. Hover a tile or a colour to read it out. The choices are kept until
the app closes.

In the browser, F5 (or the bug button, once the settings switch shows it) opens the same debugger
docked beside the picture, laid out as the NES panel: Continue, Step over and Step into, the run-to
buttons, a folding Breakpoints row, the disassembly and CPU Trace, then Registers, Memory and
Memory Watch. A breakpoint stop opens the panel with "Paused at breakpoint: …" at its top. The
breakpoints and watches are kept for each game in this browser. Its PPU Viewer button lays the same
"GBA PPU Viewer" over the code and registers, with the desktop's four tabs scaled to the panel's
width; the button stays lit while it is open, and the two button rows above it keep working, so
every step or stop refreshes it. Tapping a tile or a colour reads it out as hovering does. The
viewer, its tab and every choice in it come back when the panel opens again or another GBA game is
loaded, until the page reloads; nothing is kept in the browser.

## Diagnostics

GBA trace channels are available for emulator diagnostics:

```bash
neser --gba-trace-cpu path/to/game.gba
neser --gba-trace-bus path/to/game.gba
neser --gba-trace-dma path/to/game.gba
neser --gba-trace-swi path/to/game.gba
neser --gba-trace-mgba-log path/to/game.gba
```

## Automated GBA tests

GBA automated tests live under:

- `src/gba/integration_tests/`
- `roms/gba/automated_tests/`

The repository includes the jsmolka `gba-tests` suite as a submodule at:

```text
roms/gba/automated_tests/gba-tests
```

Run the ARM/Thumb/Memory suite tests with:

```bash
cargo test --no-default-features --lib gba::integration_tests::gba_suite_tests::
```

These execute:

- `roms/gba/automated_tests/gba-tests/arm/arm.gba`
- `roms/gba/automated_tests/gba-tests/thumb/thumb.gba`
- `roms/gba/automated_tests/gba-tests/memory/memory.gba`

For source-level architecture details, see [architecture.md](architecture.md).
