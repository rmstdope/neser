# nr-geeu: the review packet was too large to paste into the reviewer's prompt

## What happened
`produce-bead` says to paste the output of `scripts/review-packet` whole into the review sub-agent's prompt. For PR #3425 the packet was 86 KB (1966 lines, about 37k tokens). Most of it was the diff of the two deleted autorun engines, about 900 lines that a reviewer only needs to see go. The producer could not re-emit it reliably: reading the packet back hit the per-read context cap after 1125 lines. So the prompt named the packet's file path, stored unedited, and told the reviewer to read the whole file. The review was usable: the reviewer checked the packet against the tree and read all of it.

## Why
The packet embeds the full diff, deletions included. A refactoring that deletes files makes the packet roughly as large as the files it removes, and the rule assumes the producer can paste whatever the script prints.

## Cost
About five minutes and one extra 25k-token read, spent before switching to the path hand-off. The packet's integrity was not affected.

## Prevent by
`scripts/review-packet` could abbreviate wholly deleted files to their path and line count (the reviewer can run `git show origin/main:<path>`), or `produce-bead` *The review loop* could allow handing over the packet's path when the packet exceeds a stated size.

## Seen before
Yes: docs/retrospectives/nr-5qo5.md (174 KB for PR #3404, from a rename that showed as a whole delete plus a whole add). That is the second time, and the cause is the same: a diff dominated by deleted files. The `produce-bead` rule has not changed since.
