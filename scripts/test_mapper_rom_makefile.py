"""The mapper verification ROM recipes share no file, so `make -j` is safe (nr-q969)."""

from __future__ import annotations

import re
import shlex
import shutil
import subprocess
import unittest
from collections import Counter
from itertools import pairwise
from pathlib import Path

SUITE = Path(__file__).resolve().parents[1] / "roms/nes/automated_tests/mapper_verification"
OBJ_DIR = "bin/obj/"

Command = list[str]
Recipe = list[Command]


def _dry_run() -> str:
    return subprocess.run(
        ["make", "-n", "-B", "all"],
        cwd=SUITE,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.replace("\\\n", " ")


def _recipes(dry_run: str) -> list[Recipe]:
    """The commands of every ROM recipe, tokenised, as `make -n` would run them."""
    recipes: list[Recipe] = []
    for line in dry_run.splitlines():
        if re.match(r'echo "\s+ASM\s', line):
            recipes.append([])
        elif recipes and not line.startswith('echo "'):
            # A combined recipe chains its aspects with && on one line.
            recipes[-1].extend(shlex.split(cmd) for cmd in line.split("&&"))
    return recipes


def _writes(recipe: Recipe) -> set[str]:
    return {path for cmd in recipe for flag, path in pairwise(cmd) if flag in ("-o", ">")}


def _generated_reads(recipe: Recipe) -> set[str]:
    """Files under the object directory a recipe reads: linked objects and includes."""
    reads: set[str] = set()
    for cmd in recipe:
        for previous, word in pairwise(cmd):
            if not word.startswith(OBJ_DIR):
                continue
            if previous == "-I":
                reads.add(f"{word}/mapper_config.inc")
            elif word.endswith(".o") and previous != "-o":
                reads.add(word)
    return reads


@unittest.skipUnless(shutil.which("make"), "make is not installed")
class MapperRomMakefileTests(unittest.TestCase):
    dry_run: str
    recipes: list[Recipe]

    @classmethod
    def setUpClass(cls) -> None:
        cls.dry_run = _dry_run()
        cls.recipes = _recipes(cls.dry_run)

    def test_every_rom_recipe_is_read(self) -> None:
        summary = re.search(r"Built (\d+) combined \+ (\d+) single", self.dry_run)
        assert summary is not None
        linked = [r for r in self.recipes if any(c[:1] == ["ld65"] for c in r)]
        self.assertEqual(len(linked), int(summary[1]) + int(summary[2]))

    def test_no_two_recipes_write_the_same_file(self) -> None:
        written = Counter(path for r in self.recipes for path in _writes(r))
        self.assertEqual(sorted(p for p, n in written.items() if n > 1), [])

    def test_a_recipe_reads_only_what_it_wrote_itself(self) -> None:
        for recipe in self.recipes:
            self.assertEqual(_generated_reads(recipe) - _writes(recipe), set())


if __name__ == "__main__":
    unittest.main()
