# NESER

NESER is a Nintendo emulation systems engine written in Rust. It provides native desktop and browser frontends for multiple emulated systems, with shared platform code for audio, video, input, save states, configuration, ROM browsing, and debugging.

Supported emulation targets:

- Nintendo Entertainment System / Famicom / related variants
- Game Boy and Game Boy Color
- Game Boy Advance
- Super Nintendo Entertainment System (SNES)
- Nintendo 64

For emulator-specific options and notes, see:

- [NES-specific documentation](README-NES.md)
- [Game Boy-specific documentation](README-GB.md)
- [Game Boy Advance-specific documentation](README-GBA.md)
- [SNES-specific documentation](README-SNES.md)
- [Nintendo 64-specific documentation](README-N64.md)

## Installation

### Pre-built releases

Download the latest archive for your platform from [GitHub Releases](https://github.com/rmstdope/neser/releases).
Each release's notes are also in `docs/releases/`. Releases are cut with the `release` skill
(`.claude/skills/release/SKILL.md`): it computes the next version (maintenance, minor or major),
drafts the notes from what merged since the previous tag, lands them through a pull request once
approved, and pushes the tag that runs the release workflow.

Release archives contain a top-level `neser/` directory. Extract the archive, enter that directory, and run the included binary:

```bash
cd neser
./neser --version
./neser
```

On Windows, run `neser.exe --version` and `neser.exe` from the extracted `neser\` directory.

Release packages include the native emulator binary, runtime assets, shader presets required by configured presets, `neser.conf.example`, `README.md`, the system-specific README files, and `LICENSE`.

### Install from crates.io

```bash
cargo install neser
```

No SDL2 setup is required. The native frontend uses Rust crates for windowing, audio, and gamepad input. Linux source builds may still require system development packages for backend libraries used by those crates, such as ALSA and Wayland/X11.

## Building from source

### Hosted browser frontend

The browser frontend is also packaged for `https://neser.rmstdope.eu`.
Successful main CI builds publish an immutable `ghcr.io/rmstdope/neser-web` image
for the opt-in VPS poller managed in `rmstdope-infra`. The hosted image contains
the emulator only: players load their own ROMs and firmware. Browser saves are
local to that site's origin, not shared with other NESER sites.
See [container deployment](deploy/README.md) for the build and release contract.
The existing SFTP deployment and native releases are unchanged.

Prerequisites:

- Rust via [rustup](https://rustup.rs); the exact toolchain is pinned in `rust-toolchain.toml`
  and rustup installs it, with clippy, rustfmt and the wasm target, on the first `cargo` run
- Platform build tools needed by Rust native dependencies
- Node.js 22.13+ and [pnpm](https://pnpm.io) for the web frontend (`corepack enable` installs the
  pnpm version `package.json` pins); run `pnpm install` once

Native desktop build:

```bash
cargo build --release --bin neser
```

Released binaries are profile-guided (PGO), and so is the build to use for Nintendo 64 games: a
plain release build runs them well below full speed. `python3 scripts/build_pgo.py` builds `neser`
and `n64_run` that way into `target/<host triple>/release/`. It needs `llvm-profdata`
(`rustup component add llvm-tools`) and trains on test ROMs from `roms/`, plus the N64 homebrew
game if `scripts/fetch_n64_homebrew.sh` has fetched it.

Native desktop run from source:

```bash
cargo run --release --bin neser -- [OPTIONS] [ROM]
```

Examples:

```bash
cargo run --release --bin neser --
cargo run --release --bin neser -- path/to/game.nes
cargo run --release --bin neser -- path/to/game.gb
cargo run --release --bin neser -- path/to/game.gba
cargo run --release --bin neser -- path/to/game.sfc
```

The repository contains multiple binaries, so include `--bin neser` when using `cargo run`.

## Running NESER

NESER can be launched with or without a ROM path:

```bash
neser
neser path/to/rom
```

When launched without a ROM path, NESER opens the ROM browser. When launched with a ROM path, it loads that ROM directly.

The ROM browser's game titles and descriptions come from a database built into NESER, so there is nothing to set up. Cover art is downloaded and cached in `~/.neser/image_cache/` as games are found. To use your own database, set `metadata_db_path`.

Use the built-in help for the complete current CLI reference:

```bash
neser --help
```

Common examples:

```bash
neser --fullscreen path/to/rom
neser --no-audio path/to/rom
neser --config path/to/neser.conf path/to/rom
```

### Headless frame capture

`--headless` runs a ROM without opening a window and writes a single frame to a
PNG, then exits. It works for all four systems and is intended for scripting and
CI — comparing a capture against a reference image, for example.

```bash
neser --headless --output shot.png path/to/rom              # 60 frames (default)
neser --headless --frames 300 --output shot.png path/to/rom
```

`--output` is required, and `--frames`, `--capture-every` and `--output` are rejected
without `--headless`. The exit code is 0 on success and 1 with a message on failure, so a
script can branch on it.

To capture a series of checkpoints in one run, add `--capture-every K`: every frame that
is a multiple of K is also written next to `--output` as `<stem>_<N>.png`, with N
zero-padded to the width of `--frames`, and `--output` still receives the final frame.

```bash
neser --headless --frames 3600 --capture-every 300 --output out/shot.png path/to/rom
# writes out/shot_0300.png, out/shot_0600.png, ..., out/shot_3600.png and out/shot.png
```

Each checkpoint is byte-identical to a single-frame capture at the same `--frames`, so a
sweep against a reference emulator (see `scripts/reference_capture/README.md`) costs one
run per ROM instead of one per checkpoint. `--capture-every` must be at least 1 and at
most `--frames`. Existing files at those paths are overwritten, as `--output` is.

Captures are reproducible: the mode forces zero-initialised RAM, takes no input,
and refuses to combine with the autorun flags or `--tui`. The same ROM and frame
count produce byte-identical PNGs across runs and across builds.

NES captures use the same palette as the window: --nes-palette (or nes-palette= in the
config file) applies. Pass --nes-palette mesen to compare against Mesen2. Original Game Boy
captures likewise use --gb-palette (or gb-palette=), and grey when neither is set; on
Game Boy Color hardware they use --gbc-palette (or gbc-palette=), and auto when neither is set.

Note that a ROM may still be showing a blank screen in its first frames — the
default of 60 is enough for the test ROMs in `roms/`, but a ROM with a longer
boot or intro sequence needs a larger `--frames`.

### Nintendo 64

Open a `.z64`, `.n64` or `.v64` file as for every other console, with no PIF boot file.
[README-N64.md](README-N64.md) says what works today, on the desktop and in the browser: the game
NESER is built to play, the controls and what is not available yet.

A headless runner, `cargo run --release --bin n64_run -- game.z64 --until "Finished in"`, runs an
image with no window and prints what it wrote through ISViewer and where it stopped (`--steps N`
bounds the run, 400 million by default, enough for n64-systemtest; a run that spends it without the
`--until` text says so; `--screenshot out.png` saves the picture the video interface was showing).
`--speed SECONDS` instead runs that much console time and prints the speed against the real console,
average and slowest second.
The test ROMs under `roms/n64/` run through `cargo test --lib`.

`cargo run --release --bin n64_bench -- --mario sm64.z64` measures the N64's speed the same way
every time: two fixed scenes, 64Beats (from the game jam, fetched by
`scripts/fetch_n64_homebrew.sh`) and Mario, castle grounds (Super Mario 64 (USA), which cannot be
committed and is given with `--mario`), each natively and in a hidden Chrome (`--chrome <path>`
when it is not where it is usually installed). It prints each scene's % of real time and slowest
second in both places, then where the browser's time goes (CPU, glue, RSP, RDP, VI). The browser
half needs `pnpm install` and builds its own copy of the web build. CI's `n64-speed` job measures
64Beats natively on every pull request, twice with the change and twice with main's code on the same
runner, and comments when it got more than 5% slower than main.
`--rsp` also measures the RSP on its own: the tasks it ran in each scene are recorded while the
scene plays natively and replayed with the RSP alone, natively and in Chrome, and the report adds
*RSP alone (replayed tasks)*, each scene's time to replay them, and *Slowest vector instructions*,
the time one run of each vector instruction takes and its share of the RSP's time, both scenes
together. A replayed task that does not end exactly as it did in its scene is reported, never
timed.
To compare a change with what was there before, run `cargo run --release --bin n64_bench --
--save-build target/n64-bench/before` first: `target/n64-bench/before/n64_bench` then measures that
build, compiling nothing. `--keep <dir>` is `--rsp` that keeps the recorded tasks, and
`--replay <dir>/64beats.rsp --against target/n64-bench/before` replays them in the saved build and
the current one and prints both.
`--idle-loops` plays each scene once more, natively and untimed, and adds *Waiting in idle loops*:
per frame, on average, the instructions executed inside tight loops that only wait (a backward
jump whose passes are at most 32 instructions and store nothing), all instructions, and the share.
A short loop that only computes in registers counts too, so the share is an upper bound on the
waiting a skip could remove.

`cargo run --release --bin n64_lockstep -- <ROM>...` shows that a faster way of running the N64
behaves exactly like the reference interpreter: it runs both side by side on the same ROM and
presses, compares the whole machines every million steps, and prints either `identical` or the
first step after which they differ, the instruction that ran in it and what differs.
`--scene 64Beats` and `--mario <file>` run the benchmark's scenes; `--until TEXT`, `--steps` and
`--press` work as for `n64_run`, and `--interval` sets how many steps run between comparisons. CI
runs it on nemu64-test, Krom's tests and 64Beats whenever the N64 core changes.

Both sides of that check run one build's code, so a change to what they share (the CPU's
instructions, say) is compared with itself. To compare two builds, record the hash of the whole
machine at every checkpoint on one, and compare the other with it, given the same ROMs and
options. The hash is taken with the video, audio and transfer devices brought up to date, so a
change to when they are advanced does not by itself show as a difference. A record file whose first
line is not `n64_lockstep checkpoints 2` is refused; record it again.

```sh
cargo run --release --bin n64_lockstep -- --record /tmp/main.txt <ROM>...     # the old build
cargo run --release --bin n64_lockstep -- --against /tmp/main.txt <ROM>...    # the new build
```

ROMs are matched by file name and contents, not by path, so the two builds can be run from
different checkouts. Each ROM is reported as the same at every checkpoint, or with the first checkpoint that differs;
record both again with a smaller `--interval` to narrow it down. A build that saves the machine
differently (a new field in the save state, say) differs before the first step, as its hashes
cannot be compared.

### Timing traces against Mesen2

When an NES or SNES game drifts from Mesen2, `timing_trace` (`cargo build --release
--features native --bin timing_trace`) writes NESER's half of two traces: the clock at each
NMI entry, and every instruction between two NMI entries; on the NES also the register and
mapper reads and writes between two NMI entries (`io`) and CPU RAM at each NMI entry (`ram`). The Mesen2 scripts in
`scripts/reference_capture/` write the other half, and `python -m scripts.diff_timing_traces`
names the first divergent line. It reads no `neser.conf` but takes `neser`'s NES flags, such
as `--nes-debug-nmi-rule mesen2`. The recipe is in `scripts/reference_capture/README.md`,
"Tracing against Mesen2".

## Web frontend

The browser frontend is built from the Rust WASM target and the JavaScript frontend under `web/`.

It runs in Chrome 111, Edge 111, Firefox 114 and Safari 16.4 (macOS and iOS) or newer. These are the
oldest supported browsers, listed in `web/src/supported_browsers.ts`. The WASM build requires
WebAssembly SIMD (`+simd128` in `.cargo/config.toml`). Every one of them has it, but Safari 15.x–16.3 does
not and cannot load the emulator.

Supported ROM extensions in the web frontend include `.nes`, `.gb`/`.gbc`/`.cgb`, `.gba`, SNES `.sfc`/`.smc`, and Nintendo 64 `.z64`/`.v64`/`.n64`.

SNES games with a DSP-1, DSP-2, DSP-3 or DSP-4 chip (Super Mario Kart, Pilotwings, Dungeon
Master, SD Gundam GX, Top Gear 3000) need the chip's genuine firmware, which you supply: on the
desktop put `dsp1b.rom`, `dsp2.rom`, `dsp3.rom` or `dsp4.rom` in `~/.neser/firmware` (or set `snes-firmware-dir`); the browser version
asks for each chip's file once. See [README-SNES.md](README-SNES.md).

**Play together** (top bar) connects two browsers for a NES or Super Nintendo network game:
the host gets a short room code (like `K7Q-M4X`) to read out or copy, and the other player types it.
The two browsers meet through NESER's meeting service, liaison (`wss://liaison.rmstdope.eu/ws`), which
only passes the connection setup between them and never sees the game; they then connect directly,
each browser first asking outpost, NESER's own STUN server (`stun:outpost.rmstdope.eu:3478`), for its
public address, so players in different homes can play together and each can see the other's internet
address. Networks that pick a new public port for every destination (common on mobile, hotspot and
work networks) cannot be connected directly; for those, liaison hands both browsers the room's TURN
relay on outpost, in Sweden, and the game goes through it, which the window and the top-bar chip
("Relayed") say. Players who can connect directly still do. When even the relay cannot connect them,
or liaison had no relay to give, both players are told so after about 10 seconds. With outpost down,
only computers on the same network (or VPN) connect. liaison accepts pages served from
https://neser.rmstdope.eu and from `localhost`/`127.0.0.1` only, so a self-hosted copy reached by another
address (a LAN IP, say) cannot start a network game. The two must run the same NESER build, and
a connection slower than 120 ms round trip is refused. Once connected the host presses **Start game**:
the game (with any SNES firmware it needs) and the host's current moment are sent to the other
player, who needs no copy of the game and does not keep it, and both start from that moment after a
3-2-1 count. Then they play one game together: the host is player 1 and the other player is
player 2, each with their usual keys or gamepad. Pause and Reset act on both games, and Settings,
Keys and controls and the Play together window pause both while open; Save, Load, Eject, Library
and the debugger are greyed out meanwhile. If one game falls behind (a hidden tab), the other waits
for it. The two games check once a second that they still match; if they ever drift apart, both
stop, the other player's game is set to the host's moment, and both carry on after a 3-2-1 count
(if that takes more than 15 seconds, playing together ends). Either player can end playing
together; the host can then keep playing alone.

See [web/README.md](web/README.md) for detailed prerequisites, build, run, and test commands.

Build and serve it:

```bash
pnpm install    # once, and after package.json changes
pnpm start      # pnpm run build, then pnpm run serve
```

`pnpm run build` compiles the wasm and bundles the app into `dist/`; `pnpm run serve` serves
`dist/` at <http://localhost:8000> (or on the port in `NESER_WEB_PORT`).

While developing, run `pnpm run dev` instead: edits to the web code under `web/` show up in the
open page at once, and saving Rust code rebuilds the wasm and reloads the page on its own.

## Configuration

NESER can be configured with config files and command-line arguments.

Configuration priority is:

1. Built-in defaults
2. `~/.neser/neser.conf`
3. `./neser.conf`
4. `--config <file>` if specified
5. Command-line arguments

Copy the example config to get started:

```bash
mkdir -p ~/.neser
cp neser.conf.example ~/.neser/neser.conf
```

See [neser.conf.example](neser.conf.example) for all documented configuration keys and valid values.

## Controls

The native frontend supports keyboard and gamepad input.

Common hotkeys:

| Key | Action |
| --- | --- |
| `Space` | Pause/resume |
| `Escape` | Release mouse grab / close overlays |
| `Ctrl+Q` | Quit |
| `Ctrl+R` | Reset |
| `Ctrl+F` | Toggle fullscreen |
| `F1` | Toggle FPS overlay |
| `F2` / `F3` | Volume up/down |
| `F4` | Cycle shader preset |
| `F5` | Toggle debugger (NES, Game Boy, Game Boy Color, GBA, SNES; the Nintendo 64 shows a notice) |
| `F6` / `F7` | Save/load state |
| `F8` | Cycle the palette (NES system palette, or the original Game Boy's shade palette or Game Boy Color tints), or switch Game Boy Color or Game Boy Advance colour correction (the Nintendo 64 shows a notice) |
| `F10` / `F11` | Debugger step over/into |

System-specific controls and controller options are documented in:

- [README-NES.md](README-NES.md)
- [README-GB.md](README-GB.md)
- [README-GBA.md](README-GBA.md)
- [README-SNES.md](README-SNES.md)
- [README-N64.md](README-N64.md)

## Development

Recommended setup after cloning:

```bash
git config core.hooksPath .githooks
```

The hooks in `.githooks` auto-format staged Rust and Python files (Python with the checkout's
`.venv/bin/ruff`, or `ruff` on PATH; a commit with staged Python and no ruff is refused), then
forward to the beads hooks under `.beads/hooks` that keep the work board in step with git.
Running `bd init` again will point `core.hooksPath` at `.beads/hooks`; set it back to
`.githooks` afterwards so both keep running.

Working with the fleet: development is driven by a fleet of AI agents run by
[Cerebro](https://github.com/rmstdope/cerebro), and planned work is tracked as beads (`bd`) on a
board that syncs through a Dolt remote on this repository, not through git. After cloning:

```bash
git submodule update --init --recursive     # cerebro, shaders and SNES test ROMs
bd bootstrap                                # fetch the work board (refuses if .beads has a database already)
bd list                                     # see it; bd dolt pull / bd dolt push keep it in sync
.cerebro/cerebro/scripts/cerebro-tui        # the fleet view (needs cargo)
```

`CLAUDE.md` describes how work moves; `docs/migration/github-to-beads.md` records how the GitHub
issues were moved onto the board. GitHub issues remain open as the inbox for bug reports and
requests from outside.

The full local gate is one script, `./scripts/gate-full.sh` (`--fast` for the quick subset). Run it
before opening a pull request. It leaves the builds of other configurations to CI, which runs them on
the pull request: doctests, wasm and frontend-only clippy, `wasm-pack test`, and
`pnpm run build:wasm && pnpm run typecheck`. They are in the list below for running by hand.

If `wasm-pack test` fails with `http status: 404`, its cached ChromeDriver does not match the
installed Chrome. `python3 scripts/chromedriver_match.py` prints one that does (any `chromedriver`
on `PATH` first, then wasm-pack's cache) to pass as `--chromedriver`; with none it names both
versions. Put a matching one first on `PATH`, e.g. from
[Chrome for Testing](https://googlechromelabs.github.io/chrome-for-testing/).

The gate and CI also rebuild the mapper verification ROMs (`scripts/check_mapper_roms.py`, needs
[cc65](https://cc65.github.io/)) and fail when one does not assemble or differs from the committed
file in `roms/nes/automated_tests/mapper_verification/bin/`.

Useful checks on their own:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --target wasm32-unknown-unknown --no-default-features --features wasm --all-targets -- -D warnings
cargo clippy --no-default-features --features frontend --all-targets -- -D warnings
cargo test --all-features --lib --bins
cargo test --doc
wasm-pack test --headless --chrome --no-default-features --features wasm
python3 scripts/check_mapper_roms.py
pnpm test
pnpm run build:wasm && pnpm run typecheck
ruff check scripts
ruff format --check scripts
mypy --config-file scripts/pyproject.toml scripts
```

Run tests for a specific Rust source area:

```bash
./scripts/test-dir.sh src/gb --skip-integration
./scripts/test-dir.sh src/nes/cartridge
./scripts/test-dir.sh src/snes
```

`--skip-integration` skips the integration-test modules of all consoles
(`nes`/`gb`/`gba`/`snes`) for fast iteration; run without it before creating a
PR. SNES test commands, asset policy, and the golden-baseline approval
workflow are documented in [README-SNES.md](README-SNES.md).

### Bumping the Rust toolchain

Local builds and CI use the one Rust version pinned in `rust-toolchain.toml`, so a new stable
release cannot turn CI red on unchanged code. Moving to a newer Rust is a deliberate pull request:

1. Change `channel` in `rust-toolchain.toml` to the new exact version (for example `1.99.0`).
2. Run `./scripts/gate-full.sh`; rustup installs the new toolchain on the first `cargo` call.
3. Fix every new clippy lint and rustfmt change in the same pull request.

`RUSTUP_TOOLCHAIN` in the environment beats the file. rustup's `cargo` sets it for every process
it starts, so a shell opened from a program launched with `cargo run` inherits `stable`.
`scripts/gate-full.sh`, `scripts/test-dir.sh`, `pnpm run build:wasm` and the pre-commit hook
unset it. For any other command, run `unset RUSTUP_TOOLCHAIN` first, and check with `rustup show active-toolchain`.

The pin uses rustup's minimal profile, so CI downloads no more than it needs. rust-analyzer needs
the standard library source: run `rustup component add rust-src` once per pinned version.

### Python tooling

The tools under `scripts/` are configured by
[`scripts/pyproject.toml`](scripts/pyproject.toml), which holds the ruff and
mypy settings and pins the dependencies as [PEP 735][pep735] dependency groups.
Create the virtualenv once, from the repository root:

```bash
./scripts/setup-venv.sh                    # or PYTHON=python3.14 ./scripts/setup-venv.sh
source .venv/bin/activate
```

The script creates `.venv` if it is missing and installs the `test` and `dev`
groups exactly as CI does. Every Cerebro-prepared worktree runs it on install.
`scripts/gate-full.sh` uses `.venv/bin/python` and never the system `python3`,
so the full gate stops at once, with one line naming this script, when `.venv`
is missing.

The `test` group holds the runtime dependencies of the tools; `dev` holds ruff
and mypy. A third group, `deploy`, is only needed for `scripts/deploy.py`.
Installing the groups requires pip 25.1 or newer.

Then, with the virtualenv active:

```bash
python -m unittest discover -s scripts -t . -p "test_*.py"
ruff check scripts
ruff format --check scripts
mypy --config-file scripts/pyproject.toml scripts
```

CI runs exactly these four commands on Python 3.14. `ruff format` rewrites in
place, so enabling the pre-commit hook above keeps the formatting check green
without thinking about it. mypy is silent by default and strict only for the
shared data-access modules listed in `scripts/pyproject.toml`; adding a module
to that list is how type coverage grows.

[pep735]: https://peps.python.org/pep-0735/

## Repository guide

- `src/` contains Rust emulator, frontend, and shared platform code.
- `web/` contains the browser frontend.
- `roms/` contains automated test ROMs and test assets.
- `scripts/` contains build, packaging, test, ROM management, and metadata tools.
- `shaders/` and `vendor/slang-shaders/` contain shader presets used by the native frontend.
  `vendor/slang-shaders/` is a pinned submodule; see
  [docs/VENDOR_SUBMODULES.md](docs/VENDOR_SUBMODULES.md) for when and how to move the pin, and
  how to re-verify shader reachability afterwards.
- [architecture.md](architecture.md) describes the codebase structure in more detail.

## License

NESER is licensed under the MIT License. See [LICENSE](LICENSE).
