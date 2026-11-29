# nr-d7bt — a "relates-to" dependency the bead could not be built without

## What happened
The bead was assigned while nr-516e.1 (PR #3409) was still in review. Its only link to that bead was `relates-to`. The bead could not be built or tested without #3409's code: `GameBoy::run_one_frame_discarding_audio`, the generic checkpoint restore, and the GB record/replay test harness. So the branch was built on #3409's open head. The PR was held until #3409 merged, then rebased onto main. The rebase conflicted in the shared test helper, which #3409's own review had changed after the branch was made.

## Why
The dependency was filed as `relates-to`, not `blocks`, so the board saw the bead as ready while what it builds on was unmerged.

## Cost
About 40 minutes waiting for #3409 to merge. One hand-resolved rebase conflict. One fast-gate rerun, because the rebase commit skipped the pre-commit `cargo fmt` hook.

## Prevent by
Whoever files a follow-up bead that names another bead's unmerged code links it as a `blocks` dependency (`beads-workflow`, *Modelling dependencies*), so it is not assignable until that work ships.

## Seen before
Nothing like it in `docs/retrospectives/` yet.
