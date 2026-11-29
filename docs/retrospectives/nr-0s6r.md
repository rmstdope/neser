# nr-0s6r — the DSP firmware-cancel web test

## A Playwright init script cannot observe `document.documentElement`

**What happened.** The first `recordToasts` helper called `new MutationObserver(…).observe(document.documentElement, …)` inside `page.addInitScript`. The test then read an empty record although the toast was shown, and I first took the failure for the race being fixed.

**Why.** An init script runs after the document is created but before the parser has made `<html>`, so `documentElement` is null and `observe` throws inside the script. The script fails without telling the test, and the array set before the call is all that survives.

**Cost.** One misleading red run and about five minutes. It also cast doubt on my RED reproduction until a run without the artificial delay showed the recorder itself was broken.

**Prevent by.** In `web/integration/helpers/`, observe `document` (as `toast.helpers.ts` now does), never `document.documentElement` or `document.body`, from an init script.

**Seen before.** Nothing like it yet.

## Local load exposed a second 5 s race in the same test

**What happened.** At load average 70–200, `--repeat-each 10` of the fixed test failed 9 of 10 times, not at the toast but on the wait for `#snes-firmware-modal`. That dialog opens only after the wasm core has been initialised, and the wait used the default 5 s timeout. In the same run, the whole `app-shell` spec also failed 5 unrelated tests.

**Why.** CPU starvation from other fleet sessions. The CI traces had shown the dialog opening within 0.3 s, so this race had not turned CI red yet, but it is the same class: a wait that covers the core loading needs the suite's `EXPECT_TIMEOUT_MS` (15 s), not the default.

**Cost.** One repeat run (about 3 minutes) and the time it took to tell the real race apart from the unrelated failures.

**Prevent by.** Any web integration wait that spans the core's start (a dialog or state reached only after `ensureWasmInitialized`) takes `EXPECT_TIMEOUT_MS` from `web/integration/helpers/lifecycle.helpers.ts`. Judge local Playwright results with `--workers 1` (as CI runs them) whenever `uptime` shows a load average above the core count.

**Seen before.** Local load is in docs/retrospectives/nr-dezp.md, nr-5qo5.md and nr-dt39.md. The core-start wait is new.
