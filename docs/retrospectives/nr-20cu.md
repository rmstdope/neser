# nr-20cu — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3448

## Playwright's webServer timed out on a fresh worktree's first wasm build, again

**What happened.** The first `smoke-port -- pnpm exec playwright test web/integration/specs/gba-filter.integration.spec.ts` in the freshly prepared worktree ended with `Error: Timed out waiting 600000ms from config.webServer.` No test ran. The cargo wasm build alone reported `Finished wasm-release ... in 8m 01s`, so wasm-bindgen and Vite then overran the 600 s limit. Run again, the same command built incrementally and the specs ran.
**Why.** As in nr-gtx: `playwright.config.ts` allows 600 s for "about two minutes of cargo", but a cold release wasm build on this machine took 8 minutes. The load average was 90–128 from other fleet sessions.
**Cost.** One wasted 10-minute run.
**Prevent by.** The nr-gtx proposal, still open: build the web bundle in `.cerebro/project.conf`'s `prewarm` (`bash scripts/build_web.sh`) for beads whose plan names a Playwright spec, or size `webServer.timeout` in `playwright.config.ts` to a measured cold build.
**Seen before.** nr-gtx (same symptom and cause), nr-zdy.1 (a webServer timeout with a different cause).

## Local Playwright could not measure the change the bead is about

**What happened.** The bead's validation is that the three tests take a few seconds each. At a load average of 90–150, locally every step was slow: navigation 25 s, `setInputFiles` 22 s, each `#screen` screenshot about 7 s. Two of the three tests hit the 45 s test timeout after the skipped-intro poll had passed on its first screenshot. Only a trace showed that the change worked. The reviewer's run on one worker passed all three.
**Why.** CPU starvation from other fleet sessions' builds. Under that load the local clock tells you nothing about CI's time.
**Cost.** Two Playwright runs (about 10 minutes) and reading a trace to separate load from logic.
**Prevent by.** For a bead whose acceptance is a CI time, the plan's *Validation* should name the CI job's timing as the measure and use local runs for pass/fail only, read from a trace when the machine is loaded.
**Seen before.** nr-dezp, nr-qymp (netplay timing tests failing under high load; the same cause, a different symptom).
