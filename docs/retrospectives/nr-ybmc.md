# nr-ybmc: retrospective

## The Game Boy record-and-replay integration test flakes under parallel load

**What happened.** I ran the plan's validation:
`smoke-port -- pnpm exec playwright test web/integration/specs/extended-ux.integration.spec.ts`
(9 workers). It reported 22 passed and 1 flaky. The flaky test was *Given a Game Boy game from a
file, when a run is recorded and saved…* (line 182). Its first attempt timed out at line 190: the
top bar still read `Recording 00:00` after the 10-second wait for `/^Recording 00:0[1-9]$/`. That
is before any save, so before the code this bead changed. The retry passed. The test also passed
3/3 when run alone with `--repeat-each=3 --retries=0`.

**Why.** Not established. The likely cause is that, with 9 workers on one machine, the Game Boy
page does not get a recording second onto its clock within 10 s.

**Cost.** One extra targeted run (about 2 minutes), needed to rule out the bead's own new
assertion in the same test.

**Prevent by.** In `web/integration/specs/extended-ux.integration.spec.ts`, line 190: wait for the
recording to have run frames (for example, poll the run's frame index) rather than for wall-clock
seconds on the top bar, or run this spec with fewer workers.

**Seen before.** Not in `docs/retrospectives/`.
