"""Tests for ``scripts/web_shard_weights.py``, which recomputes the web-integration shard cut (nr-uwqk)."""

import contextlib
import io
import os
import tempfile
import unittest
from typing import ClassVar
from unittest import mock

from scripts import web_shard_weights
from scripts.web_shard_weights import best_cut, format_weights, list_ids, parse_durations

APP = "web/integration/specs/app-shell.integration.spec.ts"


class ParseDurationsTest(unittest.TestCase):
    def test_reads_passing_tests_in_every_unit(self) -> None:
        lines = [
            "web-integration (1/2)\tRun web integration tests\t2026-11-29T10:10:00.1Z "
            f"  ✓   1 {APP}:9:5 › web app shell › renders essential controls (935ms)",
            f"  ✓   2 {APP}:19:5 › web app shell › starts a game (5.7s)",
            f"  ✓   3 {APP}:30:5 › web app shell › plays together (1.2m)",
        ]
        self.assertEqual(
            parse_durations([lines]),
            {
                f"{APP} › web app shell › renders essential controls": 0.935,
                f"{APP} › web app shell › starts a game": 5.7,
                f"{APP} › web app shell › plays together": 72.0,
            },
        )

    def test_strips_colour_codes(self) -> None:
        line = f"  \x1b[32m✓\x1b[39m  \x1b[2m1\x1b[22m {APP}:9:5 › shell › renders \x1b[2m(2.0s)\x1b[22m"
        self.assertEqual(parse_durations([[line]]), {f"{APP} › shell › renders": 2.0})

    def test_ignores_failures_and_other_output(self) -> None:
        lines = [
            f"  ✘   1 {APP}:9:5 › shell › renders (45.0s)",
            "✓ built in 1.01s",
            "  84 passed (21.4m)",
        ]
        self.assertEqual(parse_durations([lines]), {})

    def test_retry_lines_count_as_the_same_test(self) -> None:
        line = f"  ✓   2 {APP}:9:5 › shell › renders (retry #1) (4.0s)"
        self.assertEqual(parse_durations([[line]]), {f"{APP} › shell › renders": 4.0})

    def test_a_moved_test_keeps_its_measurement(self) -> None:
        line = f"  ✓   1 {APP}:40:5 › shell › renders (2.0s)"
        listed = list_ids(f"  {APP}:9:5 › shell › renders")
        self.assertEqual(list(parse_durations([[line]])), listed)

    def test_averages_a_test_over_several_logs(self) -> None:
        first = [f"  ✓   1 {APP}:9:5 › shell › renders (2.0s)"]
        second = [f"  ✓   7 {APP}:9:5 › shell › renders (4.0s)"]
        self.assertEqual(parse_durations([first, second]), {f"{APP} › shell › renders": 3.0})


class ListIdsTest(unittest.TestCase):
    def test_reads_the_ids_playwright_list_prints(self) -> None:
        output = "\n".join(
            [
                "Listing tests:",
                f"  {APP}:9:5 › web app shell › renders essential controls",
                "Total: 1 test in 1 file",
            ]
        )
        self.assertEqual(list_ids(output), [f"{APP} › web app shell › renders essential controls"])


class BestCutTest(unittest.TestCase):
    def test_picks_the_count_nearest_half(self) -> None:
        durations = [10.0, 10.0, 10.0, 70.0]  # 100 s; three tests make 30, four make 100

        def shard_one(k: int) -> float:
            return sum(durations[:k])

        self.assertEqual(best_cut(len(durations), shard_one), 3)

    def test_stays_put_across_a_group_that_cannot_be_split(self) -> None:
        # A serial group of four tests (k = 2..5 reach it) goes to shard 1 whole once its first test is in.
        def shard_one(k: int) -> float:
            return [0.0, 5.0, 45.0, 45.0, 45.0, 45.0, 60.0, 90.0][k]

        self.assertEqual(best_cut(7, shard_one), 2)

    def test_never_leaves_a_shard_empty(self) -> None:
        def shard_one(k: int) -> float:
            return [0.0, 100.0, 101.0][k]

        self.assertEqual(best_cut(2, shard_one), 1)

    def test_weights_are_the_two_shard_sizes(self) -> None:
        self.assertEqual(format_weights(70, 167), "70:97")


class MainTest(unittest.TestCase):
    """main() with Playwright's listing replaced: four tests in group order, the last unmeasured."""

    ORDER: ClassVar[list[str]] = [f"{APP} › t{i}" for i in range(4)]

    def fake_list(self, env: dict[str, str] | None = None, shard: bool = False) -> list[str]:
        if not shard:
            return list(self.ORDER)
        assert env is not None
        return self.ORDER[: int(env["PWTEST_SHARD_WEIGHTS"].split(":")[0])]

    def run_main(self, log: str) -> str:
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "shard.log")
            with open(path, "w", encoding="utf-8") as file:
                file.write(log)
            out = io.StringIO()
            with (
                mock.patch.object(web_shard_weights, "playwright_list", self.fake_list),
                contextlib.redirect_stdout(out),
            ):
                self.assertEqual(web_shard_weights.main([path]), 0)
        return out.getvalue()

    def test_prints_the_even_cut_and_names_unmeasured_tests(self) -> None:
        log = "\n".join(f"  ✓   {i} {APP}:{i}:5 › t{i} ({s}s)" for i, s in enumerate([30.0, 10.0, 20.0]))
        # t3 is counted at the mean, 20 s: 30 | 10 + 20 + 20 is 30:50, 30 + 10 | 20 + 20 is 40:40.
        self.assertEqual(
            self.run_main(log).splitlines(),
            [
                'PWTEST_SHARD_WEIGHTS: "2:2"',
                "shard 1: 2 tests, 40 s; shard 2: 2 tests, 40 s",
                f"not in the logs, counted at the mean of 20.0 s: {APP} › t3",
            ],
        )

    def test_refuses_logs_without_passing_tests(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "shard.log")
            with open(path, "w", encoding="utf-8") as file:
                file.write("nothing here\n")
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(web_shard_weights.main([path]), 1)


if __name__ == "__main__":
    unittest.main()
