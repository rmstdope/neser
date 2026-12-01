# nr-93jv — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-01
- **PR:** #3523

## A scroll place restored after the NES panel redraw was pulled back by about 116 px a moment later

**What happened.** The hexdump rows' `scrollLeft` was read before `updateDebuggerPanel` replaced the panel's HTML and set back afterwards. A `console.log` straight after the restore printed the right value (139). Yet the Playwright keep-place test read 23 after Step into. The restore was correct, and something later in `showDebuggerPanel` moved it.

**Why.** `showDebuggerPanel` calls `updateZoomButtonState()` after the redraw. Its `probeZoomAvailability` resizes the canvas to try the neighbouring zoom levels. While the picture is smaller, the docked debugger beside it is wider, so the rows' maximum `scrollLeft` shrinks and the browser clamps the place. Restoring the canvas does not bring the place back. Any scroll position kept inside the docked debugger, sideways or (for a pane whose height depends on the picture) up and down, is exposed to this.

**Cost.** About 15 minutes: a probe spec and an instrumented build to find where the value changed.

**Prevent by.** The comment now in `showDebuggerPanel` (`web/src/app.ts`). It reads the place again before `updateZoomButtonState()` and restores it after. Any future state kept in the docked panel should be restored after that call, not only after the `innerHTML` rebuild.

**Seen before.** nr-dv5 and nr-b5h record the zoom probes' cost (backing-store reassignments), not this layout side effect. None found for this.

## The Playwright spec failed wholesale locally under the default workers

**What happened.** `smoke-port -- pnpm exec playwright test …debugger-width…` with `NESER_WEB_PREBUILT=1` and the default local worker count failed 7 of 8 tests. The errors were `page.goto: net::ERR_SOCKET_NOT_CONNECTED` and the game never reaching "running". The same run with `--workers=1` gave the expected results. The reviewer later saw 4 older tests flaky in a parallel run.

**Why.** Not established. It may be the `python3 -m http.server` behind `pnpm run serve` refusing connections under several browsers at once.

**Cost.** One wasted RED run, a few minutes.

**Prevent by.** Run the web integration specs locally with `--workers=1`, as CI does (`workers: process.env.CI ? 1 : undefined` in `playwright.config.ts`). The Validation line in a plan should say so.

**Seen before.** None found.

## The rework after the failed verification (Rogue, 2026-12-01, PR #3531): no hexdump row showed, and every test passed

**What happened.** Verification at 4c804a32 found `.debugger-hexdump-block` 0 px tall at 1280x800 and at 1512x801: none of the 16 rows showed. The vitest CSS-rule tests, the six nr-93jv Playwright tests, the cold review and the gate had all passed on it.

**Why.** The box is a flex item of the column `.debugger-regs-scroll`. Giving it a non-visible overflow set its automatic minimum height to 0, so the overflowing column shrank it away. The tests asserted the 16 spans' count, `scrollWidth`, `scrollLeft` and x positions, all of which hold for a box with no height; Playwright also calls a clipped element visible. Nobody looked at the page before delivery.

**Cost.** A failed verification and a second pull request.

**Prevent by.** A browser test of a layout claim asserts that the thing is drawn (`elementFromPoint` inside its own box, as `hiddenRows` in `debugger-width.integration.spec.ts` does), and the producer looks at a screenshot at the acceptance's window size before opening the pull request. A candidate line for *Validation* in `produce-bead`.

**Seen before.** None found.

## The keep-place test failed intermittently once the rows had height

**What happened.** With the fix in, the keep-place test failed after Step over or Run to next frame in some runs (`Expected: 132, Received: 118`). Part of it was the new test helper moving the rows with `scrollIntoView`; the rest remained after that was fixed.

**Why.** The test scrolled the rows to the far end. The right column's width follows the code column's text (360 to 381 px across runs and redraws), so a wider column leaves less to scroll and the browser pulls a far-end place back.

**Cost.** About ten minutes of logging the geometry per redraw.

**Prevent by.** A test that expects a scroll place to survive a redraw sets one part of the way, well inside the smallest range, as the test in `debugger-width.integration.spec.ts` now does.

**Seen before.** The first section of this file records another way this place is pulled back.
