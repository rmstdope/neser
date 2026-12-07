"""Count the pixels where an N64 golden differs from Krom's console screenshot (nr-2gji).

The RDP beads judge NESER's goldens against the console screenshots beside Krom's ROMs
(``roms/n64/automated_tests/krom_rdp/<name>.png``). The comparison is:

* row-aligned: the screenshot's row ``y`` is compared with the golden's row
  ``floor(y * scale + offset)``, one monotone mapping for the whole frame, fitted over the
  small range the video interface's vertical stretch needs (:data:`LINES_DROPPED`,
  :data:`OFFSETS`). A console line the golden lacks counts. A 0 is not proof of row-exactness:
  a picture moved by a row or so does not count, nor does an edge a scanline off when
  nothing else in the frame pins the mapping, nor can an extra golden line the console lacks
  in a frame with few edges (the scaled mapping skips it);
* dither-tolerant: a pixel differs only when some channel is more than ``--tolerance``
  (default 20) levels apart.

Usage::

    python -m scripts.compare_krom_screenshot <golden.png> <screenshot.png> [--tolerance N]
    python -m scripts.compare_krom_screenshot <ROM name>   # krom_rdp/golden/<name>.png vs krom_rdp/<name>.png

Prints the number of differing pixels. Exits 0 once it has printed.
"""

from __future__ import annotations

import argparse
import functools
import math
from pathlib import Path

from PIL import Image

KROM_DIR = Path(__file__).resolve().parents[1] / "roms/n64/automated_tests/krom_rdp"
DEFAULT_TOLERANCE = 20
#: Golden lines (of 240) the console's picture may leave out when it is scaled to full height.
LINES_DROPPED = range(-1, 4)
#: Vertical offsets tried, in golden rows: -2 to +1 in eighths.
OFFSETS = tuple(eighths / 8 for eighths in range(-16, 9))


def _rows(image: Image.Image) -> list[list[tuple[int, int, int]]]:
    rgb = image.convert("RGB")
    width, height = rgb.size
    raw = rgb.tobytes()
    pixels = [(raw[i], raw[i + 1], raw[i + 2]) for i in range(0, len(raw), 3)]
    return [pixels[y * width : (y + 1) * width] for y in range(height)]


def _row_cost(a: list[tuple[int, int, int]], b: list[tuple[int, int, int]], tolerance: int) -> int:
    return sum(
        1
        for (r1, g1, b1), (r2, g2, b2) in zip(a, b, strict=True)
        if abs(r1 - r2) > tolerance or abs(g1 - g2) > tolerance or abs(b1 - b2) > tolerance
    )


def count_differing(golden: Image.Image, screenshot: Image.Image, tolerance: int = DEFAULT_TOLERANCE) -> int:
    """Differing pixels under the best whole-frame vertical mapping of golden onto screenshot."""
    if golden.size != screenshot.size:
        raise ValueError(f"sizes differ: golden {golden.size}, screenshot {screenshot.size}")
    g_rows, s_rows = _rows(golden), _rows(screenshot)
    height = len(g_rows)

    @functools.cache
    def cost(gy: int, sy: int) -> int:
        return _row_cost(g_rows[gy], s_rows[sy], tolerance)

    def total(scale: float, offset: float) -> int:
        return sum(cost(min(max(math.floor(sy * scale + offset), 0), height - 1), sy) for sy in range(height))

    return min(total(1 - dropped / 240, offset) for dropped in LINES_DROPPED for offset in OFFSETS)


def _resolve(arg: str) -> tuple[Path, Path] | None:
    if "/" in arg or arg.endswith(".png"):
        return None
    return KROM_DIR / "golden" / f"{arg}.png", KROM_DIR / f"{arg}.png"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("paths", nargs="+", help="<golden.png> <screenshot.png>, or one krom_rdp ROM name")
    parser.add_argument("--tolerance", type=int, default=DEFAULT_TOLERANCE)
    args = parser.parse_args(argv)
    if len(args.paths) == 1 and (named := _resolve(args.paths[0])):
        golden, screenshot = named
    elif len(args.paths) == 2:
        golden, screenshot = Path(args.paths[0]), Path(args.paths[1])
    else:
        parser.error("give a golden and a screenshot, or one ROM name")
    for path in (golden, screenshot):
        if not path.is_file():
            parser.error(f"no such file: {path}")
    with Image.open(golden) as first, Image.open(screenshot) as second:
        print(count_differing(first, second, args.tolerance))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
