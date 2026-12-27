# Reference-emulator screenshot capture

Headless capture recipes for the screenshot reference of each system, verified on
2026-09-25 on macOS (Apple Silicon), the NES and CGB checks on 2026-09-26. Each recipe was
checked end to end: the reference capture and a NESER `--headless` capture of the same ROM
matched pixel-for-pixel through `python -m scripts.diff_screenshots`
(NES: blargg_ppu_tests power_up_palette frame 120 with --nes-palette mesen; GB:
dmg-acid2 after 10 s; CGB: cgb-acid2 after 10 s, both against the SameBoy tester the
recipe builds, with colour correction disabled (see "Colour: DMG and CGB"); GBA: mGBA
suite frame 300, and every frame from 1 to 120 but 9 with `--skip-bios-intro`). The
Mesen2 recipe was re-verified on animated NES and SNES content on 2026-09-27 (nr-mxn; see
"Frame numbering" under Mesen2).

| System | Reference | Tool | Frame-exact |
|---|---|---|---|
| NES, SNES | Mesen2 2.1.1 | `compare_mesen2` (`Mesen --testRunner` + `mesen2_capture.lua`) | yes |
| GB / CGB | SameBoy 1.0.3 | `sameboy_tester` (built from source, patched) | no, time-based |
| GBA | mGBA 0.11 (git) | `mgba-headless` (built from source, patched) + `mgba_capture.lua` | yes |
| N64 | ares master `99a40a4` | `ares` desktop-ui (built from source, patched: `ares-capture-frame.patch`), see "ares (N64)" | yes |

NESER side, for every system:

```bash
cargo build --release --bin neser
target/release/neser --headless --frames <N> --output neser.png <rom>
# NES: add --nes-palette mesen (Mesen2's colours; without it whites differ)
# GBA with NESER's built-in BIOS: add --skip-bios-intro (see "Frame numbering" under mGBA)
python -m scripts.diff_screenshots neser.png reference.png --shift-search 1
```

`--headless` forces zero-initialised RAM; pin the same on the reference side.

## Mesen2 (NES and SNES)

Binary: `/Applications/Mesen.app/Contents/MacOS/Mesen`, the official release zip from
`https://github.com/SourMesen/Mesen2/releases` (`Mesen_<ver>_macOS_ARM64_AppleSilicon.zip`,
unzip twice: the zip holds `Mesen.app.zip`). Strip the quarantine flag with
`xattr -dr com.apple.quarantine /Applications/Mesen.app`. There is no Homebrew cask.

Lua file I/O is disabled by default and `emu.takeScreenshot()` cannot be saved without it:

```bash
SET="$HOME/Library/Application Support/Mesen2/settings.json"
cp "$SET" "$SET.backup"
sed -i '' 's/"AllowIoOsAccess": false/"AllowIoOsAccess": true/' "$SET"
# ... capture ...
mv "$SET.backup" "$SET"        # restore when done
```

`settings.json` only exists after Mesen2 has been started once (the first testRunner run
creates it, so run the capture twice on a fresh install).

With file access off, Mesen2 leaves the Lua globals `io` and `os` undefined. `mesen2_capture.lua`
checks for that before anything else: it prints one `ERROR: Lua file access is off; set
"AllowIoOsAccess": true ...` line and stops Mesen2 with exit code 1 at once. Without that
check, the run would sit silently until `--timeout` (nr-hg7).

### Comparing a ROM: `compare_mesen2`

Compare a NES or SNES ROM with this one command; sweep beads name it rather than copying flags,
so a confound found later is fixed in the command once:

```bash
cargo build --release --bin neser
python -m scripts.reference_capture.compare_mesen2 <rom.nes|rom.sfc> --frames 120 600 --out-dir out/
```

It prints what each emulator decided about the ROM, then one line per frame, and writes
`mesen2-<N>.png` and `neser-<N>.png` into `--out-dir` (a new temporary directory when it is
left out) for `python -m scripts.diff_screenshots`. Exit status 0 means every frame matched, 1 a
frame differs, 2 a capture failed. All of `--frames` are captured in one Mesen2 run from
power-on, so twelve checkpoints up to frame 3600 cost one run, not twelve (nr-beae). A frame
that either emulator did not capture prints `frame <N>: capture failed: <why>` and the other
frames are still compared; the exit status is then 2.

```text
Mesen2: [iNes] Mapper: 0 Sub: 0
Mesen2: [DB] Game not found in database
NESER:  Loaded rom with CRC32: 5CE951EA, mapper=0, submapper=0, PRG-ROM=32KB, CHR-ROM=8KB
NESER:  Hardware: NES (NTSC) | Port 1: Joypad | Port 2: Joypad
frame 120: 0 differing pixels
```

### Validating a timing change against the whole library: `sweep_old_new`

A CPU/APU/PPU timing change is checked against every ROM with one command, not a scratch loop
(nr-6gs, nr-9pn, nr-kyu, nr-h7w3). Build the binary before the change and the one after, then:

```bash
python -m scripts.reference_capture.sweep_old_new --old /path/to/neser-old --new target/release/neser \
    --roms roms/ --frames 300 600 1200 3600 --out-dir out/
```

It captures every `.nes`, `.sfc` and `.smc` under `--roms` at each frame with both binaries, prints
`changed: <rom> frames <N>...` for the ROMs whose frames differ, then runs `compare_mesen2` with
the new binary on only those: a NES ROM under both NMI rules (the default, and
`--nes-debug-nmi-rule=mesen2`), a SNES ROM once. Its NESER flags are `compare_mesen2`'s own
(`NESER_FLAGS`, the empty config, a fresh ROM copy per run), so none is copied. `--no-mesen2`
stops after the list; `--jobs` sets how many ROMs are captured at once. Exit status: 0 nothing
changed, 1 something changed, 2 a capture failed.

