# Making the N64 core fast without giving up low-level emulation

Status: research, 2026-12-09. The navigator's decisions of 2026-12-10 are in section 8: web first,
no recompilers, a real timing model early, SIMD chosen by benchmark, wasm threads and a GPU RDP
decided later. Decided on 2026-12-14, after the single-threaded work was measured (section 8.2): no
wasm threads and no GPU RDP for now.

Sections 1, 2 and 6 describe the core as it was before that work; section 8.2 has its speed now.

## 1. Summary

- **Where the time goes depends on the game.** Two games were measured on an Apple M5 Pro (section
  2):

  | | N64brew Game Jam 2024 (homebrew) | Super Mario 64 (commercial) |
  |---|---|---|
  | Gameplay speed | 74% of real time | 46% of real time |
  | Slowest second | 44% | 37% |
  | Largest costs | the VR4300 interpreter and the per-instruction glue around it, about 73% together | the VI picture filter 31%, the RDP 21%, the CPU 21%, the RSP 15% |

- **The cheapest large win is in the VI.** Super Mario 64 turns on the VI's anti-alias, divot and
  dither filters. NESER's scan-out recomputes the filter for the same frame-buffer pixel about six
  times per field. Filtering each line once (4.10) is exact, small, and should be worth about 1.3×
  on Super Mario 64 alone.
- **No exotic technique is needed for full speed in either game.** These changes keep the emulation
  exactly as it is and all work on the web build too:
  1. a batched run loop;
  2. a pre-decoded ("cached") interpreter;
  3. a SIMD RSP vector unit;
  4. an RDP pixel pipeline specialised per primitive;
  5. the VI line filter.

  The model in section 6 predicts 2.5× for the game jam and 2.9× for Super Mario 64. That puts both
  games' slowest seconds just above full speed.
- **Recompilers are ruled out** (navigator, 2026-12-10: web first, no recompilers). In Super Mario
  64 the CPU is only a fifth of the time, so a JIT would have given about 1.2× there. The design
  study stays in 4.4 for the record.
- **The RDP and RSP matter more in commercial games.** In Super Mario 64 they take 21% and 15% of
  the time, which supports RDP threads and a SIMD RSP. A GPU RDP (4.9) is still not needed for full
  speed in either measured game.
- **Some work helps every console.** A run-until-event API on the platform layer, pre-decoded
  interpreters, SIMD in the wasm build, and a benchmark and profiling harness would benefit NES,
  SNES, GB and GBA as well (section 7).
- **Better timing also means less work.** The core now counts every VR4300 instruction as one
  cycle. Modelling the real stalls (cache misses, multiply/divide latency, RDRAM) would make it more
  accurate *and* cut the number of instructions emulated per second (section 4.6).

## 2. Measurements

### 2.1 Speed

The speed comes from the release binary's own benchmark:

```bash
cargo build --release --bin n64_run
./target/release/n64_run roms/n64/homebrew/gamejam2024.z64 --speed 10
```

The binary was built with fat LTO and one codegen unit, as `[profile.release]` sets. Published
releases are also profile-guided (nr-qwhh.30), so they may run somewhat faster than the figures
below. All runs were on a quiet machine (load average under 4 on a 12+ core host; the emulator is
single-threaded).

| Game | Scene | Console time | Average speed | Slowest second |
|---|---|---|---|---|
| Game jam | Boot, logos and title screen (no input) | 10 s | 67% | 44% |
| Game jam | The full test path to 64Beats, then playing it (the presses from `the_game_jam_plays_a_minigame`) | 80 s | 74% | 44% |
| Super Mario 64 | Boot to the title screen with the Mario head (no input) | 10 s | 54% | 44% |
| Super Mario 64 | Title, file select, Lakitu's intro, then the camera sweep over the castle grounds | 80 s | 46% | 37% |

The Super Mario 64 run used these presses:

```text
--press START@560000000-580000000 --press A@1000000000-1020000000
--press A@1500000000-1520000000 ... (A every 400 M steps up to 3900000000)
```

It reaches the castle grounds at about 42 s of console time. Screenshots checked the scenes at each
console second. Super Mario 64 boots and runs correctly in NESER.

Full speed means 93.75 M CPU cycles per second. Because the core counts one cycle per instruction,
that is also 93.75 M instructions per second. In the game jam the core manages about 70 M per
second, roughly 65 host clock cycles per emulated instruction, glue included.

### 2.2 Where the time goes

Each scene was sampled with macOS `sample`, 15 s at 1 kHz. Self time is grouped by the module of
the function on top of the stack. The gameplay samples started at about 50 s of console time: in
64Beats for the game jam, on the castle grounds for Super Mario 64.

| Block | Game jam title | Game jam gameplay | SM64 title | SM64 gameplay |
|---|---|---|---|---|
| VR4300 (`cpu::*`: step, decode, memory, special, CP0, caches) | 50.7% | 53.8% | 24.3% | 20.6% |
| Per-instruction glue (`N64Console::run_tick`, `N64::step` with the inlined `SystemBus::tick`, the driver loop) | 18.0% | 19.7% | 11.6% | 11.7% |
| RDP (`rdp::*`: pixel, combine, sample, fill_rectangle, ...) | 16.3% | 11.3% | 12.5% | 21.2% |
| RSP (`run_rsp` with the inlined scalar core and vector unit, DMA) | 10.2% | 9.4% | 20.7% | 15.2% |
| VI scan-out (`vi::*`: fetch, filter, scan_out) | 4.1% | 5.2% | 30.4% | 30.9% |
| Bus register accesses and the rest | 0.6% | 0.6% | 0.5% | 0.4% |

Shares hide that the games differ in total cost. The table below converts them into host seconds
spent per second of console time (share ÷ speed). Gameplay only:

| Block | Game jam (74%) | Super Mario 64 (46%) |
|---|---|---|
| VR4300 | 0.73 s | 0.45 s |
| Glue | 0.27 s | 0.25 s |
| RDP | 0.15 s | 0.46 s |
| RSP | 0.13 s | 0.33 s |
| VI | 0.07 s | 0.67 s |
| **Total** | **1.35 s** | **2.17 s** |

What the comparison shows:

- **The VI.** The VI costs ten times as much in Super Mario 64, because the game turns on the
  anti-alias, divot and dither filters, which the game jam's libdragon setup leaves off. 86% of the
  VI time is in one function, `vi::Fetch::filtered` (section 4.10).
- **The RDP and RSP.** They cost about three times as much in Super Mario 64: Nintendo's Fast3D
  microcode, textured and Z-buffered 3D on every frame, with the anti-aliased coverage the VI
  filter then reads.
- **The CPU.** Super Mario 64's CPU costs less in absolute terms, although both games run 93.75 M
  instructions per console second. A likely explanation is that libultra's idle thread spins in a
  tight loop of cheap instructions, while the game jam's waits poll RCP registers through the bus.
  This is not verified: an idle-loop counter (section 9, step 1) would settle it, and it would also
  make Super Mario 64 a good candidate for idle-loop skipping (4.7).
- **The glue.** The per-instruction glue costs the same in both, as expected: it is paid per
  instruction, whatever the instruction.

How to read the tables:

- **Inlining blurs the edges.** LTO inlines across modules, so `Vr4300::step` contains the inlined
  address translation, I-cache lookup, decode and CP0 Count tick. `N64::step` contains the inlined
  `SystemBus::tick`.
- **Other games will differ again.** The libretro profiles show how far it can go: with an
  interpreted RSP and angrylion, "the RDP eats up 70% of the profile" in Super Mario 64 (libretro,
  2016). That RDP was older and different, but the point stands: profile more games before ranking
  late work.

### 2.4 In the browser, and the benchmark's baseline

`n64_bench` (nr-99pa.1) measures two fixed scenes the same way every time, natively and in a hidden
Chrome, and is the "before" every later part of the work is measured against:

```bash
scripts/fetch_n64_homebrew.sh                                  # once, for 64Beats
cargo run --release --bin n64_bench -- --mario <Super Mario 64 (USA)>
```

**Before you measure** (nr-yt7b). Fetch the game jam, then save the build you compare against
before touching the source:

```bash
cargo run --release --bin n64_bench -- --save-build target/n64-bench/before
```

`target/n64-bench/before/n64_bench` takes the same options and builds nothing, so its figures are
that build's whatever the source says by then. Save with `cargo run`, as above, since an already
built binary would be paired with a browser build of the source as it is now, and do not edit while
the save runs. For a change
to the RSP, keep the recorded tasks once and replay them in both builds, which takes no scene and
no ROM and suffers far less from the machine's load than two full runs:

```bash
target/n64-bench/before/n64_bench --mario <file> --keep target/n64-bench/rsp
cargo run --release --bin n64_bench -- --replay target/n64-bench/rsp/64beats.rsp \
    --replay target/n64-bench/rsp/mario.rsp --against target/n64-bench/before
```

A kept file is read only while the recorded RSP state keeps its layout: a change that adds or moves
a serialized field needs a new recording and cannot be compared this way. A native difference of a
few percent can come from how the binary was compiled (nr-99pa.15), so confirm it in the browser.

- **The scenes.** *64Beats* is the game jam's test path to 64Beats and then playing it, with the
  presses of `the_game_jam_plays_a_minigame`; *Mario, castle grounds* is Super Mario 64 (USA) with
  the presses in 2.1. Both run 80 s of console time from the end of the boot, as in 2.1, and are
  defined once, in `src/n64/bench.rs`.
- **Both places step the same code.** A scene is played a console second at a time by the same
  Rust (`SceneRun`, one run tick per instruction as the desktop does); only the clock differs
  (`Instant` natively, `performance.now()` in the page). The browser build is the shipped one
  (`wasm-release`, `wasm-opt -O3`, one thread; without SIMD until nr-99pa.8, with SIMD128 since) with the function names kept and the
  bus's `run_rsp` kept out of line, as the native build keeps it.
- **Where the browser's time goes** comes from Chrome's sampling profiler (1 kHz, the whole scene),
  grouped by the module of the function on top of the stack as in 2.2: `n64::cpu`, `n64::rsp`
  (with the bus's `run_rsp`), `n64::rdp` and `n64::vi`; everything else is glue (the console's
  run tick with the inlined `N64::step` and `SystemBus::tick`, the bus, the scene loop, garbage
  collection). Idle time is left out.

The baseline, 2026-12-10, Apple M5 Pro, Chrome 158, the build of nr-99pa.1:

```text
Scene                   native              browser (Chrome)
64Beats                 81%  slowest 47%    57%  slowest 32%
Mario, castle grounds   48%  slowest 38%    35%  slowest 21%

Where the browser's time goes
                        CPU   glue  RSP   RDP   VI
64Beats                 42%   20%   8%    25%   5%
Mario, castle grounds   18%   12%   14%   23%   33%
```

What it shows:

- **The browser runs at about 70% of the native speed** in both scenes (57/81 and 35/48). Its
  slowest second falls further in Super Mario 64 (21% against 38%).
- **The browser's mix is close to the native one** (2.2): the CPU and glue carry 64Beats, the VI
  and RDP carry Super Mario 64, and the VI's 33% is Super Mario 64's largest block. The web-first
  order of work in section 9 stands.
- **The RDP weighs more in the browser** than natively in 64Beats (25% against 11%): its per-pixel
  pipeline (`pixel`, `combine_cycle`, `sample`) is where wasm without SIMD loses most.
- **The machine must be quiet.** An earlier run the same morning, with other builds running (load
  average about 11), gave 64Beats 65% natively and 46% in the browser. Compare runs made under the
  same load only; CI compares a change with main on the same kind of runner for that reason, and
  warns only past 5%.

### 2.3 What the code does per instruction today

These costs are what the optimisations below remove:

- **Frontend.** The frontend calls `Emulator::run_tick()` once per VR4300 instruction, through the
  platform layer's `Console` dispatch. Each call:
  - checks the VI frame counter;
  - calls `queue_audio`;
  - returns a `u8` cycle count.

  The native frame runner also borrows the audio `RefCell` and polls for samples after every
  instruction (`src/frontends/native/frame_runner.rs`).

  Since nr-99pa.6 the N64's frontends run it a batch at a time instead (4.1), and this applies only
  to the other consoles.
- **`N64::step`.** It runs one CPU step, then `SystemBus::tick`, which calls the RSP's
  `needs_tick`/`bank` and compares owed cycles against the next device deadline. It then re-reads
  the MI interrupt line into CP0.
- **`Vr4300::step`.** In order, it:
  1. checks for a pending interrupt;
  2. translates the PC through segments and the TLB;
  3. looks up the I-cache;
  4. decodes the instruction from scratch with nested `match`;
  5. runs it;
  6. ticks Count.

  A cached load or store swaps the D-cache out of `self` with `mem::replace` around the access.
- **RSP.** Each RSP instruction is fetched from IMEM as big-endian bytes and decoded from scratch.
  The vector unit keeps its registers as `[[u8; 16]; 32]` big-endian bytes and its accumulator as
  `[i64; 8]`, and processes every operation lane by lane in scalar loops. Every operand is built
  with `from_be_bytes` per lane.
- **RDP.** Each pixel re-extracts mode bits from the 64-bit Other Modes and Combine words and calls
  through closures for texture coordinates. `Triangle::coverage` allocates a `Vec<u8>` per row.
  Since nr-99pa.11 the modes are decoded once per primitive (4.8).
- **VI.** Once per field, the scan-out re-runs the anti-alias or dither filter for the same
  frame-buffer pixel about six times (section 4.10).

## 3. What "low-level and hardware accurate" lets us change

Every technique below is judged against NESER's first principle. Three classes:

- **Exact.** The emulated machine is unchanged: every register, memory byte, interrupt and cycle
  count is what the current interpreter produces. Proof is a lockstep comparison against the
  interpreter (section 5.1) plus the existing suites (nemu64-test, Krom's tests, golden frames).
- **Exact by construction, needs care.** The technique can be exact but has known traps. Each one
  names its trap.
- **Approximation.** It trades observable behaviour for speed. It is listed so the trade is
  visible, and is not recommended.

Shortcut (HLE) microcode emulation, which replaces the RSP's work with hand-written graphics and
audio code, is out of scope. It is not discussed further.

Two facts about today's core matter for what counts as a loss:

- **Timing is already approximate.** The VR4300 charges the costs nr-99pa.10 measured
  (`src/n64/cpu/mod.rs` lists them) and one cycle for everything else. The RDP runs
  each command to completion when it is fetched. A technique that keeps today's timing loses
  nothing. A technique that makes timing more real is an accuracy *gain*.
- **The VR4300 caches are emulated with their coherence rules.** The I-cache in particular is only
  coherent through the CACHE instruction or a refill. This is what makes a recompiler's code cache
  exact: compiled code can be keyed to what the I-cache holds, which is what the hardware executes
  (section 4.4).

## 4. Approaches

Speed-ups are given two ways:

- on the block's own time ("CPU time ×3");
- and, where possible, on the whole emulator, using both games' gameplay profiles in section 2.2 (Amdahl's
  law: the rest stays as it is).

The ranges are estimates from comparable emulators and from the code. Only the profile itself is
measured.

### 4.1 Batched run loop

**What it is.** Run the core until the next event, not one instruction per call. The bus already
works out `due`, the cycle at which the next device has something to do. The idea:

- Give `N64` a `run_until(deadline)` that loops CPU steps with no frontend involvement until:
  - a device is due;
  - the RSP needs ticking;
  - an interrupt changes;
  - or a frame is complete.
