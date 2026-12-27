# nr-g9ab

## A claimed bead was left without a worktree

**What happened.** A producer session on nr-g9ab ended after writing the build plan, with no commit.
The fleet view removed its worktree (`decisions.jsonl`: `give-back`, then `tidy` `removed`), then
kept the claim (`release` `kept`, "its work is not on main"). The next session was started by the
navigator with no bead and told in the chat to pick it up, so no tree was prepared and no startup
brief was made.

**Why.** Not established for the first session's end. The claim and the worktree are released by
separate steps, and only one of them happened.

**Cost.** A few minutes and a question to the navigator, who approved running
`scripts/prepare-worktree` by hand, which `produce-bead` otherwise forbids.

**Prevent by.** `produce-bead`, *Workspace*: say what a producer does when its own claimed bead has
no tree and the navigator asked for it in the chat. Or the fleet view keeps the tree as long as it
keeps the claim.

**Seen before.** Nothing like it in this folder.

## A shell guard refused two kinds of command

**What happened.** A content-exclusion hook on this machine (the "Axis guard") refused Bash calls
containing a loop over `$(...)` or a heredoc script with variables, and refused a `diff <(...) <(...)`
with "Cannot resolve shell token" twice.

**Why.** The hook refuses what it cannot analyse; it says nothing about the files themselves.

**Cost.** Small: the editing scripts were written to files and run with literal paths, and the
comparison was dropped, since `CLAUDE.md` is a symlink to `.github/copilot-instructions.md` and there
was nothing to compare.

**Prevent by.** Using the Write tool for scripts and literal paths in Bash on this machine.

**Seen before.** Nothing like it in this folder.
