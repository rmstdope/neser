# nr-lqpd

## A shell hook refused the producer skill's own commands

**What happened:** before the review, a `PreToolUse:Bash` hook ("Axis guard") refused a call that
used a shell variable for the scripts directory and `--pid $PPID`, as `produce-bead` writes its
commands. It said it cannot resolve a path from a variable, `$(...)`, backticks or braces. Earlier
calls in the same pass that used `$PPID` had run.

**Why:** not established. The hook is outside the repository's files that were read.

**Cost:** one rejected call and a rewrite with literal paths and a literal pid.

**Prevent by:** in `produce-bead`, *State file* and *The review loop*, say that when a guard refuses
a command for its variables, it is rewritten with literal paths and the pid read from the state file.

**Seen before:** no file in `docs/retrospectives/` mentions "axis guard".