The command owns the flags and removes the confounds earlier comparisons paid for:

- **Battery saves** (nr-kds, nr-nuf, nr-7v3). Both emulators load a save by ROM file name, and
  Mesen2 keeps its saves in `~/Library/Application Support/Mesen2/Saves/`, not beside the ROM.
  A name shared between runs (one `fresh.nes` for every game, or one copy per game reused across
  checkpoints) boots later runs on an earlier run's SRAM. Every invocation of either emulator
  runs on its own copy (`<rom>-<pid>-<nanoseconds>.<ext>`), and Mesen2's `Saves`,
  `RecentGames` and `SaveStates` entries for that copy are deleted afterwards.
- **Mesen2's game database** (nr-nwy, nr-sjt, nr-1le). Mesen2 replaces the iNES header with its
  database entry without saying so on screen, and misses the database for a file with trailing
  data (it hashes everything after the header). The `[iNes]` and `[DB]` lines show which it used:
  a `[DB] Mapper:` that differs from `[iNes] Mapper:`, `Game not found in database` or `File is
  larger than expected` means the two emulators may not be running the same board. Compare
  NESER's `mapper=` before filing a difference; `--no-game-database` makes Mesen2 use the header
  (`--nes.DisableGameDatabase=true`). Mesen2's database is also wrong for some Vs. System PPUs
  (nr-1le): it is not the reference for a Vs. game's palette.
