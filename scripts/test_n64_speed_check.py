"""Tests for ``n64_speed_check.py``, the automatic check that warns when 64Beats got slower
(nr-99pa.1). Every state of docs/ui/nr-99pa.1-check.html is pinned here, word for word.
"""

import unittest

from scripts.n64_speed_check import MARKER, decide

MAIN = {"percent": 74.0, "slowest": 44.0}


class SpeedCheckTest(unittest.TestCase):
    def test_slower_by_more_than_five_percent_comments(self) -> None:
        verdict = decide({"percent": 69.0, "slowest": 40.0}, MAIN, has_comment=False)
        self.assertEqual(verdict.action, "create")
        self.assertEqual(
            verdict.comment,
            f"{MARKER}\n"
            "⚠ 64Beats got slower: 74% → 69% of real time natively (slowest second 44% → 40%).\n\n"
            "Measured on this change against the last one on main.\n",
        )

    def test_the_slowest_second_alone_can_be_slower(self) -> None:
        verdict = decide({"percent": 74.0, "slowest": 41.0}, MAIN, has_comment=False)
        self.assertEqual(verdict.action, "create")

    def test_exactly_five_percent_is_not_slower(self) -> None:
        verdict = decide({"percent": 70.3, "slowest": 41.8}, MAIN, has_comment=False)
        self.assertEqual(verdict.action, "none")
        self.assertIsNone(verdict.comment)

    def test_slower_again_edits_the_comment_already_there(self) -> None:
        verdict = decide({"percent": 60.0, "slowest": 40.0}, MAIN, has_comment=True)
        self.assertEqual(verdict.action, "edit")

    def test_no_longer_slower_edits_the_comment_to_say_so(self) -> None:
        verdict = decide({"percent": 74.0, "slowest": 44.0}, MAIN, has_comment=True)
        self.assertEqual(verdict.action, "edit")
        self.assertEqual(
            verdict.comment,
            f"{MARKER}\n64Beats is no longer slower: 74% → 74% of real time natively (slowest second 44% → 44%).\n",
        )

    def test_not_slower_writes_no_comment_and_shows_the_figures(self) -> None:
        verdict = decide({"percent": 74.0, "slowest": 44.0}, {"percent": 73.0, "slowest": 43.0}, False)
        self.assertEqual(verdict.action, "none")
        self.assertEqual(
            verdict.summary,
            "64Beats: 74% of real time natively (slowest second 44%).\n\nLast on main: 73% (slowest second 43%).\n",
        )

    def test_without_a_measurement_on_main_it_says_not_run(self) -> None:
        verdict = decide({"percent": 74.0, "slowest": 44.0}, None, has_comment=False)
        self.assertEqual(verdict.action, "none")
        self.assertEqual(
            verdict.summary,
            "64Beats: not run — there is no earlier measurement on main yet.\n",
        )

    def test_when_the_scene_did_not_run_it_says_not_run_and_leaves_the_comment(self) -> None:
        verdict = decide(None, MAIN, has_comment=True)
        self.assertEqual(verdict.action, "none")
        self.assertEqual(verdict.summary, "64Beats: not run — the scene did not run.\n")

    def test_percentages_round_half_away_from_zero(self) -> None:
        verdict = decide({"percent": 72.5, "slowest": 43.5}, {"percent": 73.5, "slowest": 44.5}, False)
        self.assertIn("64Beats: 73% of real time natively (slowest second 44%).", verdict.summary)


class ReadingTest(unittest.TestCase):
    def test_a_record_is_read_from_the_json_n64_bench_writes(self) -> None:
        from scripts.n64_speed_check import figures

        text = '{"64Beats":{"percent":74.5,"slowest":44.0},"Mario, castle grounds":null}'
        self.assertEqual(figures(text), {"percent": 74.5, "slowest": 44.0})
        self.assertIsNone(figures('{"64Beats":null}'))
        self.assertIsNone(figures(""))
        self.assertIsNone(figures("not json"))


class SeveralRecordsTest(unittest.TestCase):
    """Main is measured beside the change on the same runner, twice each (nr-5srn)."""

    def run_check(self, change: list[str], main: list[str]) -> dict[str, object]:
        import contextlib
        import io
        import json
        import tempfile
        from pathlib import Path

        from scripts.n64_speed_check import main as check

        with tempfile.TemporaryDirectory() as folder:
            args: list[str] = []
            for flag, texts in (("--change", change), ("--main", main)):
                for index, text in enumerate(texts):
                    path = Path(folder) / f"{flag[2:]}-{index}.json"
                    path.write_text(text, encoding="utf-8")
                    args += [flag, str(path)]
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(check(args), 0)
        result: dict[str, object] = json.loads(out.getvalue())
        return result

    def test_the_best_of_each_figure_is_compared(self) -> None:
        verdict = self.run_check(
            ['{"64Beats":{"percent":60.0,"slowest":30.0}}', '{"64Beats":{"percent":62.0,"slowest":29.0}}'],
            ['{"64Beats":{"percent":63.0,"slowest":28.0}}', '{"64Beats":{"percent":61.0,"slowest":31.0}}'],
        )
        self.assertEqual(verdict["action"], "none")
        self.assertEqual(
            verdict["summary"],
            "64Beats: 62% of real time natively (slowest second 30%).\n\nLast on main: 63% (slowest second 31%).\n",
        )

    def test_a_record_without_figures_is_left_out(self) -> None:
        verdict = self.run_check(
            ['{"64Beats":null}', '{"64Beats":{"percent":50.0,"slowest":25.0}}'],
            ['{"64Beats":{"percent":62.0,"slowest":31.0}}', "not json"],
        )
        self.assertEqual(verdict["action"], "create")

    def test_no_record_with_figures_on_main_says_not_run(self) -> None:
        verdict = self.run_check(['{"64Beats":{"percent":50.0,"slowest":25.0}}'], ['{"64Beats":null}', ""])
        self.assertEqual(verdict["summary"], "64Beats: not run — there is no earlier measurement on main yet.\n")


if __name__ == "__main__":
    unittest.main()
