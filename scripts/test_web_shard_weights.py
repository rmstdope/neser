"""Tests for ``scripts/web_shard_weights.py``, which recomputes the web-integration shard cut (nr-uwqk)."""

import unittest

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
                f"{APP}:9:5 › web app shell › renders essential controls": 0.935,
                f"{APP}:19:5 › web app shell › starts a game": 5.7,
                f"{APP}:30:5 › web app shell › plays together": 72.0,
            },
        )

    def test_strips_colour_codes(self) -> None:
        line = f"  \x1b[32m✓\x1b[39m  \x1b[2m1\x1b[22m {APP}:9:5 › shell › renders \x1b[2m(2.0s)\x1b[22m"
        self.assertEqual(parse_durations([[line]]), {f"{APP}:9:5 › shell › renders": 2.0})

    def test_ignores_failures_and_other_output(self) -> None:
        lines = [
            f"  ✘   1 {APP}:9:5 › shell › renders (45.0s)",
            "✓ built in 1.01s",
            "  84 passed (21.4m)",
        ]
        self.assertEqual(parse_durations([lines]), {})

    def test_retry_lines_count_as_the_same_test(self) -> None:
        line = f"  ✓   2 {APP}:9:5 › shell › renders (retry #1) (4.0s)"
        self.assertEqual(parse_durations([[line]]), {f"{APP}:9:5 › shell › renders": 4.0})

    def test_averages_a_test_over_several_logs(self) -> None:
        first = [f"  ✓   1 {APP}:9:5 › shell › renders (2.0s)"]
        second = [f"  ✓   7 {APP}:9:5 › shell › renders (4.0s)"]
        self.assertEqual(parse_durations([first, second]), {f"{APP}:9:5 › shell › renders": 3.0})


class ListIdsTest(unittest.TestCase):
    def test_reads_the_ids_playwright_list_prints(self) -> None:
        output = "\n".join(
            [
                "Listing tests:",
                f"  {APP}:9:5 › web app shell › renders essential controls",
                "Total: 1 test in 1 file",
            ]
        )
        self.assertEqual(list_ids(output), [f"{APP}:9:5 › web app shell › renders essential controls"])


class BestCutTest(unittest.TestCase):
    def test_picks_the_count_nearest_half(self) -> None:
        durations = [10.0, 10.0, 10.0, 70.0]  # 100 s; three tests make 30, four make 100

        def shard_one(k: int) -> float:
            return sum(durations[:k])

        self.assertEqual(best_cut(len(durations), shard_one), 3)

    def test_stays_put_across_a_group_that_cannot_be_split(self) -> None:
        # A serial group of four tests (indices 1-4) goes to shard 1 whole once its first test is in.
        def shard_one(k: int) -> float:
            return [0.0, 5.0, 45.0, 45.0, 45.0, 45.0, 60.0, 90.0][k]

        self.assertEqual(best_cut(7, shard_one), 2)

    def test_never_leaves_a_shard_empty(self) -> None:
        def shard_one(k: int) -> float:
            return [0.0, 100.0, 101.0][k]

        self.assertEqual(best_cut(2, shard_one), 1)

    def test_weights_are_the_two_shard_sizes(self) -> None:
        self.assertEqual(format_weights(70, 167), "70:97")


if __name__ == "__main__":
    unittest.main()
