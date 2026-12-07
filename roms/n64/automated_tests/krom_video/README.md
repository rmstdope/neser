# Krom's SetScreen and FrameBuffer (video interface)

Prebuilt ROMs from <https://github.com/PeterLemon/N64> (`SetScreen/NTSC`, `SetScreen/PAL`,
`FrameBuffer/16BPP`, `FrameBuffer/32BPP`, commit `7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`),
Unlicense (see `LICENSE`). They set the video interface's registers and draw into the frame buffer
by CPU or by DMA; there is no pass/fail row, so the proof is the picture.
`src/n64/integration_tests/golden.rs` runs each to its idle loop and compares the picture the VI
outputs with `../golden/<ROM>.png`: captures from ares at frame 300, matched with 0 px difference
(nr-k2zh; which golden is which and how each is made: `scripts/reference_capture/README.md`,
"ares (N64)").

The SetScreen goldens only prove that no picture (ORIGIN 0) is a 1x1 black frame (both ROMs draw
nothing; PAL differs from NTSC in timing, which a picture cannot show); the VI's timing is pinned
by the `n64::vi` unit tests.
