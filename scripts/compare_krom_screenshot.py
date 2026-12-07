"""Count the pixels where an N64 golden differs from Krom's console screenshot (nr-2gji).

The RDP beads judge NESER's goldens against the console screenshots beside Krom's ROMs
(``roms/n64/automated_tests/krom_rdp/<name>.png``). The comparison is:

* row-aligned: each golden row is matched to a screenshot row, monotonically (never going
  back up), so the video interface's vertical stretch does not count as a difference;
* dither-tolerant: a pixel differs only when some channel is more than ``--tolerance``
  (default 20) levels apart.

Usage::

    python -m scripts.compare_krom_screenshot <golden.png> <screenshot.png> [--tolerance N]
    python -m scripts.compare_krom_screenshot <ROM name>   # krom_rdp/golden/<name>.png vs krom_rdp/<name>.png

Prints the number of differing pixels. Exits 0 once it has printed.
"""

from __future__ import annotations

import argparse
from pathlib import Path

from PIL import Image

KROM_DIR = Path(__file__).resolve().parents[1] / "roms/n64/automated_tests/krom_rdp"
DEFAULT_TOLERANCE = 20
#: How far (in screenshot rows) from the scaled diagonal a golden row may be matched.
BAND = 8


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
    """Differing pixels after the best monotone row alignment of golden rows onto screenshot rows."""
    if golden.size[0] != screenshot.size[0]:
        raise ValueError(f"widths differ: golden {golden.size[0]}, screenshot {screenshot.size[0]}")
    g_rows, s_rows = _rows(golden), _rows(screenshot)
    g_height, s_height = len(g_rows), len(s_rows)
    cache: dict[tuple[int, int], int] = {}

    def cost(gy: int, sy: int) -> int:
        if (gy, sy) not in cache:
            cache[(gy, sy)] = _row_cost(g_rows[gy], s_rows[sy], tolerance)
        return cache[(gy, sy)]

    def window(gy: int) -> range:
        centre = gy * s_height // g_height
        return range(max(0, centre - BAND), min(s_height, centre + BAND + 1))

    # best[sy] = least cost of golden rows 0..gy with row gy matched to screenshot row sy.
    inf = float("inf")
    best: dict[int, float] = {sy: cost(0, sy) for sy in window(0)}
    for gy in range(1, g_height):
        nxt: dict[int, float] = {}
        for sy in window(gy):
            earlier = [v for k, v in best.items() if k <= sy]
            nxt[sy] = (min(earlier) if earlier else inf) + cost(gy, sy)
        best = nxt
    return int(min(best.values()))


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
    print(count_differing(Image.open(golden), Image.open(screenshot), args.tolerance))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
