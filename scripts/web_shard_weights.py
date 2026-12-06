"""Recompute ``PWTEST_SHARD_WEIGHTS`` for the web-integration CI job from the shards' CI logs.

Playwright 1.60 splits shards by test count, not by time, and not in plain file order either: it
groups tests by worker hash first, so a spec with launch options of its own (``test.use``) sorts
after every other. This tool therefore asks Playwright itself which tests shard 1 gets for each
candidate count, and picks the counts whose summed CI durations come nearest each 1/N of the total (nr-uwqk, nr-mlko).

Usage, from the repository root, with the logs of every shard of one or more CI runs::

    gh run view --job <job id> --log > shard.log      # once per web-integration job
    python scripts/web_shard_weights.py [--shards N] shard1.log shard2.log ... (N is 5 by default)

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
DEFAULT_SHARDS = 5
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


def best_cuts(total_tests: int, prefix_time: Callable[[int], float], shards: int) -> list[int]:
    """The shard sizes' running totals, ``shards - 1`` of them: the counts whose prefix time is nearest j/shards.

    ``prefix_time(k)`` is the time the first k tests take (a serial group is pulled in whole, so it
    can jump); it never decreases in k. The cuts are strictly increasing, so the weights are all
    positive; a serial group that crosses a cut can still leave a shard empty, which ``main`` prints.
    """

    total = prefix_time(total_tests)
    cuts: list[int] = []
    previous = 0
    for j in range(1, shards):
        goal = total * j / shards
        low = previous + 1
        high = total_tests - (shards - j)
        while low < high:  # the smallest k whose prefix reaches the goal
            middle = (low + high) // 2
            if prefix_time(middle) >= goal:
                high = middle
            else:
                low = middle + 1
        if low > previous + 1 and goal - prefix_time(low - 1) <= prefix_time(low) - goal:
            low -= 1
        cuts.append(low)
        previous = low
    return cuts


def format_weights(sizes: list[int]) -> str:
    return ":".join(str(size) for size in sizes)


def playwright_list(env: dict[str, str] | None = None, shard: str | None = None) -> list[str]:
    """Playwright's test ids, or those of one shard (``"1/4"``) under the weights in ``env``."""

    command = ["pnpm", "exec", "playwright", "test", *sorted_specs(), "--list"]
    if shard:
        command.append(f"--shard={shard}")
    result = subprocess.run(command, capture_output=True, text=True, check=True, env=env)
    return list_ids(result.stdout)


def sorted_specs() -> list[str]:
    return sorted(glob.glob(SPECS))


def main(args: list[str]) -> int:
    shards = DEFAULT_SHARDS
    if args[:1] == ["--shards"] and len(args) > 1 and args[1].isdigit():
        shards, args = int(args[1]), args[2:]
    paths = args
    if not paths or shards < 2:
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

    def prefix_time(k: int) -> float:
        if k not in cache:
            env = {**os.environ, "PWTEST_SHARD_WEIGHTS": format_weights([k, len(every) - k])}
            cache[k] = sum(seconds[test] for test in playwright_list(env, shard="1/2"))
        return cache[k]

    cuts = best_cuts(len(every), prefix_time, shards)
    sizes = [high - low for low, high in zip([0, *cuts], [*cuts, len(every)], strict=True)]
    weights = format_weights(sizes)
    print(f'PWTEST_SHARD_WEIGHTS: "{weights}"')
    env = {**os.environ, "PWTEST_SHARD_WEIGHTS": weights}
    for index in range(1, shards + 1):  # what Playwright really gives each shard under these weights
        tests = playwright_list(env, shard=f"{index}/{shards}")
        print(f"shard {index}/{shards}: {len(tests)} tests, {sum(seconds[test] for test in tests):.0f} s")
    for test in unmeasured:
        print(f"not in the logs, counted at the mean of {mean:.1f} s: {test}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
