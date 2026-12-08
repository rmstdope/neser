"""Tests for the profile-guided release build (nr-qwhh.30)."""

import json
import unittest
from pathlib import Path

from scripts import build_pgo

ROOT = Path(__file__).parents[1]


class BuildPgoTest(unittest.TestCase):
    def test_every_training_rom_is_in_the_repository(self) -> None:
        missing = [rom for rom, _ in build_pgo.TRAINING if not (ROOT / rom).is_file()]
        self.assertEqual(missing, [])

    def test_training_runs_every_system(self) -> None:
        # A function the training never runs is optimised as cold, so a core left out gets slower.
        suffixes = {Path(rom).suffix.lower() for rom, _ in build_pgo.TRAINING}
        for suffix in (".nes", ".gb", ".gbc", ".gba", ".sfc", ".n64"):
            self.assertIn(suffix, suffixes)

    def test_the_game_jam_trains_only_when_it_has_been_fetched(self) -> None:
        absent = build_pgo.training_arguments(ROOT, exists=lambda _: False)
        present = build_pgo.training_arguments(ROOT, exists=lambda _: True)
        self.assertNotIn(str(ROOT / build_pgo.HOMEBREW), absent)
        self.assertEqual(present[-2:], [str(build_pgo.HOMEBREW_FRAMES), str(ROOT / build_pgo.HOMEBREW)])

    def test_the_build_adds_its_flag_to_the_target_rather_than_replacing_the_flags(self) -> None:
        command = build_pgo.cargo_command("aarch64-apple-darwin", ["neser"], "-Cprofile-use=/a b/p", Path("t"))
        config = command[command.index("--config") + 1]
        key, value = config.split("=", 1)
        self.assertEqual(key, "target.aarch64-apple-darwin.rustflags")
        self.assertEqual(json.loads(value), ["-Cprofile-use=/a b/p"])
        self.assertEqual(command[command.index("--target") + 1], "aarch64-apple-darwin")
        self.assertEqual(command[command.index("--bin") + 1], "neser")

    def test_the_host_triple_is_read_from_rustc(self) -> None:
        self.assertEqual(
            build_pgo.host_triple("rustc 1.98.1\nhost: x86_64-unknown-linux-gnu\nrelease: 1\n"),
            "x86_64-unknown-linux-gnu",
        )

    def test_llvm_profdata_is_named_as_the_platform_names_executables(self) -> None:
        tool = build_pgo.profdata_path("/sysroot", "x86_64-pc-windows-msvc")
        self.assertEqual(tool.name, "llvm-profdata.exe")
        self.assertEqual(build_pgo.profdata_path("/sysroot", "aarch64-apple-darwin").name, "llvm-profdata")

    def test_the_release_workflow_builds_with_the_profile(self) -> None:
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertIn("python scripts/build_pgo.py --target ${{ matrix.target }} --bin neser", workflow)
        self.assertIn("rustup component add llvm-tools", workflow)


if __name__ == "__main__":
    unittest.main()
