"""Unit tests for scripts/reference_capture/sweep_old_new.py (nr-kqnc).

The sweep owns no NESER flags: it must take them from compare_mesen2. The cases run it against
fake ``neser`` executables that write a PNG chosen by their own name, so no emulator is needed.
"""

import contextlib
import io
import stat
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from scripts.reference_capture import sweep_old_new
from scripts.reference_capture.compare_mesen2 import NESER_FLAGS
from scripts.reference_capture.sweep_old_new import find_roms, main


def fake_neser(path: Path, colour: int, log: Path | None = None, odd_frame: int | None = None) -> Path:
    """An executable that records its argv and writes a 2x2 PNG of one grey level to --output."""
    script = f"""#!{__import__("sys").executable}
import sys, zlib, struct
args = sys.argv[1:]
{f"open({str(log)!r}, 'a').write(' '.join(args) + chr(10))" if log else ""}
out = args[args.index('--output') + 1]
frames = int(args[args.index('--frames') + 1])
grey = {colour} + (100 if frames == {odd_frame} else 0)
raw = b''.join(b'\\x00' + bytes([grey]) * 6 for _ in range(2))
def chunk(t, d):
    c = struct.pack('>I', len(d)) + t + d
    return c + struct.pack('>I', zlib.crc32(t + d))
png = b'\\x89PNG\\r\\n\\x1a\\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 2, 2, 8, 2, 0, 0, 0))
png += chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')
open(out, 'wb').write(png)
print('Loaded rom with CRC32')
"""
    path.write_text(script)
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return path


class SweepTest(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.roms = self.dir / "roms"
        (self.roms / "sub").mkdir(parents=True)
        (self.roms / "b.nes").write_bytes(b"x")
        (self.roms / "sub" / "a.sfc").write_bytes(b"x")
        (self.roms / "notes.txt").write_bytes(b"x")

    def run_main(self, *argv: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = main([*argv])
        return code, out.getvalue()

    def test_find_roms_is_recursive_sorted_and_only_roms(self) -> None:
        self.assertEqual([p.name for p in find_roms(self.roms)], ["b.nes", "a.sfc"])

    def test_unchanged_library_exits_zero(self) -> None:
        old = fake_neser(self.dir / "old", 10)
        new = fake_neser(self.dir / "new", 10)
        code, out = self.run_main("--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1", "2")
        self.assertEqual(code, 0)
        self.assertIn("0 of 2 ROMs changed", out)

    def test_changed_roms_are_listed_and_only_they_reach_compare(self) -> None:
        old = fake_neser(self.dir / "old", 10)
        new = fake_neser(self.dir / "new", 200)
        with mock.patch.object(sweep_old_new, "compare", return_value=0) as compare:
            code, out = self.run_main(
                "--old",
                str(old),
                "--new",
                str(new),
                "--roms",
                str(self.roms),
                "--frames",
                "3",
                "--out-dir",
                str(self.dir / "o"),
            )
        self.assertEqual(code, 1)
        self.assertIn("changed: b.nes frames 3", out)
        # b.nes under both NMI rules, a.sfc once.
        called = [(c.args[0].name, c.args[3].neser_arg, c.args[3].neser_bin) for c in compare.call_args_list]
        self.assertEqual(
            called,
            [
                ("b.nes", [], new),
                ("b.nes", ["--nes-debug-nmi-rule=mesen2"], new),
                ("a.sfc", [], new),
            ],
        )

    def test_only_the_differing_frames_are_reported(self) -> None:
        old = fake_neser(self.dir / "old", 10)
        new = fake_neser(self.dir / "new", 10, odd_frame=2)
        code, out = self.run_main(
            "--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1", "2", "3", "--no-mesen2"
        )
        self.assertEqual(code, 1)
        self.assertIn("changed: b.nes frames 2\n", out)

    def test_same_named_roms_get_distinct_names_and_output_directories(self) -> None:
        (self.roms / "x").mkdir()
        (self.roms / "y").mkdir()
        (self.roms / "x" / "same.nes").write_bytes(b"x")
        (self.roms / "y" / "same.nes").write_bytes(b"x")
        old = fake_neser(self.dir / "old", 10)
        new = fake_neser(self.dir / "new", 200)
        with mock.patch.object(sweep_old_new, "compare", return_value=0) as compare:
            _, out = self.run_main(
                "--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1",
                "--out-dir", str(self.dir / "o"),
            )  # fmt: skip
        self.assertIn("changed: x/same.nes frames 1", out)
        self.assertIn("changed: y/same.nes frames 1", out)
        out_dirs = {c.args[2] for c in compare.call_args_list}
        self.assertEqual(len(out_dirs), len(compare.call_args_list))

    def test_no_mesen2_stops_after_the_list(self) -> None:
        old = fake_neser(self.dir / "old", 10)
        new = fake_neser(self.dir / "new", 200)
        with mock.patch.object(sweep_old_new, "compare") as compare:
            code, _ = self.run_main(
                "--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1", "--no-mesen2"
            )
        self.assertEqual(code, 1)
        compare.assert_not_called()

    def test_neser_flags_come_from_compare_mesen2(self) -> None:
        log = self.dir / "argv.log"
        old = fake_neser(self.dir / "old", 10, log)
        new = fake_neser(self.dir / "new", 10, log)
        self.run_main("--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1")
        lines = log.read_text().splitlines()
        nes_lines = [line for line in lines if line.endswith(".nes")]
        self.assertTrue(nes_lines)
        for line in nes_lines:
            self.assertIn(" ".join(NESER_FLAGS["nes"]), line)
            self.assertIn("--headless", line)

    def test_failed_capture_exits_two(self) -> None:
        old = self.dir / "missing"
        new = fake_neser(self.dir / "new", 10)
        code, out = self.run_main("--old", str(old), "--new", str(new), "--roms", str(self.roms), "--frames", "1")
        self.assertEqual(code, 2)
        self.assertIn("capture failed", out)


if __name__ == "__main__":
    unittest.main()
