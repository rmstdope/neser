# nr-21wx: the sideways-place test read rows a redraw had removed

**What surprised us.** The debugger-width test "keep their sideways place" failed on main's CI
about one run in five, at a different step each time (`after #dbg-run-next-frame`,
`#dbg-run-next-scanline`, `#dbg-step-over`), always with the rows at 0 instead of 60. The app was
right: a MutationObserver and a per-frame poll in the page saw the place at 60 throughout.

**Cause.** `panel.locator(ROWS).evaluate(...)` resolves the element and evaluates on it in two
steps. The debugger redraws by replacing the panel's HTML, so a redraw landing in between left the
helper reading the removed rows, and a detached element's `scrollLeft` is 0. `isConnected` was
`false` in every failing read.

**What to do.** In a spec for a panel that redraws by `innerHTML`, never read a replaceable element
through `locator(...).evaluate`; evaluate on a stable ancestor and query inside it
(`panel.evaluate((root, sel) => root.querySelector(sel)...)`), so find and read are one step.
`rows()` and `hiddenRows()` in `debugger-width.integration.spec.ts` now do.

**How it was found.** Reproduced locally with `--repeat-each=16 --workers=2` (about 3 failures),
then logged redraws, scroll events and `isConnected` from the page until the read, not the app,
was the odd one out.
