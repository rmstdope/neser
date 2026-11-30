# nr-mykq — The web top bar fits a narrow window

## A layout plan left a worst case "to measure later", and nobody measured it

**What happened.** The plan said the 1001 px worst case (Debugger, a relayed Play together chip, a recording, the full counter) would be "decided by measuring in increment 4". The pass that built increment 4 measured 761 and 900 px only. The pull request went to review with the bar running up to 55 px past the window between 1001 and 1064 px. The cold review found it with a scratch probe.

**Why.** The deferred measurement was a sentence in the design, not a test. The tests looped over `[761, 900]`, so nothing failed.

**Cost.** One review round, a rework of the give-way mechanism, and a second, follow-up review.

**Prevent by.** In `produce-bead`'s *The plan* (Increments), a width or case the plan leaves "to measure" is written as a test case in the increment that decides it, so it is red until it is decided.

**Seen before.** Nothing like it in `docs/retrospectives/`.

## A container query sized by a hand-picked constant cannot hide content whose width changes

**What happened.** To make the short counter "hide whole, never cut", its slot was given a fixed `flex-basis` (`--fps-short-width: 4.5rem`) and a `@container (max-width: 4.4rem)` rule. The real chip was already 74.6 px against the 72 px constant, so it spilled onto the name. The full counter, whose width changes with its numbers, could not be handled this way at all. Separately, `.game-title` with `min-width: 0` shrank below its own `flex: none` badge.

**Why.** A container query compares the container with a constant, never with its content. CSS cannot express "hide this child when it no longer fits". The constant was a guess, not a measurement.

**Cost.** The same review round as above. The fix replaced the query with `fitFpsCounter` (slot `clientWidth` vs chip `offsetWidth`, from a ResizeObserver), and made the badge the title's floor. That desktop-wide change then regressed the phone bar, which the follow-up review caught.

**Prevent by.** For "hide whole when it does not fit" on content whose width changes, compare real widths (`fitFpsCounter` in `web/src/ui/fps_counter.ts` is the pattern). Every new top-bar flex rule is scoped to `body:not(.handheld)` or `body.handheld` explicitly, and the plan's test list includes a portrait phone case with a long name.

**Seen before.** Nothing like it in `docs/retrospectives/`.
