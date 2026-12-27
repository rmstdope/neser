"""What the full local gate runs, and what it leaves to CI (nr-g9ab).

The full gate once repeated every CI check locally and took about an hour on a busy machine. It now
leaves the builds of other configurations to CI, which runs them on the pull request. These tests
pin both halves: the commands the gate runs, and the CI job that runs each check it dropped.
"""

import json
import re
import unittest
from pathlib import Path

from scripts.test_gate_venv import GATE, _Sandbox, _write_executable

ROOT = Path(__file__).parents[1]
CI = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")

SHARED = [
    "cargo fmt --all -- --check",
    "cargo clippy --all-targets --all-features -- -D warnings",
]
FAST = [*SHARED, "cargo test --all-features --lib --bins -- --skip integration_tests"]
FULL = [
    *SHARED,
    "python scripts/check_mapper_roms.py",
    "cargo test --all-features --lib --bins",
    "python -m unittest discover -s scripts -t . -p test_*.py",
    "python -m ruff check scripts",
    "python -m ruff format --check scripts",
    "python -m mypy --config-file scripts/pyproject.toml scripts",
    "pnpm test",
]


class GateStepsTest(_Sandbox):
    def _run_gate(self, *args: str) -> list[str]:
        gate = self.copy_script(GATE)
        for tool in ("cargo", "pnpm", "wasm-pack"):
            self.fake_tool(tool)
        _write_executable(self.repo / ".venv/bin/python", f'#!/usr/bin/env bash\necho "python $*" >> "{self.log}"\n')

        result = self.run_script(gate, *args)

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return self.calls()

    def test_full_gate_runs_only_the_local_checks(self) -> None:
        self.assertEqual(self._run_gate(), FULL)

    def test_fast_gate_is_unchanged(self) -> None:
        self.assertEqual(self._run_gate("--fast"), FAST)


def _job(name: str) -> str:
    match = re.search(rf"^  {name}:\n((?:(?:    .*)?\n)+)", CI, re.MULTILINE)
    assert match is not None, f"ci.yml has no {name} job"
    return match.group(1)


def _filter(name: str) -> list[str]:
    match = re.search(rf"^ {{12}}{name}:\n((?: {{14}}.*\n)+)", CI, re.MULTILINE)
    assert match is not None, f"ci.yml has no {name} filter"
    return re.findall(r"^\s+- '([^']+)'", match.group(1), re.MULTILINE)


class LeftToCiTest(unittest.TestCase):
    """Every check the full gate leaves out still runs in CI on the pull requests it applies to."""

    def test_checks_that_run_on_every_pull_request(self) -> None:
        left = {
            "rust-lint": [
                "cargo test --doc",
                "cargo clippy --no-default-features --features frontend --all-targets -- -D warnings",
            ],
            "wasm": [
                "cargo clippy --target wasm32-unknown-unknown --no-default-features --features wasm"
                " --all-targets -- -D warnings",
                "wasm-pack test --headless --chrome --no-default-features --features wasm",
            ],
        }
        for name, commands in left.items():
            job = _job(name)
            self.assertIsNone(re.search(r"^    (if|needs):", job, re.MULTILINE), name)
            for command in commands:
                with self.subTest(job=name, command=command):
                    self.assertIn(f"run: {command}\n", job)

    def test_wasm_build_and_typecheck_run_in_web_integration(self) -> None:
        job = _job("web-integration")
        self.assertIn("if: needs.changes.outputs.web_integration == 'true'", job)
        self.assertIn("run: pnpm run build\n", job)
        self.assertIn("run: pnpm run typecheck\n", job)
        scripts = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["scripts"]
        self.assertTrue(scripts["build"].startswith("pnpm run build:wasm && "))

    def test_a_change_to_what_these_tests_read_runs_them(self) -> None:
        # Otherwise a PR that widens tsconfig's include, or takes build:wasm out of build, skips them.
        patterns = _filter("python")
        for path in ("tsconfig.json", "package.json"):
            with self.subTest(path=path):
                self.assertIn(path, patterns)

    def test_web_integration_filter_covers_the_wasm_build_and_typecheck_inputs(self) -> None:
        patterns = _filter("web_integration")
        tsconfig = json.loads((ROOT / "tsconfig.json").read_text(encoding="utf-8"))
        inputs = [
            *tsconfig["include"],
            "tsconfig.json",
            "package.json",
            "pnpm-lock.yaml",
            "src/**",
            "build.rs",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "scripts/find_wasm_bindgen.sh",
        ]
        for path in inputs:
            with self.subTest(path=path):
                covered = any(
                    path == pattern or (pattern.endswith("/**") and path.startswith(pattern[:-2]))
                    for pattern in patterns
                )
                self.assertTrue(covered, f"web_integration does not cover {path}")


if __name__ == "__main__":
    unittest.main()
