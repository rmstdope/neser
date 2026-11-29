"""Tests for the shape of the ``web-integration`` CI job in ``.github/workflows/ci.yml``.

The job runs the Playwright suite as two shards on separate runners (nr-ks6), each keeping the
failure artifact from nr-dv5 under a name of its own. The workflow is read as text, as
``test_rust_toolchain.py`` does, since the venv carries no YAML parser.
"""

import re
import unittest
from pathlib import Path

CI_YML = Path(__file__).resolve().parent.parent / ".github" / "workflows" / "ci.yml"


def web_integration_job() -> str:
    """The text of the ``web-integration`` job, up to the next top-level job or end of file."""

    ci = CI_YML.read_text(encoding="utf-8")
    match = re.search(r"^  web-integration:\n((?:(?: {4}.*)?\n)+)", ci, re.MULTILINE)
    assert match is not None, "no web-integration job in ci.yml"
    return match.group(1)


class WebIntegrationShardsTest(unittest.TestCase):
    """The web-integration job splits the suite across two runners."""

    def setUp(self) -> None:
        self.job = web_integration_job()

    def test_job_is_a_two_shard_matrix(self) -> None:
        self.assertRegex(self.job, r"\n {6}fail-fast: false\n")
        self.assertRegex(self.job, r"\n {8}shard: \[1, 2\]\n")

    def test_each_shard_runs_its_share(self) -> None:
        self.assertIn(
            "run: pnpm run test:integration:web --shard=${{ matrix.shard }}/2",
            self.job,
        )

    def test_no_step_hands_pnpm_a_bare_double_dash(self) -> None:
        """pnpm, unlike npm, passes a ``--`` on to the script (nr-fli1.1 review).

        Playwright reads every argument after a ``--`` as a test-file filter, so
        ``pnpm run test:integration:web -- --shard=1/2`` ran the whole suite on each shard.
        """

        ci = CI_YML.read_text(encoding="utf-8")
        self.assertEqual([], re.findall(r"pnpm (?:run )?[\w:-]+ -- .*", ci))

    def test_shard_count_matches_the_matrix(self) -> None:
        matrix = re.search(r"shard: \[([^\]]*)\]", self.job)
        total = re.search(r"--shard=\$\{\{ matrix\.shard \}\}/(\d+)", self.job)
        assert matrix is not None and total is not None
        shards = [int(entry) for entry in matrix.group(1).split(",")]
        self.assertEqual(shards, list(range(1, int(total.group(1)) + 1)))

    def test_shards_are_weighted_at_the_measured_midpoint(self) -> None:
        """Playwright splits by test count in file order, so the weights place the cut.

        2:1 (nr-ks6) suited a suite whose slow specs sorted last; by nr-y7yu the slow specs sorted
        early and, on one worker, shard 1's test step took 789 s to shard 2's 166 s. 29:30 cuts
        between the last gb-hardware-choice test and gba-filter; the list reporter's passing
        durations on run 40049199903 summed 397 s and 373 s. One weight per matrix entry;
        Playwright parses them as integers.
        """

        weights = re.search(r'PWTEST_SHARD_WEIGHTS: "([0-9:]+)"', self.job)
        matrix = re.search(r"shard: \[([^\]]*)\]", self.job)
        assert weights is not None and matrix is not None
        self.assertEqual(weights.group(1), "29:30")
        self.assertEqual(len(weights.group(1).split(":")), len(matrix.group(1).split(",")))

    def test_test_step_reports_each_test_duration(self) -> None:
        """The list reporter logs every test's duration, the data the next rebalance needs."""

        self.assertIn("--shard=${{ matrix.shard }}/2 --reporter=list\n", self.job)

    def test_each_shard_uploads_its_own_failure_artifact(self) -> None:
        upload = re.search(r"- name: Upload Playwright test results\n((?: {8}.*\n)+)", self.job)
        assert upload is not None, "no upload step"
        step = upload.group(1)
        self.assertIn("if: failure()", step)
        self.assertIn("path: test-results/", step)
        self.assertIn("name: web-integration-test-results-${{ matrix.shard }}", step)

    def test_check_names_say_which_shard(self) -> None:
        pattern = re.compile(r"^ {4}name: web-integration \(\$\{\{ matrix\.shard \}\}/2\)$", re.MULTILINE)
        self.assertRegex(self.job, pattern)


