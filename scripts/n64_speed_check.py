"""The automatic speed check (nr-99pa.1): did 64Beats get slower than the last measurement on main?

CI measures 64Beats natively on every pull request (`n64_bench --native-only --json`), twice with the
change and twice with main's code on the same runner (nr-5srn), and runs this with those records and
whether the pull request already has the check's comment. Each side's best figures are compared: a
runner only ever slows a run down, so the fastest one is the least disturbed.
It prints one JSON object: what to do with the comment (`none`, `create` or `edit`), the comment's
text, and the check's details (the job summary). The words are docs/ui/nr-99pa.1-check.html's.
It never fails the change: every state, including a missing record, exits 0.

    python scripts/n64_speed_check.py --change change.json... [--main main.json...] [--has-comment]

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


def best(records: list[Figures | None]) -> Figures | None:
    """The highest of each figure among the records that hold figures, or None if none does."""
    measured = [record for record in records if record is not None]
    if not measured:
        return None
    return {key: max(record[key] for record in measured) for key in ("percent", "slowest")}


def _read(paths: list[str] | None) -> Figures | None:
    records = []
    for path in paths or []:
        try:
            records.append(figures(Path(path).read_text(encoding="utf-8")))
        except OSError:
            records.append(None)
    return best(records)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--change", action="append", help="a record of this change (repeatable)")
    parser.add_argument("--main", action="append", help="a record of main's code (repeatable)")
    parser.add_argument("--has-comment", action="store_true", help="the check already commented")
    args = parser.parse_args(argv)
    verdict = decide(_read(args.change), _read(args.main), args.has_comment)
    print(json.dumps(asdict(verdict), ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
