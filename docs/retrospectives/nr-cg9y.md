# nr-cg9y: the "dither rounding" difference was the blender's memory colour delay

## What happened
The bead (and the krom_rdp README) put the remaining screenshot differences down to dither and
blender rounding. On current main only 1 of the 801 pixels was left, and it was neither: the first
blender cycle of 2-cycle mode reads the previous pixel's memory colour.
The 7984 pixels by which the `RDPTex0And1` golden differed from the screenshot were not this: the
golden was stale, as nr-qwhh.28 established on main while this pull request was open.

## Why
The cause in the bead was a guess from how the differences looked, recorded as if established.
I credited the golden's change to my fix without measuring main's frame against the screenshot.

## Cost
Little; a wrong claim in the pull request text, and a rebase over the same test (nr-qwhh.28).

## Prevent by
When a bead leaves a console-screenshot difference behind (`roms/n64/automated_tests/krom_rdp/README.md`),
first re-measure it, and dump the pipeline inputs of one differing pixel before naming a cause.

## Seen before
Not established.
