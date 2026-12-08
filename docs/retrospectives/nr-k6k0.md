# nr-k6k0: speed was measured on a machine other agents were loading, and profiling was hand-built

## What happened
With other worktrees building and testing (load 68 on 18 cores), `n64_run --speed` read 15-28% where
a quieter machine reads 46-100%. The navigator asked for a re-test. Separately, `sample` shows only
the outermost function of the fully inlined interpreter loop, so it could not say which lines cost.

## Why
Nothing reserves the machine for a timing run, and `--speed` reports only the average and the
slowest second, not each second.

## Cost
About half an hour of timing and a repeated question to the navigator.

## Prevent by
Run `uptime` before any speed figure and give the load with it; compare two binaries by alternating
them. `--speed` printing every second would save the temporary patch used here. For line-level cost:
build with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, record with
`xcrun xctrace record --template 'Time Profiler'`, export the `time-profile` table and resolve the
leaf addresses with `atos -i`.

## Seen before
Not in this directory.