class PlaywrightSystemDependenciesTest(unittest.TestCase):
    """CI stays off the apt mirror unless Chromium really lacks a library (nr-2e2l).

    ``install-deps`` took up to eleven minutes on a slow mirror while the runner image already
    had every library Chromium needs; ``scripts/ensure_playwright_deps.sh`` checks with ``ldd``
    and falls back to apt only when one is missing.
    """

    CHECK = "run: bash scripts/ensure_playwright_deps.sh"

    def test_no_job_installs_playwright_apt_packages_unconditionally(self) -> None:
        ci = CI_YML.read_text(encoding="utf-8")
        self.assertNotIn("--with-deps", ci)
        self.assertNotIn("install-deps", ci)

    def test_web_integration_checks_deps_on_every_run(self) -> None:
        job = web_integration_job()
        step = re.search(r"- name: Check Playwright system dependencies\n((?: {8}.*\n)+)", job)
        assert step is not None, "no dependency check step in web-integration"
        self.assertIn(self.CHECK, step.group(1))
        self.assertNotIn("if:", step.group(1))
        self.assertLess(job.index("pnpm exec playwright install chromium"), job.index(self.CHECK))
        self.assertLess(job.index(self.CHECK), job.index("pnpm run test:integration:web"))

    def test_browser_install_retries_fail_the_step_when_all_fail(self) -> None:
        """Three failed downloads must fail here, not pass on to apt and a misleading test error."""

        job = web_integration_job()
        step = re.search(r"- name: Install Playwright Chromium\n((?: {8}.*\n)+)", job)
        assert step is not None, "no browser install step in web-integration"
        self.assertIn('[ "$i" -eq 3 ] && exit 1', step.group(1))

    def test_web_container_checks_deps_after_browser_install(self) -> None:
        ci = CI_YML.read_text(encoding="utf-8")
        build = ci.split("  web-container:\n", 1)[1].split("  publish-web:\n")[0]
        self.assertLess(build.index("pnpm exec playwright install chromium"), build.index(self.CHECK))
        self.assertLess(build.index(self.CHECK), build.index("node deploy/smoke.mjs"))


class WebContainerPublicationTest(unittest.TestCase):
    def test_pr_builds_are_read_only_and_publish_waits_for_the_tested_image(self) -> None:
        ci = CI_YML.read_text(encoding="utf-8")
        build, publish = ci.split("  web-container:\n", 1)[1].split("  publish-web:\n")
        self.assertNotIn("packages: write", build)
        self.assertIn("github.event_name == 'push' && github.ref == 'refs/heads/main'", publish)
        # Without a status function the implicit success() skips publishing
        # whenever path filtering skipped an upstream test job.
        self.assertIn("!cancelled() && !contains(needs.*.result, 'failure')", publish)
        self.assertIn("needs.web-container.result == 'success'", publish)
        self.assertIn("packages: write", publish)
        self.assertIn("docker load --input web-container.tar", publish)
        self.assertIn("node deploy/smoke.mjs", build)
        self.assertLess(build.index("node deploy/smoke.mjs"), build.index("docker save"))

    def test_publish_is_gated_by_every_other_check_and_reruns_preserve_manifest(self) -> None:
        """publish-web, not web-container, waits for every job: only publishing must (nr-0dac)."""

        ci = CI_YML.read_text(encoding="utf-8")
        jobs = set(re.findall(r"^  ([a-z][a-z-]+):$", ci, re.MULTILINE))
        _, publish = ci.split("  web-container:\n", 1)[1].split("  publish-web:\n")
        needs = re.search(r"needs: \[([^\]]+)\]", publish)
        assert needs is not None, "publish-web lists no needs"
        self.assertEqual(
            {name.strip() for name in needs.group(1).split(",")},
            jobs - {"publish-web", "push", "pull_request"},
        )
        self.assertIn("!contains(needs.*.result, 'failure')", publish)
        self.assertIn("!contains(needs.*.result, 'cancelled')", publish)
        for step in publish.split("      - ")[1:]:
            if "docker load" in step or "docker push" in step or "upload-artifact@" in step:
                self.assertIn("if: steps.existing.outputs.found != 'true'", step)


