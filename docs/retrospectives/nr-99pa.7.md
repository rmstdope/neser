# nr-99pa.7 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-11
- **PR:** #3725

## The plan's expected speed-up was not there for four consoles, and the first before/after compared different loads

**What happened.** docs/n64/performance-architecture.md 7.1 said the NES, Game Boy and SNES might
spend a share of their time in per-instruction glue similar to the N64's 18–20%. I took the "before"
numbers with `frame_bench` at load average 4–5 and the "after" numbers at 5–8. The first comparison
showed gains of 2–5% that were mostly noise. When I built the "before" binary separately and ran
the two interleaved at the same load, the NES, Game Boy, Game Boy Color and SNES did not change
(within ±1%) and the GBA improved by 2%. Only the N64's frame-step through the platform layer
gained (53% → 63%).

**Why.** The frame loops of the smaller consoles already called the concrete core's `run_tick`
directly: the debugger controllers and `WebConsole<E>` are generic over the core. So the only
dynamic dispatch was on the platform paths (autorun, headless capture, `frame_bench`), and there a
dispatched call costs little next to one instruction of emulation. The doc's estimate had been
written before anyone read how those loops call the core.

**Cost.** About 20 minutes: the A/B build and a 17-minute interleaved run. The bead still shipped
as planned, with numbers that say plainly that it gains nothing for four consoles.

**Prevent by.** A *Measuring a change against main* step in docs/n64/performance-architecture.md
2.4, for any `frame_bench` or `n64_bench` before-and-after: export the base commit with
`git archive <sha> | tar -x -C <scratch dir>`, build it there with its own `CARGO_TARGET_DIR`, then
run base and change interleaved (base, change, base, change, …) and compare medians. Before an
estimate like 7.1's turns into a plan, read how the frontends actually call the core.

**Seen before.** nr-99pa.5 and nr-99pa.6 (the "before" measured edited code). The same-load point
is in the doc's 2.4 ("The machine must be quiet"); the separate-build recipe is new.
