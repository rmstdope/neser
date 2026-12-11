# nr-99pa.9.5: `run(FRAME_MS)` in the play test harness never returns

**What happened.** Two new `play.test.ts` cases waited for a phase with `while (...) await run(FRAME_MS)`. Both hit Vitest's 5 s timeout, and even the `console.log` inside the loop never printed. Using `run(10)` fixed both.

**Why.** `FRAME_MS` is `1000 / FULL_SPEED`, which is fractional. `run(ms)` loops until `performance.now() >= now + ms` and advances the fake clock to `min(end, next whole-millisecond tick)`. Once the clock is within a fraction of a millisecond of a fractional `end`, `vi.advanceTimersByTimeAsync` is given a sub-millisecond step and appears not to move the faked `performance.now()`. The loop then spins without end. That last point was not established beyond the symptom.

**Cost.** About ten minutes: two 5 s timeouts, a debug print that never showed, then the diagnosis.

**Prevent by.** In `web/src/netplay/play.test.ts`, give `run` only whole milliseconds. Either `run` rounds `ms` up with `Math.ceil`, or its doc comment says so. Use `runSteady` for fractional intervals.

**Seen before.** Related: `docs/retrospectives/nr-ayk5.7.md` notes that `run` rounds animation-frame intervals to whole milliseconds. It does not cover the hang on a fractional duration.
