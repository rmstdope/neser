# nr-99pa.14 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-13
- **PR:** #3762

## The content-exclusion guard refused a command over Markdown bold in a sed pattern

**What happened.** A Bash call that edited one line of `docs/n64/performance-architecture.md` with
`sed`, whose pattern held the line's `**bold**`, was refused twice: "Pattern syntax error near
position 158: recursive wildcards must form a single path component". The call also held a commit
and a build, so neither ran, and a background check started right after it used stale binaries.

**Why.** Not established. The message reads as if the guard took `**` for a glob.

**Cost.** A restarted check (a few minutes), and the doc's section 9 has no "done in nr-99pa.14"
note on step 8, since the guard says not to work around a block.

**Prevent by.** `.claude/skills/produce-bead/SKILL.md`, *Building*: edit Markdown with the Edit
tool, not `sed` in Bash, and keep an edit in a call of its own.

**Seen before:** nr-rznu, nr-99pa.13 (the guard refused a command over files it did not name).

## Showing the new CPU matches the old needed a hand-made harness

**What happened.** The bead asks that the lockstep harness show identical behaviour, but both of
its sides run the same CPU code, so a change to that code is compared with itself. An uncommitted
example printed a hash of the machine every million steps, built once from main and once from the
branch, and the two trails were diffed.

**Why.** `n64_lockstep` compares two ways of running one build, and writes nothing that another
build's run can be compared with.

**Cost.** About 20 minutes to write it and run it over every CI ROM.

**Prevent by.** `src/bin/n64_lockstep.rs`: an option that writes each checkpoint's hash to a file,
and one that compares a run against such a file.

**Seen before:** nr-99pa.12, nr-99pa.13 (two builds compared with a hand-made harness).

## Binaryen inlined the CPU's line runner, and the report counted its time as glue

**What happened.** The first browser profile of the new runner showed the CPU at 34% of 64Beats
where main had 55%, and `N64Console::run_batch_until` at 30%: `run_steps` had no frame of its own.

**Why.** `wasm-opt -O3` does not honour Rust's `#[inline(never)]`.

**Cost.** One extra browser build and run.

**Prevent by.** Done here for this function (`--no-inline=*run_steps*` in
`scripts/n64_bench_browser.mjs`). Check that a new hot function has a frame in the profile before
reading the CPU and glue shares.

**Seen before:** nr-99pa.1.