- **Controller ports** (nr-0an). Without port flags Mesen2 takes its ports from
  `settings.json`, where port 2 may be empty, and games that read which pads are connected play
  differently (Super Bomberman 3's attract demo lagged a frame at 2917). Both systems get a
  standard pad in each port (`--nes.portN.type=NesController`,
  `--snes.portN.type=SnesController`), and NESER runs with an empty `--config` file, so a
  `neser.conf` port or palette line cannot apply; NESER's defaults are the same pads. For a
  Mouse or Super Scope game (NESER picks the device itself from
  `src/snes/input/mouse_games.rs` and `super_scope_games.rs`) pass the Mesen2 type with
  `--mesen2-arg`, which replaces the pinned flag with the same key, and NESER's port with
  `--neser-arg` (for example `--mesen2-arg=--snes.port2.type=SnesMouse --neser-arg=--snes-controller-port2
  --neser-arg=mouse`).
- **Region** (nr-f6o). NESER's `Hardware:` line names the region it picked; NESER's ROM database
  makes some "NTSC" files PAL or Dendy. Record it per ROM with a sweep's results, so a
  region-gated change is read per region. NESER prints no cartridge lines for SNES ROMs.

What it runs, for reading only: Mesen2 `--testRunner --enableStdout --timeout=<T>
--Video.VideoFilter=None --Video.AspectRatio=NoStretching`, frame skipping off, zero RAM and the
port flags above, with `CAPTURE_FRAMES=<N>,<N>,... CAPTURE_OUT=<absolute dir>/mesen2-{frame}.png`
and `mesen2_capture.lua`, once per ROM; NESER `--config <empty> --headless --frames N`
(`--nes-palette mesen` for the NES), once per frame, whose `--headless` forces zero RAM. The
frame-skip flag is mandatory for animated content: testRunner emulation runs far faster than
real time and otherwise renders only every other frame. The capture script saves each listed
frame, prints `SAVED <path>` for it and stops the emulator after the last one; a run to frame
3600 takes seconds on an idle machine.

The timeout `T` is derived from the frames (`mesen2_timeout_for`): 120 s, plus a second for
every 10 frames up to the last, plus 5 s for each saved frame, so `--frames 300 600 ... 3600`
gets 540 s. A fixed 30 s lost every frame past about 2400 under fleet load (nr-5ex), where
110 s was enough for 3600; the allowance is about three times that. `--mesen2-arg=--timeout=<s>`
still replaces it. The command waits for its run up to `T` + 60 s, and for any other
`Mesen --testRunner` to finish first up to twice that: two testRunners at once make the second
exit 0 with no output. `MESEN2_BIN`, `NESER_BIN` and `MESEN2_HOME` (or `--mesen2-bin`,
`--neser-bin`, `--mesen2-home`) point it elsewhere.

The command never builds NESER. A binary whose file is older than the last commit that
touched `src/`, `Cargo.toml`, `Cargo.lock` or `build.rs` gets a `WARNING:` line naming both
times before any frame is compared (nr-b67o, nr-wy0g); the exit status is unchanged, and
uncommitted edits are not checked. If `cargo build --release` then rebuilds nothing, the binary
is current and the warning can be ignored. No warning is not proof that the binary was built
from this tree: other files, such as `assets/` or `.cargo/config.toml`, are not checked.

Frame numbering: the script counts `startFrame` events from power-on and, at the N-th,
reads the pixels with `emu.getScreenBuffer()`, so `CAPTURE_FRAMES=N` is the N-th emulated
frame, the same frame as NESER's `--frames N`. Two easier-looking choices are both wrong
by one frame (nr-mxn):

- `endFrame`: Mesen2 raises it before the PPU sends the frame it has just rendered
  (`SnesPpu.cpp` and `NesPpu.cpp` call `ProcessEvent(EndFrame)` before `SendFrame()`),
  so a screenshot there is always frame N-1. The script did this until nr-mxn.
- `emu.takeScreenshot()`: it copies the output of Mesen2's video-decode thread, which
  `SendFrame()` only signals. On a loaded machine the decode of frame N has not always
  run by `startFrame`, and the screenshot is frame N-1 some of the time (4 of 48
  captures at load average 30-50).

`emu.getScreenBuffer()` filters the PPU's own buffer on the emulation thread, and at
`startFrame` that buffer still holds frame N (the SNES PPU switches buffers at the end
of scanline 0, the NES PPU on the pre-render line, right after raising `StartFrame`). Because it returns pixels,
the script encodes the PNG itself (uncompressed, so a few hundred KB). The buffer is
uncropped: the script keeps the SNES lines 7-230 of 239 (14-461 of 478 in hi-res), the
224 (448) that NESER outputs and Mesen2's default SNES overscan shows, and the NES
buffer's 240 lines as they are. Mesen2's own overscan settings therefore no longer
affect the capture. One setting still does: with the SNES `DeinterlaceMode` set to
`CurrentField`, Mesen2 clears the buffer of an interlaced frame at scanline 240, and the
capture of such a frame is black. The default, `Weave`, is safe; check
`settings.json` if an interlaced capture comes out black. The script is written and
verified for the NES and the SNES only.

A static screen cannot show a one-frame offset, and the recipe had only been checked on
static frames before nr-mxn. Verified 2026-09-27 on animated content, capture N against
NESER N at 0 px and against N±1 not:
`undisbeliever-ppu-window/window-precalculated-single.sfc` (SNES) and
`nmi_sync/demo_ntsc.nes` (NES; it alternates two images each frame, so it pins the
parity only), at 24 frames each, twice at load average 30-50 with no miss. It was also
verified on `mandrill64PerTileRowHiRes.sfc` (512x448) and on the NES static check above.
The check is `NESER_MESEN2_CAPTURE_TEST=1 python -m unittest scripts.test_mesen2_capture`.
It is opt-in because it needs Mesen2 and a release build of the tree under test (the
gate builds none). It leaves `AllowIoOsAccess` alone. The same module's
`TestMesen2CaptureWithoutFileAccess` (nr-hg7) checks the file-access error above. It
simulates the setting being off with a shim that sets `io` and `os` to nil, and needs Mesen2
but no NESER build.
`scripts/test_compare_mesen2.py` pins `compare_mesen2` itself (a ROM copy per Mesen2
invocation, its save removed afterwards, the flags per system and the printed cartridge lines)
against fake emulators, so it runs in the gate with no Mesen2 installed.

## Tracing against Mesen2 (NES and SNES)

**First, on the NES, rule out the known NMI difference.** NESER delays an NMI that arrives
in the second cycle of a taken same-page branch, as the NESdev "CPU interrupts" page says;
Mesen2 delays only IRQ there, and the navigator kept the NESdev rule (nr-046, nr-3wg,
nr-nb0). A game that waits for vblank in a `BEQ`/`BNE` loop then runs a frame behind
Mesen2's scene changes. Rerun the comparison with NESER under Mesen2's rule:

```bash
python -m scripts.reference_capture.compare_mesen2 <rom> --frames <frames> \
  --neser-arg=--nes-debug-nmi-rule=mesen2
```

If every frame matches now, the drift is that kept difference and needs no trace. If a
frame still differs, the difference is something else: trace it as below, passing
`--nes-debug-nmi-rule mesen2` to `timing_trace` too, so the trace does not show the kept
difference again. The switch is a debug flag of both `neser` and `timing_trace`
(`--nes-debug-nmi-rule nesdev|mesen2`); `nesdev` is the default and what ships. Write
`--neser-arg=...` with the `=`, since argparse reads a separate value that starts with `--`
as an option (nr-dt39).

Then, for a game that still drifts, compare *when* things happen before comparing
pictures. A picture shows only what the game has drawn, and RAM can differ long before
that reaches the screen (nr-046). Two traces do it, each written by both emulators in the
same format and compared by `scripts/diff_timing_traces.py` (nr-ggx):

- **NMI clock log**: one line per NMI entry, `nmi=<n> pc=<handler> clk=<clock>`. A
  CPU-timing drift moves the next NMI entry, so this one line per frame finds the frame in
  seconds. The same answer took over an hour with a per-instruction trace (nr-4lq).
- **Exec trace**: one line per instruction, `pc=<address> clk=<clock>`, between two NMI
  entries: the frame the NMI log pointed at.
- **RAM dump** (NES): `nmi=<n> clk=<clock> ram=<2 KiB as hex>` at each NMI entry. Run it
  when the NMI clocks all agree but the game state differs: the diff names the first RAM
  address that differs, which is often frames before a picture shows it (nr-046).
- **I/O log** (NES): `R|W <addr> <value> clk=<clock>` for every register and mapper access
  between two NMI entries: reads of $2000-$401F, writes to $2000-$5FFF and $8000-$FFFF
  (PRG RAM at $6000-$7FFF is left out), OAM DMA's transfers (its $2004 writes) included. The dummy re-reads of the address a DMA
  halted the CPU on are not logged, so a register read repeatedly during a halt shows once; and
  a dummy access the CPU makes (a page-cross read, the double write of a read-modify-write)
  is logged, so if Mesen2's callbacks leave one out, that line is a false divergence. It is the step after
  the exec trace: once the exec trace has named the instruction where the two part, this
  names the register write, or the value a read returned, that differed. Its clock is the
  CPU cycle count *at* the access, which is what Mesen2's memory callback reports, so the two
  agree at offset 0 (checked on `nmi_sync/demo_ntsc.nes`, 263 accesses in one frame).

The clock on each exec or NMI line is the clock *before the instruction's opcode fetch*: CPU cycles
on the NES, master clocks on the SNES, Mesen2's `masterClock` on both. NESER needs no
patching. `timing_trace` reads the PC, the clock and two trace counters the cores keep
(NMIs taken, instructions executed).

```bash
cargo build --release --features native --bin timing_trace
ROM=<rom>; T="$PWD/trace"; mkdir -p "$T"
MESEN=/Applications/Mesen.app/Contents/MacOS/Mesen
FLAGS="--nes.RamPowerOnState=AllZeros"   # SNES: SNES_MESEN2_FLAGS in compare_mesen2.py
# NES: add --nes-debug-nmi-rule mesen2 to both timing_trace commands to trace under Mesen2's
# NMI rule (above).

# 1. The first NMI entry whose clock differs.
target/release/timing_trace nmi "$ROM" --nmis 3600 --out "$T/neser_nmi.txt"
TRACE_NMIS=3600 TRACE_OUT="$T/mesen_nmi.txt" \
  $MESEN --testRunner --enableStdout --timeout=300 $FLAGS "$ROM" \
  scripts/reference_capture/mesen2_nmi_clock.lua
python -m scripts.diff_timing_traces "$T/neser_nmi.txt" "$T/mesen_nmi.txt"
# -> first divergence at line K: clock offset 6 -> 18   (line K is NMI entry K)

# 2. Every instruction from entry K-1 up to entry K: the instruction that drifted.
target/release/timing_trace exec "$ROM" --from-nmi <K-1> --to-nmi <K> --out "$T/neser_exec.txt"
TRACE_FROM_NMI=<K-1> TRACE_TO_NMI=<K> TRACE_OUT="$T/mesen_exec.txt" \
  $MESEN --testRunner --enableStdout --timeout=300 $FLAGS "$ROM" \
  scripts/reference_capture/mesen2_exec_trace.lua
python -m scripts.diff_timing_traces "$T/neser_exec.txt" "$T/mesen_exec.txt"

# 3. NES only: the register accesses of that frame, and the RAM at each entry. The first
#    line that differs names the access or the RAM address; no patched build is needed.
target/release/timing_trace io "$ROM" --from-nmi <K-1> --to-nmi <K> --out "$T/neser_io.txt"
TRACE_FROM_NMI=<K-1> TRACE_TO_NMI=<K> TRACE_OUT="$T/mesen_io.txt" \
  $MESEN --testRunner --enableStdout --timeout=300 $FLAGS "$ROM" \
  scripts/reference_capture/mesen2_io_trace.lua
python -m scripts.diff_timing_traces "$T/neser_io.txt" "$T/mesen_io.txt"
# -> first divergence at line N: W $2001 value 1E vs 0E

target/release/timing_trace ram "$ROM" --nmis 3600 --out "$T/neser_ram.txt"
TRACE_NMIS=3600 TRACE_OUT="$T/mesen_ram.txt" \
  $MESEN --testRunner --enableStdout --timeout=300 $FLAGS "$ROM" \
  scripts/reference_capture/mesen2_ram_dump.lua
python -m scripts.diff_timing_traces "$T/neser_ram.txt" "$T/mesen_ram.txt"
# -> first divergence at line K: ram $0314: 3F vs 40 (2 bytes differ)
```

`--from-nmi 0` traces from power-on. `TRACE_OUT` must be absolute, and the scripts need
`"AllowIoOsAccess": true` as `mesen2_capture.lua` does. `timing_trace` reads no
`neser.conf`: it runs with default settings and zero-filled RAM, which is what the Mesen2
flags pin. On top of those it takes `neser`'s NES flags (`--nes-...`, and their
`--no-nes-` and `--disable-nes-` forms), parsed as `neser` parses them (nr-vjbj).
`--nes-filter` is the exception: the tool draws no picture, so its value is ignored and
not checked. NES flags have no effect on a SNES ROM. A per-instruction Mesen2 trace runs
at roughly 250k SNES master clocks a second, about a second and a half per SNES frame, so
keep the exec window to the frames the NMI log points at.

