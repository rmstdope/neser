# nr-dezp — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-11-29
- **PR:** #3423

## A CI-duration acceptance could not be judged from the per-test durations alone

**What happened.** The acceptance asked for the test's CI duration to drop by at least 12 s. The bead's evidence gave the test as 50.7 s, but that figure belonged to the neighbouring test at :417. The resync-limit test at :454 took 57.9 to 60 s across five main runs. On the PR, the same head took 47.0, 47.9 and 47.3 s, which is a drop of about 11.5 s by medians. Cutting the shortened limit from 2 s to 1 s changed nothing measurable. One more run on a slower runner took 1.1 min, and its whole play-together file ran about 30% slower. Temporary `Date.now()` marks in the test finally showed where the time goes:
- 45 s in `startPlaying`;
- 18 s from the tamper to the joiner's resync screen;
- 1.4 s from that screen to the host's ended screen, which is the wait that used to be at least 15 s.

**Why.** CI runners differ in speed by tens of percent from run to run. The connect phase and the hash-mismatch detection dominate this test, and both scale with the runner, so a 13 s saving is the same size as the noise between runs. The bead's 50.7 s was the wrong test's line in the log.

**Cost.** Four extra web-integration CI runs, about 1.5 h of wall time. That included a pointless 2 s → 1 s change, made before the marks showed the limit was no longer the cost.

**Prevent by.** For an acceptance written as "CI duration drops by N s", measure the segment the change touches first, with timing marks printed from the test (the list reporter shows test stdout), and compare totals only as medians over several runs. A Testing bead should quote the test's own duration line. Here the 50.7 s came from the line just above it in the log.

**Seen before.** nr-v5x (timing comparisons skewed by load: check `uptime`, prefer a load-independent measure).

## The play-together spec cannot run locally at load average ~90

**What happened.** On unchanged main, `smoke-port -- pnpm exec playwright test …play-together… -g "never reaches the joiner"` failed. The joiner's resync screen never appeared within 20 s. The snapshot showed 4.1 fps.

**Why.** Established. At 4 fps the lockstep hash is compared too rarely for the mismatch to be found within `CONNECT_TIMEOUT_MS`.

**Cost.** No local before/after measurement. CI had to serve as the only validation.

**Prevent by.** Run `uptime` before a local Playwright play-together run. Above roughly the core count, go straight to CI for that spec.

**Seen before.** nr-qymp and nr-v5x (load from other sessions skewing timing-sensitive tests).