- The frontend calls it once per frame, or once per audio buffer.
- `queue_audio`, the frame-counter check and the `RefCell` audio borrow then run once per batch.

**Class.** Exact. Nothing the machine sees changes; only how often the host looks at it.

**Speed.** It removes most of the glue's 18–20%, about **1.2× overall**. It also lets the compiler
keep the CPU loop hot and inlined, which usually gives a further few percent.

**Pros.**
- Small, mechanical and low-risk.
- A prerequisite for every faster CPU technique: a JIT block can't return to the frontend after
  every instruction.

**Cons.**
- The platform layer's `run_tick` contract ("one instruction, return its cycles as `u8`") is shared
  by all consoles, the debuggers, the recorder, headless capture and the web console. Batching is
  added beside it (section 7.1), not instead of it.

**Built in nr-99pa.6** for the N64 (`N64::run` in `src/n64/system.rs`, `N64Console::run_batch`
and `run_frame` in `src/n64/console.rs`):

- **A batch per frontend call.** The desktop's frame runner, the page and `n64_bench` run a batch
  that ends after the step in which the VI ended a frame or the AI played its first sound, at the
  blank-screen fallback's cycle, or at the caller's step budget (`n64_bench` ends one where its
  presses are read). The picture and the sound are taken once per batch, exactly as a step at a time
  took them. `run_tick` is a batch of one instruction, so headless capture, autorun and the tests
  that need instruction granularity are unchanged.
- **The CPU alone between events.** While the RSP is idle and the CPU's interrupt line already
  shows MI's, the batch steps the CPU and only counts the cycles the devices are owed, until one is
  due. A write to an RSP, RDP or stub register makes the devices due at once, as a device
  register's access already did, so the step that could start the RSP or move MI's line ends the
  stretch and is finished as `N64::step` finishes it. Advancing the devices at any cycle is exact,
  so the earlier catch-up changes nothing. Since nr-99pa.22 a read of an RSP, RDP or stub register
  no longer does this: it can do neither.
- **Exact.** `n64_lockstep --candidate batched` finds no difference from the interpreter on
  nemu64-test, Krom's 124 ROMs, 64Beats and Mario, castle grounds; CI now runs its lockstep job on
  this candidate. Both sides of that check run on the changed bus, so it proves the batch equals
  stepping that bus, not that the bus equals the one before. That rests on catching the devices up
  early being exact, as `catch_up` already assumed (a device event fires only when the owed cycles
  cross its due cycle, and an early advance crosses none), and on the N64 suites and golden frames,
  which pass unchanged.

Measured with `n64_bench --mario`, 2026-12-11, Apple M5 Pro, Chrome 158, before (main at
nr-99pa.5) and after, on the same machine (load average 3–4 before, 2.5–3 after):

```text
Before                  native              browser (Chrome)
64Beats                 78%  slowest 44%    63%  slowest 33%
Mario, castle grounds   65%  slowest 50%    51%  slowest 39%

After                   native              browser (Chrome)
64Beats                 94%  slowest 49%    76%  slowest 37%
Mario, castle grounds   73%  slowest 54%    59%  slowest 43%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 43%   21%   9%    26%   1%
64Beats, after                  46%   12%   10%   31%   1%
Mario, castle grounds, before   24%   18%   22%   33%   3%
Mario, castle grounds, after    26%   10%   24%   37%   3%
```

- **About 1.2× in the browser** (64Beats 63% → 76%, Mario 51% → 59%) and natively (78% → 94%,
  65% → 73%), as the estimate above said.
- **The glue fell by about half, not to a few percent.** In Chrome nearly all that is left is the
  batch loop itself (`N64Console::run_batch`, 10% of 64Beats): one call into the CPU per
  instruction, and the full step taken whenever the RSP runs, which is 15% of 64Beats' steps.
  Stretches of the CPU alone are short, 37 steps on average, because the games touch RCP registers
  that often. Taking the call out means a CPU that runs a block of decoded instructions itself (4.2,
  nr-99pa.14); the RSP's pacing per step is the per-access work of nr-99pa.18. Moving the loop into
  `Vr4300` was tried and changed nothing: the compiler inlined it back.
- **`n64_bench` slightly overstates the loop's cost against the desktop's.** Its scenes also end a
  batch every 1024 steps, where their presses are read, which the desktop's frame runner does not;
  batches end at every audio sample (about every 2,100 cycles) anyway, so the difference is small.

### 4.2 Pre-decoded ("cached") interpreter, for the CPU and the RSP

**What it is.** Decode once, run many times.

- **CPU.** Each emulated I-cache line keeps, beside its 8 words, 8 pre-decoded entries: an enum
  or a handler function pointer, plus the register indices and immediates. They are filled when
  the line is filled. The fetch path then becomes "line valid and tag matches → run the entry".
  - A refill or a CACHE invalidate is the only way a line's words change, so it is also the only
  invalidation needed.
  - Uncached execution (KSEG1, used at boot and by some loaders) stays on the plain decode path.
- **RSP.** Keep `[Decoded; 1024]` for IMEM, re-decoded for the words an IMEM write or an SP DMA
  into IMEM touches.

Gopher64, an interpreter-only Rust N64 emulator, does both (verified in its source:
`src/device/cache.rs` decodes on `icache_fill`; `rsp_cpu.rs` keeps 1024 pre-decoded IMEM
instructions).

**Specialise on mode.** A pre-decoded entry can also bake in what is constant for the
instruction:

- the 64-bit-instruction legality check, which today runs on every instruction in user mode;
- the sign-extended immediate;
- the branch target.

Store which mode an entry was decoded for (kernel or user, FR bit, reverse-endian), and re-decode
if it changes.

**Class.** Exact. The decoded entry is a pure function of the instruction word and mode. The cache
already decides which words run.

**Speed.** Typical for this step in other emulators is 1.5–2.5× on CPU time, minus whatever LLVM
already hoists today. On its own that is **1.2–1.45× overall** in the game jam and 1.1–1.15× in
Super Mario 64, where the CPU is a fifth of the time. The RSP
gains less from pre-decoding than from SIMD (4.3).

**Pros.**
- Works unchanged on wasm.
- Keeps one execution engine, so there is nothing to keep in step.
- Builds the block-discovery and invalidation machinery a JIT needs later (4.4).

**Cons.**
- Memory: 512 lines × 8 entries.
- The I-cache model gets a second representation that must never drift from the words. The
  lockstep harness (5.1) and a debug assertion cover this. (Built without a second copy: see
  *Built in nr-99pa.14* below.)

**Built in nr-99pa.14** for the VR4300 (`src/n64/cpu/decode.rs` and `run.rs`) and in nr-99pa.15
for the RSP (below).

- **A decoded entry per I-cache word** (`Decoded`), made when the line is filled and when a state
  is loaded. It holds the word and what follows from the word alone: the registers each kind of
  interlock would make it wait for, whether it reads Count, is 64-bit only, or ends a line's run.
  The line keeps only the entries, so there is no second copy to drift from the words, and no mode
  is baked in, so no mode change invalidates anything. A save state still holds the eight words.
- **A run through a line** (`Vr4300::run_steps`, which `N64::run` calls for the stretches the CPU
  runs alone). The interrupt check, the address translation and the line lookup are made once, and
  the entries are then taken one after the other, each still a whole step: interlock, execution,
  exception, Count and Random, and the check whether a device is due. A run ends at the line's end,
  a jump, an exception, a pending interrupt, or before any COP0 instruction or CACHE, which are the
  ones that can change what the next fetch sees.
- **Exact.** `n64_lockstep --candidate batched` (whose reference never takes a line's run) finds no
  difference on nemu64-test, Krom's 124 ROMs, 64Beats and Mario, castle grounds. A hash of the
  whole machine every million steps over the same runs was the same as main's build's.

What paid and what did not, measured on 64Beats:

- **The decoded entry alone gained nothing**, in host cycles natively or in seconds in Chrome. The
  classification it saves was already cheap, and so were `step`'s other checks: a build with the
  alignment, reverse-endian, Count and late-store-log work removed was no faster either.
- **The line run gained about 7% in all**, and inlining `execute` into it about as much again.
  Inlining `memory` as well added nothing.
- **Executing runs of simple instructions as blocks was not built.** Runs of them average about
  1.4 instructions in both scenes, so the entry cost would be paid nearly every other instruction.

Measured with `n64_bench --mario`, 2026-12-13, Apple M5 Pro, Chrome 158, main at nr-99pa.13 and then
this bead, one after the other (load average 4–10):

```text
Before                  native              browser (Chrome)
64Beats                 139%  slowest 69%   111%  slowest 56%
Mario, castle grounds   96%  slowest 69%    76%  slowest 58%

After                   native              browser (Chrome)
64Beats                 152%  slowest 66%   124%  slowest 59%
Mario, castle grounds   106%  slowest 76%   84%  slowest 58%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 55%   14%   11%   17%   2%
64Beats, after                  55%   10%   13%   20%   2%
Mario, castle grounds, before   39%   12%   27%   18%   4%
Mario, castle grounds, after    39%   10%   27%   20%   4%
```

- **About 1.1× on both scenes, in both places**, below this section's estimate of 1.2–1.45×.
- **The CPU's time fell by about 10% in the browser** although its share is unchanged, because the
  whole run got shorter: 39.6 s to 35.5 s on 64Beats and 41.0 s to 37.1 s on Mario (80 s of
  console time divided by the speed, times the share).
- **The glue fell from 10.1 s to 6.5 s and from 12.6 s to 9.5 s.** The call per instruction from
  4.1 is gone while the CPU runs alone; what is left is mostly the whole step taken while the RSP
  runs (nr-99pa.18). `n64_bench` keeps `run_steps` out of line in the browser build, as it does
  the `run_rsp` functions, or Binaryen would inline it and the CPU's time would be counted as glue.
  Both are named once, in `bench::FRAMED`, and the build fails if one has no frame (nr-8562).

**The RSP, built in nr-99pa.15** (`src/n64/rsp/decode.rs`).

- **An eight-byte entry per IMEM word:** which arm of the interpreter runs it, its register fields,
  and its immediate as the instruction reads it (branch targets resolved). The table is not part
  of a save state.
- **Stale until run.** Whoever writes IMEM (the CPU through the bus, SP DMA, the replay) marks the
  words it wrote stale, and a stale entry is decoded when the program counter reaches it, through
  the interpreter's own jump table. Debug builds hold every entry to the word in IMEM.
- **Exact.** A hash of the whole machine at every lockstep checkpoint on nemu64-test, Krom's 124
  ROMs, 64Beats and Mario, castle grounds is the same as main's build's, and the RSP tasks main's
  build recorded replay to exactly the same ends. `n64_lockstep` alone cannot show this, as both
  its sides run the same RSP.

What did not pay, measured on one recording of both scenes' tasks: a cached entry checked against
the IMEM word on every fetch (10% slower natively, 8 to 15% in Chrome; MIPS fields cost next to
nothing to extract); handler function pointers (about 75% slower in Chrome); and giving the hot
vector ops and LWC2/SWC2 kinds their own jump-table arms (slower natively: `step` grew). The estimate
in 8.1.1 that pre-decoding would be at least as large a win as SIMD was wrong.

Measured with `n64_bench --rsp --mario`, 2026-12-13, Apple M5 Pro, Chrome 158; before is main at
70908092, after this bead, in the order before, after, after, before (load average 3–4.5):

```text
RSP alone (replayed tasks)     native                    browser (Chrome)
                               before        after       before          after
64Beats                        2,046–2,083   2,045–2,082 2,858–2,884 ms  2,511–2,528 ms
Mario, castle grounds          7,064–7,117   7,063–7,170 10,152–10,160   9,336–9,499

Scene                          native                    browser (Chrome)
                               before        after       before          after
64Beats                        142–143%      145%        121–123%        123–126%
  slowest second               63–67%        67–68%      57–60%          60–61%
Mario, castle grounds          100%          102–103%    84–85%          86–88%
  slowest second               71–72%        68–73%      60–61%          62–64%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 55%   10%   12%   20%   2%
64Beats, after                  56%   10%   12%   20%   2%
Mario, castle grounds, before   39%   9%    28%   20%   4%
Mario, castle grounds, after    40%   10%   26%   20%   4%
```

- **In the browser the RSP takes 12% less time on 64Beats' tasks and 7% less on Mario's.** In the
  whole game that is about 2% on Mario, and within noise on 64Beats.
- **Natively `n64_bench` shows no change.** A separate tool replaying one recording gave 3 to 6%
  less, so the native figure depends on how the binary happens to be compiled.

### 4.3 RSP vector unit in SIMD and a better data layout

**What it is.** The vector unit is 8 lanes of 16 bits. That is exactly one 128-bit register on
every host NESER runs on:

| Host | SIMD register |
|---|---|
| Apple Silicon | NEON `int16x8_t` |
| x86_64 | SSE2 to SSE4.1 `__m128i` |
| WebAssembly | SIMD128 `i16x8` |

The changes:

- Store the 32 vector registers host-endian as `[[i16; 8]; 32]` and swap bytes only at LxV/SxV.
- Split the 48-bit accumulator into three 16-bit planes (high, mid, low) of 8 lanes each, as CEN64
  and ares do.
- Then each multiply family becomes a handful of `mulhi`/`mullo`/`add`/`compare` vector operations
  instead of 8 scalar 64-bit iterations.

Prior art:

- CEN64: hand-written SSE (`arch/x86_64/rsp/*.h`).
- ares: an SSE4.1 path beside a scalar reference.
- Gopher64: `std::arch` SSE.
- On ARM, ares and Gopher64 both go through the `sse2neon` translation header rather than
  hand-written NEON.

In Rust:

- `core::arch::aarch64`, `x86_64` and `wasm32` intrinsics behind one small lane type;
- or, once stabilised, `std::simd`, which compiles to all three from one source.
- A scalar implementation stays as the reference, and a fuzzer compares the two on random inputs.
  parallel-rsp keeps such a fuzzer.

**Class.** Exact, as long as the fuzzer and the nemu64-test RSP suite agree. The clamping and
VCO/VCC/VCE rules are bit-exact integer operations; no floating point is involved.

**Speed.** 3–8× on vector-op time is typical. The RSP is 9% of the time in the game jam and 15% in
Super Mario 64, so about **1.05–1.1× overall** in the first and **1.1–1.15×** in the second.

**Pros.** Self-contained; it helps the wasm build directly once SIMD128 is enabled (7.3).

**Cons.**
- Three code paths (NEON, SSE, wasm), unless `std::simd` or a portable wrapper is used.
- Every vector opcode needs fuzz coverage.

### 4.4 Dynamic recompilation (JIT) of the VR4300

> **Ruled out (navigator, 2026-12-10):** no recompilers, and only improvements that benefit the web (section 8). Kept as research for the record.

**What it is.** Translate runs of guest MIPS code into host machine code, cache the result and jump
into it. This is the technique behind every fast N64 emulator. ares, the most accuracy-focused
one, does it without leaving low-level emulation. Its design (`ares/n64/cpu/recompiler.cpp`, whose
header comment documents it) is the model to follow:

- **Blocks.** A block is a linear run ending at:
  - a 4 KiB section boundary;
  - an indirect jump;
  - a breakpoint;
  - or a write that changes Count/Compare.
- **Specialisation key.** Blocks are keyed on the mode state they were compiled under:
  - privilege and addressing mode;
  - FPU enable, FR and rounding mode;
  - reverse-endian;
  - whether GP/SP point into cached RDRAM.

  Per-instruction mode checks become compile-time choices.
- **I-cache accuracy.** Only code that runs from cached RDRAM, with the I-cache coherent, is
  compiled. Everything else is interpreted. The block emits a one-compare I-cache tag guard at
  entry and at each line boundary, with a slow path that fills the line. I-cache behaviour stays
  exactly as interpreted.
- **Cycles.** Cycles are summed at compile time and written back only at branches, helper calls
  and block exits.
  - A block must not run past the next scheduled event.
  - ares bounds the drift by synchronising at least every 4096 cycles. NESER would make it exact
    by checking the remaining budget at block entry and interpreting the block instead if it
    would cross the deadline.
- **Invalidation.** It is per 4 KiB section and line-aware, triggered from:
  - CPU stores;
  - cache-line write-backs;
  - PI DMA into RDRAM.

  If the running block is hit, it ends at the next instruction.
- **Interpreter.** The interpreter stays as the reference and the fallback for rare paths: cache
  misses, odd opcodes and exceptions.

**Exceptions.** Exceptions stay precise:

- Each instruction that can fault (loads, stores, overflow arithmetic, TLB-mapped accesses,
  coprocessor-unusable) exits through a side path that sets PC, `in_delay_slot` and Count exactly
  as the interpreter would.
- Interrupts are taken at block boundaries. That is exact only if the block also ends wherever an
  interrupt could become pending. The block budget check ensures it does: the scheduler knows when
  the next interrupt source is due.

**Memory accesses.** Loads and stores stay exact without host "fastmem" tricks:

- KSEG0 and KSEG1 addresses translate at compile time when the base register is known.
- Otherwise a software page table (an array of 4 KiB pages pointing at RDRAM or at a slow-path
  marker) resolves the address in a few instructions.
- The D-cache must be honoured, because its write-back behaviour is observable. A cached access
  inlines the D-cache tag check, like ares's I-cache guard, and takes a slow path on a miss.

Host-MMU fastmem (mapping guest memory into host virtual memory and catching faults) works only
natively, fights the D-cache model, and is not recommended.

**Backends in Rust:**

- **dynasm-rs.** It emits x86_64, aarch64 and riscv from assembly written in Rust source, with near
  zero compile latency. It has no IR or register allocation of its own, so one backend is written
  per host architecture. Dillonb's N64 emulator moved its recompiler to a Rust crate on it (dgbir:
  an SSA IR with linear-scan allocation and x86_64/aarch64 backends).