**Reading the diff.** Only a *change* in the clock offset means anything. By default the
first line's offset is the baseline, so a drift that happened before a trace's first line
is invisible: before NMI 1 for an NMI log, before entry K for `exec --from-nmi K`. Pass
`--baseline` when you know the expected offset. It is 0 on the NES, where NESER's CPU cycle
count and Mesen2's `masterClock` start together. On the SNES it is the offset of an
`exec --from-nmi 0` trace, 0 on every ROM traced so far. A trace whose first line is
already off that baseline has drifted earlier, so look before it.

In an exec trace, an offset that leaves the baseline for a single line and comes straight
back is listed as a *stamp difference*, never a divergence. A stall that falls on an
instruction boundary is charged to the instruction before it by one emulator and to the
one after it by the other, and the totals still agree. Three cases are known:

- NES OAM DMA after a `$4014` write: Mesen2 stamps the next instruction before the
  513/514-cycle stall, NESER after it.
- SNES DRAM refresh (40 master clocks) at the start of an opcode fetch.
- An SNES WAI woken with the interrupt masked: NESER runs the two wake cycles and the next
  instruction in one step, so it stamps that instruction 2 CPU cycles early.

In an NMI log every line is a frame, so a single late entry there *is* a divergence.

**Mesen2 Lua behaviours** (Mesen2 2.1.1), each one paid for by a bead:

- `emu.addMemoryCallback(cb, type, lo, hi, emu.cpuType.snes)` never fires. The same call
  without the `cpuType` argument does (nr-dh7).
- A memory callback on `$2100-$21FF` sees bank `$00` only. Writes through bank `$80`
  (FastROM) or with DBR=`$81` are missing, which looks like NESER writes Mesen2 never made
  (nr-dh7).
- `read` callbacks never fire on PPU registers (`$2137-$213F`, with or without the bank or
  `cpuType`/`memType`). Sample the register in an `exec` callback on the instruction after the
  load instead, by reading `cpu.a` (nr-4cl).
- An `exec` callback fires once per instruction, at the opcode fetch, with the full 24-bit
  address on the SNES. `emu.getState().masterClock` inside it is the clock before that
  fetch, the point `timing_trace` samples (nr-4cl, nr-ggx).
