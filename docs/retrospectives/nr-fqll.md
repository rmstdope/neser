# nr-fqll — retrospective

## The status bar the acceptance names shows nothing

**What happened:** The agreed experience gives the status bar's words for each state ("Debugger paused", "Running...", "Paused"). The Playwright assertions written for them all read an empty `#status`.

**Why:** `setStatus()` in `web/src/app.ts` blanks every non-error message, so `#status` shows only errors. The words are still passed in, but nobody sees them.

**Cost:** One red Playwright round and a rewrite of four assertions. The reviewer also raised a finding about a status word that could never be seen.

**Prevent by:** In `skills/agree-experience`, when a mockup or acceptance names status-bar words, check that `setStatus` shows non-error messages before agreeing them. Or file a bead to retire the status-bar lines from acceptances.

**Seen before:** No.

## Integration specs flake on ROM loads and a main-branch test fails

**What happened:**
- With the default worker count, several specs failed at `page.goto` with `ERR_CONNECTION_RESET`, or waited forever for the `running` state while still `idle`. Both are the one-thread `python3 -m http.server` the Playwright `webServer` uses.
- `debugger-width.integration.spec.ts:124` (1700-px GBA) failed 4 of 4 runs on origin/main as well.

**Why:** Not established for the 1700-px test. For the resets: the single-threaded server under parallel workers.

**Cost:** About 15 minutes: rerunning, then rebuilding main's web code to prove the failure was there before this change.

**Prevent by:**
- Serve `dist/` with a threaded server in `playwright.config` (`python3 -m http.server` is not threaded on every Python; `ThreadingHTTPServer` or Vite preview is).
- File a bead for the main-branch failure of `debugger-width.integration.spec.ts:124`.

**Seen before:** No.
