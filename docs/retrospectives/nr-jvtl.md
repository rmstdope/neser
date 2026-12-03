# nr-jvtl — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-03
- **PR:** (this pull request)

## The slow screens went unmeasured for a whole session

**What happened.** The bead was handed back once as unmeasurable: the clock and birthday screens
sit behind the game's self-test, a hard reset, B and a second hard reset, and the headless run
stopped at the first backup warning. The figures that did exist were taken at load averages of
59 to 100 and overstated the cost about twofold. In this session a first Node run of the wasm
build also reported plausible numbers while no input reached the game: `WasmSnes::set_button`
takes a 1-based port, `Snes::set_button` a 0-based one.

**Why.** No tool times a core on a scripted screen of a given ROM, and a timing says nothing
about which screen it was taken on.

**Cost.** One handed-back session, a second round of verification, and one discarded benchmark.

**Prevent by.** A script under `scripts/` that loads a ROM into the wasm build in Node, replays
timed presses and resets, prints per-screen frame times and writes a picture of each timed
screen. For this game: A, reset, B, reset, Start, Start reaches the clock screen.

**Seen before.** `nr-vhd.md` (scripted input and a reset reproduced what looked unreachable).
