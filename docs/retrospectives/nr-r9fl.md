# nr-r9fl — The web top bar keeps four letters of the game name or none

## A top bar hint longer than one line was covered by the picture

**What happened.** The badge's new hint wraps for a long name. Every assertion on it passed (below the badge, inside the window), and a screenshot showed its second line behind the game picture.

**Why.** `.app-topbar` has `backdrop-filter`, so it is a stacking context without a z-index; `.screen-wrap` (`z-index: 10`) paints above everything in it. Earlier hints were one line and ended above the frame.

**Cost.** Found only by looking at the screenshot; one more rebuild.

**Prevent by.** A plan that adds anything dropping below the top bar lists a screenshot of it over a running game in *Validation* (`web/main.css`, `.app-topbar:has(#game-system[data-tip]:hover)` is the pattern).

**Seen before.** Nothing like it in `docs/retrospectives/`.

## A browser test that waits two frames can lose to the once-a-second redraw

**What happened.** "A three-digit rate in a 500 px window" injects counter text and measures after two animation frames; it read the real "1 fps" instead. The same file's new width sweep timed out. Separately, faking the title's text and then pausing the game lost the fake: pausing redraws the title.

**Why.** Under SwiftShader on a loaded machine (load average above 40) a running game draws about one frame a second, so two frames outlast the counter's 1 Hz redraw. `updateGameTitle` runs on every change of the game's state.

**Cost.** Two reruns of the spec and one full-suite run with a flaky result.

**Prevent by.** In `web/integration/specs`, a test that injects or sweeps top bar content pauses the game first and injects after pausing (`runWidestBar` in `top-bar-narrow.integration.spec.ts`).

**Seen before.** `nr-v5x.md`, in part: timing on a loaded fleet machine was noise there too.