- `emu.eventType.nmi` fires when the NMI is raised, a few cycles before the CPU enters the
  handler, so the scripts use it only to arm an `exec` callback on the handler, which they
  read from the vector with `emu.read`. `emu.read` is a debugger read with no side effects.
  A CPU read of `$FFFA` is watched by some mappers (MMC5).
- `endFrame`, `startFrame` and NESER's ready-to-render point all sit at different places in
  the frame. `endFrame` and `is_ready_to_render()` fall on opposite sides of the writes at
  the start of SNES scanline 225 (nr-dh7), and WRAM dumps taken at each emulator's own frame
  event showed a one-frame lag that was not there (nr-4lq). Compare by NMI entry or by clock,
  never per frame event.
- The NMI entry is the only synchronous sampling point when a game spins an RNG in its idle
  loop: any mid-frame RAM sample differs between the emulators (nr-046).
- `emu.getState()` builds the whole console state on every call, so calling it per
  instruction is slow. Find the frame with the NMI log first (nr-4lq).
- `emu.getState()`'s APU fields are stale mid-frame: Mesen2 runs the APU lazily, catching up
  only at register accesses, the frame end or an IRQ. Time an APU event with a memory
  callback on the event itself (a `read` callback on the DMC sample range gives each fetch's
  `cpu.cycleCount`), never with a state snapshot (nr-6gs).
- `emu.stop()` is not immediate. Callbacks keep firing for a while after it, so a script
  that stops after its last line must ignore them (nr-ggx).
- Two `--testRunner` runs at once make one exit 0 with no output. Run them one at a time.

The check that both halves agree is `NESER_MESEN2_TRACE_TEST=1 python -m unittest
scripts.test_mesen2_traces`. It is opt-in like `test_mesen2_capture` and needs Mesen2 and a
release `timing_trace`. It diffs the NMI log and two exec windows of
`nmi_sync/demo_ntsc.nes` and `window-precalculated-single.sfc` and expects no divergence,
and it checks that both scripts stop at once, naming the setting, when Lua file access is
off.

## SameBoy (GB and CGB)

The SameBoy.app cask has no command-line mode. Its repository ships a headless
`Tester/` frontend that runs a ROM for a number of seconds and writes a BMP. Build it with
one small patch that turns off its colour correction (why: "Colour: DMG and CGB"):

```bash
git clone --depth 1 https://github.com/LIJI32/SameBoy ~/repos/SameBoy
cd ~/repos/SameBoy && git apply <neser>/scripts/reference_capture/sameboy-tester-no-color-correction.patch
make -k build/bin/tester/sameboy_tester -j8
```

On an existing clone, run `git checkout Tester/main.c && git pull` first. `git apply`
refuses loudly if upstream moved the line (or if the patch is already applied). The patch
replaces the tester's hard-coded `GB_COLOR_CORRECTION_EMULATE_HARDWARE` in
`GB_set_color_correction_mode` with `GB_COLOR_CORRECTION_DISABLED` (checked against
upstream 213a12c); the tester has no command-line flag for it.

Without rgbds the boot-ROM step fails; `-k` and the binary as target let the tester link
anyway (plain `make tester -j8` stops at the boot-ROM error on a fresh tree).

Result: `~/repos/SameBoy/build/bin/tester/sameboy_tester`. Because the bundled boot ROMs
did not build, point `--boot` at the ones inside `/Applications/SameBoy.app` (installed
with `brew install --cask sameboy`):

```bash
cp <rom.gb> work/            # the BMP lands next to the ROM, as <rom>.bmp
cd work && ~/repos/SameBoy/build/bin/tester/sameboy_tester \
  --dmg --length 10 --boot /Applications/SameBoy.app/Contents/Resources/dmg_boot.bin <rom.gb>
python -c "from PIL import Image; Image.open('<rom>.bmp').convert('RGB').save('sameboy.png')"
```

Models: `--dmg` (DMG-B), `--sgb` (SGB2), default is CGB-E with `cgb_boot.bin`. The tester
disables SameBoy's randomisation (`GB_random_set_enabled(false)`), so captures are
reproducible. Do not pass `--start`; it makes the tester press START/A on a schedule.

Caveat, time-based not frame-based: `--length N` is N seconds measured in blocks of
139810 emulated cycles, and the tester keeps running until the screen is non-blank (up to
four seconds more). NESER's DMG boot animation also takes longer than SameBoy's boot ROM,
so early captures diverge on timing alone (dmg-acid2 at 120/180/240 NESER frames vs 2/3/4 s
of SameBoy differ by 44 %; at 600 frames vs 10 s they are identical). Use SameBoy only for
screens that are static by the capture time, and prove it by capturing at two lengths that
give byte-identical BMPs before trusting the diff.

### Colour: DMG and CGB

Measured 2026-09-26 (nr-x4l), NESER `--headless --frames 600` against `sameboy_tester
--length 10`, both stable (NESER 600 = 720 frames, SameBoy 10 s = 12 s, byte-identical):

| ROM | SameBoy model | Differing pixels | Cause |
|---|---|---|---|
| dmg-acid2.gb | `--dmg` (DMG-B) | 0 / 23040 | none: both use greys 0, 85, 170, 255 |
| cgb-acid2.gbc | default (CGB-E) | 6814 / 23040 (29.6 %) | SameBoy's colour correction only |

That table is the stock tester. The CGB difference is colour alone. Every NESER colour
maps to exactly one SameBoy colour (e.g. (255,255,0) → (255,213,0), (0,0,255) →
(0,107,255), (107,189,255) → (125,233,255)): NESER expands RGB555 as `(c << 3) | (c >> 2)`,
the formula cgb-acid2 specifies, while the stock tester hard-codes
`GB_COLOR_CORRECTION_EMULATE_HARDWARE` (a deprecated alias of
`GB_COLOR_CORRECTION_MODERN_BALANCED`). With the patched tester the recipe builds, measured
2026-09-26 (nr-y3e), both ROMs match: cgb-acid2 0 / 23040 and dmg-acid2 0 / 23040 (DMG
output never passes through the correction, so the patch leaves it unchanged).