- **cranelift-jit.** It brings an optimising IR and register allocation for free, but its README
  calls it "extremely experimental" and its compile latency is much higher. A 2025 report of
  nondeterministic failures on Apple Silicon traced to missing `MAP_JIT` handling closed with the
  fix unmerged. Check this before relying on it.
- **Apple Silicon.** Generated code must live in `MAP_JIT` memory, with per-thread write
  protection toggled around emission (`pthread_jit_write_protect_np`) and the instruction cache
  flushed. A notarised app needs the `com.apple.security.cs.allow-jit` entitlement. iOS does not
  allow third-party JIT at all.
- **WebAssembly.** Neither backend emits native code inside wasm. The browser route is generating
  wasm modules at run time and instantiating them, as v86 does for x86: hot pages are compiled
  asynchronously into one module each. That is a separate, second backend. No N64 emulator is known
  to do it.

**Class.** Exact by construction, needs care. The traps are:

- precise exceptions in delay slots;
- block budgets around Count/Compare;
- invalidation from every writer (CPU, D-cache write-back, PI, SI and RSP DMA into RDRAM; a
  CACHE instruction on the I-cache);
- mode changes mid-block.

The mitigation is lockstep differential testing against the interpreter (5.1) on every test ROM
and game, as ares, parallel-rsp and Dillonb's emulator all do with their own compare harnesses.

**Speed.** A JIT of this kind typically runs guest code 4–10× faster than a well-written
interpreter. Accuracy guards (I-cache and D-cache checks, exact budgets) put NESER's JIT at the
lower end. None of the accurate emulators publishes a JIT-versus-interpreter figure.

- On its own, 5× on CPU time gives **about 1.75× overall** in the game jam, but only about 1.2× in
  Super Mario 64.
- With the batched loop, **2.4–2.9×** (CPU at 4–10×).

**Pros.**
- The biggest single lever.
- The design is proven to keep LLE accuracy (ares).

**Cons.**
- The largest build and verification cost of any approach, one backend per host architecture, and
  no wasm benefit.
- A macOS entitlement and signing change.
- A permanent second execution engine to keep in step.
- A class of bugs (stale code, wrong exception state) that only differential testing catches.

### 4.5 RSP recompiler

> **Ruled out (navigator, 2026-12-10):** no recompilers (section 8). Kept as research for the record.

**What it is.** The same idea for the RSP. IMEM is 4 KiB and microcode is uploaded far less often
than it runs, so blocks can be keyed by a hash of their IMEM bytes, as ares does with XXH3. A
re-uploaded microcode then finds its old blocks. ares also models the RSP's dual issue in the JIT.

**Class.** Exact by construction. Invalidation is simple: only SP DMA and CPU writes reach IMEM.

**Speed.** parallel-rsp (GNU Lightning) against the cxd4 interpreter, which already used SSE, in
Super Mario 64 with angrylion: **1.35–1.56× overall** depending on host (libretro, 2020). Most of
that is achievable with 4.2 and 4.3 alone, because the vector work, not dispatch, is the expensive
part.

**Pros.** Smaller and better contained than a CPU JIT.

**Cons.**
- The same Apple Silicon and wasm limits as 4.4.
- It only pays once the RSP is a large share of time. In Super Mario 64 it is 15%, and after 4.3 it
  would be far less.

Do it after 4.3, and only if profiles of RSP-heavy games ask for it.

### 4.6 A real VR4300 timing model (accuracy work that is also a speed-up)

> **Decided (navigator, 2026-12-10):** part of the roadmap, to be done early (section 9, step 5).

**What it is.** Charge the cycles the hardware actually spends:

- I-cache and D-cache misses (line fills from RDRAM);
- multiply and divide latency;
- multi-cycle FPU operations;
- load-use interlocks;
- uncached and RCP register access latency.

ares models these. nemu64-test has `timing` and `cycle` feature sets to verify them.

**Why it is faster.**

1. A console second is a fixed 93.75 M cycles. At one cycle per instruction, NESER emulates 93.75 M
   instructions per console second, whatever the game does.
2. On hardware, a fraction of those cycles are stalls, in which no instruction runs.
3. A game's real work then takes more cycles, so its idle spin loop runs fewer iterations.
4. Total instructions per console second fall by the stall fraction.

**Class.** An accuracy *gain*. Today's timing is the approximation (section 3).

**Speed.** Unmeasured. If 10–35% of cycles are stalls in typical game code, CPU time drops by the
same share: **about 1.1–1.5× on CPU time**. Research per the n64-hardware-research skill, not this
document, has to pin the penalties down.

**Pros.** It is what the first principle asks for anyway.

**Cons.**
- Timing changes can expose latent bugs elsewhere, such as games that only work because the CPU is
  too fast.
- Every golden frame captured at a fixed step count shifts.

**The check.** nemu64-test is built with its `timing` and `cycle` feature sets (nr-99pa.10.1), and
`src/n64/integration_tests/nemu64.rs` asserts their 38 tests. Before any timing change, 4 pass and
34 fail, each listed in `known_failures.txt` with the bead that owns it: nr-99pa.10.2 (multiply,
divide, FPU), .3 (cache misses), .4 (uncached and write-buffer), .5 (register dependency), .6
(Count, Random, MTC0, likely branches, exceptions, Compare), and outside this work nr-pbte (the
cycle-accurate tests) and nr-dcce (the RDP clock and RSP Timing).

**The baseline (nr-99pa.10.1)**, 2026-12-11, Apple M5 Pro, Chrome 158, before any timing change:

```text
Scene                   native              browser (Chrome)
64Beats                 93%  slowest 48%    76%  slowest 37%
Mario, castle grounds   70%  slowest 46%    53%  slowest 40%

Where the browser's time goes
                        CPU   glue  RSP   RDP   VI
64Beats                 46%   13%   10%   29%   1%
Mario, castle grounds   27%   10%   24%   36%   3%

Waiting in idle loops       per frame, on average
                            in idle loops   all instructions   share
64Beats                       0.1 M            1.6 M             9%
Mario, castle grounds         1.4 M            1.6 M            89%
```

- **Instructions emulated per console second: 93.75 M in both scenes**, because every instruction
  counts as one cycle. `--idle-loops`' 1.6 M instructions per frame is the same figure (93.75 M
  over about 60 fields a second). Each part of nr-99pa.10 that charges real cycles lowers it.
- **Taken on a quiet machine** (load average 4 to 8). Two runs the same afternoon with other builds
  running (load average 15 to 67) gave 64Beats 70–81% natively and 48–68% in the browser, and Mario
  40–47% and 35%, with slowest seconds down to 17%; where the browser's time goes did not move.
  As 2.4 says, compare an after only with a before taken under the same load.

**What nr-99pa.10.6 changed (Count, Random, MTC0, likely branches, exceptions, ERET)**, 2026-12-11,
same machine, Chrome 158, run once with Super Mario 64 from `--mario`:

```text
Scene                   native              browser (Chrome)
64Beats                 94%  slowest 51%    76%  slowest 39%
Mario, castle grounds   70%  slowest 47%    54%  slowest 40%

Where the browser's time goes
                        CPU   glue  RSP   RDP   VI
64Beats                 48%   11%   10%   29%   1%
Mario, castle grounds   30%   10%   24%   34%   3%

Waiting in idle loops       per frame, on average
                            in idle loops   all instructions   share
64Beats                       0.1 M            1.5 M             9%
Mario, castle grounds         1.4 M            1.6 M            89%
```

- **Against the baseline above, nothing moved beyond noise.** The new costs are a few cycles on
  rare instructions (a Count or Status write, an exception, an `ERET`, a not-taken likely
  branch). `--idle-loops` shows what they cost in instructions per console second: 64Beats'
  frame fell from 1.6 M to 1.5 M instructions (the report rounds to 0.1 M, so that is anywhere
  from 0 to 12%), Mario's stayed at 1.6 M.
- **Load.** The runs were taken at load average 5 to 10, as the baseline's 4 to 8. A run
  taken the same hour at load 9 to 13 gave 74% / 65% (64Beats) and 59% / 58% (Mario), which is
  the machine, not the change; as 2.4 says, compare only runs under the same load.

**What nr-99pa.10.2 changed (multiply, divide and the FPU's operations)**, 2026-12-11, same
machine, Chrome 158, Super Mario 64 from `--mario`. The costs are nemu64-test's measured ones, since
n64brew gives none: MULT 5, DMULT 8, DIV 37, DDIV 69; the FPU's full latency (ADD and SUB 3, MUL 5
or 8, DIV and SQRT 29 or 58, conversions 5) or 2 when an operand makes the result trivial; and one
cycle when a COP1 operation reads the register the one just before it wrote. Before is main with
nr-99pa.10.6 (51e4a994), after adds this part; two pairs, one in each order, and the report printed
with two decimals for the instruction counts:

```text
                      before 1   after 1    after 2    before 2     load average
64Beats  native       73% / 38%  92% / 50%  93% / 47%  79% / 40%    before 1 10 to 21, after 1 10
         browser      74% / 39%  69% / 37%  74% / 38%  61% / 36%    to 6, after 2 6 to 5,
Mario    native       70% / 52%  71% / 52%  71% / 53%  60% / 27%    before 2 5 to 11
         browser      55% / 41%  49% / 35%  56% / 39%  45% / 24%    (% of real time / slowest second)

Waiting in idle loops   per frame, on average             before    after
                        all instructions   64Beats        1.50 M    1.49 M
                                           Mario          1.57 M    1.53 M
                        in idle loops      Mario          1.40 M    1.37 M
```

- **Instructions emulated per console second**, the figure a load cannot move: 64Beats
  93.75 M → about 93.1 M (−0.7%), Mario 93.75 M → about 91.4 M (−2.5%). They are the 93.75 M a
  console second holds divided by what an instruction now costs on average, so Mario, which uses the
  FPU the most, loses the most. The report's two decimals leave the figures good to about ±0.4%.
