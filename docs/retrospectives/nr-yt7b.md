# nr-yt7b — retrospective

- **Implementer:** Rogue
- **Date:** 2026-12-26
- **PR:** #3795

## Embedding a script from outside src/ broke two things only the full gate and the review saw

**What happened.** `include_str!("../../scripts/n64_bench_browser.mjs")` passed the fast gate and
clippy, then failed `scripts/test_crate_package.py` 30 minutes into the full gate: the crate's
`include` list did not carry the file. The review then found that `rust_paths` and CI's `rust`
filter did not count it either, so a change to the script alone would have skipped the Rust jobs.

**Why.** A file embedded from outside `src/` is listed in three places (`Cargo.toml` `include`,
`.cerebro/project.conf` `rust_paths`, `.github/workflows/ci.yml`), and only the first has a check.

**Cost.** One failed full-gate run, one review finding and a gate in a fresh clone.

**Prevent by.** `scripts/test_project_conf_rust_paths.py`: derive the embedded files from the
`include_str!`/`include_bytes!` calls, as `test_crate_package.py` does, and require each to
classify as `rust`, instead of the hand-kept `CARGO_INPUTS` list.

**Seen before:** nr-81i7, nr-w1pc, nr-ubcv (the crate package check caught an embedded file only in
the full gate; nr-w1pc proposed running that test in the fast gate).

## The content-exclusion guard refused deleting a throwaway clone

**What happened.** After the gate in a clone under the session scratchpad, `rm -rf` of the clone
was refused for its `.vscode/settings.json`. The whole command was refused with it, and the clone
was left in place.

**Why.** The guard protects editor settings files wherever they are, a copy of the tree included.

**Cost.** One refused call, and a clone with its build folder left on disk until the scratchpad is
cleared.

**Prevent by.** `.claude/skills/produce-bead/SKILL.md`, *Building*: say that the throwaway clone is
not to be deleted by the producer (or is deleted by the fleet's tooling).

**Seen before:** nr-99pa.13 (the guard refused a command that took a copy of the worktree).
