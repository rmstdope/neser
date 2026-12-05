"""Guard: no workflow references an action that runs on a deprecated Node runtime (nr-49uu)."""

import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).parents[1] / ".github/workflows"

# The first major of each action that does not run on Node 20 or older (composite, or node24),
# read from the `runs.using` line of its action.yml. Check that line before adding an entry.
FIRST_SUPPORTED_MAJOR = {
    "Swatinem/rust-cache": 2,
    "actions/cache": 5,
    "actions/checkout": 5,
    "actions/download-artifact": 7,
    "actions/setup-node": 5,
    "actions/setup-python": 6,
    "actions/upload-artifact": 6,
    "docker/login-action": 4,
    "dorny/paths-filter": 4,
    "pnpm/action-setup": 5,
    "softprops/action-gh-release": 3,
    "taiki-e/install-action": 2,
}


class WorkflowActionRuntimeTests(unittest.TestCase):
    def test_every_action_runs_on_a_supported_runtime(self) -> None:
        workflows = sorted([*WORKFLOWS.glob("*.yml"), *WORKFLOWS.glob("*.yaml")])
        self.assertLessEqual({"ci.yml", "release.yml"}, {path.name for path in workflows})
        for path in workflows:
            name = path.name
            text = path.read_text(encoding="utf-8")
            references = re.findall(r"^\s*(?:- )?uses:\s*(\S+)", text, re.MULTILINE)
            self.assertTrue(references, f"{name} references no actions")
            for reference in references:
                if "/.github/workflows/" in reference:
                    continue  # a reusable workflow, not an action
                with self.subTest(workflow=name, uses=reference):
                    action, _, version = reference.partition("@")
                    self.assertIn(action, FIRST_SUPPORTED_MAJOR, "runtime not checked")
                    major = re.fullmatch(r"v(\d+)(?:\.\d+)*", version)
                    assert major is not None, f"not a version tag: {version}"
                    self.assertGreaterEqual(int(major.group(1)), FIRST_SUPPORTED_MAJOR[action])

    def test_a_release_workflow_change_runs_this_guard(self) -> None:
        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        python_filter = ci.split("\n            python:\n", 1)[1].split("\n            shader_assets:\n")[0]
        self.assertIn("- '.github/workflows/release.yml'", python_filter)


if __name__ == "__main__":
    unittest.main()
