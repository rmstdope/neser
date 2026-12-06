# nr-39zx — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-06
- **PR:** #3575

## A bead listed two shown strings among the "never shown" ones

**What happened.** The bead said the save-state controller's "State saved" and "State loaded" were
dead strings and that its dependency should become `clearStatus` and `setStatus`. Both are shown:
`web/src/app.ts` wrapped the dependency and sent every non-error message to the toast overlay.
**Why.** The claim follows from `setStatus` alone; the wrapper at the call site added a second
reader of the message.
**Cost.** None beyond reading the wrapper. Followed as written, both toasts would have gone,
against the acceptance's "the page looks exactly as before". They now go through `announce`.
**Prevent by.** In a sweep finding that calls an argument unused, trace each injected dependency to
the function that is actually passed in, not to the name it is declared with.
**Seen before.** none found
