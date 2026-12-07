# nr-qwhh.23 — a wrong depth scale was approved by eye

**What happened.** The Z buffer was first built with the triangle's z as `z >> 14` (half the console's
15.3 range). The moved `Cycle1FillZBufferTriangle` golden was approved "by eye" against the console
screenshot, and the review's doubt about the scale was recorded as unsettled for lack of a reference.
After the rebase, a pixel count against that same screenshot showed the new picture was worse than main
(83 pixels differing against 42); with `z >> 13` it is 0.

**Why.** The screenshot sits one row below the frame buffer (frame buffer (x, y) is screenshot (x, y + 1)),
so a side-by-side look cannot tell a two-pixel move of an intersection edge. The screenshot was a usable
reference all along and nobody counted against it.

**Cost.** A review finding left open and a wrong value on the branch until the rebase.

**Prevent by.** When a golden of a Krom RDP ROM moves, count differing pixels of the old and the new frame
against the ROM's screenshot (at the (0, 1) offset) before approving; the new count must not be higher.

**Seen before.** Not found in `docs/retrospectives/`.
