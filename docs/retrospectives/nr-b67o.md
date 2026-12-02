# nr-b67o — the plan write was lost without an error

## What happened
`bd update nr-b67o --design-file <scratchpad file> --add-label planned` ran past the shell's 120 s
limit and was moved to the background with empty output. The bead was not read back, so the code
was written and committed while `design` was still empty. By the time it was noticed the
scratchpad file was gone too, and the plan had to be written again. The retry succeeded.

## Why
Why the first write was slow or did not land is not established. It went unnoticed because the
write was not read back before building.

## Cost
The plan was rewritten, and the build started without a recorded one. The first increment's tests
were also written together with the code, so the failing run was only shown afterwards.

## Prevent by
produce-bead, *The plan*: make the read-back (`bd show <id> --json`, non-empty `design`) a stated
precondition of writing the `build` phase, and run `bd update` with an explicit long timeout.

## Seen before
Nothing found in docs/retrospectives/.
