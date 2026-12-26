"""Holds the scraper's platform registry to the emulator's ``Platform`` enum."""

import re
import unittest
from pathlib import Path

from scripts.metadata_scraper.main import PLATFORMS

_ROOT = Path(__file__).resolve().parents[2]
_RUST_FILE = "src/platform/rom_extensions.rs"


def _block(source: str, opening: str) -> str:
    """The text between ``opening`` and the brace that closes it."""
    start = source.index(opening) + len(opening)
    depth = 1
    for position in range(start, len(source)):
        depth += {"{": 1, "}": -1}.get(source[position], 0)
        if depth == 0:
            return source[start:position]
    raise ValueError(f"unclosed block: {opening}")


class TestPlatformRegistry(unittest.TestCase):
    def setUp(self) -> None:
        source = (_ROOT / _RUST_FILE).read_text(encoding="utf-8")
        self.variants = re.findall(r"^\s*(\w+),", _block(source, "pub enum Platform {"), re.MULTILINE)
        arms = re.findall(r"Platform::(\w+) => (\d+),", _block(source, "fn thegamesdb_id(self) -> i64 {"))
        self.rust_ids = {variant.lower(): int(game_db_id) for variant, game_db_id in arms}

    def test_every_platform_variant_has_a_parsed_id(self) -> None:
        self.assertTrue(self.variants)
        self.assertEqual(sorted(self.rust_ids), sorted(variant.lower() for variant in self.variants))

    def test_scraper_has_the_same_platforms_and_ids_as_the_emulator(self) -> None:
        scraper_ids = {slug: info["id"] for slug, info in PLATFORMS.items()}
        self.assertEqual(scraper_ids, self.rust_ids)

    def test_ci_runs_the_python_tests_when_the_rust_enum_changes(self) -> None:
        workflow = (_ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        python_filter = workflow.split("\n            python:\n")[1].split("\n            shader_assets:\n")[0]
        self.assertIn(f"- '{_RUST_FILE}'", python_filter)
