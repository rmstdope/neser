# nr-5cdb — retrospective

## The bug's acceptance contradicted an agreed test

**What happened.** The bead said a Game Boy game left on None + DMG Green should come back on DMG
Green after an SNES game. `palette-button.integration.spec.ts` already pinned the opposite for the
nearest case: a Game Boy game loaded straight after another, on None, "starts from its own starting
palette, Grey ... not the last choice". Fixing only the cross-console path would have made the two
paths disagree, and fixing it generally broke an agreed test. So the producer had to stop and ask
the navigator, who chose "remember always".

**Why.** The bead was filed during verification from the one path that was seen to fail (nr-7r8k's
scenario). Nobody checked whether the expected behaviour was already decided the other way for a
neighbouring path.

**Cost.** One navigator question, asked mid-build. It would have been a wrong fix, or a hand-back,
if the navigator had been away.

**Prevent by.** When a bug bead is filed from a verification, the filer greps the integration specs
for the strings the acceptance names (here `Palette: Grey`) and states in the bead any agreed test
the expected behaviour would change.

**Seen before.** nr-630 ("The agreed Grey shades contradicted 'today's shades, unchanged'"), which
was a similar clash between an agreed wording and existing behaviour.