The CGB capture itself (default model CGB-E; the BMP lands next to the ROM):

```bash
cp roms/gb/automated_tests/acid/cgb-acid2.gbc work/
cd work && ~/repos/SameBoy/build/bin/tester/sameboy_tester \
  --length 10 --boot /Applications/SameBoy.app/Contents/Resources/cgb_boot.bin cgb-acid2.gbc
# NESER, from the repo root:
target/release/neser --headless --frames 600 --output neser.png roms/gb/automated_tests/acid/cgb-acid2.gbc
```

**Why the reference is patched rather than NESER.** NESER's CGB output stays the raw
expansion: it is the formula cgb-acid2 specifies for its reference image, so NESER's
captures stay comparable against the test ROM's own expectation. NESER's optional CGB
colour correction (nr-1gg) is a different curve from SameBoy's, and nr-1gg's design
rejected SameBoy's "modern balanced" look, so NESER does not imitate it. Leave any CGB
colour correction off for reference captures: headless captures apply it when it is on.
Turning the correction off on the reference side is the one change that makes both sides
agree (decided by the navigator, nr-y3e).

## mGBA (GBA)

`/Applications/mGBA.app` and the Homebrew `mgba` formula are the Qt GUI, which takes no
script on its command line (the Homebrew 0.10.5 bottle also fails to start against ffmpeg
9, `libavcodec.62.dylib` missing). Build mGBA's own headless tool from source instead,
with Lua scripting and one small patch:

```bash
git clone --depth 1 https://github.com/mgba-emu/mgba ~/repos/mgba
cd ~/repos/mgba && git apply <neser>/scripts/reference_capture/mgba-headless-video-buffer.patch
mkdir build && cd build
cmake .. -DBUILD_QT=OFF -DBUILD_SDL=OFF -DBUILD_HEADLESS=ON -DENABLE_SCRIPTING=ON -DUSE_LUA=ON \
         -DUSE_FFMPEG=OFF -DBUILD_GL=OFF -DBUILD_GLES2=OFF -DCMAKE_BUILD_TYPE=Release
make -j8 mgba-headless        # needs brew: cmake lua libpng libzip libepoxy
```

The patch gives the core a framebuffer. Stock `mgba-headless` never renders, so
`emu:screenshot()` writes a 33-byte PNG holding only the header.

```bash
CAPTURE_FRAME=300 CAPTURE_OUT="$PWD/mgba.png" \
  ~/repos/mgba/build/mgba-headless --script scripts/reference_capture/mgba_capture.lua <rom.gba>
```

No BIOS file is passed, so mGBA uses its HLE BIOS. Pass `-b <bios.bin>` on the mGBA side
and the equivalent NESER option only when the ROM under test exercises the real BIOS.

Frame numbering. Both sides count frames from power-on (`emu:currentFrame()` and NESER's
`--frames`), but they do not reach the cartridge at the same frame:

