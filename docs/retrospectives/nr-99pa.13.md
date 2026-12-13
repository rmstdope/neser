# nr-99pa.13 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-13
- **PR:** #3761

## The content-exclusion guard refused commands that took a copy of the worktree

**What happened.** Two Bash calls were refused for access to
`.venv/lib/python3.14/site-packages/certifi/cacert.pem`, although neither named it. Both ran
`git archive HEAD` in the worktree to make a second tree for the "before" benchmark. No copy was
made: the "before" code was measured by checking `src/n64/rsp` out of main inside the worktree.

**Why.** Not established. The guard refuses `*.pem`, and the venv holds one; archiving the tree is
the one thing the two commands shared.

**Cost.** About 10 minutes, and each before-and-after run had to switch sources in place, so no
source could be edited while it built.

**Prevent by.** `.claude/skills/produce-bead/SKILL.md`, *Workspace*: say that a second source tree
is not to be taken for a comparison; check the other revision's files out in place.

**Seen before:** nr-rznu (the guard refused a command over files it did not name).

## Comparing two builds of the RSP needed a hand-made replay harness again

**What happened.** Full `n64_bench --rsp --mario` runs, alternating old and new, gave the same code
up to twice the time (load average 5–26). A verdict came only from recording the tasks once and
replaying them with both builds, which took a temporary patch to `n64_bench` (to keep the
recording), an uncommitted example binary (to replay it natively) and copies of both wasm builds.

**Why.** `n64_bench` records, replays and deletes the recording in one run of about ten minutes.

**Cost.** About 90 minutes of full runs that decided nothing, then the harness.

**Prevent by.** `src/bin/n64_bench.rs`: an option that keeps the recorded tasks, and one that
replays a kept file natively and in the browser without playing the scenes again.

**Seen before:** nr-99pa.12 (the same advice, record once and replay; no tool was added),
nr-99pa.1.
