# nr-u0c7 — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-11-29
- **PR:** #3438

## The review packet was too large to paste into the reviewer's prompt

**What happened.** `scripts/review-packet nr-u0c7 3438 --gated 08b9fd03` printed 96 KB, about 2,500 lines and 43k tokens. About 1,700 of those lines were the deleted near-copies of the J.Y. Company ASIC in `mapper211/281/282.rs`. `produce-bead` (*The review loop*) says to paste the packet into the sub-agent's prompt whole. Reading it back stopped at the per-read cap after 1,249 lines. I gave the reviewer the packet's file path instead, stored unedited, and said so in the posted review. The review was usable.
**Why.** For a refactoring that deletes copies, the deletions take up most of the diff. The packet has no size limit and no mode that summarises deletions, and the skill has no path for a packet too large to paste.
**Cost.** About five minutes, and a deviation from the skill's literal wording. The bytes stayed unedited, so the review's independence was not affected.
**Prevent by.** `produce-bead`, *The review loop*: allow handing over the packet file by path when it is over a size threshold (≈ 50 KB). Or have `scripts/review-packet` collapse whole-file deletion hunks to a line count with the `git show origin/main:<path>` command to see them.
**Seen before.** nr-geeu (86 KB), nr-5qo5 (174 KB): this is the third time.
