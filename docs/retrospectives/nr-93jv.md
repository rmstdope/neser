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
