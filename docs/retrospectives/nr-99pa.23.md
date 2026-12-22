# nr-99pa.23 — retrospective

- **Implementer:** Nightcrawler
- **Date:** 2026-12-23
- **PR:** #3775

## Built on a sibling that was being built at the same time

**What happened.** nr-99pa.19 (RSP stretches while the CPU waits) and nr-99pa.23 (the same while it
works) were handed out at the same moment. The second needs the first's `pass_waiting` change, and
its own description says to take it only after nr-99pa.19 and nr-99pa.22 and to re-measure. The
work was done in two hours and then waited most of two days for #3769 to merge, with three rebases.
**Why.** The order was written in the description, not on the board: the two beads were linked
`relates-to`, so nothing held the second back (`bd dep add ... blocks` was refused because the
pair already had an edge).
**Cost.** A session held for about 40 hours, two questions to the navigator, and benchmarks and
lockstep run again on the new base.
**Prevent by.** Whoever files a family writes "take only after X" as a `blocks` edge, not as a
sentence; the ranking step checks a description that says so against `bd dep list`.
**Seen before.** `docs/retrospectives/nr-99pa.10.2.md`, the first section.

## A closure that grew was no longer inlined, and the profile called it glue

**What happened.** The first browser figures showed 64Beats no faster, with `glue` up from 8% to
18%. `run_cpu`'s per-step closure had grown by the lag branch and was no longer inlined into the
CPU's run loop.
**Why.** Nothing says so: the tests and lockstep are green, and the native figures were too noisy
to show it. Only the per-function samples of `n64_bench_browser.mjs run` did.
**Cost.** One extra round of browser benchmarks, about an hour.
**Prevent by.** For a change to `run_cpu`'s closures, look at the per-function samples of the
browser run, not only the report's five blocks; keep the closure's rare paths in
`#[inline(never)]` functions, as `run_rsp_step` is.
**Seen before.** `docs/retrospectives/nr-99pa.1.md` (the browser build inlining against the
native attribution).
