# nr-7l3c — retrospective

## Local Playwright runs with default workers failed new dialog tests at random

**What happened.** The new `dialog-centring.integration.spec.ts` passed under the fix and then
failed again at random on repeat runs. The failures were "dialog hidden" after the opening click,
and once a timed-out `page.goto`. They moved between tests from run to run. With `--workers=1`
the same spec passed 39 out of 39 (`--repeat-each=3`).

**Why.** Not fully established. The machine's load average was about 17, from other fleet
sessions. Playwright's default local worker count then starves each Chromium, as nr-oi18 found
on CI.

**Cost.** About half an hour of probing app wiring and dialog `close()` calls for a cause in the
app that was not there.

**Prevent by.** A `.cerebro/traps.md` entry: "Local Playwright runs: use `--workers=1` (as CI
does) before believing a failure; default workers flake under fleet load."

**Seen before.** nr-1gg (local default workers failed, one worker passed) and nr-oi18 (CI's
two workers starved Chromium). Neither reached `traps.md`, which is still empty.

## Centred on macOS, half a scrollbar off on CI

**What happened.** The pull request went red twice on CI: at 900×1100 the SNES firmware and
autorun dialogs (daisyUI `.modal`) sat 7.5 px left of the window's middle. They passed locally on
macOS and in the `mcr.microsoft.com/playwright:v1.60.0-noble` container.

**Why.** CI's library lists 695 ROMs, so its page scrolls at 900×1100. While a `.modal` is open,
daisyUI hides the page's overflow and keeps the scrollbar's strip reserved
(`scrollbar-gutter: stable`), and the modal's `inset: 0` stops at that strip. Headless Chromium runs
with `--hide-scrollbars`: the bar takes no room, but the strip is still reserved, so it was empty
and the modal centred half a bar to its left. Native `<dialog>` sheets get no reserved strip. With
scrollbars drawn (Linux, Windows desktop) every dialog, the modals included, centres in the area
beside the bar, and they always agreed. So the red was the hidden-bar case, which overlay
scrollbars also produce, and not a desktop user's. Locally the bug never showed: macOS draws
overlay bars and reserves no strip, and the container's page did not scroll. The first
explanation, that real classic scrollbars caused it, was wrong, and the cold review caught it by
running the container with the bars drawn.

**Cost.** Two CI rounds, an hour reproducing it, and one more round after a fix that rested on the
wrong reason.

**Prevent by.** A layout test that depends on scrollbars makes the page scroll on purpose
(`body.style.minHeight = "300vh"`) and runs both ways in the Linux Playwright container: as
Playwright launches by default (bars hidden) and with `ignoreDefaultArgs: ["--hide-scrollbars"]`
(bars drawn; top level of its own file, since it needs a new browser). It measures against the
window less the bar actually drawn, because a page's `clientWidth` reads the whole window while
daisyUI's modal holds the strip. `dialog-centring.integration.spec.ts` and
`dialog-centring-scrollbars.integration.spec.ts` do this.