- **Pass `--skip-bios-intro` on the NESER side when it runs its built-in BIOS** (the
  default, and what matches mGBA's HLE BIOS). NESER's built-in BIOS plays its
  logo and jingle by default, which delays the cartridge by about 255 frames (the mGBA
  suite draws its menu at frame 9 in mGBA and at frame ~265 in NESER without the flag).
  mGBA's HLE BIOS has no intro and jumps straight to the cartridge. With the flag, NESER
  runs only the BIOS hardware init. Do not pass it with a real BIOS image (`-b` on the
  mGBA side, `--gba-bios-path` on NESER's): both sides then play the real intro, and the
  flag only writes 1 to IWRAM 0x03007FFC, the user IRQ-handler pointer, so RAM is no
  longer zero-initialised.
- **Expect one frame of offset while a ROM is still drawing its first screen.** mGBA's
  no-BIOS boot (`GBASkipBIOS`) sets VCOUNT to 126 at cartridge entry, so its first frame is
  only 102 of 228 lines long; NESER enters the cartridge near line 0 after running its
  BIOS init. The mGBA suite matches pixel for pixel at every frame from 1 to 120 except
  frame 9, where mGBA has already finished drawing the menu and NESER finishes at frame 10.
  Compare at a frame where the screen is static (capture two consecutive frames on each
  side and check they are identical).

Before the cartridge writes DISPCNT, both show a white screen (forced blank, DISPCNT =
0x0080).

## ares (N64)

ares (the screenshot reference the `n64-hardware-research` skill names) has no command-line
screenshot mode, and its CaptureScreenshot hotkey cannot be pressed from a script without
macOS Accessibility. Build ares from source with one small patch instead (nr-qwhh.16); it
makes the run frame-exact like the mGBA recipe. Verified 2026-12-07 on macOS (Apple
Silicon) with ares master `99a40a4`, Xcode 27.2, `brew install cmake ninja`:

```bash
git clone --depth 1 --recurse-submodules https://github.com/ares-emulator/ares ~/repos/ares
cd ~/repos/ares && git apply <neser>/scripts/reference_capture/ares-capture-frame.patch
cmake -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DARES_CORES="n64" -DCMAKE_OSX_ARCHITECTURES=arm64
ninja -C build desktop-ui        # first run downloads the prebuilt dependencies
```

The patch does three things. It writes the n-th frame ares presents (post-VI, as ares draws it) to a
PNG and exits. With `ARES_CAPTURE_HIDDEN` set, ares shows no window and never takes keyboard focus,
so a capture run does not disturb whoever is using the computer, and an error it would show in a
dialog is printed instead, with exit status 1 (nr-8hs0). The hidden mode exists on macOS only, so
`compare_ares_n64` runs only there. And the patch fixes one bug in the RDP renderer ares bundles,
parallel-rdp (nr-ed14, see "LOD_FRAC in one-cycle mode" below); an ares built without that hunk
draws only the background on SetPrimColor and seven of the textured triangle ROMs. An ares already built with the older patch
needs `git checkout .`, the `git apply` above and the `ninja` run again; `compare_ares_n64` refuses
a build without the hidden mode.
ares is a GUI program, so give it its own settings file and tell it to keep running unfocused
(`Input/Defocus=Allow`: otherwise ares pauses while its window is in the background and no
frame ever arrives). Run it hidden with `ARES_CAPTURE_HIDDEN=1` and `Video/Driver=None`: the frame
is taken before the video driver, so nothing is presented and the pixels are those of a windowed
run. The PIF boot code is built into ares; no firmware file is needed. The
ROM must end in `.n64`, `.z64` or `.v64` in lower case (copy a `.N64` first):

```bash
ARES_CAPTURE_HIDDEN=1 ARES_CAPTURE_FRAME=300 ARES_CAPTURE_OUT="$PWD/ares.png" \
  ~/repos/ares/build/desktop-ui/ares.app/Contents/MacOS/ares \
    --settings-file "$PWD/ares-settings.bml" --setting Input/Defocus=Allow \
    --setting Video/Driver=None \
    --no-file-prompt --system "Nintendo 64" rom.n64
```

It prints `SAVED <path> <w>x<h>` and exits 0 (1 if the PNG could not be written).

Frame 300 was used for all nine ROMs: each draws its picture once and goes idle within a few
frames. Most then show a static screen, so any later frame equals the one NESER captures at its
idle loop plus 4 retraces; the 640x480 ROMs alternate Y_SCALE's offset every retrace, so their
frames alternate between two pictures (see "Which golden is which" below). For an animated
ROM, align the two sides' frame counts first, as for mGBA above.

### Which golden is which (nr-k2zh; framebuffer results nr-iyau, 2026-12-07)

NESER keeps two kinds of N64 golden, and ares is compared with each in its own way.

**VI-output goldens**, `roms/n64/automated_tests/golden/*.png`, checked by
`src/n64/integration_tests/golden.rs`: what the video interface outputs, as ares shows it. The
frame is the whole 640-pixel raster of one NTSC field (640x240; PAL 640x288) with the programmed
active area inside it, or the 480 (576) line raster with only the current field's rows lit when
SERRATE is set, and 1x1 black when ORIGIN is 0. The geometry (active area from H_START 108 and
V_START 34 on NTSC, 128 and 44 on PAL) is n64brew's `Video Interface`; the filters (anti-alias
blend by coverage, which for 16 bpp includes the RDP's two hidden bits, dither filter, divot, the bilinear resample in 1/32
steps, 16 bpp read as the top five bits per channel with no bit replication, and the 8-pixel left
and 7-pixel right guard band) are
parallel-rdp's, the renderer ares uses. Twelve are captures from ares at frame 300, made with the
recipe above (`ARES_CAPTURE_FRAME=300`), and NESER matches each with **0 px difference**.
Unmodelled VI features are listed at the top of `src/n64/vi.rs`.
The thirteenth, `ExceptionSyscall.png`, is NESER's own capture: the ROM prints the CP0 registers and
ares starts them at other values than the ROM's PASS rows expect (ErrorEPC 0 and Status
0x34000000 against 0xFFFFFFFF and 0x241000E0, so ares shows FAIL rows), so the text differs; its
VI geometry is the same code as the other twelve. The 640x480 ROMs flip Y_SCALE's offset on every
retrace, so which of two pictures ares shows at frame 300 differs per ROM; the golden tests
settle one retrace less for CPUADD, CP1ADD and FrameBufferCPU32 (`ODD_STATE`). That is a fitted
parity: NESER counts retraces from its idle detection, ares from power-on, so a change that
moves a ROM's idle point by one retrace flips it.  Aligning by counting
retraces from power-on, as ares does, was not tried.

**Framebuffer goldens**, `roms/n64/automated_tests/krom_rdp/golden/*.png`: the raw RDP frame
buffer before the VI (320x240), so the RDP tests do not depend on the VI. ares has no such
capture; compare it after a defined crop and scale with

```bash
python -m scripts.reference_capture.compare_ares_n64 --ares <ares binary> --settings <ares-settings.bml>
```

The Krom RDP ROMs show the buffer with X_SCALE 0x200, so frame buffer pixel (x, y) is at ares
pixel (2x, y + 1) (the first line of the raster is above V_START), frame buffer columns 4 to
316 and rows 0 to 236 are visible (guard band and V_END), and a 16 bpp golden is reduced to its
top five bits per channel (the two 32 bpp buffers, FillRectangle32BPP and RDPTestCPU, are
compared in full). The script compares the 22 ROMs with a 320x240 golden; RDPTex0And1 and
CombinerLongTailConstants are 640x480 and are checked against Krom's console screenshot instead.

Re-run 2026-12-07 (nr-h1l7, ares `99a40a4` with the LOD_FRAC hunk, frame 300, pixels differing of
74,181). angrylion-rdp-plus (`9c8b9ed`) is the tie-break ("The tie-break" below). "Console's" says
whose picture is the console's.

