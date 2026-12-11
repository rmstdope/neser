# nr-99pa.10.2 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-11
- **PR:** #3748

## The part's own tests could not pass until a sibling part, built at the same time, had merged

**What happened.** nr-99pa.10.2 (multiply, divide, FPU) owned five nemu64-test timing tests in
`known_failures.txt`. With only this part built, none of them passed: every measurement of an odd
number of cycles failed "Two measurements aren't close", because nemu64-test's harness relies on a
Count write clearing the half cycle, and the MTC0 costs and the 5-cycle exception entry that its
`JustFire` rows add are nr-99pa.10.6's. The unit tests were green and the cost model right; the
integration tests only turned green on top of 10.6 (checked by applying a copy of its diff to a
scratch tree, then waiting for it to merge and rebasing, about 1.5 hours later).
**Why.** The split at planning gave each failing test one owner by name, but a test is one pass/fail
over many rows, and its rows need several parts. The parts were not marked as depending on each
other, so both were built in parallel and collided in `cp0.rs`, `exec.rs` and `mod.rs`.
**Cost.** About 1.5 hours waiting, one rebase with conflicts in four files, and a benchmark taken
twice (the first "before" and "after" were overtaken by the 10.6 merge).
**Prevent by.** When a plan splits a bead whose tests are measured by a shared harness (the
Count-based timing tests here), give the part that fixes the harness's own clock (Count, MTC0) a
dependency edge from every part that is judged through it (`bd dep add`), so the build order is on
the board rather than in a note.
**Seen before.** None found.

## Benchmark percentages moved 10 to 20 points between runs of the same build

**What happened.** `n64_bench` before/after pairs on one machine gave 64Beats native 73% to 93%
and Mario browser 45% to 56% for the same code, following the load average (4 to 40, other agents
building). A pair taken during a build looked like a 5 to 10 point slowdown.
**Why.** Not established beyond load: the instruction counts per frame, which load cannot move,
were stable across runs.
**Cost.** Four benchmark pairs of 15 to 30 minutes each, instead of one.
**Prevent by.** For a change that only alters how many cycles an instruction costs, report the
instructions per frame (`--idle-loops`, two decimals) as the effect and the percentages as context
with their load averages, as §4.6 of `docs/n64/performance-architecture.md` now does.
**Seen before.** `docs/n64/performance-architecture.md` 2.4 already says to compare runs only under
the same load.
