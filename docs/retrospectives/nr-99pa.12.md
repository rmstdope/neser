# nr-99pa.12 — retrospective

- **Implementer:** Storm
- **Date:** 2026-12-12
- **PR:** #3760

## A 200,000-case fuzzer could not see a one-off error in VMULF's rounding edge in the browser

**What happened.** The review changed `0xC000` to `0xC001` in the route's VMULF sign test. The
native fuzzer first failed at case 43,289, so the browser's 20,000 cases, the only test of the
wasm route, would have passed it. With 0x4000 and 0xC000 added to the fuzzer's lane values it
fails at case 9.

**Why.** The edge values were the clamps' and carries' (0, 0x7FFF, 0x8000, 0xFFFF). No two of them
multiply to -0x4000, where twice the product plus 0x8000 changes sign. Breaking a route on purpose
(dropping a flag update) proved the fuzzer was wired up, not that it reached the edges.

**Cost.** One review finding and a second gate run, about 25 minutes.

**Prevent by.** When fuzzing an exact rewrite, take each comparison constant in the new code, give
the generator operands that land on it, and mutate that constant by one to see the test go red
within the smallest case count any run uses.

**Seen before:** nr-99pa.11 (a random pin passed while breakages went through it).

## Native scene figures from the full benchmark runs could not show a 5% gain

**What happened.** Two full `n64_bench --rsp --mario` runs each way gave Super Mario 64 76–82% of
real time natively before and 80–92% after, one "after" below a "before". Four alternating
`--native-only` runs each gave 92–93% and 97–98%.

**Why.** Other builds ran on the machine (load average 5–13 during the full runs, over 100 earlier
in the pass); a full run takes about nine minutes, long enough for the load to change under it.

**Cost.** About 20 minutes of extra runs. Comparing the candidates was not affected: every build
replayed one recording of the RSP tasks, which takes seconds and was interleaved.

**Prevent by.** For a before-and-after under 10%, plan alternating `--native-only` runs for the
native column from the start. To compare variants of one component, record its input once and
replay it in every variant.

**Seen before:** nr-99pa.1 (timings compare only under the same load).
