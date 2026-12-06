# Krom's RDP demos (fill and copy mode)

Prebuilt ROMs and the console screenshot beside each, from <https://github.com/PeterLemon/N64>
(commit `7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`), Unlicense (see `LICENSE`):

- `FillRectangle16BPP320X240`, `FillRectangle32BPP320X240` (`RDP/{16,32}BPP/Rectangle/FillRectangle`)
- `CopyTextureRectangle16BPPRGBA16B320X240`, `CopyTextureRectangle16BPPTLUTRGBA8B320X240`,
  `CopyTextureRectangle16BPPTLUTRGBA4B320X240` (`RDP/16BPP/Rectangle/TextureRectangle`)
- `RDPTestCPU` (`RDPTest/CPU`)

Each `.png` is what Krom's real console showed (320x240, RGB). `src/n64/integration_tests/krom_rdp.rs`
runs every ROM headless, requires 0 differing pixels against `golden/<name>.png` (NESER's own frame,
see Goldens below) and requires the frame and the console screenshot to hold the same set of rows.

Left out on purpose: the `Cycle1*` ROMs (1-cycle mode), triangles, lines and Z buffer
(nr-qwhh.8), `RDPTestRSP` (needs the RSP, nr-qwhh.6).

Not built here, since no test pins them: Texture Rectangle Flip and COPY into an 8 bit colour
image (both ignored), 4 bit and RGBA32 texture loads.

## Goldens

`golden/<name>.png` is the raw frame buffer NESER draws (320x240 RGB), regenerated with
`NESER_UPDATE_GOLDEN=1 cargo test --lib krom_rdp`. Krom's screenshot beside each ROM is the video
interface's output, not the frame buffer: the NTSC picture is stretched by a few lines and starts
a few lines down (the fill demo's rectangle ends at row 141, not 139), so pixels cannot be
compared before nr-qwhh.9. Approval (nr-qwhh.7, 2026-12-06 session): for all six ROMs every one
of the 240 rows of the screenshot is, byte for byte, a row of NESER's frame, and every row of
NESER's frame occurs in the screenshot; columns match exactly. Re-do the pixel comparison against
the screenshot once the video interface exists.
