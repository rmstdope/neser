# nr-cuft — retrospective

## A bug filed against a commit its fix was already landing on top of

**What happened:** nr-cuft (a SNES card goes black after an N64 file is dropped over the game) was seen at 9e8d142a, while nr-99pa.9.2 was being verified. nr-42hg's fix for the same cause, #3731 (ac70ccd9), merged right after that commit. It was filed the same day, also from a verification. By the time nr-cuft was claimed, main no longer had the bug. The bead's own scenario passed on the current head; it failed only once both of nr-42hg's changes were reverted locally.

**Why:** The bead says "not tried at an earlier commit". Nothing checked a later one either, nor whether an open or just-merged bead named the same symptom ("card picture black").

**Cost:** One builder pass: two release builds, three Playwright runs, and a question to the navigator that took 80 minutes to come back. All of it went to proving there was nothing left to fix. A regression test still came of it.

**Prevent by:** `verify-neser`'s bug filing could search the board for the symptom (`bd search "<symptom words>" --status all`) and re-check on the newest main when a related bead merged after the verified commit. `fix-bug` step 1 could do the same check before building: `git log <seen-at>..origin/main` for beads that share the symptom.

**Seen before:** Nothing like it in `docs/retrospectives/`.
