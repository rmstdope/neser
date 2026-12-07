"""The N64 ares comparison's crop and scale (nr-k2zh)."""

import tempfile
import unittest
from pathlib import Path

from PIL import Image

from scripts.reference_capture.compare_ares_n64 import (
    capture,
    comparable_names,
    compare_region,
    is_five_bit,
)


def raster(fill: tuple[int, int, int]) -> Image.Image:
    return Image.new("RGB", (640, 240), fill)


class TestCompareRegion(unittest.TestCase):
    def test_a_frame_buffer_pixel_is_found_at_double_x_and_one_row_down(self) -> None:
        golden = Image.new("RGB", (320, 240), (0, 0, 0))
        golden.putpixel((50, 20), (255, 0, 0))
        ares = raster((0, 0, 0))
        ares.putpixel((100, 21), (248, 0, 0))
        result = compare_region(ares, golden, five_bit=True)
        self.assertEqual(result.differing, 0)

    def test_a_difference_is_counted_and_located(self) -> None:
        golden = Image.new("RGB", (320, 240), (0, 0, 0))
        golden.putpixel((50, 20), (255, 0, 0))
        result = compare_region(raster((0, 0, 0)), golden, five_bit=True)
        self.assertEqual((result.differing, result.first), (1, (50, 20)))

    def test_the_guard_band_and_the_rows_below_the_picture_are_not_compared(self) -> None:
        golden = Image.new("RGB", (320, 240), (0, 0, 0))
        golden.putpixel((2, 20), (255, 0, 0))
        golden.putpixel((50, 238), (255, 0, 0))
        result = compare_region(raster((0, 0, 0)), golden, five_bit=True)
        self.assertEqual(result.differing, 0)

    def test_a_32_bit_golden_is_not_reduced_to_five_bits(self) -> None:
        golden = Image.new("RGB", (320, 240), (0, 0, 0))
        golden.putpixel((50, 20), (255, 7, 0))
        ares = raster((0, 0, 0))
        ares.putpixel((100, 21), (248, 0, 0))
        self.assertEqual(compare_region(ares, golden, five_bit=False).differing, 1)
        self.assertEqual(compare_region(ares, golden, five_bit=True).differing, 0)


class TestIsFiveBit(unittest.TestCase):
    def test_the_32_bit_frame_buffers_are_not_reduced(self) -> None:
        # RDPTestCPU's buffer is 32 bpp although its name does not say so (nr-iyau).
        self.assertFalse(is_five_bit("RDPTestCPU"))
        self.assertFalse(is_five_bit("FillRectangle32BPP320X240"))

    def test_a_16_bit_frame_buffer_with_a_32_bit_texture_is_reduced(self) -> None:
        self.assertTrue(is_five_bit("Cycle1TextureTriangle16BPPRGBA32B320X240"))


def fake_ares(directory: Path, marker: str) -> Path:
    """A stand-in binary that writes its arguments and ARES_CAPTURE_HIDDEN to ``seen``."""
    ares = directory / "ares"
    # The variable's name is spelled in two halves so that only ``marker`` puts it in the file.
    script = f'#!/bin/sh\n# {marker}\nn=HIDDEN\neval "h=\\$ARES_CAPTURE_$n"\necho "$h $*" > "{directory}/seen"\n'
    ares.write_text(script)
    ares.chmod(0o755)
    return ares


class TestCapture(unittest.TestCase):
    def test_ares_runs_hidden_and_presents_nowhere(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            rom = directory / "Some.N64"
            rom.write_bytes(b"")
            ares = fake_ares(directory, "ARES_CAPTURE_HIDDEN")
            capture(ares, directory / "settings.bml", rom, 300, directory / "out.png")
            seen = (directory / "seen").read_text()
        self.assertTrue(seen.startswith("1 "), seen)
        self.assertIn("--setting Video/Driver=None", seen)

    def test_an_ares_that_cannot_hide_is_refused_before_it_opens_a_window(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            rom = directory / "Some.N64"
            rom.write_bytes(b"")
            ares = fake_ares(directory, "built with the older patch")
            with self.assertRaisesRegex(RuntimeError, "rebuild"):
                capture(ares, directory / "settings.bml", rom, 300, directory / "out.png")
            self.assertFalse((directory / "seen").exists())


class TestComparableNames(unittest.TestCase):
    def test_only_roms_with_a_320x240_golden_are_compared(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            rdp = Path(tmp)
            (rdp / "golden").mkdir()
            for name in ("Small", "NoGolden", "Large"):
                (rdp / f"{name}.N64").write_bytes(b"")
            Image.new("RGB", (320, 240)).save(rdp / "golden" / "Small.png")
            Image.new("RGB", (640, 480)).save(rdp / "golden" / "Large.png")
            self.assertEqual(comparable_names(rdp), ["Small"])


if __name__ == "__main__":
    unittest.main()
