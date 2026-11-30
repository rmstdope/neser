# nr-qfwm.1 — retrospective

- **Implementer:** Storm
- **Date:** 2026-11-30
- **PR:** #3480 (rework after verification failed at 8f9ca444; first delivered in #3471)

## A breakpoint reached in the first frame after Continue held the game with no panel

**What happened.** Psylocke found that on dmg-acid2, with `WR=FF40` enabled, pressing Continue at
that stop froze the picture. The core stopped again almost at once, but the panel never came back,
and the bug button could only "close". Two review rounds and the Playwright spec had passed.
**Why.** `web/src/app.ts` shows the panel for a stop the game reaches by itself through an edge
flag, `gbDebuggerDrawnStopped` ("the panel last drew a stop"). Rendering the panel set it, and only
a frame that saw the game running cleared it. Closing the panel did not. A stop inside the very
first frame after Continue was never seen as running, so it looked already drawn. Every test that
reopened the panel used a breakpoint frames away (`FRM=n+20`), which passes through a running frame
first.
**Cost.** One verification round, a reopened P0 bead and a second PR. The diagnosis took a few
minutes once the flag was read.
**Prevent by.** A flag that mirrors what the screen shows is cleared wherever the screen changes:
here `hideDebuggerPanel` clears it. A browser spec for "a breakpoint reopens the panel" includes a
breakpoint inside the first frame after Continue: the new case in
`gb-debugger.integration.spec.ts` uses a Cycle breakpoint 500 cycles on. The GBA panel's
`debugger_take_stop` is a consumed event rather than an edge flag, and has no such gap.
**Seen before.** none found
