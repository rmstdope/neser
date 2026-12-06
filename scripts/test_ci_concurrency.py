"""CI runs of a pull request supersede each other; runs on main never do."""

import re
import unittest
from pathlib import Path

CI = Path(__file__).parents[1] / ".github/workflows/ci.yml"


class CiConcurrencyTest(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI.read_text()
        match = re.search(r"^concurrency:\n((?:  .*\n|\s*\n|#.*\n)+)", self.text, re.M)
        self.assertIsNotNone(match, "ci.yml needs a top-level concurrency block")
        assert match is not None
        self.block = match.group(1)

    def test_pull_requests_share_a_group_per_ref(self) -> None:
        self.assertIn(
            "group: ci-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}",
            self.block,
        )

    def test_other_events_get_a_unique_group(self) -> None:
        self.assertRegex(self.block, r"group: .*github\.run_id")

    def test_only_pull_requests_are_cancelled(self) -> None:
        self.assertRegex(
            self.block,
            r"cancel-in-progress: \$\{\{ github\.event_name == 'pull_request' \}\}",
        )

    def test_rule_and_reason_are_written_beside_it(self) -> None:
        index = self.text.index("\nconcurrency:")
        self.assertIn("publish", self.text[max(0, index - 900) : index])


if __name__ == "__main__":
    unittest.main()
