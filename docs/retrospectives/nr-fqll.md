# nr-fqll — retrospective

## The status bar the acceptance names shows nothing

**What happened:** The agreed experience gives the status bar's words for each state ("Debugger paused", "Running...", "Paused"). The Playwright assertions written for them all read an empty `#status`.

**Why:** `setStatus()` in `web/src/app.ts` blanks every non-error message, so `#status` shows only errors. The words are still passed in, but nobody sees them.

**Cost:** One red Playwright round and a rewrite of four assertions. The reviewer also raised a finding about a status word that could never be seen.

**Prevent by:** In `skills/agree-experience` (in the Cerebro harness, so not changed by this pull request), when a mockup or acceptance names status-bar words, check that `setStatus` shows non-error messages before agreeing them. Or file a bead to retire the status-bar lines from acceptances.

**Seen before:** No.

## Integration specs flake on ROM loads and a main-branch test fails

**What happened:**
- With the default worker count, several specs failed at `page.goto` with `ERR_CONNECTION_RESET`, or waited forever for the `running` state while still `idle`. Both are the one-thread `python3 -m http.server` the Playwright `webServer` uses.
- `debugger-width.integration.spec.ts:124` (1700-px GBA) failed 4 of 4 runs on origin/main as well.

**Why:** Not established for the 1700-px test. For the resets: the single-threaded server under parallel workers.

**Cost:** About 15 minutes: rerunning, then rebuilding main's web code to prove the failure was there before this change.

**Prevent by:**
- Serve `dist/` with a threaded server in `playwright.config` (`python3 -m http.server` is not threaded on every Python; `ThreadingHTTPServer` or Vite preview is).
- File a bead for the main-branch failure of `debugger-width.integration.spec.ts:124`. Not needed in the end: it passed in the full run after main was merged on 2026-12-01.

**Seen before:** No.

## The agreed experience left a panel that could not be closed

**What happened:** The first agreed experience made the bug button the only control that closes the panel, but the bug button is hidden unless "Show debugger button" is on, and F5 opens the panel either way. CI's `web-integration` went red on three `settings-panel.integration.spec.ts` scenarios that closed the panel with F5, and the bead went back to UX for the panel's own ×.

**Why:** Neither the acceptance nor the design considered the setting. The design's *Validation* listed the specs the change touched by name, and `settings-panel` was not among them, though it drives F5.

**Cost:** A red pull request, a second UX round and a second producer pass.

**Prevent by:** When a bead changes what a key or button does, grep the integration specs for that key (`grep -l '"F5"' web/integration/specs`) and list every hit in *Validation*, or run the whole `pnpm run test:integration:web`. In `skills/agree-experience`, when a control is made the only way to do something, ask whether a setting can hide it.

**Seen before:** No.

## A Run to from a running game left the NES CPU Trace empty

**What happened:** The review found that on the NES panel a Run to pressed while the game ran under the panel stopped with an empty CPU Trace that later steps did not fill. The GB, GBA and SNES paths held the game first; the NES one did not.

**Why:** The design said "NES Run to already runs synchronously from any state" without reading what else `debugger_open()` does: it is the only call that turns the NES core's trace on.

**Cost:** One review finding and one more fix round.

**Prevent by:** When a design lets a control be pressed from a state it could not be pressed from before, read every core call that the old state implied, per console, and add a test that presses it from the new state on each console.

**Seen before:** No.

## A scenario that waits for a stop failed only on a loaded machine

**What happened:** The Game Boy frame-breakpoint scenario failed 2 of 30 repeats with the panel still on the stop it was continued from: twenty frames had not run within the default five-second poll. It passed 15 of 15 once it waited up to 20 s for the button to read Continue (F5).

**Why:** Load average about 60 on 18 cores (other worktrees compiling); each repeat took 10 to 47 s.

**Cost:** About 30 minutes of repeat runs.

**Prevent by:** In a spec that waits for the game to reach a stop, wait on the button reading Continue (F5) with an explicit timeout, not on a machine value under the default one.

The recording scenarios in `leave-recording.integration.spec.ts` ("Save and open", "Throw away and open") behave the same way and are not this change's: main's web code failed them 6 of 8 at load average 54, and main and the branch both passed 8 of 8 at about 20.

**Seen before:** The load flakes above.