| ROM | differing | why | console's |
|---|---|---|---|
| CopyTextureRectangle16BPP RGBA16B, TLUT RGBA4B, TLUT RGBA8B; FillRectangle32BPP; FillTriangle16BPP; CopyTextureTriangle16BPPRGBA16B; SetPrimColor16BPP; CombinerOverflow; the seven non-YUV Cycle1TextureTriangle16BPP | 0 | | both (but see `krom_rdp/README.md`, "Triangle edges against the console") |
| Cycle1FillTriangle16BPP, Cycle1ShadeTriangle16BPP | 300 each | VI filter on edges | NESER's golden |
| Cycle1FillZBufferTriangle16BPP | 586 | VI filter on edges | NESER's golden |
| FillRectangle16BPP | 1,024 | VI filter on the rectangle's edges | NESER's golden |
| RDPTestCPU | 75-99 | the DPC CLOCK value the ROM prints, a running counter that differs from run to run | neither value can be held to the console |
| Cycle1TextureTriangle16BPPYUV16B | 209 | ares and angrylion convert the diagonal texel where the fraction passes one texel; NESER the floored one (below) | NESER's golden |
| AlphaCompare | 27 | rows 128-131: alpha compare against noise (`dither_alpha_en`), a random threshold that NESER does not model | neither can be held to it pixel for pixel |

**The one-step pixels (nr-no02).** CombinerOverflow (6,426) and AlphaCompare's second row (66) were
one 5-bit step off: the console adds the alpha dither value to the alpha the blender multiplies by,
not only to the one alpha compare tests (n64brew `Reality Display Processor/Pipeline`, "Dither
Shade Alpha"; angrylion `combiner_1cycle`). Krom's console screenshot has NESER's new value, to the
level, at all 6,492 of them.

**YUV16B (nr-no02).** The ROM samples with `sample_type` 1 and `bi_lerp_0` 0. There angrylion (and
ares) take luma and chroma from the first or the diagonal texel by the fractions. Krom's console
screenshot has NESER's value, to the level, at all 209 pixels and angrylion's at none, so NESER
keeps the floored texel. n64brew names the two bits (`Reality Display Processor/Commands`, Set Other
Modes) and does not say which texel the conversion reads. Why the references differ from the
screenshot is not established.

#### LOD_FRAC in one-cycle mode (nr-ed14)

The cause of the empty captures was ares itself, not the capture hunk or the settings. SetPrimColor
and the seven non-YUV Cycle1TextureTriangle ROMs draw in one-cycle mode with an alpha of
`texel0 alpha * LOD_FRAC` and blend by that alpha. parallel-rdp (`combiner_uses_lod_frac` in
`rdp_renderer.cpp`, the same on its own master on 2026-12-07) asks for LOD_FRAC only in two-cycle
mode, so in one-cycle mode it was never computed, the alpha came out 0 and every shape blended
into the background. Replacing that multiplier with the primitive alpha in SetPrimColor's commands, inside ares,
brought the shapes back. The patch's hunk makes one-cycle mode look at the second combiner, the one
that mode runs; angrylion (`rdp.c`) does the same. With it, the eight captures are usable: nr-ed14's
pixel counts were exactly the ones nr-iyau measured between NESER and angrylion, and the other
ROMs' counts did not change (RDPTestCPU's varies from run to run).

**The VI.** On the four "VI filter" ROMs (Cycle1FillTriangle, Cycle1ShadeTriangle,
Cycle1FillZBufferTriangle, FillRectangle16BPP) what differs is the VI's anti-aliasing, which the
raw frame buffer golden does not have. NESER's 640x240 VI output equals the ares capture with 0 differing pixels (nr-l6u1; the
four VI-output goldens above pin it; Cycle1ShadeTriangle's since nr-8rpx, once nr-h1l7 had its
frame buffer right). Before nr-l6u1 the other three differed on 849, 1,665 and 2,490 pixels
because `src/n64/vi.rs` read a 16 bpp pixel's two hidden coverage bits as 0.

A CPU write leaves the hidden bits as they are, in NESER as in both renderers; n64brew does not say
what it does to them on the console. A halfword the RDP never wrote is where the renderers differ:
ares's reads 3, angrylion reads the halfword's lowest bit twice over. NESER's depth test follows
angrylion, so a Z buffer the CPU cleared holds the dz angrylion reads (nr-zi1w); its colour image and
video interface reads stay at 3, the value the goldens captured from ares are pinned on.

#### The tie-break

angrylion-rdp-plus settles whose pixel is right. From the repository root, one command replays a
ROM's RDP commands through it and lists the pixels that differ from NESER's frame buffer (nr-yhds):

```bash
python -m scripts.reference_capture.compare_angrylion_n64 Cycle1TextureTriangle16BPPYUV16B320X240
```

Name a Krom RDP ROM or give a ROM file; with neither, every ROM in
`roms/n64/automated_tests/krom_rdp` runs (about 15 s once built). `--pixels N` lists more than the
first 10 differing pixels of an image, and `--steps N` gives a ROM longer to reach its first Sync
Full. It needs `git`, `cc`, `c++` and `cargo`; the first run
fetches angrylion at the pinned commit into `target/angrylion/` (its source is not in this tree: it
carries the MAME licence, which forbids commercial use). Exit status 0 means every pixel agrees; a ROM that cannot be compared gets one line saying so and
exit status 1.

NESER runs the ROM up to the first Sync Full and dumps the commands, with RDRAM before and after
them (`n64_run <rom> --rdp-dump <dir>`); `angrylion_replay.c` runs the same commands on the same
RDRAM, and every colour image the list draws into is compared, the Z buffer included when the list
clears it as one. The comparison is of the frame buffer before the VI, and of RDRAM's visible bits,
not the hidden coverage bits. What it cannot judge: anything after the first Sync Full, what the
CPU writes afterwards (RDPTestCPU's text), and a list whose data the CPU or RSP rewrites between
its parts. Pixels the RDP draws from noise differ without a fault (AlphaCompare's rows 128-131).

As of nr-7xqo the other difference is YUV16B's 209 pixels (above).
