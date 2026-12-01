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

## A Game Boy browser test failed in CI because no frame ran while its waiting card showed

**What happened.** Shipping returned the pull request: `web-integration (1/2)` red twice. Both
attempts hit the job's 30-minute limit, and the one test failure in them,
`gb-debugger.integration.spec.ts` "a Run to Timer that never lands ... F5", also turned main red
(run 46689686299): the frame number after F5 equalled the one before the Run to. The CI trace
showed identical cycle counts 1.6 s apart, with the card visible and the game not paused.

**Why.** The card comes from a 500 ms `setTimeout`; the game runs on animation frames. The trace's
screencast was seconds behind on the CI runner, so the card can show before any frame has run.
Delaying `requestAnimationFrame` in the page reproduces the failure every time. Why the two job
attempts ran about 40% longer than other runs was not established.

**Cost.** One return from shipping and about an hour.

**Prevent by.** A browser test that needs the game to have run waits for animation frames
(`waitForAnimationFrames` in `gb-debugger.integration.spec.ts`), never for a timer-driven element
or a fixed time.

**Seen before.** `nr-i8g9` fixed a related assumption about the frame number after a Run to IRQ.
