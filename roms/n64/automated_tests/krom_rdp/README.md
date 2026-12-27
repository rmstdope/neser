# Krom's RDP demos (fill, copy, triangles, combiner)

Prebuilt ROMs and the console screenshot beside each, from <https://github.com/PeterLemon/N64>
(commit `7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`), Unlicense (see `LICENSE`):

- `FillRectangle16BPP320X240`, `FillRectangle32BPP320X240` (`RDP/{16,32}BPP/Rectangle/FillRectangle`)
- `CopyTextureRectangle16BPPRGBA16B320X240`, `CopyTextureRectangle16BPPTLUTRGBA8B320X240`,
  `CopyTextureRectangle16BPPTLUTRGBA4B320X240` (`RDP/16BPP/Rectangle/TextureRectangle`)
- `RDPTestCPU` (`RDPTest/CPU`)
- `FillTriangle16BPP320X240`, `Cycle1FillTriangle16BPP320X240`, `Cycle1ShadeTriangle16BPP320X240`,
  `Cycle1FillZBufferTriangle16BPP320X240`,
  `Cycle1TextureTriangle16BPP{RGBA16B,RGBA32B,I4B,I8B,IA4B,IA8B,IA16B,YUV16B}320X240`,
  `CopyTextureTriangle16BPPRGBA16B320X240`
- `SetPrimColor16BPP`, `CombinerOverflow`, `AlphaCompare`
- `CombinerLongTailConstants` (`RDP/CombinerLongTailConstants`) and `RDPTex0And1`
  (`RDP/RDPTex0And1`), both in a 640x480 mode

No line demo and no `RDPTestRSP` are vendored here.

Each `.png` is what Krom's real console showed (RGB). `src/n64/integration_tests/krom_rdp.rs` runs
every ROM headless and requires 0 differing pixels against `golden/<name>.png`, NESER's own frame
(see "Goldens" below), except `CombinerLongTailConstants`, which has no golden and is held to its
screenshot only.

## Goldens

`golden/<name>.png` is the raw frame buffer the RDP draws, before the video interface (VI), so the
RDP tests stay independent of the VI. It is regenerated with
`NESER_UPDATE_GOLDEN=1 cargo test --lib krom_rdp`. The one region not compared is the DPC clock
value `RDPTestCPU` prints, which moves with instruction timing.

The console screenshot of a 320x240 ROM is the VI's output: the NTSC picture is stretched by a few
lines and starts a few lines down, so it is not compared byte for byte (see the next section).
`CombinerLongTailConstants` and `RDPTex0And1` reach the VI 1:1, so `krom_rdp.rs` compares their
frames with the screenshots directly, and every pixel is identical.

The VI-output goldens are in `../golden/`, checked by `src/n64/integration_tests/golden.rs`; four of
them are of ROMs here. ares is compared with the framebuffer goldens after a documented crop and
scale (`scripts/reference_capture/compare_ares_n64.py`; result in
`scripts/reference_capture/README.md`, "Which golden is which").

## Comparing a golden with the console screenshot

`python -m scripts.compare_krom_screenshot <name>` (or `<golden.png> <screenshot.png>`) prints the
number of pixels where a golden differs from Krom's console screenshot, row-aligned (one monotone
vertical scale and offset for the whole frame, so the VI's stretch does not count; a console line
the golden lacks counts, but a 0 is not proof of row-exactness: a picture moved by a row or so, a
lone edge one scanline off, or an extra golden line in a frame with few edges can be absorbed) and
dither-tolerant (a channel must be more than 20 levels off; `--tolerance N`).

It counts 0 for every ROM's `golden/<name>.png` except these:

| golden | pixels | why |
|---|---|---|
| Cycle1TextureTriangle16BPP RGBA16B, RGBA32B | 178 | see "Triangle edges against the console" |
| Cycle1TextureTriangle16BPP I4B | 1,122 | the same |
| Cycle1TextureTriangle16BPP I8B | 1,210 | the same |
| Cycle1TextureTriangle16BPP IA4B | 535 | the same |
| Cycle1TextureTriangle16BPP IA8B, IA16B | 482 | the same |
| AlphaCompare | 32 | its last row compares against noise, which is random and not modelled |

