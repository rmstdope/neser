#!/usr/bin/env python3
"""Build the mapper verification suite from its sources and compare it with ``bin/`` (nr-n6se).

The gate and CI run the committed ROMs, so without this a source that no longer assembles, or a
ROM nobody rebuilt, stays green. The build goes to a temporary directory; ``bin/`` is only read.
Needs ``make`` and cc65 (``ca65``, ``ld65``).
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from pathlib import Path

SUITE = Path(__file__).resolve().parents[1] / "roms/nes/automated_tests/mapper_verification"
TOOLS = ("make", "ca65", "ld65")


def _roms(root: Path) -> set[str]:
    return {path.relative_to(root).as_posix() for path in root.rglob("*.nes")}


def compare(committed: Path, built: Path) -> list[str]:
    """One line for every ROM that differs, or exists on one side only."""
    have, made = _roms(committed), _roms(built)
    problems = [f"built but not in bin/: {name}" for name in sorted(made - have)]
    problems += [f"in bin/ but not built: {name}" for name in sorted(have - made)]
    problems += [
        f"differs from a rebuild: {name}"
        for name in sorted(have & made)
        if (committed / name).read_bytes() != (built / name).read_bytes()
    ]
    return problems


def check(suite: Path = SUITE, tools: Sequence[str] = TOOLS) -> int:
    """Return 0 when a fresh build of ``suite`` equals its ``bin/``, else 1."""
    for tool in tools:
        if shutil.which(tool) is None:
            print(f"check_mapper_roms: {tool} not found (cc65: https://cc65.github.io/)")
            return 1

    with tempfile.TemporaryDirectory() as built:
        # -k so that every source that does not assemble is named, not only the first.
        make = subprocess.run(
            ["make", "-C", str(suite), "-k", f"-j{os.cpu_count() or 1}", f"BIN_DIR={built}"],
            capture_output=True,
            text=True,
        )
        if make.returncode != 0:
            print(make.stderr, end="")
            print("check_mapper_roms: the suite did not build")
            return 1
        problems = compare(suite / "bin", Path(built))

    for problem in problems:
        print(problem)
    if problems:
        print(
            f"check_mapper_roms: {len(problems)} ROM(s) do not match. Rebuild them with "
            f"`make -B -C {os.path.relpath(suite)}`, run nes::integration_tests::mapper_tests and "
            "commit bin/. A ROM that is in bin/ but not built needs deleting, or its Makefile target "
            "back. If only CI says so, its cc65 assembles differently from yours."
        )
        return 1
    print("check_mapper_roms: bin/ matches a build of the sources")
    return 0


if __name__ == "__main__":
    sys.exit(check())
