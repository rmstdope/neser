# nr-99pa.16

## A temporary probe written into the worktree could not be taken out again

**What happened.** To find which loops the two scenes wait in, a throwaway counter and an ignored
test were written into `src/n64/bench/idle.rs` and `src/n64/bench.rs` in the bead's worktree.
`git checkout` on those two files, to remove them, was then refused by Claude Code's auto mode as a
destructive action, which also rules out undoing them by hand.

**Why.** Not established beyond the refusal's wording. The files held only the probe.

**Cost.** The before-and-after builds, the lockstep runs and the gate were made from throwaway
clones of the committed branch instead of the worktree, and the worktree stayed dirty until a
person allowed the revert.

**Prevent by.** Writing a measuring probe in a throwaway clone under the session's scratchpad, never
in the bead's worktree. A line in `produce-bead`, *Building*, would say so; it is not made here, since a
skill change is the navigator's (`produce-bead`, *The retrospective*).

**Seen before.** No.