- **Speed: nothing moved beyond load.** The percentages swing by 10 to 20 points between runs
  of the same build (before 2 against before 1, after 1 against after 2), more than any change
  between before and after; the quiet runs (after 2, nr-99pa.10.6's) agree. As 2.4 says, compare
  only runs taken under the same load. What the part saves is the 1 to 2.5% of instructions, which
  the CPU's share of the browser's time (46 to 49% of 64Beats', 29 to 32% of Mario's) turns into well
  under 1% of time: far inside the noise.
- **The check.** The five timing tests of this part (`Timing: Individual instructions (CPU)`,
  `MULT/DIV to MFLO interlock`, `COP1 instruction (32 bit)` and `(64 bit)`, `COP1 register
  dependency`) pass and are out of `known_failures.txt`; 21 of the 38 timing and cycle tests are
  still listed, with the bead that owns each.

**What nr-99pa.10.3 changed (cache line fills and write-backs)**, 2026-12-12, same machine,
Chrome 158, Super Mario 64 from `--mario`. n64brew gives no figures. A data line fill or write-back
is 41 cycles, two fills in five one more, fitted to nemu64-test's `Timing: Load Miss` (42 cycles in
all, the load's own among them, average a little above that); an instruction line fill is ares's 48,
which no test measures. A CACHE instruction's own transfers are not charged. Before is main with
nr-99pa.10.2 (b8c8dace), after adds this part; runs in the order before, after, after, before, with
two decimals for the instruction counts:

```text
                      before 1   after 1    after 2    before 2     load average
64Beats  native       82% / 47%  57% / 22%  82% / 44%  73% / 43%    before 1 16 to 18, after 1 18
         browser      65% / 35%  57% / 33%  60% / 33%  57% / 34%    to 7, after 2 7 to 8,
Mario    native       67% / 48%  73% / 50%  74% / 53%  40% / 19%    before 2 8 to 14
         browser      51% / 36%  55% / 38%  58% / 42%  35% / 19%    (% of real time / slowest second)

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats                before   51%   12%   10%   25%   1%
                       after    53%   11%    8%   27%   1%
Mario, castle grounds  before   31%   10%   24%   32%   3%
                       after    30%    9%   24%   34%   3%

Waiting in idle loops   per frame, on average             before    after
                        all instructions   64Beats        1.49 M    1.32 M
                                           Mario          1.53 M    1.05 M
                        in idle loops      64Beats        0.13 M    0.12 M
                                           Mario          1.37 M    0.88 M
```

- **Instructions emulated per console second** fall a lot for the first time: 64Beats about 93.1 M
  → 82.5 M (−11%), Mario about 91.4 M → 62.7 M (−31%). Mario does the same work (the instructions
  outside idle loops are 0.16 and 0.17 M a frame before and after) and waits less in its idle loop
  for it. 64Beats is idle for only 9% of its instructions, and runs fewer outside its idle loops too
  (1.36 M → 1.20 M a frame): what waits for cache lines is not done in that frame.
- **Speed.** The runs were taken under a load average of 6 to 18, so single figures swing by
  20 points or more between runs of the same build. Mario's runs after are no slower than either run
  before, as fewer instructions a second would have it; 64Beats shows nothing beyond the load. As
  2.4 says, compare only runs taken under the same load.
- **The check.** `Timing: Data cache Size` and both `Timing: Load Miss` tests pass, as does
  `RSP Timing: Clock is just 24 bit`; all four are out of `known_failures.txt`.
- **What the fills needed besides their cost.** An MFC0 of Count waits for the fill of a line the
  fetch runs into three instructions on; the bus is told of a fill before the instruction's own
  accesses, so the clocks it reads include it; and a cartridge-bus write is ignored while the latch
  still holds an earlier one, which until now the PI's busy time alone did.

**What nr-99pa.10.4 changed (uncached memory, the RCP, the cartridge and the PIF)**, 2026-12-12,
same machine, Chrome 158, Super Mario 64 from `--mario`. What a whole load takes, its own cycle
included: 32 cycles from RDRAM (36 from the bank the VI shows, 35 for 64 bits), 22 from an RCP
register or SP memory, 216 from a cartridge with a retail header's timing, 2961 from the PIF. An
uncached instruction fetch costs what a load does. A store is posted through the four-entry write
buffer and costs one cycle until that is full; an entry leaves in 18 cycles to RDRAM, 8 elsewhere,
and every read of memory waits for the buffer to empty. `src/n64/bus_timing.rs` names each figure's
source: nemu64-test and n64-systembench measure the reads, n64brew the RDRAM store rate; the 8 is an
estimate. n64brew's "5 or 6 cycles" for an RCP register is not taken, as the measurement says 22.
Before is main with nr-99pa.10.3 (b19d2e9f), after adds this part; runs in the order before, after,
then both again natively:

```text
                      before 1     after 1      after 2      before 2
64Beats  native       86% / 47%    112% / 57%   112% / 56%   86% / 47%
         browser      67% / 36%    87% / 43%
Mario    native       77% / 54%    77% / 56%    77% / 56%    78% / 56%
         browser      59% / 42%    59% / 43%                 (% of real time / slowest second)

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats                before   52%   11%    8%   27%   1%
                       after    44%   11%   11%   34%   1%
Mario, castle grounds  before   30%    9%   24%   34%   3%
                       after    30%    9%   24%   34%   3%

Waiting in idle loops   per frame, on average             before    after
                        all instructions   64Beats        1.32 M    0.84 M
                                           Mario          1.05 M    1.05 M
                        in idle loops      64Beats        0.12 M    0.08 M
                                           Mario          0.88 M    0.88 M
```

- **Instructions emulated per console second**: 64Beats about 79 M → 50 M (−36%), Mario unchanged
  at about 63 M.
- **Why 64Beats.** It is not work left undone. 64Beats waits for the RSP by polling `SP_STATUS`,
  `SP_PC` and the instruction there (libdragon's wait, which watches for an RSP crash), all three
  RCP accesses: counted over the scene, about two thirds of its console cycles are now spent on
  register reads, so the same wait takes far fewer turns. The idle-loop report does not count
  this loop as idle. Its speed rises with the instructions saved: 86% to 112% natively, 67% to
  87% in the browser.
- **Mario** waits in an idle loop on a RAM flag, which costs what it did.
- **The check.** Both `Timing: Load from uncached` tests pass and are out of `known_failures.txt`;
  `Timing: 4 element write-buffer for uncached memory` still passes. No golden frame changed: four
  Krom ROMs that flip between two fields go idle a retrace earlier or later, and are captured at
  the retrace that shows the ares picture. Krom's InputCPU now moves its pixel once a frame, as its
  three direct loads from PIF RAM outlast the scanline it waits for.
- **What the reads needed besides their cost.** A cartridge write keeps the PI busy for 134 RCP
  cycles with a retail header, as measured, where the old formula gave 176; and it now has a floor
  when a program has zeroed the timing registers, which nemu64-test's `check PI.STATUS IOBUSY`
  needs now that reading the status takes longer than the old 9 cycles of busy.

**What nr-99pa.10.5 changed (load-use interlocks)**, 2026-12-12, same machine, Chrome 158, Super
Mario 64 from `--mario`. An instruction that names, in its `rs` or `rt` field, the register the
load just before it wrote waits one cycle, whether or not it reads it (n64brew, *Load Delay
Interlock*; nemu64-test says which fields each kind of instruction compares); an FPU load makes
only the next FPU instruction wait, on the fields naming FPRs, which no test measures. The same
test needs CACHE Index Load Tag (data) to take 6 cycles; no other CACHE operation is measured.
Before is main with nr-99pa.10.4 (36d48b00), after adds this part; runs in the order before, after,
after, before, then each natively once more with two decimals for the instruction counts:

```text
                      before 1     after 1      after 2      before 2     before 3   after 3
64Beats  native       112% / 51%   111% / 49%   57% / 24%    106% / 51%   108% / 52% 108% / 51%
         browser      87% / 43%    88% / 41%    70% / 34%    83% / 42%
Mario    native       78% / 55%    77% / 55%    73% / 49%    74% / 53%    74% / 53%  74% / 52%
         browser      59% / 40%    59% / 42%    55% / 34%    57% / 40%    (% of real time / slowest second)

Waiting in idle loops   per frame, on average             before    after
                        all instructions   64Beats        0.84 M    0.82 M
                                           Mario          1.05 M    1.03 M
                        in idle loops      64Beats        0.08 M    0.08 M
                                           Mario          0.88 M    0.87 M
```

- **Instructions emulated per console second**: 64Beats about 50 M → 49 M (−2%), Mario about 63 M
  → 62 M (−2%).
- **Speed: nothing moved beyond load.** After 2 was taken while the load average rose to 11.
- **The check.** `Timing: CPU register dependency` passes, so `known_failures.txt` is empty: every
  nemu64-test test NESER asserts, the timing and cycle sets among them, passes. No golden picture
  changed; CPUADD, CP1ADD and the two 32 bpp frame buffer ROMs go idle a retrace earlier or later
  in their two-field flip and are captured at the retrace that shows the ares picture.

**What nr-99pa.10 changed as a whole.** The baseline is nr-99pa.10.1's (fe9201b7, above), the
after is this part. The baseline commit was built again and measured in the same session as the
runs above (load average 4 to 8), so the two sides saw the same machine:

```text
                      nr-99pa.10.1 baseline        after nr-99pa.10.5
                      recorded     measured again  (runs 1 and 3 above)
64Beats  native       93% / 48%    88% / 48%       111% / 49%, 108% / 51%
         browser      76% / 37%    76% / 37%       88% / 41%
Mario    native       70% / 46%    72% / 47%       77% / 55%, 74% / 52%
         browser      53% / 40%    57% / 42%       59% / 42%

Instructions per console second     before     after
64Beats                             93.75 M    about 49 M (-48%)
Mario, castle grounds               93.75 M    about 62 M (-34%)
```

- **Instructions** follow from the frame's 1.57 M at one cycle each: 0.82 M (64Beats) and 1.03 M
  (Mario) now.
- **Against the baseline measured again, 64Beats is about a quarter faster natively and a sixth
  faster in the browser**, almost all of it
  from nr-99pa.10.4's register polls.
- **Mario gains little** although it runs a third fewer instructions: nearly all of those are turns
  of its idle loop, which were the cheapest to emulate.

### 4.7 Exact idle-loop skipping

**What it is.** Detect loops whose only effect is to pass time until an event, and jump straight to
the event:

- `j .` with a nop delay slot;
- `b .`;
- a tight loop polling MI_INTR, VI_V_CURRENT, SP_STATUS or a RAM flag that only an interrupt
  handler or a DMA can change.

When the core sees such a loop with no event before the deadline, it advances Count and the cycle
counter by a whole number of loop iterations up to the next scheduled event, and leaves PC and
registers exactly as that many iterations would. Gopher64, Dillonb's emulator and CEN64 all detect
busy waits; CEN64's README calls its detection the key to its speed.

**Class.** Exact by construction, needs care.

- **What is safe to skip.** Only loops whose side effects are fully known: no stores, and loads only
  of locations no other agent can change before the next event. Count and any loop counter register
  must end exactly where iterating would leave them.
- **The trap.** A loop that polls RDRAM written by the RSP. The RSP runs concurrently, so the loop
  is only skippable up to the RSP's next DMA or the next RDP Sync Full.

**Speed.** Unknown until measured: it depends on how much of each frame a game spends waiting. The
game jam menus and 64Beats are light scenes and probably wait much of each frame, so the gain could
be large there (1.5–3× is plausible for light scenes) and small in heavy ones. It does not improve
the worst case, which is the frame with no idle time.

Measure first: count instructions executed inside tight backward loops per frame (section 9).

**Pros.** Cheap to build. It composes with everything else. It works on wasm.

**Cons.**
- It is a pattern match, so a game's own idle code may not match.
- The speed-up is largest exactly where speed already matters least.

**Built in nr-99pa.16**, for one loop only: `b .` or `j .` with a `nop` in its delay slot
(`src/n64/cpu/idle.rs`).

- **What the measurement showed.** `--idle-loops` (nr-99pa.4) put Super Mario 64's idle share at 89%
  and 64Beats' at 9%. Broken down by loop (a probe made for this bead), 82.6% of all of Mario's
  instructions are that one two-instruction loop, libultra's idle thread, and the RSP is running
  during 49% of those steps. 64Beats has no such loop: its largest are a bit search whose counter
  advances (6.5%) and a wait on Count (3%), which were left to run.
- **What is skipped.** The loop touches no register, no memory and no bus, and each step is one
  cycle, so the CPU counts its steps without running them (`Vr4300::pass`), up to the step the
  Count/Compare interrupt rises in. The bus bounds them short of the next device event; while the
  RSP runs it is still ticked a cycle at a time, stopping at the cycle MI's line moves
  (`SystemBus::pass_waiting`). `N64::step` skips nothing and stays the reference.
- **Exact.** `n64_lockstep --candidate batched` finds no difference on nemu64-test, Krom's 124
  ROMs and both scenes, and both scenes' checkpoints are the same as the build before at every one
  of them.

Measured with `n64_bench --mario`, 2026-12-13, Apple M5 Pro, before (36f8a8af) and after, run
alternately, four times each. The machine was busy with other work (load average 5 to 30), so each
run is listed; % of real time and, after the slash, the slowest second:

```text
Before     64Beats native   browser       Mario native    browser
run 1       81% / 23%       86% / 42%      77% / 34%       69% / 35%
run 2      112% / 54%       86% / 33%      94% / 60%       86% / 56%
run 3      144% / 77%      119% / 55%      96% / 68%       76% / 32%
run 4      103% / 28%      101% / 52%      89% / 40%       78% / 53%
After
run 1       99% / 44%      103% / 47%     140% / 64%       87% / 49%
run 2      145% / 68%      122% / 60%     163% / 104%     124% / 80%
run 3      151% / 76%      124% / 62%     165% / 101%     123% / 79%
run 4      135% / 66%      121% / 60%     166% / 107%     126% / 81%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
Mario, before                   44%   5%    26%   21%   4%
Mario, after                    27%   7%    31%   30%   6%
64Beats, before and after       57-58% 8-9% 11-12% 20-21% 2%
```

- **Mario:** the best run goes from 96% to 166% natively and from 86% to 126% in the browser. The
  CPU's share of the browser's time, which the load does not move, falls from 44% to 27%.
- **64Beats:** no change to speak of. It has no loop this skips, its browser shares are the same,
  and the spread between its runs is the machine's load.

**Built on in nr-99pa.19: the RSP runs a stretch at a time while the loop is passed.**
`pass_waiting` no longer ticks the bus a cycle at a time: `Rsp::run_stretch` runs the RSP until the
cycle the rest of the console would see it (it halts, moves its interrupt, runs a Sync Full or
starts a DMA) or one short of a DMA's end. `n64_lockstep --candidate batched` finds no difference on
nemu64-test, Krom's ROMs and both scenes, and every checkpoint is the same as the build before.

Measured with `n64_bench --mario`, 2026-12-22, Apple M5 Pro, before (main at 8cf6a5f1) and after,
run alternately, four times each, load average 2 to 6. Median of the runs, % of real time:

```text
                                        before    after
Mario, native, whole scene              170%      188%
Mario, native, slowest second           113%      116%
Mario, browser (Chrome), whole scene    134%      150%
Mario, browser (Chrome), slowest second  88%       92%
```

The whole scene gains 10 to 12%, the slowest second 3 to 5%: the estimate of 15 to 30% on Mario's
slow seconds did not come true. 64Beats, which has no idle loop, is unchanged. Runs on a loaded
machine (load 6 to 60) could not show the difference at all.

### 4.8 RDP: per-primitive specialisation, then threads

**Specialise.** Decode Other Modes, Combine and the tile state once per primitive (per Set Other
Modes or Set Combine) into a plan:

- the cycle type;
- which combiner inputs are live, already as indices;
- whether texture, Z, alpha compare, coverage and dither are on;
- the blender selections.

Then run a span loop chosen from a small set of monomorphised variants, for example:

- 1-cycle, untextured, no Z;
- 1-cycle, textured, Z;
- 2-cycle general;
- copy;
- fill.

Also:

- remove the per-row `Vec` in `Triangle::coverage`;
- step the interpolants incrementally across the span instead of recomputing them per pixel;
- skip the second texture sample when the combiner does not read it.

This is what angrylion does in C with its per-mode function pointers.

- **Class:** exact. The same arithmetic, decided earlier.
- **Speed:** 2–3× on RDP time, about 1.06–1.1× overall in the game jam and 1.13–1.16× in Super
  Mario 64 (RDP 21%), and much more in fill-
  and texture-heavy games.

**What was built (nr-99pa.11)**, 2026-12-12. Each 1-cycle and 2-cycle primitive decodes the
registers once into a plan (`src/n64/rdp/plan.rs`): the combiner's selectors as indices into one
input table, the blender's selections, the flags, and which of the three texel samples and the LOD
anything reads. The span loop is one of four variants (1-cycle or 2-cycle, with or without a
texture); a texel nothing reads is not sampled; each tile's shift, clamp, mask and mirror are
worked out once; interpolants are a base and a step per scanline; coverage goes into a stack buffer
clipped to the scissor instead of a `Vec` per row; FILL writes a row at a time. COPY is as it was.

Pixels are bit for bit as before: the Krom RDP and golden frames are unchanged, 10 000 random
primitives leave the memory and hidden bits the old pipeline left (`rdp::pinned_tests`), and RDRAM
with the hidden bits, hashed after each of the 160 console seconds of the two scenes, is identical.

Same machine as above, Chrome 158, Super Mario 64 from `--mario`; before is main with nr-99pa.10.5
(913ac25a). Runs in the order before, after, after, before:

```text
                      before 1     after 1       after 2       before 2
64Beats  native       100% / 51%   134% / 65%    137% / 66%    109% / 53%
         browser      56% / 33%    111% / 54%    109% / 53%    86% / 38%
Mario    native       65% / 49%    91% / 68%     91% / 66%     69% / 41%
         browser      55% / 32%    73% / 53%     71% / 52%     49% / 35%
load average          10 to 17     6             5 to 6        5 to 6      (% of real time / slowest second)

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats                before   43%   11%   10%   35%   1%
                       after    55%   14%   12%   18%   2%
Mario, castle grounds  before   31%   9%    24%   33%   3%
                       after    38%   11%   30%   17%   4%

RDP time over a scene's 80 s of console time          before 1   after 1   after 2   before 2
browser (80 s / speed x share)   64Beats              50 s       13 s      13 s      33 s
                                 Mario                49 s       19 s      19 s      54 s
```

The native report has no shares, so the RDP was also timed natively with a temporary clock around
the command processing, the two builds run one after the other (load average 6 to 7): 64Beats
23.9 s to 10.1 s, Mario 36.9 s to 15.5 s.

- **RDP time falls 2.4× natively and 2.6 to 2.8× in the browser in Mario** (against either run
  before), so the acceptance's 2× is met in both places.
- **Speed.** Against the run before at the same load (before 2), Mario gains 49% to 71-73% of real
  time in the browser and 69% to 91% natively; 64Beats 86% to 109-111% and 109% to 134-137%.
- **What is left** of the RDP is the per-pixel work itself: texel fetch and filtering, the combiner,
  the blender and the memory accesses. Threads (below) are still undecided.

**Threads (native first).** Split each primitive's rows across worker threads by `y mod N`, as
angrylion-rdp-plus does: each worker replays the command buffer on its own copy of the RDP state
and draws only its rows. Rows only meet in memory where the framebuffer, Z buffer and textures do.

- **Class:** exact by construction, with one trap. A primitive that reads what another row of the
  *same* primitive writes (a texture that aliases the colour image, or self-overlapping RDRAM
  regions) depends on row order. Detect address overlap between the texture/TLUT source and the
  colour/Z image when a primitive is set up, and draw that primitive on one thread.
  parallel-rdp's README names a few such undefined-behaviour effects it does not reproduce for the
  same reason; NESER would fall back instead of dropping them.
- **Speed:** close to linear in threads for large primitives. On an M5 Pro (12+ cores) RDP time
  could fall 4–8×. Small primitives gain little because of synchronisation.
- **Web:** wasm threads need `SharedArrayBuffer`, which needs cross-origin isolation (COOP/COEP
  headers) on the page serving the emulator (section 7.4).

**Asynchronous RDP (an approximation; avoid).** Running the RDP on its own thread concurrently with
the CPU, and synchronising only at Sync Full, is what parallel-rdp's async mode does. It breaks the
CPU reading the framebuffer before the RDP has finished, and parallel-rdp notes that it breaks Jet
Force Gemini's shadows. Today's RDP finishes each command when it is fetched. Keeping that, and
parallelising *inside* a command batch, is the exact route.

### 4.9 RDP on the GPU

> **Navigator, 2026-12-10:** only a web-capable route is considered (wgpu, section 8.1.3). parallel-rdp over FFI is ruled out.

**What it is.** Run the RDP as compute shaders. parallel-rdp (Themaister) is the existing proof:

- **Accuracy.** It is bit-exact with angrylion on its 163-test conformance suite, apart from a few
  documented undefined-behaviour effects that conflict with parallelism (chroma key and some TMEM
  edge cases are missing).
- **Architecture.**
  - tile binning on the GPU;
  - specialisation constants per RDP state, with an ubershader fallback while pipelines compile;
  - TMEM on the GPU;
  - RDRAM imported as a host buffer.
- **Performance.** It renders 2000–5000 VI frames per second on mid-range desktop GPUs, and its
  author concludes "emulation performance is now completely bound by CPU and LLE RSP performance".
- **Requirements.** Vulkan 1.1 with 8/16-bit storage. On macOS, ares and Gopher64 run it through
  MoltenVK.

**Routes for NESER:**

| Route | What it means |
|---|---|
| Link parallel-rdp through FFI | C++ and a Vulkan dependency (MoltenVK on macOS). Licence to be checked before deciding. Native only: no WebGPU port of parallel-rdp exists. |
| Write a wgpu compute RDP in Rust | One code base for Metal, Vulkan, DX12 and WebGPU. WebGPU lacks 8/16-bit storage in its core, so packing workarounds are needed. Bit-exactness against the software RDP has to be built and proven from scratch. It is a multi-month project for an expert: parallel-rdp took years. |

**Class.** Exact by construction, needs care. Two traps:

- **Readback.** Every CPU or RSP read of RDRAM that the RDP may have written needs the GPU work
  finished and the data visible. RDRAM ownership must be tracked, as parallel-rdp's RDRAM tracker
  does.
- **The software RDP stays.** It remains the reference, and differential frame comparison against
  it becomes part of the gate.

**Speed.** It removes RDP time from the CPU, at a synchronisation cost of about 1 ms per frame when
sync points are frequent (parallel-rdp: "the typical CPU stall is about 1 ms"). Today that is at
most 1.1–1.2× overall in the game jam and about 1.25× in Super Mario 64 (RDP 21%). After 4.8's
specialisation and threads the RDP is a few percent, so the GPU adds little more for either game. It
pays in a game where the software RDP is half the time or more, and neither measured game is one.

**Pros.** It also opens the door to upscaled rendering later, as a player option outside the
accurate default.

**Cons.**
- The largest effort after a CPU JIT.
- A GPU dependency for the core: today the native frontend uses only OpenGL (`glow`) for
  presentation.
- Correctness depends on GPU drivers.
- Headless test runs in CI need a GPU or a software Vulkan/WebGPU adapter.

Recommendation: do 4.8 first. Decide on a GPU RDP only after profiling more commercial games on the
faster CPU.

### 4.10 VI scan-out: filter each line once

**What it is.** The VI turns the frame buffer into the picture once per field. Its fetch stage runs
up to three filters per pixel, and then resamples:

1. the anti-alias blend, for pixels with partial coverage;
2. the dither filter;
3. the divot filter.

NESER implements them as nested per-pixel calls (`src/n64/vi.rs`):

- `SampledLine` caches each *resampled source pixel* per line. Each one is a `divot`, which calls
  `filtered` for three horizontal neighbours.
- Each `filtered` reads up to 7 pixels (anti-alias) or 9 pixels (dither) through `Fetch::pixel`.
- Nothing caches `filtered` itself. So every source pixel is filtered about three times by the
  divots of its neighbours, and every source line is sampled twice: once as the upper and once as
  the lower line of the bilinear pair.

That is roughly 6 filter evaluations and 40–60 `Fetch::pixel` calls per frame-buffer pixel, per
field. Super Mario 64 turns all three filters on, and spends 31% of its time here, 86% of it in
`filtered`. The game jam leaves them off and spends 5%.

**The CPU route:**

1. Keep a ring of three decoded source lines (colour and coverage), each decoded once.
2. Run the anti-alias or dither filter once per pixel into a filtered-line buffer.
3. Run the divot on that buffer.
4. Reuse the lower line as the next row's upper line instead of re-sampling it.

Every pixel is then decoded once and filtered once. The arithmetic does not change, only how often
it is repeated. The loops become straight passes over arrays, which LLVM can vectorise.

**The GPU route.** A fragment shader on the presentation path, using the existing `glow` renderer
natively and WebGL2 on the web. It removes the cost entirely, but makes the picture depend on the
GPU's integer arithmetic. Since the CPU route is cheap and keeps the software path as the only
path, prefer it.

**Class.** Exact. The same operations on the same inputs, which the VI golden frames and the Krom
video tests check.

**Speed.** 5–8× on VI time. For Super Mario 64 that is about **1.3× overall on its own**: from 46%
to about 61%. In the game jam it is about 1.05×.

**Pros.** The best payoff for effort in this document for commercial games. It is self-contained in
one file and helps the web build equally.

**Cons.** None of note. The filters' edge handling at the clamped left and right borders must be
kept exactly as it is.

**Built in nr-99pa.5** (`Lines` in `src/n64/vi.rs`): each buffer line is decoded once into a
small cache of four lines, filtered once, then put through the divot; the upper and lower lines of
the bilinear pair are kept from row to row as before. The picture is unchanged: the VI golden
frames and Krom's video tests pass as they were, a unit test compares the line pipeline with
filtering each pixel on its own, and 48 Super Mario 64 screenshots (one per console second to the
castle grounds) are byte-identical before and after.

Measured with `n64_bench --mario`, 2026-12-10, Apple M5 Pro, Chrome 158, before (main at
nr-99pa.4) and after, on a machine shared with other builds (load average 4–5 for both):

```text
Before                  native              browser (Chrome)
64Beats                 71%  slowest 41%    59%  slowest 32%
Mario, castle grounds   46%  slowest 37%    31%  slowest 25%

After                   native              browser (Chrome)
64Beats                 76%  slowest 44%    50%  slowest 32%
Mario, castle grounds   60%  slowest 30%    52%  slowest 39%

Where the browser's time goes, VI     before  after
64Beats                               4%      1%
Mario, castle grounds                 32%     3%
```

- **The VI's share of Super Mario 64's time fell about 10×**, from 32% to 3%, and in 64Beats
  from 4% to 1%.
- **Super Mario 64 in the browser went from 31% to 52% of real time** (slowest second 25% to 39%),
  more than the 1.3× estimated above: the same in a second run after the change. Natively it went
  from 46% to 60–63%; its slowest second, 30% and 45% in the two runs, follows the machine's
  load more than the change.
- **64Beats moved only with the machine's load.** A first run after the change, started while the
  load average was about 12, gave 64Beats 50% natively; the run above gave 76%. Its VI was 4% of
  the time, so this bead cannot move it by more than that.

### 4.11 The CPU and RSP together: no threads, the RSP trails the CPU

Running the VR4300 and the RSP on separate host threads looks tempting: they are two processors.
But they share:

- RDRAM;
- DMEM (which the CPU reads and writes through the bus);
- the SP registers and semaphore;
- the MI interrupt.

Exactness needs them to agree on the order of every interaction. That means either:

- lockstep synchronisation, whose cost on a few-cycle granularity is far higher than the work;
- or speculative execution with rollback, a large project.

ares and Gopher64 do not do it. Gopher64 instead runs the RSP in bursts on the same thread ("the
RSP runs a whole burst while COUNT stands still"), which is an *approximation*: the CPU and RSP no
longer interleave at cycle level. NESER should not copy that.

The exact middle ground is bounded catch-up on one thread, which nr-99pa.23 built. Only MFC0,
MTC0 and BREAK reach beyond the RSP's registers, DMEM and IMEM, so the RSP may be left behind the
CPU until the next of them could be due (`Rsp::quiet_cycles`: the decoder counts ahead through
jumps and down both sides of a branch), and is run up to date before any CPU access to SP memory,
the SP registers or the DP's. A DMA running, the RSP's interrupt up or single-stepping leave it
ticked every step. The window needs no DMA latency argument: nothing that touches RDRAM is ever
run late. It saves dispatch overhead, not work. `N64::step`, the reference, never lags.

Measured 2026-12-23, Apple M5 Pro, Chrome, main at nr-99pa.19 (ef634a3a) and this, run
alternately at load average 2.4 to 4.9. Native is `n64_bench --native-only --mario`, three pairs;
the browser is the benchmark's own page driver (`scripts/n64_bench_browser.mjs run`): Mario six
pairs, 64Beats three pairs of whole `n64_bench` runs from 2026-12-22 at load 5 to 19. Medians, %
of real time and, after the slash, the slowest second:

```text
         64Beats native   browser       Mario native    browser
Before    158% / 83%      129% / 68%     187% / 114%    150% / 92%
After     167% / 99%      136% / 79%     198% / 132%    158% / 105%
```

Mario's six browser pairs spread 149 to 151% before and 157 to 158% after, its RSP 15.2 to 15.5 s
of the scene before and 14.1 to 14.5 s after. 64Beats in the browser is the noisiest figure: its
pairs went 99 to 136%, 135 to 136% and 129 to 141%.

### 4.12 Smaller exact gains in the current code

These are worth taking along the way. Each is small, and none needs a design decision:

- **Store RDRAM host-endian per 32-bit word.** Mupen64plus stores it this way. Word loads and stores
  (the vast majority) then skip `from_be_bytes`/`to_be_bytes`; byte and halfword accesses `XOR` the
  address with 3 or 2. Every DMA and the RDP must use the same convention, so it is a contained but
  wide change.
- **Remove the `mem::replace` of the D-cache** around every cached access, by passing the cache and
  the bus as separate borrows.
- **Fold the MI interrupt line into CP0 only when MI changes**, not after every instruction.
- **Skip CP0 interrupt checks** when no interrupt is pending and none can become pending before the
  next event. A batched loop gets this for free.
- **Tick Count lazily.** Compute Count as `base + cycles/2` when read, and schedule the Compare
  match as an event, instead of incrementing it every instruction.

Together these are worth perhaps 1.1–1.3× on CPU time. They are partly subsumed by 4.2 and 4.4.

**Built in nr-99pa.18.** The estimate was far too high: most of it had already been taken by the
time these were built, and the whole is within the benchmark's spread.

- **RDRAM host-endian** (`src/n64/rdram.rs`). Its premise did not hold here: cached loads come from
  the data cache, which already held host-order words, so RDRAM itself was read only 0.018 times per
  CPU instruction in 64Beats and 0.054 in Mario, and written 0.003 and 0.010 (counted with a
  temporary probe). The navigator chose to have it built all the same. `Rdram` owns the bytes, so
  every DMA, the RDP and the VI go through it; a save state still holds big-endian bytes. The first
  version, with more checks per access than the slices it replaced, stopped `read_pixel` and
  `write_pixel` being inlined and raised the RDP's share of 64Beats in Chrome from 20% to 24%. One
  bounds check per aligned access, with the two forced inline, put it back at 20–21%.
- **The D-cache swap** is gone (`cpu::cache::DataPort` borrows the cache and the bus apart). No
  change could be measured.
- **MI's line into CP0.** nr-99pa.6 had already done this where the CPU runs alone. The stretches
  where the RSP runs now use the CPU's line runs too (nr-99pa.14), the RSP ticked after each step
  and CP0 written only when the line moves. That was the full step per instruction nr-99pa.6 left:
  the glue in Chrome fell from 10–11% to 8–9% in 64Beats and from 10% to 5% in Mario.
- **Lazy Count** was already built (`Cp0::count`, and `timer_at` as the scheduled match, since
  nr-k6k0 and nr-99pa.10.6). Skipping the interrupt check within a line was not built.
- **Exact.** A hash of the whole machine every million steps over nemu64-test, Krom's 124 ROMs,
  64Beats and Mario, castle grounds is the same as main's build's, and `n64_lockstep --candidate
  batched` finds no difference on them.

Measured with `n64_bench --mario`, 2026-12-13, Apple M5 Pro, Chrome 158. Before is main at
nr-99pa.15, four runs; after is this bead, three runs, taken between them (load average 4–12; one
run of main at 13 is left out). Ranges are over the runs:

```text
Scene                   before                          after
                        native        browser (Chrome)  native        browser (Chrome)
64Beats                 150–159%      122–128%          150–157%      119–128%
  slowest second        67–72%        57–60%            78–79%        57–63%
Mario, castle grounds   98–108%       84–87%            101–112%      75–89%
  slowest second        57–79%        59–63%            56–83%        47–66%

Where the browser's time goes   CPU     glue    RSP     RDP     VI
64Beats, before                 56%     10–11%  12%     20%     2%
64Beats, after                  57–58%  8–9%    11–12%  20–21%  2%
Mario, castle grounds, before   39–40%  10%     26–27%  20%     4%
Mario, castle grounds, after    45%     5%      25%     21%     4%
```

Those runs were taken on a busy machine and their spread hides the difference, Mario's in Chrome
looking as if it could be a loss. Measured again the same day, three runs each, alternating, every
run started at a 1-minute load below 5:

```text
Scene                   before                          after
                        native        browser (Chrome)  native        browser (Chrome)
64Beats                 153–158%      124–128%          154–155%      126–128%
  slowest second        69–71%        58–60%            77–79%        63–64%
Mario, castle grounds   108–109%      85%               110–112%      86–89%
  slowest second        77–79%        60%               82–84%        61–65%
```

No scene is slower. The gain is small: a few points, mostly in the slowest second.

## 5. What every approach needs first

### 5.1 A lockstep differential harness

Run two machines on the same input:

- the reference interpreter;
- the machine with the optimisation under test.

Compare a hash of the architectural state (GPRs, PC, CP0, FPU, RSP, RDRAM pages dirtied this step,
MI interrupts) after every N steps. On a mismatch, bisect to the first diverging instruction.

This is how ares, parallel-rsp (its vector fuzzer and compare scripts) and Dillonb's emulator
(`rsp_dynarec_compare.c`) keep their fast paths honest. It turns "exact by construction" into
"shown exact on these ROMs". It belongs in CI on the nemu64-test, Krom and game jam ROMs.

**Built in nr-99pa.2** as `n64_lockstep` (`src/n64/lockstep/`, `src/bin/n64_lockstep.rs`):

```bash
cargo run --release --bin n64_lockstep -- --candidate interpreter <ROM>...
cargo run --release --bin n64_lockstep -- --scene 64Beats --mario <Super Mario 64 (USA)>
```

- **What is compared.** Everything a save state holds: the whole `N64` as it serialises (the CPU
  with CP0, FPU, TLB and both caches; RDRAM, DMEM and IMEM, the RSP, the RDP, MI, PI, SI with the
  PIF and EEPROM, AI, VI, SRAM, Flash and the bus's own counters). RDRAM is compared as a slice,
  the rest as postcard bytes, every interval (1,000,000 steps unless `--interval` says otherwise).
  The sound both sides played is handed over at each checkpoint where they agree, as a frontend
  would, so neither buffer grows for the whole run. A scene's end and `--until` are seen at a
  checkpoint, so a run may go up to one interval further.
- **The runner's contract.** A candidate's result may depend only on the machine it is given: the
  search for the first difference replays a stretch from copies of the machines with the same
  runner, so any cache a fast path keeps belongs in `N64`, where it is copied and compared.
  It is stricter than the list above: a later fast path that legitimately ticks the devices at
  other moments narrows the comparison in its own bead.
- **The first instruction.** Both machines are copied at the start of every interval. When they
  differ at its end, the interval is replayed from the copies and halved until the step that made
  the difference is found; the tool prints that step, the instruction that ran in it, and up to 20
  differing places with both values (`cpu.gpr[8]  reference 0x1  candidate 0x2`). Presses are
  applied at absolute steps, identically on both sides, so the replay is exact.
- **Between two builds (nr-ojhi).** Both sides run one build's code, so a change to what they
  share is compared with itself. `--record FILE` writes a SHA-256 of what is compared, of the
  booted machine and at every checkpoint of each identical run; `--against FILE` on another build,
  given the same ROMs, `--interval` and presses, reports each run as the same or names the first
  checkpoint that differs. The hash is of the reference's machine as it serialises, taken on a
  copy whose timed devices are first brought up to date (nr-8x69), so builds that advance them at
  other moments hash alike; the two sides of one run are still compared as they are. A build
  that lays out its save state differently differs at the booted machine and cannot be compared.
- **Candidates.** `Candidate` lists the fast paths; until the first optimisation it holds only the
  interpreter, so today the check shows its own replay exact. Each optimisation bead adds its
  candidate and runs the check with it.
- **In CI.** The `n64-lockstep` job in `ci.yml` runs on every change to the N64 core, its test
  ROMs, the platform layer or the crate root: nemu64-test to its end, every Krom ROM for 20 million steps, and the 64Beats scene. Any
  difference fails it, and so does a ROM or scene that could not run.

The check's own cost, 2026-12-10, Apple M5 Pro, interpreter against interpreter:

| Run | Console time | % of real time | n64_bench, same scene, native |
|---|---|---|---|
| 64Beats | 80 s | 33% | 84% |
| Mario, castle grounds | 80 s | 26% | 50% |
| nemu64-test, to its end | 3.3 s | 59% | |
| Krom's 124 ROMs, 20 M steps each | 26 s | 36 s in all | |

Two machines run where one did, so the check should run at about half the benchmark's speed:
64Beats reaches 33% where half the benchmark is 42%, and Mario 26% where it is 25%. Mario comes out
above half because the two are not measured alike: the check steps `N64` directly, without the
desktop's per-instruction glue that `n64_bench` pays, and adds a copy and a comparison of the whole
machine every interval. How the cost divides between
those was not measured; it does not matter for a check that runs in CI and not in play.

`n64_bench` before and after this bead (main at a28080ff, then the branch; nothing in the emulated
machine changed):

```text
                        before                          after
Scene                   native        browser (Chrome)  native        browser (Chrome)
64Beats                 76%  slow 30%  61%  slow 34%    84%  slow 47%  62%  slow 34%
Mario, castle grounds   45%  slow 25%  36%  slow 30%    50%  slow 40%  37%  slow 30%
```

The browser figures agree within 1%. The native ones differ by the machine's load, not by the
change: the run before was made while other builds ran (load average about 6), the run after on a
quieter machine (about 2.5), as section 2.4 warns.

### 5.2 A performance benchmark in CI

Built in nr-99pa.1 (section 2.4): `n64_bench` measures two fixed scenes, 64Beats and Mario,
castle grounds, natively and in Chrome, with the browser's time per block. CI's `n64-speed` job
measures 64Beats natively on every pull request, twice with the change and twice with main's code
on the same runner (nr-5srn: records from different runners differed by 15% with no change), and
comments on a pull request whose best % of real time or slowest second fell by more than 5% of
main's. It never fails a
change.

## 6. Estimated effect

The model takes each game's gameplay profile (section 2.2) and divides each block by the factor
shown (Amdahl's law). The factors are this document's estimates.

| Package | Factors assumed |
|---|---|
| A: batched loop | glue ÷10 |
| B: A + pre-decoded CPU interpreter | CPU ÷2 |
| C: B + RSP SIMD + RDP specialisation + VI line filter | RSP ÷2, RDP ÷2.5, VI ÷5 |
| D: C + RDP threads (native) | RDP ÷10 |
| E: D + CPU JIT instead of the pre-decoded interpreter (native) | CPU ÷5 |
| F: E + RSP JIT and RDP on the GPU | RSP ÷4, RDP ÷∞ |

The results:

| Package | Game jam: whole emulator | Game jam: average / slowest second | SM64: whole emulator | SM64: average / slowest second |
|---|---|---|---|---|
| Today | 1× | 74% / 44% | 1× | 46% / 37% |
| VI line filter alone | 1.05× | 78% / 46% | 1.33× | 61% / 49% |
| A | 1.2× | 90% / 54% | 1.1× | 51% / 41% |
| B | 1.8× | 134% / 79% | 1.3× | 58% / 47% |
| C | **2.5×** | 186% / **111%** | **2.9×** | 134% / **108%** |
| D (on the web only with wasm threads, 8.1.2) | 2.75× | 204% / 121% | 3.6× | 165% / 133% |
| E (ruled out: recompiler) | 4.9× | 366% / 218% | 4.6× | 212% / 170% |
| F (ruled out: recompiler, native GPU) | 6.0× | — | 6.3× | — |

How to read it:

- **The steps pay off in a different order for each game.** The batched loop and the pre-decoded
  CPU carry the game jam. The VI, RDP and RSP work carries Super Mario 64. Package C is where both
  reach full speed.
- **The slowest seconds are uncertain.** The "slowest second" columns assume that second has the
  same mix as the average. Slow seconds are probably heavier on the RSP and RDP, which makes the
  CPU-only steps optimistic there.

Not in the table, because unmeasured:

- **Idle-loop skipping (4.7).** Possibly large in both games if their idle loops match, but nothing
  in the worst seconds.
- **The timing model (4.6).** About 1.1–1.5× on CPU time, while gaining accuracy.

The web build starts lower: wasm typically runs 1.3–2× slower than native, without threads today
(with SIMD128 since nr-99pa.8). It can use A, B, C and the idle skipping, plus SIMD128. It cannot use a native JIT. The web
speed is now measured: section 2.4 for the baseline, section 8.2 after the work.

## 7. Optimisations that benefit every console

### 7.1 A run-until API on the platform layer

Every console is driven one instruction at a time: `Emulator::run_tick()` is called per CPU
instruction through the `Console` dispatch, by both frontends, headless capture and the autorun
frame-step. Each call goes through dynamic dispatch, so nothing inlines across it, and each call
also does the frontend's per-call bookkeeping (frame flag, audio queue).

The proposal:

- Add `run_until_frame()` and `run_cycles(n)` to the `Emulator` trait. The default implementation
  loops `run_tick`, so nothing breaks.
- Let each core override them with a tight internal loop.
- Debuggers and the recorder that need instruction granularity keep using `run_tick`.

The N64 measured 18–20% of its time in this glue. The NES, GB and SNES cores run far fewer
instructions per second, but their per-instruction work is also smaller, so the share may be
similar. Measure each core before claiming a number.

**Built in nr-99pa.7** (`src/platform/emulator.rs`):

- **`Emulator::run_until_frame()` and `run_cycles(n)`.** `run_cycles` runs until a frame is ready
  or at least `n` cycles (in `run_tick`'s units) have run, whichever comes first; `run_until_frame`
  is `run_cycles(u64::MAX)`. So one loop per core, `run_steps_until`, which the default calls with
  the core's own `run_tick`: the trait's default body is compiled per core, so the loop pays no
  dynamic dispatch. The Game Boy (picks DMG or CGB once), the GBA (reads its trace levels once,
  not per instruction), the SNES (takes its CPU once) and the N64 (its batches, with the cycle
  deadline `N64::run` already had) override it; the NES keeps the default.
- **Every console works through it.** The web page, the desktop's N64, headless capture and
  autorun's frame-step run a frame in one call. The desktop's and the page's debuggers do too
  whenever nothing is armed, and drain the sound once per frame; with a breakpoint, a step over, a
  Run to or (Game Boy) the CPU trace on, they step an instruction at a time as before. The NES and
  Game Boy debuggers, which keep per-instruction bookkeeping for cycle and frame breakpoints, bring
  it up to date after a fast frame. `run_tick` is unchanged, for the debuggers, tracing and tests.
- **Exact.** `src/platform/run_until_tests.rs` runs each console (NES, Game Boy, Game Boy Color,
  GBA, SNES, N64) by `run_until_frame`, by `run_cycles` and by `run_tick` and finds the same save
  state, picture and sound after every frame and every stretch.

Measured 2026-12-11, Apple M5 Pro, `frame_bench <rom> 600` (the platform layer's frame-step, sound
discarded), before (the commit that taught `frame_bench` every console) and after, built side by
side and run interleaved three times at the same load (load average 4.5–7); the median % of real
time of the 18 timed runs each:

```text
Console        Game                              before   after
NES            Super Mario Bros. 3                 644%    643%
Game Boy       Kirby's Dream Land 2               1236%   1225%
Game Boy Color Link's Awakening DX                1123%   1121%
GBA            Metroid: Zero Mission               290%    296%
SNES           Super Mario World                   254%    256%
N64            Super Mario 64                       53%     63%
```

And `n64_bench --mario` (before: main at nr-99pa.6, load 4–5; after: this bead, load 4–7):

```text
Before                  native              browser (Chrome)
64Beats                 91%  slowest 45%    74%  slowest 37%
Mario, castle grounds   71%  slowest 51%    56%  slowest 40%

After                   native              browser (Chrome)
64Beats                 93%  slowest 48%    74%  slowest 36%
Mario, castle grounds   72%  slowest 54%    56%  slowest 40%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 45%   12%   10%   31%   1%
64Beats, after                  46%   12%   10%   30%   1%
Mario, castle grounds, before   26%   10%   24%   37%   3%
Mario, castle grounds, after    26%   10%   24%   37%   3%
```

- **The NES, Game Boy and SNES gain nothing measurable; the GBA about 2%.** Their frontends'
  loops already called the core's `run_tick` directly (the debugger controllers and the web
  console are generic over the concrete core), so there was no dynamic dispatch to remove, and
  their per-instruction work dwarfs a loop's bookkeeping. The GBA's gain is the trace levels it no
  longer reads through the app context per instruction. The estimate above, "the share may be
  similar", was wrong for them.
- **The N64 gains about 1.2× on the platform layer's frame-step** (53% → 63%): autorun, headless
  capture and `frame_bench` stepped it one `run_tick`, a batch of one, at a time.
- **`n64_bench`, the desktop and the page do not change** (within the run-to-run noise): they
  already ran the N64 a batch at a time since nr-99pa.6.

### 7.2 Pre-decoded interpreters

The same idea as 4.2 applies to:

- the GBA's ARM7TDMI (decode tables per ARM and Thumb opcode, cached per ROM/IWRAM page);
- the SNES's 65816 and SPC700, to a lesser degree (their decode is already a byte-indexed table).

### 7.3 Turn on SIMD128 in the wasm build

`.cargo/config.toml` enables `bulk-memory`, `mutable-globals` and `nontrapping-fptoint` for wasm,
but not `simd128`. SIMD128 has been supported by every major browser since Safari 16.4 (2023), and
web-features lists it as Baseline "widely available" since 2025-09-27.

Enabling it:

- lets LLVM auto-vectorise loops in every core (pixel conversion, audio mixing, PPU line
  composition);
- is required for 4.3 on the web.

It is a one-line change plus a check that the oldest browser the project supports has it.

**Built in nr-99pa.8.** `.cargo/config.toml` adds `+simd128`. Every wasm build reads it: the page's,
`wasm-pack test`, the wasm clippy leg and `n64_bench`'s browser half. The shipped module, after
`wasm-opt -O3`, carries about 10,600 SIMD instructions. Most are wide loads, stores and constants
(copies and zeroing), but there is real arithmetic too (`i32x4.add`, `i8x16.shuffle`).
`the_wasm_build_requires_simd128` (`src/frontends/web/wasm_tests.rs`) fails if the flag goes.

- **The oldest supported browsers** are Chrome 111, Edge 111, Firefox 114 and Safari 16.4 (macOS
  and iOS). They are Vite 8's default build target, which the page was already built for, now
  pinned in `web/src/supported_browsers.ts` and read by `vite.config.ts`. SIMD128 shipped in
  Chrome and Edge 91, Firefox 89 and Safari 16.4, so requiring it drops no supported browser.
  `supported_browsers.test.ts` fails if a browser below its SIMD128 version is listed, or if the
  Vite config stops reading the list. One older browser does lose the page: `build.target` only
  sets how the JavaScript is transpiled, so Safari 15.x–16.3 (macOS and iOS) could load it until
  now. These versions were never in the supported list. They now cannot load the wasm module
  (wasm has no run-time feature detection), and the page shows them its existing load failure.
- **Measured** 2026-12-11, Apple M5 Pro, Chrome 158, `n64_bench --mario`, then
  `n64_bench --rsp --mario`. Before: main at nr-99pa.7, load average 4–7. After: this bead, load
  average 4–6. The same tree and the same script.

```text
Before                  native              browser (Chrome)
64Beats                 93%  slowest 48%    74%  slowest 37%
Mario, castle grounds   72%  slowest 54%    57%  slowest 40%

After                   native              browser (Chrome)
64Beats                 92%  slowest 48%    73%  slowest 37%
Mario, castle grounds   71%  slowest 53%    58%  slowest 41%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 46%   12%   10%   30%   1%
64Beats, after                  47%   12%   10%   29%   1%
Mario, castle grounds, before   26%   10%   24%   37%   3%
Mario, castle grounds, after    26%   10%   25%   36%   3%

RSP alone (replayed tasks)      native     browser (Chrome)
64Beats, before                  2,566 ms    3,803 ms
64Beats, after                   2,574 ms    3,666 ms
Mario, castle grounds, before   12,074 ms   16,712 ms
Mario, castle grounds, after    12,094 ms   16,904 ms

Slowest vector instructions,    native         browser
time each                       before after   before after
VMADN                             7 ns   7 ns   11 ns  12 ns
VMADH                            10 ns  10 ns   10 ns  11 ns
VMUDL                            10 ns  10 ns   12 ns  13 ns
VMADM                             9 ns   9 ns    9 ns  10 ns
VMUDN                            11 ns  10 ns   11 ns  12 ns
VADD                              6 ns   6 ns    8 ns   9 ns
VMULF                            16 ns  16 ns    9 ns  11 ns
VSUB                              8 ns   8 ns    8 ns   9 ns
```

- **Nothing measurable moves.** Every scene stays within 1–3 points of its before figure, natively
  and in the browser, the noise of runs taken minutes apart. The browser's time splits the same
  way, and the RSP's replay totals move by under 4%, one up and one down. The N64's hot paths are
  branchy scalar code (the interpreters, the RDP's per-pixel pipeline), which LLVM does not
  vectorise unaided. The native build is unchanged by construction, since the flag is wasm-only.
- **The vector instructions' time each read 1–2 ns higher in the browser.** That holds for all
  eight above, while the native column held. It is not established as a slowdown. The figures are
  whole nanoseconds, where one step is about 10%, and the replay totals do not show it: 64Beats'
  browser total got 3.6% faster and Mario's 1.1% slower. It may be the autovectoriser's code for
  the 8-lane loops. nr-99pa.12 should measure its own baseline on this build, not take these
  figures as fact.
- **What it buys is the ability.** Hand-written SIMD (4.3, 8.1.1) can now run in the browser, and
  every core's loops are free to vectorise.

### 7.4 Threads in the browser

Any multithreaded technique (4.8 on the web, or running the core off the main thread) needs
`SharedArrayBuffer`, and so cross-origin isolation (COOP/COEP headers) on the page serving the
emulator. If the host cannot set headers, a service-worker shim can set them, at some cost.

A simpler first step for every console is to run the emulator in a Web Worker and post frames to
the main thread. That frees the main thread's frame budget but does not speed up the emulation.

### 7.5 Host-side work per frame

- Frame conversion and scaling (`scale_to_screen` in the N64 console, and the per-pixel colour
  conversion in other cores) can move into the presentation shader.
- Audio resampling can run once per batch instead of once per produced sample.

Small, but paid on every console every frame.

### 7.6 Measurement tooling

A documented way to profile, plus the per-console benchmark from 5.2. Options:

- `samply` or `cargo flamegraph` natively;
- the browser profiler for wasm.

This document's numbers came from macOS `sample`, which works with no installation.

## 8. Decisions

The navigator answered the open questions on 2026-12-10.

| # | Question | Decision | What follows |
|---|---|---|---|
| 1 | Is a real VR4300 timing model (4.6) part of the accuracy roadmap? | **Yes.** It also speeds things up, so do it sooner rather than later. | 4.6 moves up the order of work (section 9). |
| 2 | Is a recompiler acceptable? | **No.** Consider only improvements that benefit the web. | Both recompilers (4.4, 4.5) are ruled out. A run-time wasm code generator is ruled out with them, and so are native-only routes (parallel-rdp over FFI). Packages E and F in section 6 are dropped. |
| 3 | Native or web first? | **Web first.** | Every step is judged by its effect in the browser. The benchmark (5.2) must measure the web build, which this document has not done yet. |
| 4 | Crate decisions | **Discussed; see 8.1.** | SIMD: the benchmark chooses between the candidates (8.1.1). Wasm threads: decided after the web benchmark, and not for now (8.1.2, 8.2). GPU RDP: not for now (8.1.3, 8.2). |
| 5 | Can the server send COOP/COEP headers? | **Yes.** The navigator controls the VPS that serves the web frontend. | Wasm threads are possible (7.4), subject to 8.1.2. |

### 8.1 Crate and toolchain options, web first

With recompilers ruled out, three choices are left. Each lists the options, what each costs the web
build, and a recommendation.

#### 8.1.1 SIMD for the RSP vector unit (4.3) and other hot loops

The RSP's 8 × 16-bit lanes map onto wasm SIMD128's `i16x8`. Wasm has no run-time feature detection:
a module either requires SIMD128 or does not use it. Every browser has had SIMD128 since Safari 16.4
(2023), so requiring it is reasonable. The alternative is two bundles and a loader that picks one
(the `wasm-feature-detect` library).

| Option | Web | Native | Toolchain | Notes |
|---|---|---|---|---|
| `core::arch::wasm32` intrinsics directly | SIMD128 | Scalar fallback, unless an `aarch64` NEON path is written too | Stable, no dependency | The most control. Two code paths per vector opcode if native should be fast too. |
| `wide` crate | SIMD128 backend for `i16x8` | NEON backend on aarch64, SSE on x86 | Stable (MSRV 1.89; the repo pins 1.98.1) | One source for all hosts, scalar fallback built in. Selected at compile time by target feature (`+simd128`), with no run-time detection. Need to check it has the `mulhi`/saturating operations the vector unit needs, or whether those still drop to `core::arch`. |
| `fearless_simd` crate | SIMD128 level | NEON, SSE2, with run-time dispatch | Stable | Described in 2026 surveys as the most complete stable option. Its 16-bit integer vector coverage still needs checking. |
| `std::simd` | Would be ideal | Would be ideal | **Nightly only** (tracking issue #86656 still open) | Ruled out while the repo pins a stable toolchain. |
| No SIMD library: data layout and autovectorisation only | Whatever LLVM vectorises with `+simd128` | The same | Stable | No dependency, but fragile: a refactor can silently lose the vectorisation. |

**Decided (navigator, 2026-12-10): the benchmark chooses.** Build the benchmark first (section 9,
step 1), then measure the candidates against it. Two levels are needed:

- **An RSP benchmark.** The RSP is only 9–15% of whole-game time, so a 20% difference between
  libraries would show as 2–3% in a scene benchmark, within run-to-run noise. The benchmark runs the
  RSP alone on real microcode tasks captured from Super Mario 64 and the game jam (IMEM, DMEM and
  the RDRAM each task reads at its start). It runs natively and in the browser, because wasm
  code generation differs per library.
- **The scene benchmarks** then confirm that the winner moves the whole game.

**The RSP benchmark, built in nr-99pa.3:** `n64_bench --rsp` (with `--mario <file>` for the
second scene).

- **Recording.** While a scene plays natively, the RSP records every task it runs, from the CPU
  clearing its halt to its halting (`src/n64/rsp/tape.rs`): its state and DMEM/IMEM at the start,
  every MFC0 it read (the SP and DP registers, which depend on the CPU, the RDP and the DMA
  engine's timing), every DMA copy into DMEM/IMEM with the step it came before, and its end.
  64Beats' 80 s are 5,349 tasks and 732 million RSP instructions. Kept raw they were 862 MB
  (3.2 million DMA copies, 51 million MFC0 reads, most of them polling); kept compact (each blob
  of copied bytes and each 256-byte page of DMEM/IMEM once, reads as runs of one value, and
  what only the check needs, the MTC0s, the copies out and the end of DMEM/IMEM, as hashes) they
  are 137 MB.
- **Replaying.** The RSP alone runs each task again (`src/n64/rsp/replay.rs`): the recorded reads
  are fed back and each copy laid down before its step, and no RDP command runs. A task must end
  exactly as it did (registers, PC, vector unit, DMEM/IMEM, every MTC0 and every copy out), or the
  scene is reported, not timed. The tasks are replayed in 50 chunks: each chunk once checked and
  counted, then timed three times, the fastest kept. A replay's steps pay nothing the game's do
  not: the step hook runs only while recording. Before that fix, and in a baseline taken before
  this one, the native totals read about 9% (64Beats) and 6% (Mario) higher and the browser's
  about 2%; part of that is run-to-run noise.
- **Time each.** Each vector instruction (the COP2 computational ops) keeps samples of the real
  instruction words and vector unit states it ran on (its 1st, 2nd, 4th, 8th … run, up to 16);
  its time each is those samples run on copies of their vector units, enough times to take at
  least 5 ms, the fastest of three rounds that go through every instruction in turn. Its share of
  the RSP time is its count × its time each over the scenes' total replay time. It times the
  vector unit's own work, not the interpreter's fetch and decode, which is what a SIMD route
  changes.
- **Keeping and replaying.** `--keep <dir>` is `--rsp` that keeps `64beats.rsp` and `mario.rsp`,
  and `--replay <file>` replays a kept one without playing its scene (2.4, *Before you measure*).
- **In the browser** the page receives the recording in 16 MB pieces (a single response of 100 MB
  or more closes Chrome under Playwright) and replays it through the same Rust, timed with
  `performance.now()`.

The RSP benchmark's baseline, 2026-12-10, Apple M5 Pro, Chrome 158, the build of nr-99pa.3 (Mario's
80 s are about 4.5 times 64Beats' RSP work; every replayed task matched in both places):

```text
RSP alone (replayed tasks)     native     browser (Chrome)
64Beats                         2,757 ms    3,771 ms
Mario, castle grounds          12,635 ms   16,943 ms

Slowest vector instructions    time each          share of the
                               native   browser   browser's RSP time
VMADN                            8 ns     11 ns    6%
VMADH                           10 ns     10 ns    5%
VMUDL                           10 ns     12 ns    3%
VMADM                            9 ns      9 ns    3%
VMUDN                           11 ns     11 ns    2%
VADD                             6 ns      8 ns    2%
VMULF                           17 ns      8 ns    1%
VSUB                             8 ns      8 ns    1%
and 26 more, each under 1% of the browser's RSP time
```

What it says for the SIMD evaluation: the vector unit's own work is under half of the RSP's
replay time (the eight named instructions 23%, the other 26 under 1% each, so at most 49%). The
rest is the interpreter: fetch, decode and the scalar core, the vector loads and stores, and the
MFC0/MTC0 polling. Even a SIMD route that made every vector instruction free would leave more than
half of the RSP's time, which points at the pre-decoded RSP (nr-99pa.15) as at least as large a
win. The multiply-accumulate family (VMADN, VMADH, VMADM, VMUDL, VMUDN) is where a SIMD route
pays most. The browser is about 1.35 times slower than native here, much closer than on whole
scenes. VMULF is the one instruction faster in the browser than natively (8 ns against 17 ns),
with the timing rounds interleaved across instructions, so it is not a cold start: the native
code generation of its path is worth a look when the SIMD routes are compared.

**Keeping the evaluation cheap:**
- First count which vector opcodes the captured tasks spend their time in.
- Prototype only those few in each candidate: `core::arch::wasm32`, `wide`, `fearless_simd`, and
  layout plus autovectorisation.
- Every candidate must pass the fuzzer against the scalar reference before it is timed.

Enabling `+simd128` in the wasm build (7.3) does not wait for this. It is the baseline every
candidate is measured from.

**Evaluated in nr-99pa.12, and decided (navigator, 2026-12-12): `fearless_simd`.**

- **What was prototyped.** The eight instructions with 1% or more of the browser's RSP time (VMADN,
  VMADH, VMUDL, VMADM, VMUDN, VADD, VMULF, VSUB), four times over: plain 8-lane array loops for
  LLVM to vectorise, `core::arch::wasm32`, `wide` 1.7 and `fearless_simd` 1.3. All four passed the
  fuzzer against the scalar reference (200,000 random states natively, 20,000 in Chrome) before
  they were timed, and each failed it when broken on purpose.
- **The layout they share.** The vector registers are host-order `[u16; 8]` and the accumulator
  three planes of lanes (high, middle, low). LWC2, SWC2 and MFC2/MTC2 see the console's
  big-endian bytes, and a save state holds what it held before. The layout alone changes neither
  the RSP's time nor its behaviour (a long random run is pinned).
- **How they were timed.** Both scenes' tasks were recorded once and every build replayed that one
  recording, through the same `Replay` as `n64_bench --rsp`, four times each, interleaved, natively
  and in Chrome. 2026-12-12, Apple M5 Pro, Chrome 158, load average 4–6 for most runs (up to 52 for
  single ones), so the fastest of the four is shown:

```text
RSP alone (replayed tasks)        64Beats                Mario, castle grounds
                               native    browser         native     browser
Before (scalar, byte layout)   2,509 ms  3,510 ms        11,547 ms  15,868 ms
New layout, scalar             2,491 ms  3,454 ms        11,780 ms  15,820 ms
Autovectorised                 2,279 ms  3,201 ms         8,848 ms  12,466 ms
wide                           2,306 ms  3,110 ms         8,715 ms  11,037 ms
fearless_simd                  2,254 ms  3,085 ms         8,102 ms  11,136 ms
core::arch::wasm32             2,595 ms  3,213 ms        11,891 ms  10,935 ms
                               (scalar natively)         (scalar natively)

Time each in Mario, browser   scalar  auto   wide  fearless  wasm32
VMADN                          11 ns   6 ns   4 ns   4 ns     3 ns
VMADH                          11 ns   6 ns   4 ns   4 ns     4 ns
VMUDL                          13 ns   5 ns   3 ns   3 ns     3 ns
VMADM                          10 ns   7 ns   4 ns   4 ns     4 ns
VMUDN                          12 ns   5 ns   3 ns   3 ns     3 ns
VADD                            8 ns   5 ns   3 ns   3 ns     3 ns
VMULF                          11 ns   5 ns   5 ns   5 ns     4 ns
VSUB                            9 ns   6 ns   3 ns   3 ns     3 ns
```

- **What it says.** In the browser `wide`, `fearless_simd` and `core::arch::wasm32` are within
  run-to-run noise of each other, about 30% less RSP time in Mario; the autovectorised loops reach
  about 20%. Natively `fearless_simd` is fastest (30% less), and `core::arch::wasm32` gains nothing
  without a second, NEON, path.
- **Why `fearless_simd`.** Fastest natively and level in the browser, one source for every host, no
  `unsafe` in NESER, and one dependency. On x86-64 it picks SSE2, SSE4.2 or wider at run time;
  x86-64 was not timed. The losing prototypes are in the history of nr-99pa.12's pull request.
- **64Beats gains less** (about 10%): more of its RSP time is outside these instructions.

**In the whole game** (`n64_bench`, 2026-12-12, Apple M5 Pro, Chrome 158; before is main at
bf0a496f, after is nr-99pa.12, the runs alternating). Native figures are four `--native-only` runs
each at load average 3–7; browser figures are two full `--rsp --mario` runs each at load average
5–13:

```text
Scene                   native                      browser (Chrome)
                        before       after          before       after
64Beats                 134–138%     139–140%       108–109%     109–110%
Mario, castle grounds   92–93%       97–98%         69–70%       75–77%
  slowest second        62–69%       68–71%         45–52%       57%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 54%   14%   12%   18%   2%
64Beats, after                  55%   14%   12%   17%   2%
Mario, castle grounds, before   38%   11%   30%   17%   4%
Mario, castle grounds, after    40%   12%   26%   18%   4%

RSP alone (replayed tasks)      native               browser (Chrome)
64Beats, before                 2,540–2,636 ms       3,584–3,735 ms
64Beats, after                  2,275–2,327 ms       3,223–3,340 ms
Mario, castle grounds, before   12,381–12,674 ms     16,110–16,237 ms
Mario, castle grounds, after    7,951–8,148 ms       10,981–11,272 ms
```

Super Mario 64 is faster in both places: about 5% natively and 8% in the browser. 64Beats, whose
RSP share is 12%, moves by one or two points, within the noise. The two full runs' native scene
figures swung too much with the load to use (Mario 76–82% before and 80–92% after), so the native
row is from the `--native-only` runs.

**Every other vector instruction on the route (nr-99pa.13)**, 2026-12-13. All 64 function codes
of COP2 now run on `fearless_simd`. The scalar code moved to `src/n64/rsp/reference.rs`, which
only the tests compile, and the fuzzer takes every opcode in turn (each new comparison of the
route was broken once on purpose, and each time the fuzzer failed within the 20,000 cases the
browser runs). VMOV and the reciprocals take their one lane and their ROM table in scalar code;
the rest of each is SIMD. LWC2, SWC2 and MFC2/MTC2 no longer convert a whole register to
big-endian bytes and back to touch a few of them, and a whole-block LQV or SQV is eight
byte-swapped lanes.

Apple M5 Pro, Chrome 158; before is main at 3edf17e3. The RSP's tasks of both scenes were
recorded once (as `n64_bench --rsp` records them, the file kept by a temporary patch) and both
builds replayed that one recording through the same `Replay`, natively and in Chrome, six times
each, alternating; load average 4–18, so the medians are shown:

```text
RSP alone (replayed tasks)     native                  browser (Chrome)
                               before      after       before       after
64Beats                        2,326 ms    2,102 ms    3,293 ms     2,853 ms
Mario, castle grounds          8,598 ms    7,680 ms    11,520 ms    10,359 ms
```

Every run after was faster than every run before, but for one native 64Beats run before at load
18. The RSP takes about a tenth less time: the eight instructions of nr-99pa.12 were most of what
SIMD had to give, and what is left is mainly the interpreter around them (nr-99pa.15).

**In the whole game** (`n64_bench --mario`, two runs each way in the order before, after, after,
before, load average 5–8):

```text
Scene                   native                    browser (Chrome)
                        before       after        before       after
64Beats                 135–136%     128–138%     106–110%     108–111%
Mario, castle grounds   95–96%       93–94%       76%          75–76%
  slowest second        69–72%       67–70%       57%          56–57%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats, before                 55%   14%   12%   18%   2%
64Beats, after                  55%   14%   11%   18%   2%
Mario, castle grounds, before   40%   12%   27%   18%   4%
Mario, castle grounds, after    40%   12%   27%   18%   4%
```

**The whole game is no faster than this benchmark can tell.** A tenth of the RSP's share is 1% of
64Beats' time and 3% of Mario's, within the runs' spread.

#### 8.1.2 Threads in the browser (4.8's RDP threads, and later the VI)

Wasm threads need `SharedArrayBuffer` and cross-origin isolation. The VPS can send the headers
(decision 5):

- `Cross-Origin-Opener-Policy: same-origin`
- `Cross-Origin-Embedder-Policy: require-corp`

The page then loads no cross-origin resource that does not opt in. Check whatever the web frontend
loads from other origins.

**The harder constraint is the Rust toolchain.** Threads on `wasm32-unknown-unknown` need the
`atomics` target feature and a standard library rebuilt with it (`-Z build-std`). Both are
nightly-only. `wasm-bindgen-rayon`, the usual crate, documents a pinned nightly with `rust-src`. A
blocking wait (`Atomics.wait`) is not allowed on the browser's main thread, so the emulator itself
must run in a Web Worker.

| Option | What it costs |
|---|---|
| Stay single-threaded on the web | Nothing. RDP threads stay native-only, and 4.8's specialisation must carry the RDP. |
| A pinned nightly toolchain for the threaded wasm build only, with `wasm-bindgen-rayon` | A second toolchain in CI and in the developer setup, against the "one Rust toolchain" rule in `rust-toolchain.toml`. Rayon's thread pool over Web Workers, with the emulator moved into a worker. |
| A pinned nightly, with hand-written Web Workers sharing the wasm memory | The same toolchain cost, but no rayon. A small fixed worker pool sized for the RDP's row split. |
| Wait for wasm atomics in stable Rust | No cost now. When that will happen is unknown. |

**Decided (navigator, 2026-12-10): decide after the web benchmark.** Do the single-threaded work
first and decide on threads once the browser measurement shows whether they are needed.

**Decided (navigator, 2026-12-14, nr-99pa.17): no threads now.** The browser stays
single-threaded, on the one stable toolchain. Revisit if play in the browser shows that the slow
stretches matter (section 8.2).

- Section 6 predicts both games reach full speed natively without threads. The web build is
  probably 1.3–2× slower than native, so threads may be needed there. The web measurement from step
  1 will say whether they are.
- Moving the emulator into a Web Worker is worth doing in any case, and needs no threads or
  nightly. It frees the page's main thread for input, audio and drawing.

#### 8.1.3 A GPU RDP (4.9)

With native-only routes ruled out, the only option is a compute-shader RDP written against `wgpu`.
That runs on WebGPU in the browser and on Metal or Vulkan natively.

- **Browser support.** WebGPU shipped in Chrome and Edge 113 and in Safari 26 (June 2025: macOS,
  iOS, iPadOS). Firefox shipped it in 141 on Windows and in 145 on Apple Silicon macOS. In late
  2025, Firefox on Linux, Android and Intel Macs was still in progress. A software-RDP fallback stays
  in any case.
- **Shader limits.** WGSL has no 8- or 16-bit integer storage types, so RDRAM, TMEM and the frame
  buffer would be packed into 32-bit words in the shaders. That is a cost parallel-rdp, which needs
  Vulkan's 8/16-bit storage, never paid.
- **Cost.** It is a new dependency (`wgpu`) and a multi-month project whose bit-exactness against
  the software RDP has to be built and proven.

**Decided (navigator, 2026-12-10): deferred.** Neither measured game needs it to reach full speed
(section 6). Revisit only if a game turns out RDP-bound after 4.8 and the threads decision.

**Decided (navigator, 2026-12-14, nr-99pa.17): not needed now.** It stays deferred; reconsider only
if another game turns out to be limited by the drawing (section 8.2).

### 8.2 After the single-threaded work (nr-99pa.17)

`n64_bench --mario` on main at 9d7b6aa3 (nr-99pa.16, the last single-threaded part), 2026-12-14,
Apple M5 Pro, Chrome 158, four runs, each started with a 1-minute load below 5. % of real time and,
after the slash, the slowest second:

```text
          64Beats native   browser       Mario native    browser
run 1      151% / 77%     124% / 62%      164% / 106%    126% / 81%
run 2      148% / 73%     118% / 61%      168% / 110%    122% / 82%
run 3      153% / 71%     121% / 59%      163% /  99%    110% / 72%
run 4      155% / 78%     128% / 64%      168% / 111%    126% / 80%

Where the browser's time goes   CPU   glue  RSP   RDP   VI
64Beats                         57%   8%    11%   21%   2%
Mario, castle grounds           26%   7%    31%   30%   6%
```

Run 3 ended with a load of 12.6, from other work on the machine; its Mario browser figures are the
low ones.

- **Both scenes average above full speed, natively and in the browser.** The browser runs 64Beats at
  118-128% and Mario at 110-126%. Against the baseline of 2.4 (57% and 35%) that is about 2.1x and
  3.5x. The two are not the same work: the timing model (4.6) has changed what a console second
  executes since then.
- **The slowest second does not reach full speed.** 64Beats' is 59-64% and Mario's 72-82% in the browser, so the goal
  of 100% with the slowest second included is not met.
- **The browser runs at 81% of the native speed in 64Beats and 73% in Mario**, on the means of the
  four runs (about 70% at the baseline).

**Which seconds are slow.** A temporary probe, not committed, ran the browser half once more with
the profiler started and stopped around every console second (load about 5):

| Scene | Console seconds under real time (of 80) | CPU / RSP / RDP in them |
|---|---|---|
| 64Beats | 4: seconds 1-4, the boot (63-75%) | 41-53% / 22-26% / 13-30% |
| Mario, castle grounds | 21: seconds 7-11, 47 and 66-80 (the slowest, about 80%) | in the 12 slowest, all in 68-80: 22-26% / 32-37% / 30-33% |

**What threads or a GPU could give.** For each second, its RDP share was taken out in part (RDP
threads) or entirely (a GPU RDP). These are upper bounds: they assume the split costs nothing to
keep in step. Each row's slowest second is the slowest after the change, which need not be the same
console second as before.

| RDP time | 64Beats slowest second / seconds under | Mario slowest second / seconds under |
|---|---|---|
| As measured | 63% / 4 | 79% / 21 |
| 2x faster | 73% / 4 | 95% / 14 |
| 4x faster | 79% / 4 | 100% / 1 |
| Gone | 86% / 4 | 105% / 0 |

So four RDP threads would at best bring Mario's slowest second to about full speed, with one second
still under, and nothing done
to the RDP alone reaches it in 64Beats' boot. Threads would cost a second, pinned nightly toolchain
for the web build (8.1.2), and a GPU RDP months of work (8.1.3).

**Decided (navigator, 2026-12-14):**

- **No wasm threads now.** Revisit if play in the browser shows that the slow stretches matter.
- **No GPU RDP now.** Reconsider only if another game is limited by the drawing.
- **The gap goes to a follow-up, nr-sria:** Mario's slowest second at full speed on one thread.
  It does not cover 64Beats' boot.

**What this does not measure.** `n64_bench` times the core in the page. The shipped page also draws
the picture and plays the sound, from a worker (nr-99pa.9).

## 9. Proposed order of work

Web first, no recompilers (section 8). Each step is a small bead. (The area-label vocabulary in
CLAUDE.md has no `n64` label yet; the 7.x steps are `platform`.)

1. **Benchmark scenes and the lockstep harness (5.1, 5.2).** Both built: nr-99pa.1 and nr-99pa.2.
   - **Scenes:** the game jam's 64Beats and Super Mario 64's castle grounds. Super Mario 64 cannot
     be committed, so its benchmark runs locally from a path the developer supplies.
   - **The web build:** measure it in the browser, since that is the target.
   - **An idle-loop counter** (instructions inside tight backward loops per frame), to settle 4.7's
     value and the CPU-cost puzzle in 2.2.
   - **An RSP benchmark** on captured microcode tasks, natively and in the browser, with a count of
     the time per vector opcode (8.1.1). Built in nr-99pa.3: `n64_bench --rsp`.
2. **VI line filter (4.10).** The best payoff for effort, self-contained and exact.
3. **Batched run loop:** N64 first (4.1, built in nr-99pa.6), then the platform API for every
   console (7.1, built in nr-99pa.7).
4. **SIMD128 in the wasm build (7.3, built in nr-99pa.8),** and the emulator moved into a Web Worker
   (8.1.2).
5. **VR4300 timing model (4.6).** Here because:
   - The timing model is on the roadmap and reduces the instructions emulated per console second.
   - It changes every golden frame captured at a fixed step count, so it lands before the later
     steps, which are then measured against the final timing.
   - The pre-decoded interpreter (step 8) carries each instruction's cycle cost in its decoded
     entry. That is easier to design once the costs are known.
6. **RDP per-primitive specialisation (4.8, built in nr-99pa.11).**
7. **RSP vector unit:**
   - evaluate the SIMD candidates on the RSP benchmark (8.1.1). Done in nr-99pa.12, which also
     built the new layout, the fuzzer and the chosen route for the eight costliest instructions;
   - then every other instruction on that route (4.3). Done in nr-99pa.13.
8. **Pre-decoded VR4300 interpreter** on I-cache lines (4.2), and pre-decoded RSP IMEM.
9. **Exact idle-loop skipping (4.7),** if step 1 shows idle time worth taking.
10. **Re-profile both games on the web.** Then decide on wasm threads for the RDP (8.1.2). A GPU RDP
    (8.1.3) is considered only if a game is still RDP-bound after that. Done in nr-99pa.17 (8.2):
    neither, for now.

## 10. Sources

- **NESER code:**
  - `src/n64/system.rs` (bus, `tick`, `advance_devices`);
  - `src/n64/cpu/{mod,exec,cache}.rs`;
  - `src/n64/rsp/{mod,vector}.rs`;
  - `src/n64/rdp/{mod,pipeline}.rs`;
  - `src/n64/console.rs`;
  - `src/frontends/native/frame_runner.rs`;
  - `src/platform/emulator.rs`.
- **Profiles:** macOS `sample` on `n64_run --speed`, 2026-12-09, M5 Pro, with the game jam ROM
  (release 1.2.1) and a Super Mario 64 cartridge image (not in the repository). The commands are
  in section 2.
- **ares:**
  - CPU and RSP recompiler design comments: `ares/n64/cpu/recompiler.cpp`,
    `ares/n64/rsp/recompiler.cpp` (https://github.com/ares-emulator/ares);
  - `ares/n64/accuracy.hpp`;
  - v127 (sljit) and v130 (parallel-rdp on macOS) release notes at ares-emu.net.
- **Gopher64:** https://github.com/gopher64/gopher64 (`src/device/cache.rs`, `rsp_cpu.rs`,
  `rsp_interface.rs`).
- **parallel-rdp:** https://github.com/Themaister/parallel-rdp, and the libretro announcement
  https://www.libretro.com/?p=48552.
- **parallel-rsp:** https://github.com/Themaister/parallel-rsp. Benchmarks:
  https://www.libretro.com/index.php/parallel-n64-with-parallel-rsp-dynarec-release-fast-and-accurate-n64-emulation/
- **libretro 2016 profiles (RDP and RSP shares):**
  https://www.libretro.com/index.php/parallel-rdp-and-rsp-updates-september-2016
- **angrylion-rdp-plus:** https://github.com/ata4/angrylion-rdp-plus (`n64video.c`, `rasterizer.c`).
- **Dillonb's emulator:** https://github.com/Dillonb/n64. Its IR: https://github.com/Dillonb/dgbir
- **mupen64plus new_dynarec:**
  https://sources.debian.org/src/mupen64plus-core/2.6.0-2/doc/new_dynarec.mediawiki
- **CEN64:** https://github.com/n64dev/cen64
- **v86** (wasm JIT design): https://github.com/copy/v86/blob/master/docs/how-it-works.md
- **Wasm SIMD support:** https://web-platform-dx.github.io/web-features-explorer/features/wasm-simd
- **dynasm-rs:** https://github.com/CensoredUsername/dynasm-rs
- **cranelift-jit:** https://github.com/bytecodealliance/wasmtime/tree/main/cranelift/jit
- **Apple JIT porting guide:**
  https://developer.apple.com/documentation/apple-silicon/porting-just-in-time-compilers-to-apple-silicon
- **cqcumbers on N64 dynarecs:** https://emudev-org.pages.dev/2021/02/01/Dynarec.html
- **wasm threads in Rust (nightly, build-std):** https://github.com/RReverser/wasm-bindgen-rayon
- **WebGPU browser support:** https://web.dev/blog/webgpu-supported-major-browsers
- **`std::simd` status:** https://github.com/rust-lang/rust/issues/86656
- **`wide`:** https://docs.rs/crate/wide/latest
- **`fearless_simd`:** https://docs.rs/fearless_simd

Not verified in a primary source:

- the Apple MAP_JIT details;
- the threading inside ares;
- any measured angrylion-plus threading speed-up.

The speed-up ranges not attributed to a source are this document's estimates.
