# nr-dt39 — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3422

## The full gate went red on netplay tests this change does not touch

**What happened.** `./scripts/gate-full.sh` passed every leg until `pnpm test`. There, three tests in
`web/src/netplay/play.test.ts` failed ("two computers at slightly different speeds (nr-ayk5.7)"):
two hit the 5 s timeout, and one failed with `expected 6 to be less than 5`. The PR touches no
file under `web/`. That test file then passed alone (59/59), and so did a full `pnpm test` rerun
(1139/1139).
**Why.** The machine's load average was 58–80 while several producers were building. These tests
depend on wall-clock time and the 5 s default timeout. This is not established beyond that.
**Cost.** About ten minutes: reading the failure, rerunning the file and the leg, and filing the bug.
**Prevent by.** nr-9ckh: make the three tests independent of wall-clock time, as nr-qymp did for the
netplay sending tests.
**Seen before.** nr-qymp (the netplay sending tests timed out on a loaded machine).
