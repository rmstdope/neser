# nr-famo — retrospective

- **Implementer:** Storm
- **Date:** 2026-12-01
- **PR:** #3535

## An agreed experience relied on a status line the web page never shows

**What happened.** The acceptance and `docs/ui/nr-famo-reset.html` say the status line reads
"Soft reset" / "Hard reset" "as today". A Playwright assertion on `#status` received `""`.
**Why.** `setStatus` in `web/src/app.ts` clears the line for every message that is not an error and
never writes the text; the call sites still pass the words, so they read as if shown. The line was
left as it is, since the acceptance says unchanged.
**Cost.** One failed browser-suite run (a wasm build and the two specs).
**Prevent by.** In `web/src/app.ts`, drop the unused message from non-error `setStatus` calls (or
give clearing its own function), so neither a UX agent nor a producer reads them as visible words.
**Seen before.** none found.
