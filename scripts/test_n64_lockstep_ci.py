"""The lockstep check's CI job (nr-99pa.2): it must run whenever the N64 core, its test ROMs or the
tool itself change, and a failure must keep main's web build from publishing.

Read as text, as ``test_ci_job_timeouts.py`` reads the workflows: the venv has no YAML parser.
"""

import re
import unittest

from scripts.test_ci_job_timeouts import WORKFLOWS, jobs


def filter_paths(name: str) -> list[str]:
    """The paths of one filter in ci.yml's ``changes`` job."""

    text = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    match = re.search(rf"^            {name}:\n((?:              - .*\n)+)", text, re.M)
    if not match:
        return []
    return re.findall(r"- '([^']+)'", match.group(1))


class LockstepJobTest(unittest.TestCase):
    def setUp(self) -> None:
        self.job = jobs("ci.yml").get("n64-lockstep", "")

    def test_the_job_exists(self) -> None:
        self.assertTrue(self.job, "ci.yml has no n64-lockstep job")

    def test_it_runs_when_the_core_its_roms_or_the_tool_change(self) -> None:
        self.assertIn("needs.changes.outputs.n64 == 'true'", self.job)
        self.assertIn("needs.changes.outputs.n64_test_assets == 'true'", self.job)
        self.assertIn("src/n64/**", filter_paths("n64"))
        self.assertIn("src/bin/n64_lockstep.rs", filter_paths("n64"))
        self.assertIn("scripts/fetch_n64_homebrew.sh", filter_paths("n64"))

    def test_it_runs_when_the_crate_root_or_platform_change(self) -> None:
        # A serde or postcard bump changes what the check compares; the platform layer is under
        # every console.
        self.assertIn("needs.changes.outputs.root_rust == 'true'", self.job)
        self.assertIn("needs.changes.outputs.platform == 'true'", self.job)

    def test_main_publishes_only_after_it(self) -> None:
        needs = re.search(r"^    needs: \[(.*)\]$", jobs("ci.yml")["publish-web"], re.M)
        assert needs is not None
        self.assertIn("n64-lockstep", [n.strip() for n in needs.group(1).split(",")])


if __name__ == "__main__":
    unittest.main()
