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
