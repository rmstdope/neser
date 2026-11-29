# nr-qymp — retrospective

- **Implementer:** Bishop
- **Date:** 2026-11-29
- **PR:** #3414

## A Vitest test that timed out kept running and failed the next test

**What happened.** `pnpm exec vitest run web/src/netplay/session_sending.test.ts` failed 11 of 17 times at load average ~60. One test timed out at 5 s, and the next test then failed on an assertion that was not its own: `expect(starts).toEqual([])` received a `{ role: "join", inputDelay: 2 }` start.

**Why.** Established. The `run()` helper waited out 50 real `setImmediate` rounds per 10 ms fake-clock step, so long fake runs took 5–18 s of wall time under load. Vitest does not stop a test body when it times out. The body kept advancing the fake clock that the next test's `beforeEach` had installed, and its session's late start was pushed into the module-level `starts` the next test was checking. The failure that gets reported is therefore often not the test that is slow.

**Cost.** Unrelated gate runs went red: Rogue's nr-gghl.1, and earlier nr-5qo5. Here, one bead to diagnose and fix.

**Prevent by.** A fake-timer test helper flushes microtasks between steps (`await Promise.resolve()`), never real macrotasks. Callbacks write into state the current test owns, never a module-level variable reassigned in `beforeEach`. When one test times out, look first for the next test's odd failure. `web/src/netplay/play.test.ts` was also seen failing under load in nr-5qo5 ("expected 6 to be less than 5"). This bead did not touch it, and it wants its own Testing bead.

**Seen before.** nr-5qo5 (the same files failing under load; cause not established there).
