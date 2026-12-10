"""The automatic speed check's CI job (nr-99pa.1): it measures 64Beats natively, with the change and
with main's code on the same runner (nr-5srn), comments on a pull request that got slower, and never
fails the change.

Read as text, as ``test_ci_job_timeouts.py`` reads the workflows: the venv has no YAML parser.
"""

import unittest

from scripts.test_ci_job_timeouts import WORKFLOWS, jobs


def workflow_text() -> str:
    return (WORKFLOWS / "n64-speed.yml").read_text(encoding="utf-8")


class SpeedCheckJobTest(unittest.TestCase):
    def setUp(self) -> None:
        self.job = jobs("n64-speed.yml").get("n64-speed", "")

    def test_the_job_exists(self) -> None:
        self.assertTrue(self.job, "n64-speed.yml has no n64-speed job")

    def test_it_never_fails_the_change(self) -> None:
        self.assertIn("continue-on-error: true", self.job)

    def test_it_has_a_time_limit(self) -> None:
        self.assertIn("timeout-minutes:", self.job)

    def test_it_runs_on_pull_requests_and_by_hand(self) -> None:
        workflow = workflow_text()
        self.assertIn("pull_request:", workflow)
        self.assertIn("workflow_dispatch:", workflow)
        self.assertNotRegex(workflow, r"(?m)^  push:")

    def test_it_measures_64beats_natively(self) -> None:
        self.assertIn("scripts/fetch_n64_homebrew.sh", self.job)
        self.assertIn("n64_bench --native-only --json", self.job)

    def test_mains_code_is_built_on_the_same_runner(self) -> None:
        # A record kept from another runner differed by 15% with no change (nr-5srn).
        self.assertNotIn("n64-speed-main", self.job)
        # Main as the change was merged with it: the merge commit's first parent, which cannot lag
        # behind as the event's base sha can (review of #3720).
        self.assertIn("git cat-file -p HEAD", self.job)
        self.assertNotIn("github.event.pull_request.base.sha", self.job)
        self.assertIn("inputs.base", self.job)

    def test_main_and_the_change_are_measured_in_abba_order(self) -> None:
        order = [self.job.index(f"--json {name}.json") for name in ("base-1", "change-1", "change-2", "base-2")]
        self.assertEqual(order, sorted(order))

    def test_every_record_is_compared(self) -> None:
        for name in ("base-1", "base-2"):
            self.assertIn(f"--main {name}.json", self.job)
        for name in ("change-1", "change-2"):
            self.assertIn(f"--change {name}.json", self.job)

    def test_it_may_comment_and_edits_its_one_comment(self) -> None:
        self.assertIn("pull-requests: write", self.job)
        self.assertIn("scripts/n64_speed_check.py", self.job)
        self.assertIn("<!-- n64-speed -->", self.job)
        self.assertIn("-X PATCH", self.job)

    def test_a_base_that_cannot_be_fetched_still_gives_a_verdict(self) -> None:
        self.assertIn('if git fetch --no-tags --depth=1 origin "$base"', self.job)

    def test_only_a_pull_request_is_commented_on(self) -> None:
        self.assertIn("if: github.event_name == 'pull_request'", self.job)

    def test_it_edits_only_its_own_comment(self) -> None:
        self.assertIn('.user.login == "github-actions[bot]"', self.job)

    def test_release_never_calls_it(self) -> None:
        # release.yml calls ci.yml, which may not ask for pull-requests: write (nr-9dm1).
        self.assertNotIn("n64-speed", jobs("ci.yml"))

    def test_its_details_are_the_job_summary(self) -> None:
        self.assertIn("GITHUB_STEP_SUMMARY", self.job)


if __name__ == "__main__":
    unittest.main()
