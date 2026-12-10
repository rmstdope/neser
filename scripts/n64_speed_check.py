"""The automatic speed check (nr-99pa.1): did 64Beats get slower than the last measurement on main?

CI measures 64Beats natively on every pull request (`n64_bench --native-only --json`) and runs this
with that record, main's last record and whether the pull request already has the check's comment.
It prints one JSON object: what to do with the comment (`none`, `create` or `edit`), the comment's
text, and the check's details (the job summary). The words are docs/ui/nr-99pa.1-check.html's.
It never fails the change: every state, including a missing record, exits 0.

    python scripts/n64_speed_check.py --change change.json [--main main.json] [--has-comment]

Standard library only.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

SCENE = "64Beats"
MARKER = "<!-- n64-speed -->"
# Slower means either figure fell by more than this share of its value on main.
THRESHOLD = 0.05

Figures = dict[str, float]


@dataclass
class Verdict:
    action: str
    comment: str | None
    summary: str


def pct(value: float) -> str:
    """A whole percentage, rounded half away from zero, as `n64_bench` prints it."""
    return f"{math.floor(value + 0.5)}%"


def figures(text: str) -> Figures | None:
    """64Beats' figures from an `n64_bench --json` record, or None if it was not measured."""
    try:
        record = json.loads(text)
    except ValueError:
        return None
    scene = record.get(SCENE) if isinstance(record, dict) else None
    if not isinstance(scene, dict):
        return None
    try:
        return {"percent": float(scene["percent"]), "slowest": float(scene["slowest"])}
    except (KeyError, TypeError, ValueError):
        return None


def _change_line(main: Figures, change: Figures) -> str:
    return (
        f"{pct(main['percent'])} → {pct(change['percent'])} of real time natively "
        f"(slowest second {pct(main['slowest'])} → {pct(change['slowest'])})."
    )


def decide(change: Figures | None, main: Figures | None, has_comment: bool) -> Verdict:
    if change is None:
        return Verdict("none", None, f"{SCENE}: not run — the scene did not run.\n")
    if main is None:
        why = "there is no earlier measurement on main yet"
        return Verdict("none", None, f"{SCENE}: not run — {why}.\n")
    figures_lines = (
        f"{SCENE}: {pct(change['percent'])} of real time natively "
        f"(slowest second {pct(change['slowest'])}).\n\n"
        f"Last on main: {pct(main['percent'])} (slowest second {pct(main['slowest'])}).\n"
    )
    slower = any(change[key] < main[key] * (1 - THRESHOLD) for key in ("percent", "slowest"))
    if slower:
        warning = (
            f"⚠ {SCENE} got slower: {_change_line(main, change)}\n\n"
            "Measured on this change against the last one on main.\n"
        )
        action = "edit" if has_comment else "create"
        return Verdict(action, f"{MARKER}\n{warning}", f"{warning}\n{figures_lines}")
    if has_comment:
        comment = f"{MARKER}\n{SCENE} is no longer slower: {_change_line(main, change)}\n"
        return Verdict("edit", comment, figures_lines)
    return Verdict("none", None, figures_lines)


def _read(path: str | None) -> Figures | None:
    if path is None:
        return None
    try:
        return figures(Path(path).read_text(encoding="utf-8"))
    except OSError:
        return None


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--change", help="this change's n64_bench --json record")
    parser.add_argument("--main", help="the last record measured on main")
    parser.add_argument("--has-comment", action="store_true", help="the check already commented")
    args = parser.parse_args(argv)
    verdict = decide(_read(args.change), _read(args.main), args.has_comment)
    print(json.dumps(asdict(verdict), ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
