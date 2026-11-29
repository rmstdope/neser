# nr-0dac — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3424

## The first timing of a CI-time acceptance read 2m46s, though the job it measured took 58 s

**What happened.** The acceptance asks for under a minute from web-integration finishing to the
run finishing. On run 46226671824, `gh run view --json jobs` showed web-integration (2/2) done at
05:24:34 and the run done at 05:27:20. The web-container job itself ran 05:26:21–05:27:19. Only
the jobs API (`created_at` against `started_at`) showed the other 106 s: web-container waited that
long for a runner. Earlier runs had waited 2–3 s, and both shards on the same run had also queued
for about 100 s. A later run at the head measured 36 s.
**Why.** Runner congestion while several fleet branches ran CI at once. The run-level timestamps
that `gh run view` prints include it.
**Cost.** One more run to measure, and a small extra change (dropping the buildx setup, 12 s)
made partly to keep a margin under queue noise.
**Prevent by.** A plan whose validation times CI reads both `created_at` and `started_at` from
`gh api repos/<owner>/<repo>/actions/runs/<run>/jobs`, reports queue time apart from job time,
and judges the acceptance on a run whose queue time is ordinary.
**Seen before.** nr-3bo (CI queued behind other fleet runs, from the polling side).

## web-integration shard 2 ran 15–30 minutes on every branch, so one run timed out

**What happened.** Shard 2's tests normally take about 6 minutes. Today they took 15–25 on main and
on four other branches, and on run 46229329832 (this PR, abb78348) they hit the 30-minute job
timeout and were cancelled, which skipped web-container. None of shard 2's steps change in this
PR.
**Why.** Not established here; nr-dezp (a play-together test that waits out its time) was in
flight against it.
**Cost.** One cancelled run, about 30 runner minutes.
**Prevent by.** Not this bead's to fix; the run-length comparison against main
(`gh run list --workflow CI` then each run's `web-integration (2/2)` job times) is what showed it
was not the change, and is worth doing before reading a timeout as one's own.
**Seen before.** none found.
