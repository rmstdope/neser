"""The gate and CI build the mapper verification suite and compare it with ``bin/`` (nr-n6se).

The behaviour is driven through a stand-in suite whose Makefile copies its "sources", so these
tests need ``make`` but not cc65, which the python-tests job does not install.
"""

from __future__ import annotations

import io
import shutil
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from scripts import check_mapper_roms

ROOT = Path(__file__).resolve().parent.parent

MAKEFILE = """\
BIN_DIR := bin
all: $(BIN_DIR)/a.nes $(BIN_DIR)/singles/b.nes
$(BIN_DIR)/a.nes: a.s
\t@mkdir -p $(dir $@) && cp $< $@
$(BIN_DIR)/singles/b.nes: b.s
\t@mkdir -p $(dir $@) && cp $< $@
"""


@unittest.skipUnless(shutil.which("make"), "make is not installed")
class CheckMapperRomsTest(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.suite = Path(directory.name)
        (self.suite / "Makefile").write_text(MAKEFILE)
        (self.suite / "bin/singles").mkdir(parents=True)
        for name, committed in (("a", "bin/a.nes"), ("b", "bin/singles/b.nes")):
            (self.suite / f"{name}.s").write_bytes(name.encode())
            (self.suite / committed).write_bytes(name.encode())

    def run_check(self) -> tuple[int, str]:
        out = io.StringIO()
        with redirect_stdout(out):
            status = check_mapper_roms.check(self.suite, tools=("make",))
        return status, out.getvalue()

    def test_a_matching_suite_passes(self) -> None:
        status, out = self.run_check()
        self.assertEqual(status, 0, out)

    def test_a_rom_that_differs_fails(self) -> None:
        (self.suite / "bin/singles/b.nes").write_bytes(b"stale")
        status, out = self.run_check()
        self.assertEqual(status, 1)
        self.assertIn("differs from a rebuild: singles/b.nes", out)

    def test_a_built_rom_that_is_not_committed_fails(self) -> None:
        (self.suite / "bin/a.nes").unlink()
        status, out = self.run_check()
        self.assertEqual(status, 1)
        self.assertIn("built but not in bin/: a.nes", out)

    def test_a_committed_rom_that_nothing_builds_fails(self) -> None:
        (self.suite / "bin/orphan.nes").write_bytes(b"old")
        status, out = self.run_check()
        self.assertEqual(status, 1)
        self.assertIn("in bin/ but not built: orphan.nes", out)

    def test_a_source_that_does_not_build_fails(self) -> None:
        (self.suite / "a.s").unlink()
        status, out = self.run_check()
        self.assertEqual(status, 1)
        self.assertIn("did not build", out)

    def test_the_committed_rom_is_left_alone(self) -> None:
        (self.suite / "a.s").write_bytes(b"new")
        self.run_check()
        self.assertEqual((self.suite / "bin/a.nes").read_bytes(), b"a")

    def test_a_missing_tool_fails_by_name(self) -> None:
        out = io.StringIO()
        with redirect_stdout(out):
            status = check_mapper_roms.check(self.suite, tools=("no-such-assembler",))
        self.assertEqual(status, 1)
        self.assertIn("no-such-assembler not found", out.getvalue())


class CheckIsWiredInTest(unittest.TestCase):
    def test_the_full_gate_runs_it(self) -> None:
        gate = (ROOT / "scripts/gate-full.sh").read_text(encoding="utf-8")
        self.assertIn("\nstep py scripts/check_mapper_roms.py\n", gate)

    def test_ci_runs_it_with_cc65_and_publishing_waits_for_it(self) -> None:
        ci = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        job = ci.split("\n  mapper-roms:\n", 1)[1].split("\n  wasm:\n", 1)[0]
        self.assertIn("apt-get install -y cc65", job)
        self.assertIn("run: python3 scripts/check_mapper_roms.py", job)
        self.assertNotIn("\n    if:", job)
        needs = ci.split("\n  publish-web:\n", 1)[1].split("needs: [", 1)[1].split("]", 1)[0]
        self.assertIn("mapper-roms", needs.split(", "))


if __name__ == "__main__":
    unittest.main()
