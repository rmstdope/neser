# nr-qwhh.7 — retrospective

- **Implementer:** Nightcrawler
- **Date:** 2026-12-06
- **PR:** (opened after this file; see the bead)

## Krom's console screenshots are VI output, so they are not pixel goldens for the frame buffer

**What happened.** The plan compared each Krom RDP ROM's raw frame buffer byte for byte with the
screenshot Krom committed beside it. All six differed in 1041 to 76638 pixels. The fill demo's
second rectangle ends at row 141 in the screenshot, 139 in the command list; columns matched exactly.
**Why.** The screenshots show what the video interface outputs (NTSC active area of 237 lines, so a
stretch of two or three lines and an offset), not RDRAM. Established from `ScreenNTSC`'s VI_V_VIDEO
and the rectangle edges; no VI exists yet (nr-qwhh.9).
**Cost.** About an hour: a debugging detour assuming an RDP edge-rounding bug.
**Prevent by.** (Done in this PR.) In `n64-hardware-research` (step 6, visual verification), say that screenshots in
Krom's repository are VI output and need the video interface to compare pixel for pixel; before then,
approve a raw-frame golden by row-set equality as `krom_rdp/README.md` does.
**Seen before.** none found.
