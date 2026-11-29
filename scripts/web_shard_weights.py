"""Recompute ``PWTEST_SHARD_WEIGHTS`` for the web-integration CI job from the shards' CI logs.

Playwright 1.60 splits shards by test count, not by time, and not in plain file order either: it
groups tests by worker hash first, so a spec with launch options of its own (``test.use``) sorts
after every other. This tool therefore asks Playwright itself which tests shard 1 gets for each
candidate count, and picks the count whose summed CI durations come nearest half (nr-uwqk).

Usage, from the repository root, with the logs of both shards of one or more CI runs::

    gh run view --job <job id> --log > shard.log      # once per web-integration job
    python scripts/web_shard_weights.py shard1.log shard2.log [more logs...]

It prints the weights to put in ``.github/workflows/ci.yml`` and the time each shard is predicted
to take. Weights equal to the shard sizes place the cut exactly: Playwright floors w1 * N / sum.
"""

import glob
import os
import re
import subprocess
import sys
from collections.abc import Callable, Iterable

SPECS = "web/integration/specs/*.integration.spec.ts"

ANSI = re.compile(r"\x1b\[[0-9;]*m")
PASSED = re.compile(
    r"✓\s+\d+\s+(?P<file>web/integration/specs/\S+?):\d+:\d+(?P<title> › .*?)(?: \(retry #\d+\))?"
    r" \((?P<value>[\d.]+)(?P<unit>ms|s|m)\)\s*$"
)
LISTED = re.compile(r"^\s+(?P<file>web/integration/specs/\S+?):\d+:\d+(?P<title> › .*\S)\s*$")
UNIT_SECONDS = {"ms": 0.001, "s": 1.0, "m": 60.0}


def parse_durations(logs: Iterable[Iterable[str]]) -> dict[str, float]:
    """Each passing test's duration in seconds, keyed by its id, averaged over every log.

    An id is the spec file and the title path, without the line and column, so a measurement
    survives an edit that moves a test; Playwright refuses two tests of one title in one file.
    """

    seen: dict[str, list[float]] = {}
    for log in logs:
        for line in log:
            match = PASSED.search(ANSI.sub("", line))
            if match:
                seconds = float(match["value"]) * UNIT_SECONDS[match["unit"]]
                seen.setdefault(match["file"] + match["title"], []).append(seconds)
    return {test: sum(times) / len(times) for test, times in seen.items()}


def list_ids(output: str) -> list[str]:
    """The test ids, as ``parse_durations`` keys them, in the output of ``playwright test --list``."""

    return [match["file"] + match["title"] for match in map(LISTED.match, output.splitlines()) if match]


def best_cut(total_tests: int, shard_one: Callable[[int], float]) -> int:
    """The shard-1 test count, 1..total_tests-1, whose shard-1 time is nearest half the total.

    ``shard_one(k)`` is the time shard 1 takes when it is given k tests; it never decreases in k.
    """

    half = shard_one(total_tests) / 2
    low, high = 1, total_tests - 1
    while low < high:  # the smallest k whose shard 1 reaches half
        middle = (low + high) // 2
        if shard_one(middle) >= half:
            high = middle
        else:
            low = middle + 1
    if low > 1 and half - shard_one(low - 1) <= shard_one(low) - half:
        return low - 1
    return low


def format_weights(shard_one_tests: int, total_tests: int) -> str:
    return f"{shard_one_tests}:{total_tests - shard_one_tests}"


def playwright_list(env: dict[str, str] | None = None, shard: bool = False) -> list[str]:
    command = ["pnpm", "exec", "playwright", "test", *sorted_specs(), "--list"]
    if shard:
        command.append("--shard=1/2")
    result = subprocess.run(command, capture_output=True, text=True, check=True, env=env)
    return list_ids(result.stdout)


def sorted_specs() -> list[str]:
    return sorted(glob.glob(SPECS))


def main(paths: list[str]) -> int:
    if not paths:
        print(__doc__, file=sys.stderr)
        return 2
    logs = []
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as log:
            logs.append(log.readlines())
    durations = parse_durations(logs)
    if not durations:
        print("no passing tests found in the logs", file=sys.stderr)
        return 1
    every = playwright_list()
    mean = sum(durations.values()) / len(durations)
    unmeasured = [test for test in every if test not in durations]
    seconds = {test: durations.get(test, mean) for test in every}

    cache: dict[int, float] = {}

    def shard_one(k: int) -> float:
        if k not in cache:
            env = {**os.environ, "PWTEST_SHARD_WEIGHTS": format_weights(k, len(every))}
            cache[k] = sum(seconds[test] for test in playwright_list(env, shard=True))
        return cache[k]

    cut = best_cut(len(every), shard_one)
    total = sum(seconds.values())
    print(f'PWTEST_SHARD_WEIGHTS: "{format_weights(cut, len(every))}"')
    first = shard_one(cut)
    print(f"shard 1: {cut} tests, {first:.0f} s; shard 2: {len(every) - cut} tests, {total - first:.0f} s")
    for test in unmeasured:
        print(f"not in the logs, counted at the mean of {mean:.1f} s: {test}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
