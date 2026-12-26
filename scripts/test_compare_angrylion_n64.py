"""Tests for the angrylion replay comparison (nr-yhds).

The end-to-end class needs a network fetch, a C/C++ compiler and a cargo build, so it runs only with
``NESER_ANGRYLION_TEST=1``.
"""

from __future__ import annotations

import contextlib
import io
import os
import subprocess
import unittest
from pathlib import Path
from unittest import mock

from scripts.reference_capture import compare_angrylion_n64 as angrylion


def set_image(size: int, width: int, address: int) -> int:
    return 0x3F << 56 | size << 51 | (width - 1) << 32 | address


def scissor(bottom: int) -> int:
    return 0x2D << 56 | (bottom * 4)


FILL_RECTANGLE = 0x36 << 56


class TargetsTest(unittest.TestCase):
    def test_a_drawn_colour_image_has_the_rows_of_the_scissor_it_was_drawn_with(self) -> None:
        commands = [set_image(2, 320, 0x100000), scissor(240), FILL_RECTANGLE]
        self.assertEqual(angrylion.targets(commands), [angrylion.Target(0x100000, 320, 2, 240)])

    def test_every_image_drawn_into_is_listed_once_with_its_tallest_scissor(self) -> None:
        commands = [
            set_image(2, 4, 0x2000), scissor(8), FILL_RECTANGLE,
            set_image(3, 4, 0x1000), FILL_RECTANGLE,
            set_image(2, 4, 0x2000), scissor(2), FILL_RECTANGLE,
        ]  # fmt: skip
        self.assertEqual(
            angrylion.targets(commands),
            [angrylion.Target(0x2000, 4, 2, 8), angrylion.Target(0x1000, 4, 3, 8)],
        )

    def test_the_z_buffer_cleared_as_a_colour_image_is_marked_as_one(self) -> None:
        commands = [0x3E << 56 | 0x2000, set_image(2, 4, 0x2000), scissor(8), FILL_RECTANGLE]
        self.assertEqual(angrylion.targets(commands), [angrylion.Target(0x2000, 4, 2, 8, z_buffer=True)])

    def test_an_image_nothing_is_drawn_into_is_not_compared(self) -> None:
        self.assertEqual(angrylion.targets([set_image(2, 4, 0x2000), scissor(8)]), [])

    def test_a_parameter_word_of_a_long_command_is_not_read_as_a_command(self) -> None:
        # A Texture Rectangle's second word starts with what would be Set Color Image.
        commands = [set_image(2, 4, 0x2000), scissor(8), 0x24 << 56, set_image(2, 4, 0x3000), FILL_RECTANGLE]
        self.assertEqual(angrylion.targets(commands), [angrylion.Target(0x2000, 4, 2, 8)])


class MainTest(unittest.TestCase):
    """``main`` with the fetch, the build and the emulators replaced."""

    def run_main(self, outcomes: list[object], argv: list[str]) -> tuple[int, str, mock.Mock]:
        out = io.StringIO()
        with (
            mock.patch.object(angrylion, "build_replay", return_value=Path("replay")),
            mock.patch.object(angrylion, "rom_path", side_effect=lambda name: Path(f"{name}.N64")),
            mock.patch.object(angrylion, "compare", side_effect=outcomes) as compare,
            contextlib.redirect_stdout(out),
        ):
            status = angrylion.main(argv)
        return status, out.getvalue(), compare

    def test_a_rom_that_cannot_be_judged_is_one_line_and_the_next_one_still_runs(self) -> None:
        agreeing = [(angrylion.Target(0, 2, 2, 2), [])]
        for failure in (subprocess.CalledProcessError(1, ["n64_run"]), ValueError("a 4 bpp colour image")):
            status, output, _ = self.run_main([failure, agreeing], ["Bad", "Good"])
            self.assertEqual(status, 1)
            self.assertIn("Bad: not compared: ", output)
            self.assertIn("Good: 0 of 4 pixels differ", output)

    def test_the_step_budget_is_passed_on(self) -> None:
        _, _, compare = self.run_main([[]], ["--steps", "7", "A"])
        self.assertEqual(compare.call_args.args[3], 7)


class DifferencesTest(unittest.TestCase):
    def test_a_differing_16_bit_pixel_is_reported_with_its_place_and_both_values(self) -> None:
        neser = bytearray(64)
        other = bytearray(64)
        neser[8 + 2 * 5 : 8 + 2 * 5 + 2] = b"\xf8\x01"
        found = angrylion.differences(bytes(neser), bytes(other), angrylion.Target(8, 4, 2, 3))
        self.assertEqual(found, [angrylion.Difference(1, 1, 0xF801, 0)])

    def test_a_32_bit_image_is_compared_a_word_at_a_time(self) -> None:
        neser = bytearray(32)
        neser[4:8] = b"\x01\x02\x03\x04"
        found = angrylion.differences(bytes(neser), bytes(32), angrylion.Target(0, 2, 3, 4))
        self.assertEqual(found, [angrylion.Difference(1, 0, 0x01020304, 0)])

    def test_nothing_outside_the_image_is_compared(self) -> None:
        neser = bytes(8) + b"\xff" * 8
        self.assertEqual(angrylion.differences(neser, bytes(16), angrylion.Target(0, 2, 2, 2)), [])

    def test_an_image_with_no_rows_is_refused_rather_than_found_equal(self) -> None:
        with self.assertRaises(ValueError):
            angrylion.differences(bytes(16), bytes(16), angrylion.Target(0, 2, 2, 0))

    def test_an_image_past_the_end_of_rdram_is_refused(self) -> None:
        with self.assertRaises(ValueError):
            angrylion.differences(bytes(16), bytes(16), angrylion.Target(8, 4, 2, 2))


@unittest.skipUnless(os.environ.get("NESER_ANGRYLION_TEST") == "1", "set NESER_ANGRYLION_TEST=1")
class EndToEndTest(unittest.TestCase):
    def test_angrylion_agrees_with_neser_on_a_fill_rectangle(self) -> None:
        self.assertEqual(angrylion.main(["FillRectangle16BPP320X240"]), 0)


if __name__ == "__main__":
    unittest.main()
