# nr-cg9y: the "dither rounding" difference was the blender's memory colour delay

## What happened
The bead (and the krom_rdp README) put the remaining screenshot differences down to dither and
blender rounding. On current main only 1 of the 801 pixels was left, and it was neither: the first
blender cycle of 2-cycle mode reads the previous pixel's memory colour. The same cause accounted for
all 7984 differing pixels of `RDPTex0And1`, whose NESER golden had pinned the wrong picture.

## Why
The cause in the bead was a guess from how the differences looked, recorded as if established.
`RDPTex0And1`'s golden was taken from NESER's own output while it differed from the console.

## Cost
Little; one wrong golden lived on main since nr-qwhh.21.

## Prevent by
When a bead leaves a console-screenshot difference behind (`roms/n64/automated_tests/krom_rdp/README.md`),
first re-measure it, and dump the pipeline inputs of one differing pixel before naming a cause.

## Seen before
Not established.
