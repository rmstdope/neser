"""Unit tests for scripts/compare_krom_screenshot.py (nr-2gji)."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image, ImageDraw

from scripts import compare_krom_screenshot
from scripts.compare_krom_screenshot import count_differing, main

RED = (255, 0, 0)


def frame(*boxes: tuple[int, int], width: int = 8, height: int = 240) -> Image.Image:
    """A black frame with full-width red bands covering rows ``top`` to ``bottom`` inclusive."""
    image = Image.new("RGB", (width, height))
    draw = ImageDraw.Draw(image)
    for top, bottom in boxes:
        draw.rectangle((0, top, width - 1, bottom), fill=RED)
    return image


def console_stretch(golden: Image.Image) -> Image.Image:
    """The picture's first 237 lines scaled to 240, as Krom's screenshots show the VI output.

    This is one of the mappings the script searches (3 lines dropped, offset 1/8), as fitted on
    the real FillRectangle screenshots.
    """
    shot = Image.new("RGB", golden.size)
    for y in range(240):
        row = golden.crop((0, int(y * 237 / 240 + 0.125), golden.width, int(y * 237 / 240 + 0.125) + 1))
        shot.paste(row, (0, y))
    return shot


class CountDifferingTest(unittest.TestCase):
    def test_a_pixel_beyond_the_tolerance_is_counted(self) -> None:
        shot = Image.new("RGB", (8, 240), (100, 100, 100))
        golden = shot.copy()
        golden.putpixel((3, 100), (100, 100, 121))
        self.assertEqual(count_differing(golden, shot), 1)

    def test_dither_within_the_tolerance_is_ignored(self) -> None:
        shot = Image.new("RGB", (8, 240), (100, 100, 100))
        golden = shot.copy()
        golden.putpixel((3, 100), (120, 80, 100))
        self.assertEqual(count_differing(golden, shot), 0)

    def test_the_consoles_vertical_stretch_is_not_a_difference(self) -> None:
        golden = frame((20, 60), (100, 100), (180, 230))
        self.assertEqual(count_differing(golden, console_stretch(golden)), 0)

    def test_a_rectangle_one_scanline_short_is_counted(self) -> None:
        # The other bands hold the mapping in place.
        pins = ((2, 20), (200, 230))
        self.assertEqual(count_differing(frame((50, 99), *pins), frame((50, 100), *pins)), 8)

    def test_a_missing_line_is_counted(self) -> None:
        self.assertEqual(count_differing(frame((20, 60)), frame((20, 60), (120, 120))), 8)

    def test_an_extra_golden_line_in_a_sparse_frame_is_absorbed(self) -> None:
        # The documented blind spot: the scaled mapping skips that golden row.
        self.assertEqual(count_differing(frame((20, 60), (120, 120)), frame((20, 60))), 0)

    def test_a_picture_moved_further_than_the_search_is_counted(self) -> None:
        self.assertGreater(count_differing(frame((56, 106)), frame((50, 100))), 0)

    def test_a_size_mismatch_is_an_error(self) -> None:
        with self.assertRaises(ValueError):
            count_differing(frame(width=4), frame(width=5))
        with self.assertRaises(ValueError):
            count_differing(frame(height=240), frame(height=480))


class MainTest(unittest.TestCase):
    def run_main(self, argv: list[str]) -> str:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(main(argv), 0)
        return out.getvalue().strip()

    def test_a_rom_name_compares_its_golden_with_its_screenshot(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "golden").mkdir()
            frame((2, 20), (50, 99), (200, 230)).save(Path(tmp) / "golden" / "Demo.png")
            frame((2, 20), (50, 100), (200, 230)).save(Path(tmp) / "Demo.png")
            with mock.patch.object(compare_krom_screenshot, "KROM_DIR", Path(tmp)):
                self.assertEqual(self.run_main(["Demo"]), "8")
            paths = [str(Path(tmp) / "golden" / "Demo.png"), str(Path(tmp) / "Demo.png")]
            self.assertEqual(self.run_main(paths), "8")

    def test_a_missing_file_is_a_usage_error_naming_it(self) -> None:
        err = io.StringIO()
        with contextlib.redirect_stderr(err), self.assertRaises(SystemExit):
            main(["NoSuchRom"])
        self.assertIn("NoSuchRom.png", err.getvalue())
