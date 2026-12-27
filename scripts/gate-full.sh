#!/usr/bin/env bash
# The full local gate: what CLAUDE.md requires to pass before a pull request is opened.
#
# One definition shared by the Cerebro fleet (.cerebro/project.conf gate_full) and by people
# running it by hand. CI (.github/workflows/ci.yml) runs these commands job by job, and also the
# builds of other configurations that this gate leaves to it (nr-g9ab): doctests, wasm and
# frontend-only clippy, wasm-pack tests, the wasm-release build and the web type-check.
# scripts/test_gate_ci_coverage.py pins both lists.
#
#   ./scripts/gate-full.sh            run the whole local gate, stop at the first failure
#   ./scripts/gate-full.sh --fast     the fast subset only (fmt, host clippy, unit tests)
#
# The Python steps use the project's .venv directly rather than `source .venv/bin/activate`,
# because the activate script hardcodes the path the venv was created at. There is no fallback to
# the system python3, which lacks the pinned tools: without .venv the full gate stops before it
# starts. `./scripts/setup-venv.sh` builds it, and every prepared worktree runs that on install.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# rustup's cargo proxy exports RUSTUP_TOOLCHAIN to every process it starts, so a shell opened from
# anything launched with `cargo run` (the Cerebro fleet view, for one) inherits `stable`, which
# beats rust-toolchain.toml. Unset it so this runs on the pinned toolchain, as CI does.
unset RUSTUP_TOOLCHAIN

fast_only=0
[[ "${1:-}" == "--fast" ]] && fast_only=1

step() {
  echo
  echo "==> $*"
  "$@"
}

py() {
  .venv/bin/python "$@"
}

# Checked up front so a missing venv costs seconds, not the Rust legs that run before Python.
if [[ $fast_only -eq 0 && ! -x .venv/bin/python ]]; then
  echo "gate-full: no .venv/bin/python; run ./scripts/setup-venv.sh" >&2
  exit 1
fi

step cargo fmt --all -- --check
step cargo clippy --all-targets --all-features -- -D warnings
# Tests run under the feature set CI archives its tests with (--all-features, so the native
# frontend's tests are compiled too; scripts/test_gate_features.py pins the match).
if [[ $fast_only -eq 1 ]]; then
  # Every unit test; the ROM-driven integration_tests modules (97% of runtime) wait for the full
  # gate, whose one run of the whole suite covers these too.
  step cargo test --all-features --lib --bins -- --skip integration_tests
  echo
  echo "fast gate passed"
  exit 0
fi

# The mapper verification ROMs in bin/ are what the tests run, so rebuild them into a temporary
# directory and compare: a source that does not assemble, or a stale ROM, stops the gate (nr-n6se).
step py scripts/check_mapper_roms.py
step cargo test --all-features --lib --bins
step py -m unittest discover -s scripts -t . -p "test_*.py"
step py -m ruff check scripts
step py -m ruff format --check scripts
step py -m mypy --config-file scripts/pyproject.toml scripts
step pnpm test

echo
echo "full gate passed"
