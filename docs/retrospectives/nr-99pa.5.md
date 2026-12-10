# nr-99pa.5 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-10
- **PR:** #3723

## The "before" benchmark would have measured the change it was meant to precede

**What happened.** I started `cargo run --release --bin n64_bench -- --mario …` in the bead's worktree
to take the "before" numbers, then edited `src/n64/vi.rs` while it was still compiling dependencies.
The bench builds the native binary and, later, the browser build (`scripts/n64_bench_browser.mjs
build`) from the same tree. Both would have compiled the edited source, and the "before" would
have measured the change.

**Why.** `n64_bench` builds from the working tree at the moment each half compiles, not from a
commit. Nothing marks a run as "before".

**Cost.** One aborted bench run, about 10 minutes, and a restart with the edit set aside.

**Prevent by.** In `docs/n64/performance-architecture.md` 2.4, where every later part of nr-99pa is
told to measure before and after, add a step: take the "before" run with the tree at the base commit
and touch no source until the run has printed its report. Alternatively, build `target/release/n64_bench`
once and run that binary. The browser half still rebuilds from the tree, so the first is the rule.

**Seen before.** None found.

## Killing n64_bench left its wasm build running, and the next run's browser half failed

**What happened.** After `kill <pid>` of the `nohup bash -c 'cargo run … n64_bench …'` wrapper, a
`node scripts/n64_bench_browser.mjs build` process and its `cargo build --profile wasm-release`
child were still running, reparented to init. I killed them by pid. The next full run printed
`Nothing was measured in the browser: the web build failed:` and quoted only cargo's progress lines.
`node scripts/n64_bench_browser.mjs build` run alone straight afterwards succeeded, and so did a
third full run.

**Why.** The orphans survived because killing the wrapper's pid does not kill its process group.
Why the second run's web build failed is not established: the killed cargo build may have left a
lock or a half-written artifact behind.

**Cost.** One 9-minute benchmark run whose browser half was lost.

**Prevent by.** Start a long benchmark with `setsid` (or kill with `kill -- -<pgid>`) so its whole
tree stops together. In `src/bin/n64_bench.rs`'s web-build error, print the tail of the build's
stderr rather than its head, since the head is only `Compiling …` lines.

**Seen before.** None found.
