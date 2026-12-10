# nr-99pa.1 — N64 speed can be measured in the same scenes, natively and in the browser

## The browser profile put the RSP at 0%

**What happened.** The first full `n64_bench` run showed 0% of the browser's time in the RSP for
both scenes. The RSP runs in `SystemBus::run_rsp`, which is `#[inline(never)]` so that a native
profile sees it. In the browser's CDP profile, `run_rsp` had no frame at all: its time was counted
inside `N64Console::run_tick`, as glue.

**Why.** `wasm-opt -O3` (Binaryen) inlines by its own rules and does not know about Rust's
`#[inline(never)]`. The hint reaches LLVM, not the wasm optimiser that runs after it.

**Cost.** One full benchmark run (about 13 minutes) whose breakdown was wrong, plus a second run to
take the baseline.

**Prevent by.** Anything that relies on a function keeping its own frame in the web build (a
profile, a stack-based attribution) passes `--no-inline=<pattern>` to `wasm-opt`, as
`scripts/n64_bench_browser.mjs` now does for `*run_rsp*`. Check for the function in the built
wasm's names before trusting a breakdown by block.

**Seen before.** No.

## A ci.yml job may not ask for pull-requests: write

**What happened.** The first version of the speed check was a `ci.yml` job with
`pull-requests: write`. The full gate's `test_release_workflow.py` failed: `release.yml` calls
`ci.yml` (`workflow_call`), and a called workflow's jobs cannot ask for more than the caller
grants (nr-9dm1).

**Why.** A permission is checked when the called workflow is parsed, whatever the job's `if:`
says, so the release would have had to grant pull-request writes.

**Cost.** One full gate run (about 15 minutes) and a move of the job into
`.github/workflows/n64-speed.yml`.

**Prevent by.** A job that writes to pull requests or issues goes in a workflow of its own, never
in `ci.yml`. `test_release_workflow.py` catches it, but only in the full gate.

**Seen before.** No.
