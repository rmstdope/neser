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

**Why.** A captured mouse: a game that did not start kept the pointer lock it had asked for,
and CI's Chromium grants it late enough to hit some runs only. Found and fixed by nr-80h1
(#3802) while this pull request was open; `docs/retrospectives/nr-80h1.md` has the account.

**Cost.** One red CI run and a second one.

**Prevent by.** Done in nr-80h1. Nothing further from this bead.

**Seen before.** nr-30ru (the same button, covered by its own card).
