"""Unit tests for scripts/compare_krom_screenshot.py (nr-2gji)."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path

from PIL import Image

from scripts.compare_krom_screenshot import count_differing, main


def solid(width: int, height: int, rgb: tuple[int, int, int]) -> Image.Image:
    return Image.new("RGB", (width, height), rgb)


def ramp(height: int, step: int = 4) -> Image.Image:
    """One distinct grey per row, so only one alignment matches."""
    image = Image.new("RGB", (4, height))
    for y in range(height):
        for x in range(4):
            image.putpixel((x, y), (y * step % 256, y * step % 256, y * step % 256))
    return image


class CountDifferingTest(unittest.TestCase):
    def test_identical_images_have_none(self) -> None:
        self.assertEqual(count_differing(ramp(40, 6), ramp(40, 6)), 0)

    def test_a_pixel_beyond_the_tolerance_is_counted(self) -> None:
        shot = solid(8, 8, (100, 100, 100))
        golden = shot.copy()
        golden.putpixel((3, 3), (100, 100, 121))
        self.assertEqual(count_differing(golden, shot), 1)

    def test_dither_within_the_tolerance_is_ignored(self) -> None:
        shot = solid(8, 8, (100, 100, 100))
        golden = shot.copy()
        golden.putpixel((3, 3), (120, 80, 100))
        self.assertEqual(count_differing(golden, shot), 0)

    def test_a_vertically_stretched_screenshot_still_matches(self) -> None:
        golden = ramp(40, 6)
        stretched = Image.new("RGB", (4, 48))
        rows = list(range(40))
        rows[10:10] = [10] * 4
        rows[30:30] = [30] * 4
        for y, source in enumerate(rows):
            for x in range(4):
                stretched.putpixel((x, y), golden.getpixel((x, source)))
        self.assertEqual(count_differing(golden, stretched), 0)

    def test_width_mismatch_is_an_error(self) -> None:
        with self.assertRaises(ValueError):
            count_differing(solid(4, 4, (0, 0, 0)), solid(5, 4, (0, 0, 0)))


class MainTest(unittest.TestCase):
    def test_prints_the_number_of_differing_pixels(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            a, b = Path(tmp) / "a.png", Path(tmp) / "b.png"
            ramp(4, 60).save(a)
            changed = ramp(4, 60)
            changed.putpixel((0, 0), (255, 255, 255))
            changed.save(b)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = main([str(a), str(b)])
        self.assertEqual((code, out.getvalue().strip()), (0, "1"))
