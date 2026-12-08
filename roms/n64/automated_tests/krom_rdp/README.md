# Krom's RDP demos (fill, copy, triangles, combiner)

Prebuilt ROMs and the console screenshot beside each, from <https://github.com/PeterLemon/N64>
(commit `7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`), Unlicense (see `LICENSE`):

- `FillRectangle16BPP320X240`, `FillRectangle32BPP320X240` (`RDP/{16,32}BPP/Rectangle/FillRectangle`)
- `CopyTextureRectangle16BPPRGBA16B320X240`, `CopyTextureRectangle16BPPTLUTRGBA8B320X240`,
  `CopyTextureRectangle16BPPTLUTRGBA4B320X240` (`RDP/16BPP/Rectangle/TextureRectangle`)
- `RDPTestCPU` (`RDPTest/CPU`)

Each `.png` is what Krom's real console showed (320x240, RGB). `src/n64/integration_tests/krom_rdp.rs`
runs every ROM headless, requires 0 differing pixels against `golden/<name>.png` (NESER's own frame,
see Goldens below) (the six nr-qwhh.7 ROMs' frames were also approved row for row against the screenshot).

nr-qwhh.20 added `Cycle1TextureTriangle16BPPYUV16B320X240` (same commit): YUV16 tiles are converted by Set Convert
K0-K3 in the texture filter (bi_lerp_0 only, so 2-cycle's second filter cycle is not modelled; a point-sampled YUV tile reads its texel by flooring, as the pinned bilinear-flagged ROM does; no bilinear YUV; other tile formats are never converted); approved by eye against the
screenshot.

nr-qwhh.27 added `CombinerLongTailConstants` (`RDP/CombinerLongTailConstants`, same commit, 640x480 AA mode 2 so shown 1:1):
Set Convert K4/K5 and Set Key R/GB (0x2B / 0x2A) are stored and read by the combiner (B: key centre, K4; C: key
scale, K5). Its test compares the frame buffer with the console screenshot directly, and every pixel is
identical (nr-cg9y). Key width and the chroma key's alpha are not modelled.

nr-qwhh.8 added: `FillTriangle16BPP320X240`, `Cycle1FillTriangle16BPP320X240`, `SetPrimColor16BPP`,
`Cycle1ShadeTriangle16BPP320X240`, `Cycle1FillZBufferTriangle16BPP320X240`,
`Cycle1TextureTriangle16BPP{RGBA16B,RGBA32B,I4B,I8B,IA4B,IA8B,IA16B}320X240`,
`CopyTextureTriangle16BPPRGBA16B320X240`, `CombinerOverflow` and `AlphaCompare` (same commit).

Approved by eye against the console screenshots (the VI stretches those, so no pixel diff): flat,
shaded and Z-buffered triangles, RGBA16/RGBA32/I8/IA8/IA16 textures and the copy triangle match
(counted since, see "Triangle edges against the console").
nr-qwhh.21 added `RDPTex0And1` (`RDP/RDPTex0And1`, same commit), which reaches 2-cycle mode: the same
8x8 texture through the 1-cycle path, the 2-cycle path and the 2-cycle path with the combined
colour, 4 times magnified with point sampling. Its 640x480 mode reaches the video interface 1:1, so
`krom_rdp.rs` compares NESER's frame with the console screenshot pixel for pixel, and all 307200
pixels are identical (nr-qwhh.28). The 1-cycle row's dither on near-black pixels went with
nr-qwhh.26: without force blend only edge pixels blend, so an interior black texel is written as it
is. The magnified rectangle also showed the half-texel offset that nr-qwhh.18 fixed.

nr-qwhh.17 fixed the faint tint in the I4 and IA4 transparent boxes (and the same one-step
green lift on every blended background): the blender read memory back with its 5-bit channels
bit-replicated (green 28 as 231), which the dither carried up to 29. Memory is now read with the low
three bits clear, as the console does (a blend over a 16-bit buffer is now up to 7/255 darker per
channel than before, which is why the other blended goldens changed). Known differences, left as
NESER draws them: `AlphaCompare`'s last row (alpha compare against noise, which is random) is not the console's.
Its second row (the blended 32-bit and 16-bit transparency draw) is the console's since nr-no02, which adds the alpha dither to the
blender's alpha. Every alpha-compare row between them matches the
screenshot texel for texel in the visible-pixel counts of both columns (nr-qwhh.19): alpha compare adds the
alpha-dither value to the combined alpha before comparing (point sampling takes texel `s >> 5`, nr-qwhh.18). No line demo and no
`RDPTestRSP` are vendored here.

Not built here, since no test pins them: Texture Rectangle Flip and COPY into an 8 bit colour
image (both ignored), 4 bit texture loads (an I4 or CI4 tile reads 16-bit loaded data).

## Comparing a golden with the console screenshot

`python -m scripts.compare_krom_screenshot <name>` (or `<golden.png> <screenshot.png>`) prints the number of
pixels where a golden differs from Krom's console screenshot, row-aligned (one monotone vertical scale and
offset for the whole frame, so the VI's stretch does not count; a console line the golden lacks counts, but a 0 is not
proof of row-exactness: a picture moved by a row or so, a lone edge one scanline off, or an extra golden line in a
frame with few edges can be absorbed) and dither-tolerant (a channel must be more than 20 levels off; `--tolerance N`).

## Triangle edges against the console (nr-h1l7)

`compare_krom_screenshot` on FillTriangle and the textured triangle goldens, before and after:

| golden | before | now |
|---|---|---|
| FillTriangle16BPP | 400 | 0 |
| Cycle1TextureTriangle16BPP RGBA16B, RGBA32B | 711 | 178 |
| Cycle1TextureTriangle16BPP I4B | 1,484 | 1,122 |
| Cycle1TextureTriangle16BPP I8B | 1,472 | 1,210 |
| Cycle1TextureTriangle16BPP IA4B | 1,239 | 535 |
| Cycle1TextureTriangle16BPP IA8B, IA16B | 1,001 | 482 |
| Cycle1TextureTriangle16BPP YUV16B | 592 | 0 |

Three rasterizer faults, not the video interface (these ROMs run it with AA off: VI_CTRL 0x202, no
gamma, no dedither filter):

- FILL and COPY triangles dropped the partly covered pixels at both ends of a span, and the
  scissor's right column (n64brew `Set Scissor`: inclusive on the right in these modes).
- Where the major edge leans with the left-major flag (`(dxhdy < 0) == flip`), the console takes
  a scanline's shade, texture and depth at the fourth sub-scanline and adds 3/4 of `de - dy`.
  NESER never read the `dy` words (n64brew `Commands`, texture coefficients: `dsdy`). Krom's ROMs
  leave `dy` at 0 and allow for the offset in the start values, so the second half of every
  textured quad was shifted.
- The 3-point filter rounded down each of its two terms instead of rounding their sum.

n64brew does not describe the last two; they follow angrylion-rdp-plus (`9c8b9ed`). After the fix,
NESER's frame buffer is byte for byte angrylion's replay of the same command list on these eight
goldens, and ares (`99a40a4`) shows 0 differing pixels on them: `FillTriangle16BPP320X240` and
`Cycle1TextureTriangle16BPP{RGBA16B,RGBA32B,I4B,I8B,IA4B,IA8B,IA16B}320X240`.
`Cycle1TextureTriangle16BPPYUV16B320X240` is not one of them: ares differs from it on 209 pixels,
where the console screenshot has NESER's value (`scripts/reference_capture/README.md`, "YUV16B").

What is still counted is therefore in the screenshot, not in NESER's frame buffer:

| golden | half-and-half texel mix | screenshot's vertical stretch |
|---|---|---|
| RGBA16B, RGBA32B | 144 | 34 |
| I4B | 1,122 | 0 |
| I8B | 1,192 | 18 |
| IA4B | 535 | 0 |
| IA8B, IA16B | 452 | 30 |

**Vertical stretch:** the screenshot's value is on the golden's row above or below, where the
tool's one-scale row mapping misses (see below).

## The half-and-half texel mixes: the screenshots predate the ROMs (nr-xirz)

Where the filter mixes black and white equally, the console screenshot shows a quarter of white,
not half. Neither the filter nor the video interface does that: **the screenshots were taken with
a different combine mode than the vendored ROMs set.**

- The seven textured triangle `.png`s were committed on 2014-08-16 (PeterLemon/N64 `1ca3e5c842`)
  and never retaken. On 2017-07-15, `d032da6e71` ("Fix Combine Mode") changed the combiner's RGB
  `A` input from `TEXEL0` to `1`. The ROMs before and after differ only in the header checksum and
  that field (byte `0x110B`, `0x21` before, `0xC1` after).
- So the console computed `(TEXEL0 - 0) * TEXEL0 + 0`: black and white are unchanged, a mix of
  weight w comes out as w squared. The I and IA alpha does not pass through the RGB combiner, so
  blending over the background is unaffected.
- With that byte put back, NESER matches the screenshots: `golden/<name>.tex0_squared.png` counts
  0 pixels for I4B and IA4B and 34 for the other five, all of them found on the neighbouring golden
  row (rows 99 to 105, the row mapping's miss). `krom_rdp.rs` pins the goldens and
  `scripts/test_compare_krom_screenshot.py` the counts (the totals only; the neighbouring row was
  checked by hand). The table's stretch column was counted on the goldens of the vendored ROMs,
  so its smaller I8B, IA8B and IA16B numbers are not comparable with the 34 here.

Ruled out against n64brew: `Reality Display Processor/Commands`, Set Other Modes, names `mid_texel`
0 as the 3-point filter and gives no weights; the console picture above agrees with the weights
NESER takes from angrylion-rdp-plus. `Video Interface`, VI_CTRL: these ROMs write 0x202
(`AA_MODE` = `RESAMPLE`, gamma, divot and dedither off), and none of the filters that page
describes squares a colour.

The goldens of the ROMs as vendored stay as they are: they are what the console would draw for
the current command list, which no screenshot shows.

## Goldens

These are the framebuffer goldens: the RDP's frame buffer before the video interface, so the RDP tests
stay independent of the VI. The VI-output goldens are in `../golden/`. ares is compared with these after a
documented crop and scale (`scripts/reference_capture/compare_ares_n64.py`; result in
`scripts/reference_capture/README.md`, "Which golden is which").

`golden/<name>.png` is the raw frame buffer NESER draws (320x240 RGB), regenerated with
`NESER_UPDATE_GOLDEN=1 cargo test --lib krom_rdp`. Krom's screenshot beside each ROM is the video
interface's output, not the frame buffer: the NTSC picture is stretched by a few lines and starts
a few lines down (the fill demo's rectangle ends at row 141, not 139), so pixels cannot be
compared before nr-qwhh.9. Approval (nr-qwhh.7, 2026-12-06 session): for all six ROMs every one
of the 240 rows of the screenshot is, byte for byte, a row of NESER's frame, and every row of
NESER's frame occurs in the screenshot; columns match exactly. Re-do the pixel comparison against
the screenshot once the video interface exists.

## Not proven

The nemu64-test build in `roms/n64/automated_tests/nemu64_test` has no `experimental_rdp` triangle test, so
the triangle paths are proven by these demos and the unit tests only. 2-cycle mode is proven by `RDPTex0And1` and `CombinerLongTailConstants` (see above) and
unit tests. What the triangle goldens still differ by from the console screenshots is listed above, in
"Triangle edges against the console (nr-h1l7)".

nr-qwhh.18: `CombinerOverflow` now matches the console screenshot: the point-sampled texel is
`s >> 5` (truncated), where it had been rounded half a texel early, so each magnified texel started
two pixels too soon. Checked by a monotone row alignment of the golden against the screenshot with
a 20-level tolerance for the VI's dither (not modelled): 0 differing pixels. (The alignment is
what makes a pixel count meaningful here, unlike the by-eye approval above.) `AlphaCompare` also
moved closer to its screenshot (2140 to 956 pixels differing by the same measure).

## Texture LOD (nr-qwhh.25)

Texture LOD is built (`src/n64/rdp/lod.rs`: mip tile selection, detail, sharpen and the LOD fraction). No
vendored ROM enables it, so only unit tests pin it; its gaps are listed in the `src/n64/rdp/` row of
`architecture.md`.

## Anti-aliasing coverage (nr-qwhh.26)

No vendored ROM sets AA_EN, so none exercises coverage; the unit tests in `src/n64/rdp/tests.rs` and
`coverage.rs` pin it, with expected values worked by hand from angrylion-rdp-plus (`coverage.c`,
`blender.c`, `fbuffer.c`, `combiner.c`, `zbuffer.c`'s blend_en/prewrap). n64brew's Set Other Modes text
only names the bits. No ares capture of an AA frame exists, so nothing here is checked against ares or
Gopher64 (parallel-rdp); where angrylion and the hardware could differ nothing was available to tell.

Built: the 8-sample mask per triangle pixel (4 sub-scanlines x 2 samples, quarter-pixel edges with a
sticky bit, crossed or out-of-range sub-scanlines losing their samples); a pixel is drawn by the one
sample of sub-scanline 0 without AA_EN and by any sample with it; coverage stored with the pixel (32
bpp alpha bits 7..5; 16 bpp the lowest bit plus two hidden bits kept in a side store, `Rdp::hidden`)
and read back as the blender's memory alpha under image read; CVG_DEST (clamp, wrap, zap, save),
COLOR_ON_CVG, CVG_TIMES_ALPHA, ALPHA_CVG_SELECT; edge-only blending without force blend, with the
blender's divider; the plain blend of a fully opaque pixel (partial reject) is skipped.

Goldens that moved (edge pixels the old any-sub-scanline rule over-drew now show the background, and
a fully opaque pixel is no longer darkened 31/32 by the blender): `Cycle1FillTriangle`,
`Cycle1ShadeTriangle`, `Cycle1FillZBufferTriangle`, `CombinerOverflow` (its greens 123 -> 132 now equal
the console screenshot's 132) and `AlphaCompare`.

Gaps, left as they are:
- `farther` in blend_en is `z >= old` and the blender's dz-dependent shifters read as 0;
- no attribute correction at partial coverage (angrylion's rgba_correct/z_correct), and no scissor
  clamping of the edge x, so coverage at a scissor edge is that of the unclipped triangle;
- a coverage overflow does not tighten the Z test (see "Z compression and z_mode" below for what the
  Z test does);
- the hidden coverage bits follow fill and copy writes (3 when the pixel's lowest bit is set) but are
  not cleared by a CPU write to RDRAM (hardware unverified);
- rectangles carry full coverage; fill and copy triangles carry none; the VI's anti-aliasing filter is
  nr-qwhh.9's.

## Seam coverage (nr-qwhh.22)

Triangles sharing a slanted edge under force blend write the seam pixel once: without AA_EN a pixel is
written on the first sample of the row only (nr-qwhh.26's coverage, after angrylion-rdp-plus `cvbit`), so
the edge has one owner. Unit test `shared_edge_under_force_blend_is_blended_once` pins it; the goldens
already carry the result. No ares binary was available; angrylion is the only reference.

## Z compression and z_mode (nr-qwhh.23)

The Z buffer now holds the console's format (18-bit depth compressed to a 3-bit exponent and
11-bit mantissa, low two bits of dz beside it) and z_mode (opaque, interpenetrating, transparent, decal)
is honoured (transparent compares as opaque does). The depth is the triangle's z as 15.3 fixed point: with it `Cycle1FillZBufferTriangle`
matches the console screenshot's colour classes in every compared pixel (frame buffer (x, y) at screenshot
(x, y + 1), columns 4 to 315, rows 4 to 229; the 16-bit compare before differed in 42). **Gap, no ROM exists:** no
vendored suite (Krom's RDP demos, nemu64-test) draws with interpenetrating or decal z_mode or reads a
compressed Z buffer back with the CPU, so z_mode and the format are pinned by unit tests from the
n64brew spec only.

Unsettled against a reference (no local ares/angrylion source was available): whether a decal passes over
a cleared (maximum-depth) buffer, whether transparent and opaque are strictly-in-front, and the size of
the console's decal tolerance (here the pixel's dz, never below the stored depth's own step, on both sides: a stand-in for
the buffer's stored dz, whose high bits are not modelled). They stay as
built until a reference or a ROM decides them.
