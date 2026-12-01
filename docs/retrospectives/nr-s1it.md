# nr-s1it

## The web shell's keys differ from the desktop's, and the plan assumed they did not

**What happened.** The bead says "Hold →", and the plan made Enter on a debugger button an
exception to "game keys". On the web neither exists: the directions of the NES, Game Boy and GBA
are W/A/S/D only (arrows are `desktop(...)` rows), and no web row binds Enter or Space. A browser
test pressing ArrowRight failed after the fix was in, and the review found the Enter exception and
its test unreachable (the test passed with the code deleted).

**Why.** The key table was only read after the design and the tests were written.

**Cost.** One extra browser-test run, and a predicate with two tests written and then removed.

**Prevent by.** In a web plan that names a key, read its rows in
`src/platform/key_bindings.rs` (`web` and `both`, never `desktop`) before writing the test.

**Seen before.** `nr-n8gn` changed this table; no earlier retrospective of this trap established.
