"""architecture.md's tables name files that exist and the binaries Cargo builds.

Root CLAUDE.md requires architecture.md to follow every move of a module, directory or
binary, and nothing checked it: rows went on naming `src/autorun/`, `src/bin/joysticks.rs`
and `roms/automated_tests/` long after those moved or were deleted, and later beads edited
the same tables beside the dead rows (nr-0dbb). These tests make the next move fail the gate.
"""

import re
import subprocess
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).parents[1]
ARCHITECTURE_MD = ROOT / "architecture.md"
CARGO_TOML = ROOT / "Cargo.toml"
BIN_DIR = ROOT / "src/bin"

# A token holding one of these is a pattern or a placeholder (`src/snes/gsu/*_tests.rs`,
# `docs/releases/<tag>.md`), not a path that can exist.
PLACEHOLDER_CHARS = set("*<>{}")


def table_paths(text: str, top_level: set[str]) -> list[tuple[int, str]]:
    """Every backticked repo path on a table row, with its 1-based line number.

    A token is a repo path when its first component is an entry at the top of the repository,
    so `src/nes/` and `build.rs` count while `Cpu`, `--fast` or `roms.json` do not.
    """
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        if not line.lstrip().startswith("|"):
            continue
        for token in re.findall(r"`([^`\n]+)`", line):
            if PLACEHOLDER_CHARS & set(token) or " " in token:
                continue
            if token.split("/")[0] in top_level:
                found.append((number, token))
    return found


def cargo_binaries(cargo_toml: str, bin_files: list[str]) -> dict[str, tuple[str, str]]:
    """Name -> (source path, first required feature, or "") for every binary Cargo builds.

    That is each `[[bin]]` entry plus each `src/bin/<name>.rs` Cargo discovers by itself.
    """
    manifest = tomllib.loads(cargo_toml)
    binaries = {}
    for entry in manifest.get("bin", []):
        features = entry.get("required-features", [])
        binaries[entry["name"]] = (entry["path"], features[0] if features else "")
    if manifest.get("package", {}).get("autobins", True):
        declared_paths = {path for path, _ in binaries.values()}
        for file in bin_files:
            if file not in declared_paths:
                binaries[Path(file).stem] = (file, "")
    return binaries


def binaries_table(text: str) -> dict[str, tuple[str, str]]:
    """Name -> (source, feature) from the Rust Binaries table, each the cell's first token."""
    heading = "### Rust Binaries"
    if heading not in text:
        raise ValueError(f"architecture.md has no {heading!r} heading; update this test with it")
    section = text.split(heading, 1)[1].split("\n#", 1)[0]
    rows = {}
    for line in section.splitlines():
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) < 3 or not cells[0].startswith("`"):
            continue
        name, source, feature = (_first_token(cell) for cell in cells[:3])
        rows[name] = (source, feature)
    return rows


def _first_token(cell: str) -> str:
    match = re.search(r"`([^`]+)`", cell)
    return match.group(1) if match else ""


def _is_ignored(path: str) -> bool:
    """True when git ignores the path: a generated or local location the row describes.

    The escape is as broad as the ignore rules: a made-up path under `target/` or `roms/games/`
    also passes, since nothing on a fresh checkout can say what such a location will hold.
    """
    result = subprocess.run(
        ["git", "check-ignore", "--quiet", "--no-index", path],
        cwd=ROOT,
        check=False,
    )
    return result.returncode == 0


class TablePathsParserTests(unittest.TestCase):
    """What counts as a path on a table row."""

    def test_takes_repo_paths_from_table_rows_only(self) -> None:
        text = "\n".join(
            [
                "Prose names `src/gone.rs`, which is not a table.",
                "| `src/nes/` | The `Cpu` uses `build.rs` and `roms.json`. |",
            ]
        )
        self.assertEqual(
            table_paths(text, {"src", "build.rs"}),
            [(2, "src/nes/"), (2, "build.rs")],
        )

    def test_skips_patterns_and_placeholders(self) -> None:
        text = "| `src/snes/gsu/*_tests.rs` | `docs/releases/<tag>.md` `src/{nes,gb}/**` |"
        self.assertEqual(table_paths(text, {"src", "docs"}), [])


class CargoBinariesParserTests(unittest.TestCase):
    """Which binaries Cargo builds."""

    def test_reads_bin_entries_and_discovered_files(self) -> None:
        manifest = "\n".join(
            [
                "[package]",
                'name = "x"',
                "[[bin]]",
                'name = "main"',
                'path = "src/main.rs"',
                'required-features = ["frontend"]',
                "[[bin]]",
                'name = "bench"',
                'path = "src/bin/bench.rs"',
            ]
        )
        self.assertEqual(
            cargo_binaries(manifest, ["src/bin/bench.rs", "src/bin/tool.rs"]),
            {
                "main": ("src/main.rs", "frontend"),
                "bench": ("src/bin/bench.rs", ""),
                "tool": ("src/bin/tool.rs", ""),
            },
        )

    def test_autobins_false_discovers_nothing(self) -> None:
        manifest = '[package]\nname = "x"\nautobins = false\n'
        self.assertEqual(cargo_binaries(manifest, ["src/bin/tool.rs"]), {})


class ArchitectureTablesTests(unittest.TestCase):
    """architecture.md as it is on this branch."""

    def setUp(self) -> None:
        self.text = ARCHITECTURE_MD.read_text(encoding="utf-8")

    def test_table_paths_exist(self) -> None:
        """Each path a table row names exists, or is a git-ignored location."""
        top_level = {entry.name for entry in ROOT.iterdir()}
        missing = [
            f"architecture.md:{number}: {path}"
            for number, path in table_paths(self.text, top_level)
            if not (ROOT / path).exists() and not _is_ignored(path)
        ]
        self.assertEqual(missing, [], "rows name paths that do not exist")

    def test_binaries_table_matches_cargo(self) -> None:
        """The Rust Binaries table names exactly the binaries Cargo builds, as Cargo declares them."""
        bin_files = sorted(f"src/bin/{file.name}" for file in BIN_DIR.glob("*.rs"))
        expected = cargo_binaries(CARGO_TOML.read_text(encoding="utf-8"), bin_files)
        self.assertEqual(binaries_table(self.text), expected)


if __name__ == "__main__":
    unittest.main()
