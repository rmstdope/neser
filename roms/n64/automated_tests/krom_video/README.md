# Krom's SetScreen and FrameBuffer (video interface)

Prebuilt ROMs from <https://github.com/PeterLemon/N64> (`SetScreen/NTSC`, `SetScreen/PAL`,
`FrameBuffer/16BPP`, `FrameBuffer/32BPP`, commit `7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`),
Unlicense (see `LICENSE`). They set the video interface's registers and draw into the frame buffer
by CPU or by DMA; there is no pass/fail row, so the proof is the picture.
`src/n64/integration_tests/golden.rs` runs each to its idle loop and compares the picture the VI
presents with `../golden/<ROM>.png`. Those goldens are NESER's own captures and are not yet
approved against ares: the recipe exists in `scripts/reference_capture/README.md`, but ares's
frames differ in size and filtering (nr-qwhh.16; decision: nr-k2zh).

The SetScreen goldens only prove the register setup and the picture size (both ROMs draw next to
nothing; PAL differs from NTSC in timing, which a picture cannot show); the VI's timing is pinned
by the `n64::vi` unit tests.
