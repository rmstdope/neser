# nr-qwhh.22: main was red from a stale golden, and every open pull request inherited it

## What happened
The pull request, which only adds a unit test and a README note, came back from shipping with
`rust-test-run (2)` red: `two_cycle_demos_match_the_golden_frames`, 7984 pixels off
`golden/RDPTex0And1.png`. Main itself had been red on that test since #3655 merged (fa385f17),
although its parent (ecc714d6) was green.

## Why
The golden #3655 added no longer matched what main drew once the two were combined; today's frame
equals Krom's console screenshot exactly. Which of the merges between the pin and #3655's own merge
moved the pixels is not established. A pull request that adds a golden can merge while behind main,
so its green CI says nothing about the combination.

## Cost
One return from shipping, and every open pull request red in the same shard.

## Prevent by
`scripts/ship` (or branch protection's `strict`) catching a branch up and waiting for CI again
before merging a diff that touches `roms/**/golden/`.

## Seen before
Not found in `docs/retrospectives/` as a red main.
