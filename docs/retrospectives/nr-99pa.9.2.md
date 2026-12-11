# nr-99pa.9.2 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-11
- **PR:** #3729

## The leave-recording spec went red under parallel load, and so did main's web code

**What happened.** `smoke-port -- pnpm run test:integration:web` finished with 345 passed, 2 flaky and 1 failed. The failure was `leave-recording.integration.spec.ts:115` ("Throw away and open"), red on its retry too: the toast showed "Cartridge loaded: dmg-acid2.gb", then nothing, never "Recording cancelled". Running the spec alone with the default workers turned 5 of its 9 tests red on the branch. With main's `web/src` checked out it was 5 of 9 red the same way. With `--workers=1` it was 9 of 9 green on the branch, and with `--repeat-each=4` the one test was 4 of 4 green.
**Why.** Not established beyond load: other fleet sessions were building at the same time, and the failures follow the worker count, not the code.
**Cost.** About ten minutes and three extra Playwright runs to show that the red was not this change's.
**Prevent by.** Sage's call, not mine: either the leave-recording scenarios wait on the window's own state with an explicit timeout (as nr-fqll proposed for the debugger specs), or the integration run caps `--workers` by the load average.
**Seen before.** nr-fqll (the same scenarios, failing 6 of 8 on main at load average 54).
