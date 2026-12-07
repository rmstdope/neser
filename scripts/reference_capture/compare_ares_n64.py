"""Compare NESER's N64 framebuffer goldens with ares captures (nr-k2zh).

``roms/n64/automated_tests/krom_rdp/golden/<name>.png`` is the raw RDP frame buffer, before the
video interface. ares only shows what the VI outputs, so the capture is compared after a defined
crop and scale (the recipe is "ares (N64)" in ``scripts/reference_capture/README.md``):

* the Krom RDP ROMs show a 320x240 frame buffer with ``X_SCALE`` 0x200, ``Y_SCALE`` 0x400,
  ``H_VIDEO`` 108..748 and ``V_VIDEO`` 37..511, so the VI raster (640 x 240, one NTSC field)
  holds frame buffer pixel ``(x, y)`` at raster pixel ``(2 * x, y + 1)``: even columns have no
  horizontal blend, and the first raster line is above ``V_START``;
* the VI keeps an 8-pixel guard band on the left and 7 on the right (parallel-rdp), so frame
  buffer columns 4 to 316 are visible, and ``V_END`` ends the picture after frame buffer row 236;
* a 16 bpp pixel reaches the output as its top five bits per channel (``& 0xF8``), so the golden
  is reduced the same way.

Usage::

    python -m scripts.reference_capture.compare_ares_n64 --ares <ares binary> \\
        --settings <ares-settings.bml> [--frame 300] [NAME ...]

Exit status 0 when every compared ROM matches over the whole region, 1 otherwise.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

from PIL import Image

RDP_DIR = Path(__file__).resolve().parents[2] / "roms/n64/automated_tests/krom_rdp"

#: Frame buffer columns and rows the VI shows for a 320x240 buffer (see the module docstring).
FIRST_COLUMN, END_COLUMN = 4, 317
FIRST_ROW, END_ROW = 0, 237
#: The raster pixel of frame buffer pixel (x, y) is (HORIZONTAL_SCALE * x, y + ROW_OFFSET).
HORIZONTAL_SCALE, ROW_OFFSET = 2, 1


#: The ROMs whose frame buffer is 32 bpp.
THIRTY_TWO_BIT = frozenset({"FillRectangle32BPP320X240", "RDPTestCPU"})


def is_five_bit(name: str) -> bool:
    """Whether ``name``'s frame buffer is 16 bpp, so its golden is reduced to five bits."""
    return name not in THIRTY_TWO_BIT


class Comparison(NamedTuple):
    """The result for one ROM: pixels compared and pixels that differ."""

    compared: int
    differing: int
    first: tuple[int, int] | None


def compare_region(ares: Image.Image, golden: Image.Image, *, five_bit: bool) -> Comparison:
    """Compare an ares 640x240 capture with a 320x240 frame buffer golden after the crop/scale."""
    if ares.size[0] != 640 or golden.size != (320, 240):
        raise ValueError(f"unexpected sizes: ares {ares.size}, golden {golden.size}")
    a, g = ares.convert("RGB").load(), golden.convert("RGB").load()
    mask = 0xF8 if five_bit else 0xFF
    compared = differing = 0
    first = None
    for y in range(FIRST_ROW, END_ROW):
        for x in range(FIRST_COLUMN, END_COLUMN):
            want = tuple(c & mask for c in g[x, y])
            got = a[HORIZONTAL_SCALE * x, y + ROW_OFFSET]
            compared += 1
            if want != got:
                differing += 1
                first = first or (x, y)
    return Comparison(compared, differing, first)


def comparable_names(rdp_dir: Path) -> list[str]:
    """The ROMs that have a 320x240 frame buffer golden, which is what the crop and scale fits.

    The 640x480 ROMs are checked against Krom's console screenshot directly (``krom_rdp.rs``).
    """
    names = []
    for rom in sorted(rdp_dir.glob("*.N64")):
        golden = rdp_dir / "golden" / f"{rom.stem}.png"
        if golden.exists():
            with Image.open(golden) as image:
                if image.size == (320, 240):
                    names.append(rom.stem)
    return names


def capture(ares: Path, settings: Path, rom: Path, frame: int, out: Path) -> None:
    """Run the recipe's patched ares on ``rom`` and save its ``frame``-th frame to ``out``.

    ares shows no window and does not take focus. An ares built without that part of the patch
    would do both, so it is refused before it starts.
    """
    if b"ARES_CAPTURE_HIDDEN" not in ares.read_bytes():
        raise RuntimeError(
            f'{ares} cannot run hidden (macOS only): rebuild it with the recipe "ares (N64)" in the README'
        )
    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / (rom.stem + ".n64")
        copy.write_bytes(rom.read_bytes())
        env = {
            **os.environ,
            "ARES_CAPTURE_HIDDEN": "1",
            "ARES_CAPTURE_FRAME": str(frame),
            "ARES_CAPTURE_OUT": str(out),
        }
        done = subprocess.run(
            [str(ares), "--settings-file", str(settings), "--setting", "Input/Defocus=Allow",
             "--setting", "Video/Driver=None", "--no-file-prompt", "--system", "Nintendo 64", str(copy)],
            env=env, check=False, capture_output=True, timeout=600,
        )  # fmt: skip
    if done.returncode != 0:
        raise RuntimeError(f"ares failed on {rom.name}: {done.stderr.decode(errors='replace')[-500:]}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--ares", type=Path, required=True)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--frame", type=int, default=300)
    parser.add_argument("names", nargs="*")
    args = parser.parse_args(argv)
    names = args.names or comparable_names(RDP_DIR)
    status = 0
    with tempfile.TemporaryDirectory() as tmp:
        for name in names:
            out = Path(tmp) / f"{name}.png"
            capture(args.ares, args.settings, RDP_DIR / f"{name}.N64", args.frame, out)
            result = compare_region(
                Image.open(out), Image.open(RDP_DIR / "golden" / f"{name}.png"), five_bit=is_five_bit(name)
            )
            print(f"{name}: {result.differing} of {result.compared} differ, first {result.first}")
            status |= result.differing > 0
    return status


if __name__ == "__main__":
    sys.exit(main())
