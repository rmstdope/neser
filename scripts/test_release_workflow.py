"""Regression tests for release workflow packaging steps."""

import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).parents[1] / ".github/workflows"
LEVELS = {"none": 0, "read": 1, "write": 2}


def _permission_blocks(workflow: str, job_indent: int) -> dict[str, dict[str, str]]:
    """Each job's `permissions:` block, read from the indentation of the YAML text.

    Only the block mapping form (`permissions:` then one `scope: level` per line) is read; any
    other form (workflow level, `read-all`, `write-all`, `{}`, flow style) is refused rather than
    silently skipped, so the check cannot pass while missing a grant.
    """

    blocks: dict[str, dict[str, str]] = {}
    job = None
    lines = workflow.splitlines()
    job_re = re.compile(rf"^ {{{job_indent}}}([A-Za-z0-9_-]+):\s*$")
    perm_indent = " " * (job_indent + 2) + "permissions:"
    for index, line in enumerate(lines):
        match = job_re.match(line)
        if re.match(r"^\s*permissions:", line) and line.rstrip() != perm_indent:
            raise ValueError(f"unsupported permissions form: {line.strip()!r}")
        if match:
            job = match.group(1)
        elif job is not None and line.rstrip() == perm_indent:
            scopes: dict[str, str] = {}
            for entry in lines[index + 1 :]:
                scope = re.match(rf"^ {{{job_indent + 4}}}([a-z-]+):\s*([a-z]+)\s*$", entry)
                if not scope:
                    break
                scopes[scope.group(1)] = scope.group(2)
            blocks[job] = scopes
    return blocks


class ReleaseWorkflowTests(unittest.TestCase):
    """Text-level checks for release archive packaging in GitHub Actions."""

    def test_release_workflow_packages_and_verifies_archives_in_build_matrix(
        self,
    ) -> None:
        """Build jobs package, verify, and upload archives instead of bare binaries."""

        workflow_path = Path(__file__).parents[1] / ".github/workflows/release.yml"
        workflow = workflow_path.read_text(encoding="utf-8")

        self.assertIn("python scripts/package_release.py", workflow)
        self.assertIn("python scripts/verify_release_package.py", workflow)
        self.assertIn("--smoke-command", workflow)
        self.assertIn("--version", workflow)
        self.assertIn("neser-${{ matrix.target }}.${{ matrix.archive_format }}", workflow)
        self.assertNotIn("archive_extension", workflow)
        self.assertIn("*.tar.gz", workflow)
        self.assertIn("*.zip", workflow)
        self.assertNotIn("mv artifacts/neser-x86_64-unknown-linux-gnu/neser", workflow)
        self.assertNotIn("artifacts/neser-linux-x86_64", workflow)

    def test_release_workflow_names_no_pinned_macos_runner(self) -> None:
        """No job may name a macOS image GitHub retires on a schedule (nr-gtow).

        Only `macos-latest` follows GitHub's supported image; every numbered label
        (macos-13, -14, -15, -15-intel, ...) retires under a release, and release.yml runs only
        on a tag push, so it is found at release time. The Intel archive is therefore
        cross-built on the Apple-silicon `macos-latest` runner.
        """

        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        for line in workflow.splitlines():
            if line.lstrip().startswith("#"):
                continue
            for label in re.findall(r"\bmacos-[A-Za-z0-9-]+", line):
                self.assertEqual(
                    label,
                    "macos-latest",
                    f"release.yml pins a macOS runner that retires: {line.strip()}",
                )
        self.assertIn(
            "- os: macos-latest\n            target: x86_64-apple-darwin",
            workflow,
        )

    def test_release_workflow_uses_supported_apple_silicon_macos_runner(self) -> None:
        """The aarch64 macOS archive must use a runner label GitHub still offers (nr-x4a7).

        v2.0.0's run cancelled the aarch64 build within a second ("The configuration
        'macos-14-arm64-us-default' is not supported"), which skipped the GitHub Release and the
        crates.io publish. `macos-latest` is Apple silicon and, like the matrix's ubuntu-latest and
        windows-latest, follows GitHub's supported image instead of retiring under the release.
        """

        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")

        self.assertIn(
            "- os: macos-latest\n            target: aarch64-apple-darwin",
            workflow,
        )
        retired = re.compile(r"\bmacos-1[234]\b")
        for path in sorted(WORKFLOWS.glob("*.yml")):
            for line in path.read_text(encoding="utf-8").splitlines():
                if line.lstrip().startswith("#"):
                    continue
                self.assertIsNone(
                    retired.search(line),
                    f"{path.name} asks for a retired macOS runner: {line.strip()}",
                )

    def test_release_ci_job_grants_every_permission_the_called_ci_workflow_asks_for(
        self,
    ) -> None:
        """A called workflow's jobs cannot ask for more than the caller grants (nr-9dm1).

        The repository's default token is read-only, so without a grant on release.yml's `ci`
        job GitHub refuses the whole tag-push run at startup, even for jobs whose `if:` would
        skip them, and nothing is released.
        """

        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        release = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        asked: dict[str, str] = {}
        for scopes in _permission_blocks(ci, job_indent=2).values():
            for scope, level in scopes.items():
                if LEVELS[level] > LEVELS[asked.get(scope, "none")]:
                    asked[scope] = level
        self.assertIn("packages", asked, "the parser no longer sees ci.yml's grants")

        granted = _permission_blocks(release, job_indent=2).get("ci", {})
        for scope, level in sorted(asked.items()):
            self.assertGreaterEqual(
                LEVELS[granted.get(scope, "none")],
                LEVELS[level],
                f"release.yml's ci job must grant {scope}: {level}",
            )

    def _job(self, name: str) -> str:
        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        match = re.search(rf"^  {name}:\n((?:    .*\n|\s*\n)+)", workflow, re.M)
        assert match is not None, f"release.yml has no {name} job"
        return match.group(1)

    def test_a_pull_request_touching_the_release_build_runs_the_workflow(self) -> None:
        """A change to how releases build is proven on its pull request, not at tag time (nr-hfod)."""

        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        self.assertIn(
            "\n  pull_request:\n    paths:\n"
            '      - ".github/workflows/release.yml"\n'
            '      - "scripts/build_pgo.py"\n\n',
            workflow,
        )

    def test_a_pull_request_runs_the_build_job_without_the_ci_job(self) -> None:
        """ci.yml already runs on the pull request; a failed `ci` still stops a tag's build."""

        self.assertIn("\n    if: github.event_name == 'push'\n", self._job("ci"))
        self.assertIn(
            "\n    if: >-\n"
            "      !cancelled()\n"
            "      && (needs.ci.result == 'success' || github.event_name == 'pull_request')\n",
            self._job("build"),
        )

    def test_pull_request_runs_supersede_each_other_and_save_no_cache(self) -> None:
        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        self.assertIn(
            "\n  group: release-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}\n"
            "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n",
            workflow,
        )
        self.assertIn("\n          save-if: ${{ github.event_name == 'push' }}\n", self._job("build"))

    def test_only_a_tag_push_releases_or_publishes(self) -> None:
        for job in ("release", "publish"):
            with self.subTest(job=job):
                self.assertIn(
                    "\n    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')\n",
                    "\n" + self._job(job),
                )


if __name__ == "__main__":
    unittest.main()
