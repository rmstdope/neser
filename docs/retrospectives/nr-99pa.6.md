# nr-99pa.6 — the N64 runs a batch per frontend call

- **Implementer:** Cyclops
- **Date:** 2026-12-11
- **PR:** #3724

## The "before" benchmark measured edited code

**What happened.** I started `n64_bench --mario …` on the untouched tree to take the "before"
numbers, then wrote the change while it ran, without compiling. The native half used the binary
built before the edits. The browser half runs `node scripts/n64_bench_browser.mjs build` when it
reaches the browser, and that built the web build from the edited tree, so the browser "before"
could already include the change. The run also measured no 64Beats, because a prepared worktree has
no `roms/n64/homebrew/gamejam2024.z64` until `scripts/fetch_n64_homebrew.sh` runs, and the report
said only `not run` for that row.

**Why.** `n64_bench`'s browser half compiles from the working tree when it gets to it, not when the
run starts; the game jam is fetched, not tracked.

**Cost.** One discarded bench run, about 12 minutes, and a rerun with the edits set aside in a WIP
commit and main's `src` checked out.

**Prevent by.** A *Before you measure* step in `docs/n64/performance-architecture.md` 2.4: fetch
the game jam first, and leave the tree untouched until the whole run, browser half included, has
finished (or take "before" from a separate checkout of main).

**Seen before.** nr-99pa.5 (`docs/retrospectives/nr-99pa.5.md`): the same trap. This is its second
time.

## A lockstep test that could not fail

**What happened.** `the_batched_candidate_follows_an_interrupt_the_cpu_raises_through_the_rsp_registers`
stayed green with the change it guards removed. Its program is an eight-instruction loop, and the
lockstep compares at every 1000 steps, a multiple of 8, so every checkpoint fell where MI's line was
down on both sides.

**Why.** The checkpoint interval was a multiple of the test program's period.

**Cost.** About 10 minutes. It was caught because I ran the test against the mutation it guards
before trusting it.

**Prevent by.** A sentence in the `Lockstep` docs (`src/n64/lockstep/mod.rs`): a test whose
difference shows only in part of a loop uses a prime interval. And the habit this caught it with:
mutate the guarded line once, and see the test go red.

**Seen before.** Nothing like it yet.
