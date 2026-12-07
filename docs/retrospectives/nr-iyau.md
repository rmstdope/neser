# nr-iyau: a reference that draws nothing, and a script that inflated a count

## What happened
ares showed only the background for SetPrimColor and seven textured triangle ROMs, at every frame
tried. The earlier table (nr-k2zh) had counted those pixels as NESER's coverage and texture
differences. Separately, `compare_ares_n64` reduced RDPTestCPU's 32 bpp buffer to five bits
because its name does not say 32BPP.

## Why
The ares cause is not established. The script took the buffer depth from the ROM's name. Nobody had
looked at the ares captures: the comparison prints only counts.

## Cost
The earlier counts could not be read as written, and the attribution needed an angrylion replay.

## Prevent by
Look at a reference capture before explaining a count from it. `compare_ares_n64` could keep its
captures (an `--out-dir` option) so they can be looked at; left to the navigator. An angrylion
replay tool in `scripts/reference_capture/` would make the tie-break `n64-hardware-research` names
repeatable; this bead's harness was a throwaway.

## Seen before
nr-qwhh.16 (ares captures that were not comparable until the recipe pinned them).
