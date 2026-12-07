# nr-no02: both RDP references disagree with the console screenshot, and the screenshot tool hides one step

## What happened
On YUV16B, ares and angrylion agree with each other and differ from NESER on 209 pixels. NESER was
changed to match them (and TMEM's YUV layout rebuilt) before the exact pixels were compared with
Krom's console screenshot, which has NESER's old value at all 209. The change was reverted.
`compare_krom_screenshot`, with its tolerance of 20 levels, also reads 0 both before and after the
CombinerOverflow fix, so it says nothing about one 5-bit step.

## Why
The references were taken as the tie-break before the hardware observation was read pixel by pixel.

## Cost
One fix built, tested and reverted. The angrylion replay was built again, a fourth time.

## Prevent by
Where a reference and NESER differ, compare those pixels with the console screenshot exactly (no
tolerance) before changing NESER: a step in `n64-hardware-research`, instruction 6. A checked-in
angrylion replay in `scripts/reference_capture/` would remove the rebuild.

## Seen before
nr-h1l7, nr-iyau (the replay harness).
