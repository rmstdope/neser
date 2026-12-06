"""Tests for ``scripts/web_shard_weights.py``, which recomputes the web-integration shard cut (nr-uwqk)."""

import contextlib
import io
import os
import tempfile
import unittest
from typing import ClassVar
from unittest import mock

from scripts import web_shard_weights
from scripts.web_shard_weights import best_cuts, format_weights, list_ids, parse_durations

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


class BestCutsTest(unittest.TestCase):
    def test_picks_the_counts_nearest_each_quarter(self) -> None:
        durations = [10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 30.0]  # 100 s: quarters at 25, 50, 75

        def prefix(k: int) -> float:
            return sum(durations[:k])

        self.assertEqual(best_cuts(len(durations), prefix, 4), [2, 5, 7])

    def test_two_shards_cut_at_half(self) -> None:
        durations = [10.0, 10.0, 10.0, 70.0]

        def prefix(k: int) -> float:
            return sum(durations[:k])

        self.assertEqual(best_cuts(len(durations), prefix, 2), [3])

    def test_stays_put_across_a_group_that_cannot_be_split(self) -> None:
        # A serial group of four tests (k = 2..5 reach it) goes to shard 1 whole once its first test is in.
        def prefix(k: int) -> float:
            return [0.0, 5.0, 45.0, 45.0, 45.0, 45.0, 60.0, 90.0][k]

        self.assertEqual(best_cuts(7, prefix, 2), [2])

    def test_never_leaves_a_shard_empty(self) -> None:
        def prefix(k: int) -> float:
            return [0.0, 100.0, 101.0, 102.0][k]

        self.assertEqual(best_cuts(3, prefix, 3), [1, 2])

    def test_weights_are_the_shard_sizes(self) -> None:
        self.assertEqual(format_weights([70, 50, 40, 7]), "70:50:40:7")


class MainTest(unittest.TestCase):
    """main() with Playwright's listing replaced: five tests in group order, the last unmeasured."""

    ORDER: ClassVar[list[str]] = [f"{APP} › t{i}" for i in range(5)]

    def fake_list(self, env: dict[str, str] | None = None, shard: str | None = None) -> list[str]:
        if shard is None:
            return list(self.ORDER)
        assert env is not None
        sizes = [int(size) for size in env["PWTEST_SHARD_WEIGHTS"].split(":")]
        index = int(shard.split("/")[0]) - 1
        start = sum(sizes[:index])
        return self.ORDER[start : start + sizes[index]]

    def run_main(self, log: str, *options: str) -> str:
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "shard.log")
            with open(path, "w", encoding="utf-8") as file:
                file.write(log)
            out = io.StringIO()
            with (
                mock.patch.object(web_shard_weights, "playwright_list", self.fake_list),
                contextlib.redirect_stdout(out),
            ):
                self.assertEqual(web_shard_weights.main([*options, path]), 0)
        return out.getvalue()

    def test_prints_the_even_cut_and_names_unmeasured_tests(self) -> None:
        log = "\n".join(f"  ✓   {i} {APP}:{i}:5 › t{i} ({s}s)" for i, s in enumerate([30.0, 10.0, 20.0]))
        # t3 and t4 are counted at the mean, 20 s: 30 + 10 | 20 + 20 + 20 is 40:60, as near half as 30 + 10 + 20 | 20 + 20 is 60:40; the tie goes to the smaller cut.
        self.assertEqual(
            self.run_main(log, "--shards", "2").splitlines(),
            [
                'PWTEST_SHARD_WEIGHTS: "2:3"',
                "shard 1/2: 2 tests, 40 s",
                "shard 2/2: 3 tests, 60 s",
                f"not in the logs, counted at the mean of 20.0 s: {APP} › t3",
                f"not in the logs, counted at the mean of 20.0 s: {APP} › t4",
            ],
        )

    def test_five_shards_by_default(self) -> None:
        log = "\n".join(f"  ✓   {i} {APP}:{i}:5 › t{i} ({s}s)" for i, s in enumerate([10.0] * 5))
        self.assertEqual(
            self.run_main(log).splitlines()[:2],
            ['PWTEST_SHARD_WEIGHTS: "1:1:1:1:1"', "shard 1/5: 1 tests, 10 s"],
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