def web_container_job() -> str:
    ci = CI_YML.read_text(encoding="utf-8")
    return ci.split("  web-container:\n", 1)[1].split("  publish-web:\n")[0]


def steps(job: str) -> list[str]:
    """The job's steps, each as its text from its leading ``- `` on."""

    return job.split("\n      - ")[1:]


class WebContainerReusesTheBuildTest(unittest.TestCase):
    """web-container serves the app web-integration built instead of building it again (nr-0dac)."""

    BUILT = "needs.web-integration.result == 'success'"
    NOT_BUILT = "needs.web-integration.result != 'success'"

    def test_one_shard_uploads_the_built_app(self) -> None:
        job = web_integration_job()
        uploads = [s for s in steps(job) if "name: web-dist" in s]
        self.assertEqual(len(uploads), 1, "web-integration must upload web-dist exactly once")
        upload = uploads[0]
        self.assertIn("uses: actions/upload-artifact@v4", upload)
        self.assertIn("if: matrix.shard == 1", upload)
        self.assertIn("path: dist/", upload)
        self.assertIn("if-no-files-found: error", upload)
        # A re-run attempt of the same run uploads the name again; without overwrite it is a 409.
        self.assertIn("overwrite: true", upload)
        self.assertLess(job.index("run: pnpm run build"), job.index("name: web-dist"))
        self.assertLess(job.index("name: web-dist"), job.index("pnpm run test:integration:web"))

    def test_container_downloads_the_app_web_integration_built(self) -> None:
        job_steps = steps(web_container_job())
        downloads = [s for s in job_steps if "download-artifact@" in s]
        self.assertEqual(len(downloads), 1)
        self.assertIn("name: web-dist", downloads[0])
        self.assertIn("path: dist", downloads[0])
        self.assertIn(f"if: {self.BUILT}", downloads[0])
        building = [s for s in job_steps if "pnpm run build" in s or "rust-cache" in s or "wasm-bindgen-cli" in s]
        self.assertEqual(len(building), 3, "build, rust-cache and wasm-bindgen steps")
        for step in building:
            with self.subTest(step=step.splitlines()[0]):
                self.assertIn(f"if: {self.NOT_BUILT}", step)

    def test_container_builds_the_image_without_buildx_setup(self) -> None:
        """docker build needs no builder of its own; setting one up cost 12 s of the tail."""

        job = web_container_job()
        self.assertNotIn("setup-buildx-action", job)
        self.assertNotIn("build-push-action", job)
        step = next(s for s in steps(job) if s.startswith("name: Build production image"))
        self.assertIn("docker build --platform linux/amd64 --build-arg REVISION=${{ github.sha }}", step)
        self.assertIn("--tag ghcr.io/rmstdope/neser-web:${{ github.sha }} .", step)
        self.assertLess(job.index("name: Build production image"), job.index("docker run"))

    def test_container_starts_when_web_integration_is_done(self) -> None:
        job = web_container_job()
        self.assertIn("needs: [changes, web-integration]", job)
        self.assertIn("always()", job)
        self.assertIn("!contains(needs.*.result, 'failure')", job)
        self.assertIn("!contains(needs.*.result, 'cancelled')", job)

    def test_container_skips_prs_that_cannot_change_the_image(self) -> None:
        ci = CI_YML.read_text(encoding="utf-8")
        condition = web_container_job().split("    if: >-\n", 1)[1].split("    permissions:")[0]
        self.assertIn("github.event_name != 'pull_request'", condition)
        self.assertIn("needs.changes.outputs.web_integration == 'true'", condition)
        self.assertIn("needs.changes.outputs.container == 'true'", condition)
        self.assertIn("container: ${{ steps.filter.outputs.container }}", ci)
        container = re.search(r"\n            container:\n((?: {14}- .*\n)+)", ci)
        assert container is not None, "no container path filter"
        for path in ("'Dockerfile'", "'.dockerignore'", "'deploy/**'", "'.github/workflows/ci.yml'"):
            self.assertIn(path, container.group(1))


if __name__ == "__main__":
    unittest.main()
