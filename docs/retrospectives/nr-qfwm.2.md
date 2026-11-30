# nr-qfwm.2: the web Game Boy PPU viewer

## Playwright run in parallel under fleet load fails in Settings, not in the change

**What happened.** The first run of `gb-ppu-viewer.integration.spec.ts` with `gb-debugger.integration.spec.ts`, at Playwright's default worker count, reported 2 failed and 6 flaky. Every failure was the same: `openSettings` timed out waiting for `#settings-panel` to become visible, including in the unchanged `gb-debugger` tests. Run with `--workers=1`, all of them passed, then and on every later run.
**Why.** The machine's load average was about 30 on 18 cores, from other fleet sessions running cargo and clippy. Several Chrome instances, each starting the wasm core, did not open the Settings dialog within the expect timeout. Nothing in the change touched Settings.
**Cost.** About ten minutes and two extra suite runs, spent ruling out the change before reading the machine's load.
**Prevent by.** Under `produce-bead` *Workspace*, next to `smoke-port`, a line saying that a browser suite failing in a step the change does not touch is first rerun with `--workers=1`, after checking `uptime`, before any debugging.
**Seen before.** Not that I found. `nr-1wbx` is a CI teardown timeout with a different cause.

## The page already scrolls sideways at phone width, so "no horizontal scroll" cannot be asserted for one panel

**What happened.** The planned phone-width check (`document.documentElement.scrollWidth <= innerWidth`) failed at 390 and 420 px with the viewer closed as well as open. The top bar's buttons (`#record-open` and others, with the debugger button on) reach past the window. The page's width even varied between runs (640, 719, 735 px).
**Why.** The top bar overflows at phone width with the debugger button shown. That predates this bead.
**Cost.** One rewrite of the spec. It now checks that every tab fits inside the viewer, and the plan and the PR say so.
**Prevent by.** A bead for the top bar's overflow at phone width, if the navigator wants one. Until then, a phone-width spec measures its own container, not `documentElement`.
**Seen before.** No.
