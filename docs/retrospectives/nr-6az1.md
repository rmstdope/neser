# nr-6az1 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-27
- **PR:** #3801

## The Last game Start button is still unclickable on CI after nr-30ru's taller window

**What happened.** CI run 52043597622, `web-integration (1/8)`, failed two `app-shell` tests on
both tries: "Given an ejected game, when a file that fails to load is picked…" and "Given an
ejected game, when a game's firmware dialog is cancelled…". Both time out clicking `#start`,
with `<header class="app-topbar …">` intercepting pointer events. Both already call
`showLastGameWithoutScrolling`. They passed 15 of 15 locally, and neither runs the code the bead
changed.

**Why.** Not established. Playwright logs "scrolling into view" before the click, and the top bar
then covers the point, so the page does still scroll at 1280×960 on the runner, or Playwright
scrolls it anyway.

**Cost.** One red CI run and a second one.

**Prevent by.** In `web/integration/specs/app-shell.integration.spec.ts`, the tests that click
`#start` under an error card should be made independent of where the page is scrolled (for
example by asserting the button and activating it from the keyboard), rather than relying on the
window's height.

**Seen before.** nr-30ru (the same button, covered by its own card).
