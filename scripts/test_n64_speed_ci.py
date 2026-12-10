"""The automatic speed check's CI job (nr-99pa.1): it measures 64Beats natively, keeps main's
record, comments on a pull request that got slower, and never fails the change.

Read as text, as ``test_ci_job_timeouts.py`` reads the workflows: the venv has no YAML parser.
"""

import unittest

from scripts.test_ci_job_timeouts import jobs


class SpeedCheckJobTest(unittest.TestCase):
    def setUp(self) -> None:
        self.job = jobs("n64-speed.yml").get("n64-speed", "")

    def test_the_job_exists(self) -> None:
        self.assertTrue(self.job, "n64-speed.yml has no n64-speed job")

    def test_it_never_fails_the_change(self) -> None:
        self.assertIn("continue-on-error: true", self.job)

    def test_it_has_a_time_limit(self) -> None:
        self.assertIn("timeout-minutes:", self.job)

    def test_it_runs_on_pull_requests_and_on_main_only(self) -> None:
        self.assertIn("github.event_name == 'pull_request'", self.job)
        self.assertIn("github.ref == 'refs/heads/main'", self.job)

    def test_it_measures_64beats_natively(self) -> None:
        self.assertIn("scripts/fetch_n64_homebrew.sh", self.job)
        self.assertIn("n64_bench --native-only --json", self.job)

    def test_main_keeps_its_record_and_pull_requests_read_it(self) -> None:
        self.assertIn("name: n64-speed-main", self.job)
        self.assertIn("artifacts?name=n64-speed-main", self.job)

    def test_it_may_comment_and_edits_its_one_comment(self) -> None:
        self.assertIn("pull-requests: write", self.job)
        self.assertIn("scripts/n64_speed_check.py", self.job)
        self.assertIn("<!-- n64-speed -->", self.job)
        self.assertIn("-X PATCH", self.job)

    def test_only_a_record_with_a_figure_becomes_mains(self) -> None:
        self.assertIn("steps.measure.outputs.measured == 'true'", self.job)

    def test_it_edits_only_its_own_comment(self) -> None:
        self.assertIn('.user.login == "github-actions[bot]"', self.job)

    def test_release_never_calls_it(self) -> None:
        # release.yml calls ci.yml, which may not ask for pull-requests: write (nr-9dm1).
        self.assertNotIn("n64-speed", jobs("ci.yml"))

    def test_its_details_are_the_job_summary(self) -> None:
        self.assertIn("GITHUB_STEP_SUMMARY", self.job)


if __name__ == "__main__":
    unittest.main()
