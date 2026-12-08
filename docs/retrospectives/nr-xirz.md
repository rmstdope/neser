# nr-xirz — retrospective

- **Implementer:** Rogue
- **Date:** 2026-12-08
- **PR:** the nr-xirz pull request

## A console screenshot disagreed with every reference because it was older than its ROM

**What happened.** Textured-triangle pixels differed from Krom's console screenshots and were put
down first to the video interface, then to an unexplained texel mix.
**Why.** The `.png`s date from 2014; the ROMs' combine mode was fixed upstream in 2017 and the
pictures were not retaken.
**Cost.** Carried as an open difference through nr-h1l7, then a bead of its own.
**Prevent by.** `.github/skills/n64-hardware-research/SKILL.md`, step 6: compare the upstream
history of a screenshot and its ROM first (done in this pull request).
**Seen before.** none found (nr-h1l7 saw the symptom, not the cause).
