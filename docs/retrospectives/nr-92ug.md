# nr-92ug

## The Axis guard hook refused two read-only commands again

**What happened:** the `PreToolUse:Bash` hook ("Axis guard") refused two commands that only read
files in the worktree. One ran `sed -n ${n}p` in a `for` loop, and was refused with "Brace expansion
is not yet supported". The other used process substitution (`grep ... <(bd show ...)`), and was
refused with "Cannot resolve shell token" and a request to tell the user and not work around it.

**Why:** not established beyond the messages: the hook could not work out which files a command
reads.

**Cost:** two rejected calls. The navigator was told about the second one.

**Prevent by:** an entry in `.cerebro/traps.md`: in this checkout, write shell commands with literal
paths and line numbers, without loop variables or process substitution, and read long files with
the Read tool.

**Seen before:** `nr-lqpd`, "A shell hook refused the producer skill's own commands".