## Triangle edges against the console

The rasterizer does three things the console does:

- FILL and COPY triangles draw the partly covered pixels at both ends of a span, and the scissor's
  right column (n64brew `Set Scissor`: inclusive on the right in these modes).
- Where the major edge leans with the left-major flag (`(dxhdy < 0) == flip`), a scanline's shade,
  texture and depth are taken at the fourth sub-scanline plus 3/4 of `de - dy` (n64brew `Commands`,
  texture coefficients: `dsdy`). Krom's ROMs leave `dy` at 0 and allow for the offset in the start
  values.
- The 3-point filter rounds the sum of its two terms, not each term.

n64brew does not describe the last two; they follow angrylion-rdp-plus (`9c8b9ed`). NESER's frame
buffer is byte for byte angrylion's replay of the same command list on `FillTriangle16BPP320X240`
and the seven non-YUV `Cycle1TextureTriangle16BPP` goldens, and ares (`99a40a4`) shows 0 differing
pixels on them. ares differs from `Cycle1TextureTriangle16BPPYUV16B320X240` on 209 pixels, where
the console screenshot has NESER's value (`scripts/reference_capture/README.md`, "YUV16B").

What the textured goldens differ from the screenshots by is therefore in the screenshot, not in
NESER's frame buffer:

| golden | half-and-half texel mix | screenshot's vertical stretch |
|---|---|---|
| RGBA16B, RGBA32B | 144 | 34 |
| I4B | 1,122 | 0 |
| I8B | 1,192 | 18 |
| IA4B | 535 | 0 |
| IA8B, IA16B | 452 | 30 |

**Vertical stretch:** the screenshot's value is on the golden's row above or below, where the
tool's one-scale row mapping misses.

## The half-and-half texel mixes: the screenshots predate the ROMs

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

## Textures, combiner and blender

- **YUV16** (`Cycle1TextureTriangle16BPPYUV16B320X240`): a YUV tile with bi_lerp_0 clear is
  converted by Set Convert K0-K3 in the texture filter, so 2-cycle mode's second filter cycle is not
  modelled. A point-sampled YUV tile reads its texel by flooring, as the pinned bilinear-flagged ROM
  does. There is no bilinear YUV, and other tile formats are never converted.
- **Set Convert K4/K5 and Set Key R/GB** (`CombinerLongTailConstants`) are read by the combiner (B:
  key centre, K4; C: key scale, K5). Key width and the chroma key's alpha are not modelled.
- **2-cycle mode** (`RDPTex0And1`): the same 8x8 texture through the 1-cycle path, the 2-cycle path
  and the 2-cycle path with the combined colour, 4 times magnified with point sampling.
- **Blending over a 16-bit buffer:** memory is read with the low three bits of each channel clear,
  not bit-replicated, as the console does.
- **Alpha compare and dither** (`AlphaCompare`): the alpha-dither value is added to the combined
  alpha before comparing, and to the alpha the blender multiplies by. Point sampling takes texel
  `s >> 5`, truncated (`CombinerOverflow` shows it).

## Anti-aliasing coverage

No vendored ROM sets AA_EN. The unit tests in `src/n64/rdp/tests.rs` and `coverage.rs` pin coverage,
with expected values worked by hand from angrylion-rdp-plus (`coverage.c`, `blender.c`, `fbuffer.c`,
`combiner.c`, `zbuffer.c`'s blend_en/prewrap); n64brew's Set Other Modes text only names the bits.
The coverage stored with edge pixels, which the VI's anti-aliasing reads, is checked against ares by
four VI-output goldens in `../golden/` (`Cycle1FillTriangle`, `Cycle1FillZBufferTriangle`,
`Cycle1ShadeTriangle`, `FillRectangle16BPP`). What AA_EN changes in the RDP has not been checked
against ares or Gopher64 (parallel-rdp).

Built: the 8-sample mask per triangle pixel (4 sub-scanlines x 2 samples, quarter-pixel edges with a
sticky bit, crossed or out-of-range sub-scanlines losing their samples); a pixel is drawn by the one
sample of sub-scanline 0 without AA_EN and by any sample with it; coverage stored with the pixel (32
bpp alpha bits 7..5; 16 bpp the lowest bit plus two hidden bits kept in a side store, `Rdp::hidden`)
and read back as the blender's memory alpha under image read; CVG_DEST (clamp, wrap, zap, save),
COLOR_ON_CVG, CVG_TIMES_ALPHA, ALPHA_CVG_SELECT; edge-only blending without force blend, with the
blender's divider; the plain blend of a fully opaque pixel (partial reject) is skipped.

Gaps:

- the blender's dz-dependent shifters read as 0 (nr-ybzm);
- no scissor clamping of the edge x, so coverage at a scissor edge is that of the unclipped
  triangle;
- a colour image or video interface read of a halfword the RDP never wrote finds both hidden bits
  set, as ares's renderer does, where angrylion takes them from the halfword's lowest bit (the depth
  test follows angrylion);
- 8-bit fills leave the hidden bits alone, where angrylion's `fbfill_8` writes them;
- the hidden coverage bits follow fill and copy writes (3 when the pixel's lowest bit is set) but are
  not cleared by a CPU write to RDRAM, as in ares's renderer (hardware unverified);
- rectangles carry full coverage; fill and copy triangles carry none.

## Seam coverage

Triangles sharing a slanted edge under force blend write the seam pixel once: without AA_EN a pixel
is written on the first sample of the row only (after angrylion-rdp-plus `cvbit`), so the edge has
one owner. The unit test `shared_edge_under_force_blend_is_blended_once` pins it.

## Z compression and z_mode

The Z buffer holds the console's format (18-bit depth compressed to a 3-bit exponent and 11-bit
mantissa, the high two bits of the 4-bit dz code beside it and the low two in the hidden bits) and
z_mode (opaque, interpenetrating, transparent, decal) is honoured. The depth is the triangle's z as
15.3 fixed point: that at the pixel's first covered sample, so a partly covered edge pixel's is
moved into it by the depth's slopes across and down, and a depth out of range wraps or saturates
by its top two bits (angrylion-rdp-plus `z_correct`, nr-wwqf). A partly covered pixel's shade colour
is moved there the same way, by 13 bits of each colour slope, and every shade value is then clamped
by its low nine bits, as the combiner's output is (`rgba_correct`, nr-74zz).

The depth test follows angrylion-rdp-plus `z_compare` (nr-lvfj): it compares with the larger of the
pixel's dz and the stored one, the stored one widened for near depths. A transparent surface draws
only strictly in front. An opaque one does where the pixel and memory coverage overflow, and
otherwise also within dz behind. An interpenetrating one is opaque except that an overflowing pixel
within dz in front keeps only part of its coverage. A decal draws within dz either side, and never
over a cleared buffer.
No vendored suite (Krom's RDP demos, nemu64-test) draws with interpenetrating or decal z_mode or
reads a compressed Z buffer back with the CPU, so z_mode and the format are pinned by unit tests:
the format from the n64brew spec, the depth test and the dz code from angrylion-rdp-plus, whose
replay agrees on every Z buffer word of `Cycle1FillZBufferTriangle16BPP320X240` (nr-7xqo). Neither
is checked on a console.

## Not built, not proven

Texture LOD is built (`src/n64/rdp/lod.rs`: mip tile selection, detail, sharpen and the LOD
fraction). No vendored ROM enables it, so only unit tests pin it; its gaps are listed in the
`src/n64/rdp/` row of `architecture.md`.

Not built, since no test pins them: Texture Rectangle Flip and COPY into an 8 bit colour image (both
ignored), and 4 bit texture loads (an I4 or CI4 tile reads 16-bit loaded data).

The nemu64-test build in `roms/n64/automated_tests/nemu64_test` has no `experimental_rdp` triangle
test, so the triangle paths are proven by these demos and the unit tests only.
