"""Unit tests for scripts/reference_capture/compare_mesen2.py (nr-ocx).

The command owns the Mesen2 comparison recipe, so these tests pin the confounds earlier
comparisons paid for: battery saves leaking between Mesen2 runs of one ROM name (nr-nuf,
nr-7v3), Mesen2's game database silently overriding the header (nr-nwy, nr-sjt), controller
ports taken from Mesen2's local settings (nr-0an) and the region NESER picked going unrecorded
(nr-f6o). The end-to-end cases run the command against fake ``Mesen`` and ``neser``
executables, so no emulator is needed.
"""

import contextlib
import io
import os
import stat
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest import mock

from scripts.reference_capture.compare_mesen2 import (
    COMMON_MESEN2_FLAGS,
    NES_MESEN2_FLAGS,
    SNES_MESEN2_FLAGS,
    build_input_commit_time,
    fresh_copy,
    main,
    merge_flags,
    mesen2_cartridge_lines,
    mesen2_flags,
    mesen2_timeout,
    mesen2_timeout_for,
    mesen2_wall_clock_limit,
    neser_cartridge_lines,
    remove_mesen2_leftovers,
    stale_binary_warning,
    system_for,
    testrunner_pattern,
)

# Real Mesen2 2.1.1 --testRunner --enableStdout output, captured 2026-10-04.
MESEN2_NES_STDOUT = """------------------------------------------------------
Loading rom: demo_ntsc.nes
File CRC32: 0xA2347476
------------------------------------------------------
[DB] Initialized - 10655 games in DB
PRG CRC32: 0xD76717F5
PRG+CHR CRC32: 0x5CE951EA
[iNes] Mapper: 0 Sub: 0
[iNes] PRG ROM: 32 KB
[iNes] CHR ROM: 8 KB
[iNes] Mirroring: Horizontal
[iNes] Battery: No
[DB] Game not found in database
[CPU] Uninitialized memory read: $0300
SAVED /tmp/out.png
"""

MESEN2_SNES_STDOUT = """-----------------------------
File: window-precalculated-single.sfc
Game: PRECALCULATED WINDOW
Type: LoROM
FastROM
Map Mode: $30
Rom Type: $00
File size: 128 KB
ROM size: 128 KB
-----------------------------
SAVED /tmp/out.png
"""

# Real NESER --headless output, captured 2026-10-04.
NESER_NES_OUTPUT = """Loaded rom with CRC32: 5CE951EA, mapper=0, submapper=0, PRG-ROM=32KB, CHR-ROM=8KB
Hardware: NES (NTSC) | Port 1: Joypad | Port 2: Joypad
Saved screenshot to out.png
"""


class TestMesen2Flags(unittest.TestCase):
    def test_nes_flags_pin_ports_and_zero_ram(self) -> None:
        for flag in (
            "--nes.DisableFrameSkipping=true",
            "--nes.RamPowerOnState=AllZeros",
            "--nes.port1.type=NesController",
            "--nes.port2.type=NesController",
        ):
            self.assertIn(flag, NES_MESEN2_FLAGS)

    def test_snes_flags_pin_standard_pads(self) -> None:
        for flag in (
            "--snes.disableFrameSkipping=true",
            "--snes.RamPowerOnState=AllZeros",
            "--snes.port1.type=SnesController",
            "--snes.port2.type=SnesController",
        ):
            self.assertIn(flag, SNES_MESEN2_FLAGS)

    def test_flags_follow_the_system(self) -> None:
        self.assertEqual(mesen2_flags("nes", no_game_database=False), NES_MESEN2_FLAGS)
        self.assertEqual(mesen2_flags("snes", no_game_database=False), SNES_MESEN2_FLAGS)

    def test_no_game_database_only_for_nes(self) -> None:
        self.assertIn("--nes.DisableGameDatabase=true", mesen2_flags("nes", no_game_database=True))
        self.assertNotIn("--nes.DisableGameDatabase=true", mesen2_flags("nes", no_game_database=False))
        self.assertEqual(mesen2_flags("snes", no_game_database=True), SNES_MESEN2_FLAGS)

    def test_an_extra_flag_replaces_the_pinned_flag_with_its_key(self) -> None:
        merged = merge_flags(SNES_MESEN2_FLAGS, ["--snes.port2.type=SnesMouse", "--snes.Overclock=1"])
        self.assertIn("--snes.port2.type=SnesMouse", merged)
        self.assertNotIn("--snes.port2.type=SnesController", merged)
        self.assertIn("--snes.port1.type=SnesController", merged)
        self.assertIn("--snes.Overclock=1", merged)

    def test_extra_flag_keys_match_regardless_of_case(self) -> None:
        merged = merge_flags(SNES_MESEN2_FLAGS, ["--snes.Port2.Type=SnesMouse"])
        self.assertNotIn("--snes.port2.type=SnesController", merged)

    def test_concurrent_testrunner_is_matched_by_basename(self) -> None:
        # Another session may start Mesen2 through PATH or a symlink (nr-ocx review).
        self.assertEqual(testrunner_pattern(Path("/Applications/Mesen.app/Contents/MacOS/Mesen")), "Mesen --testRunner")

    def test_system_for_extension(self) -> None:
        self.assertEqual(system_for(Path("a/game.nes")), "nes")
        self.assertEqual(system_for(Path("a/GAME.NES")), "nes")
        self.assertEqual(system_for(Path("a/game.sfc")), "snes")
        self.assertEqual(system_for(Path("a/game.smc")), "snes")
        with self.assertRaises(ValueError):
            system_for(Path("a/game.gb"))


class TestMesen2Timeout(unittest.TestCase):
    # Under a load average of ~90, --timeout=30 lost late frames; 115 was enough (nr-fbpv).
    def test_default_timeout_survives_a_loaded_machine(self) -> None:
        self.assertGreaterEqual(mesen2_timeout_for([120]), 115)

    def test_timeout_grows_with_the_last_frame(self) -> None:
        self.assertGreater(mesen2_timeout_for([300, 3600]), mesen2_timeout_for([300, 600]))
        self.assertEqual(mesen2_timeout_for([3600, 300]), mesen2_timeout_for([300, 3600]))

    def test_a_twelve_checkpoint_run_to_3600_gets_more_than_300_s(self) -> None:
        # nr-5ex: 3600 frames needed --timeout=110 under load; nr-9pn saw load 230.
        self.assertGreater(mesen2_timeout_for(list(range(300, 3601, 300))), 300)

    def test_a_timeout_passed_by_hand_is_read(self) -> None:
        self.assertEqual(mesen2_timeout(merge_flags(COMMON_MESEN2_FLAGS, ["--timeout=900"])), 900)

    def test_python_waits_longer_than_mesen2(self) -> None:
        for extra in ([], ["--timeout=900"]):
            with self.subTest(extra=extra):
                flags = merge_flags([*COMMON_MESEN2_FLAGS, f"--timeout={mesen2_timeout_for([120])}"], extra)
                self.assertGreater(mesen2_wall_clock_limit(flags), mesen2_timeout(flags))


class TestFreshCopies(unittest.TestCase):
    def test_each_copy_has_its_own_name(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            rom = Path(tmp) / "zelda.nes"
            rom.write_bytes(b"NES\x1a rom")
            first, second = fresh_copy(rom, Path(tmp)), fresh_copy(rom, Path(tmp))
            self.assertNotEqual(first.name, second.name)
            for copy in (first, second):
                self.assertEqual(copy.suffix, ".nes")
                self.assertEqual(copy.read_bytes(), rom.read_bytes())

    def test_leftovers_removed_only_for_that_copy(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            copy = home / "zelda-1-2.nes"
            for sub, name in (
                ("Saves", "zelda-1-2.sav"),
                ("Saves", "zelda-1-2.srm"),
                ("RecentGames", "zelda-1-2.rgd"),
                ("SaveStates", "zelda-1-2_1.mss"),
                ("Saves", "zelda.sav"),
                ("Saves", "zelda-1-23.sav"),
            ):
                (home / sub).mkdir(exist_ok=True)
                (home / sub / name).write_bytes(b"x")
            remove_mesen2_leftovers(home, copy)
            left = sorted(p.name for p in home.rglob("*") if p.is_file())
            self.assertEqual(left, ["zelda-1-23.sav", "zelda.sav"])

    def test_leftovers_tolerates_missing_directories(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            remove_mesen2_leftovers(Path(tmp), Path(tmp) / "x-1-2.nes")


class TestCartridgeLines(unittest.TestCase):
    def test_mesen2_nes_lines(self) -> None:
        self.assertEqual(
            mesen2_cartridge_lines(MESEN2_NES_STDOUT),
            [
                "PRG+CHR CRC32: 0x5CE951EA",
                "[iNes] Mapper: 0 Sub: 0",
                "[iNes] PRG ROM: 32 KB",
                "[iNes] CHR ROM: 8 KB",
                "[iNes] Mirroring: Horizontal",
                "[iNes] Battery: No",
                "[DB] Game not found in database",
            ],
        )

    def test_mesen2_snes_header_block(self) -> None:
        lines = mesen2_cartridge_lines(MESEN2_SNES_STDOUT)
        self.assertEqual(lines[0], "Game: PRECALCULATED WINDOW")
        self.assertIn("Type: LoROM", lines)
        self.assertNotIn("File: window-precalculated-single.sfc", lines)
        self.assertFalse(any(line.startswith("---") or line.startswith("SAVED") for line in lines))

    def test_neser_lines(self) -> None:
        self.assertEqual(
            neser_cartridge_lines(NESER_NES_OUTPUT),
            [
                "Loaded rom with CRC32: 5CE951EA, mapper=0, submapper=0, PRG-ROM=32KB, CHR-ROM=8KB",
                "Hardware: NES (NTSC) | Port 1: Joypad | Port 2: Joypad",
            ],
        )


# A fake Mesen2: logs its arguments and CAPTURE_FRAMES, writes a battery save named after the
# ROM into the fake Mesen2 home (as the real one does on exit), prints its cartridge lines and
# writes a 2x1 PNG to CAPTURE_OUT, with {frame} replaced, for each frame of CAPTURE_FRAMES
# except those in FAKE_SKIP_FRAMES.
FAKE_MESEN2 = textwrap.dedent(
    """\
    #!{python}
    import os, sys
    from pathlib import Path
    from PIL import Image
    log, home = Path(os.environ["FAKE_LOG"]), Path(os.environ["FAKE_MESEN2_HOME"])
    rom = Path(next(a for a in sys.argv[1:] if not a.startswith("--") and not a.endswith(".lua")))
    with log.open("a") as f:
        f.write("mesen2 " + " ".join(sys.argv[1:]) + "\\n")
        f.write("capture-frames " + os.environ["CAPTURE_FRAMES"] + "\\n")
        f.write("saves-before " + " ".join(sorted(p.name for p in (home / "Saves").glob("*"))) + "\\n")
    if os.environ.get("FAKE_NON_UTF8"):
        sys.stdout.buffer.write(b"Game: TMNT\\x80FIGHTERS\\n")
        sys.stdout.flush()
    if os.environ.get("FAKE_LUA_ERROR"):
        print('ERROR: Lua file access is off; set "AllowIoOsAccess": true')
        sys.exit(1)
    (home / "Saves").mkdir(exist_ok=True)
    (home / "Saves" / (rom.stem + ".sav")).write_bytes(b"sram")
    print("[DB] Initialized - 1 games in DB")
    print("[iNes] Mapper: 4 Sub: 0")
    print("[DB] Game found in database")
    print("[DB] Mapper: 118 Sub: 0")
    skip = os.environ.get("FAKE_SKIP_FRAMES", "").split(",")
    for frame in os.environ["CAPTURE_FRAMES"].split(","):
        if frame in skip:
            continue
        out = os.environ["CAPTURE_OUT"].replace("{frame}", frame)
        Image.new("RGB", (2, 1), (1, 2, 3)).save(out)
        print("SAVED " + out)
        if frame == os.environ.get("FAKE_HANG_AFTER"):
            import time
            time.sleep(30)
    """
)

# A fake NESER: logs its arguments, prints its cartridge lines and writes a 2x1 PNG whose
# second pixel differs when FAKE_NESER_DIFFERS is set; it fails at FAKE_NESER_FAILS_AT.
FAKE_NESER = textwrap.dedent(
    """\
    #!{python}
    import os, sys
    from PIL import Image
    args = sys.argv[1:]
    with open(os.environ["FAKE_LOG"], "a") as f:
        f.write("neser " + " ".join(args) + "\\n")
    if os.environ.get("FAKE_NESER_FAILS_AT") == args[args.index("--frames") + 1]:
        print("neser: emulation panicked")
        sys.exit(101)
    print("Loaded rom with CRC32: 12345678, mapper=4, submapper=0, PRG-ROM=128KB, CHR-ROM=128KB")
    print("Hardware: NES (PAL) | Port 1: Joypad | Port 2: Joypad")
    img = Image.new("RGB", (2, 1), (1, 2, 3))
    if os.environ.get("FAKE_NESER_DIFFERS"):
        img.putpixel((1, 0), (9, 9, 9))
    img.save(args[args.index("--output") + 1])
    """
)


class TestBuildInputCommitTime(unittest.TestCase):
    """Only a commit touching a build input can leave the binary behind (nr-wy0g)."""

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.repo = Path(self.tmp.name)
        # A git hook exports GIT_DIR and friends, which would point these commands elsewhere.
        clean = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        patcher = mock.patch.dict(os.environ, clean, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.git("init", "--quiet")

    def git(self, *args: str, date: int | None = None) -> None:
        env = dict(os.environ)
        if date is not None:
            env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = f"{date} +0000"
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
        cmd = ["git", "-C", str(self.repo), *identity, "-c", f"core.hooksPath={os.devnull}", *args]
        subprocess.run(cmd, check=True, capture_output=True, env=env)

    def commit(self, name: str, date: int) -> None:
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(str(date))
        self.git("add", name)
        self.git("commit", "--quiet", "-m", name, date=date)

    def test_a_later_commit_that_touches_no_build_input_is_ignored(self) -> None:
        self.commit("src/main.rs", 1_000_000_000)
        self.commit("docs/notes.md", 1_100_000_000)
        self.commit("scripts/tool.py", 1_200_000_000)
        self.assertEqual(build_input_commit_time(self.repo), 1_000_000_000)

    def test_a_merge_that_brings_in_a_build_input_counts_from_the_merge(self) -> None:
        # A binary built after the branch commit but before the merge does not have it.
        self.commit("docs/notes.md", 1_000_000_000)
        self.git("checkout", "--quiet", "-b", "side")
        self.commit("src/lib.rs", 1_100_000_000)
        self.git("checkout", "--quiet", "-")
        self.git("merge", "--quiet", "--no-ff", "-m", "merge side", "side", date=1_200_000_000)
        self.assertEqual(build_input_commit_time(self.repo), 1_200_000_000)

    def test_each_build_input_counts(self) -> None:
        for step, name in enumerate(("src/lib.rs", "Cargo.toml", "Cargo.lock", "build.rs")):
            with self.subTest(name=name):
                date = 1_000_000_000 + step
                self.commit(name, date)
                self.assertEqual(build_input_commit_time(self.repo), date)

    def test_no_build_input_commit_is_unknown(self) -> None:
        self.commit("docs/notes.md", 1_000_000_000)
        self.assertIsNone(build_input_commit_time(self.repo))

    def test_not_a_repository_is_unknown(self) -> None:
        self.assertIsNone(build_input_commit_time(self.repo / "absent"))


class TestStaleBinaryWarning(unittest.TestCase):
    """A NESER binary older than the last build-input commit is warned about, naming both times (nr-b67o)."""

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.binary = Path(self.tmp.name) / "neser"
        self.binary.write_text("")

    def test_binary_older_than_the_commit_names_both_times(self) -> None:
        os.utime(self.binary, (1_000_000_000, 1_000_000_000))
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_700_000_000):
            warning = stale_binary_warning(self.binary)
        self.assertIsNotNone(warning)
        self.assertIn("2001-09-09 01:46:40", warning or "")
        self.assertIn("2023-11-14 22:13:20", warning or "")

    def test_binary_newer_than_the_commit_is_silent(self) -> None:
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_000_000_000):
            self.assertIsNone(stale_binary_warning(self.binary))

    def test_warning_says_when_it_can_be_ignored(self) -> None:
        os.utime(self.binary, (1_000_000_000, 1_000_000_000))
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_700_000_000):
            warning = stale_binary_warning(self.binary)
        self.assertIn("If cargo rebuilds nothing", warning or "")

    def test_a_bare_command_name_is_looked_up_on_path(self) -> None:
        self.binary.chmod(0o755)
        os.utime(self.binary, (1_000_000_000, 1_000_000_000))
        with (
            mock.patch.dict(os.environ, {"PATH": self.tmp.name}),
            mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_700_000_000),
        ):
            self.assertIn(str(self.binary), stale_binary_warning(Path("neser")) or "")

    def test_unknown_commit_time_or_missing_binary_is_silent(self) -> None:
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=None):
            self.assertIsNone(stale_binary_warning(self.binary))
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=2_000_000_000):
            self.assertIsNone(stale_binary_warning(self.binary.with_name("absent")))


class TestCompareMesen2EndToEnd(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.home = root / "mesen2-home"
        (self.home / "Saves").mkdir(parents=True)
        (self.home / "Saves" / "other-game.sav").write_bytes(b"keep")
        self.log = root / "log.txt"
        self.out = root / "out"
        self.rom = root / "roms" / "kirby.nes"
        self.rom.parent.mkdir()
        self.rom.write_bytes(b"NES\x1a")
        # Not "Mesen": wait_for_other_mesen2 would wait on any real testRunner on the machine.
        self.mesen2 = self._executable(root / "FakeMesen", FAKE_MESEN2)
        self.neser = self._executable(root / "neser", FAKE_NESER)
        self.env = {"FAKE_LOG": str(self.log), "FAKE_MESEN2_HOME": str(self.home)}

    def _executable(self, path: Path, source: str) -> Path:
        path.write_text(source.replace("{python}", sys.executable))
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return path

    def run_main(self, *extra: str, env: dict[str, str] | None = None) -> tuple[int, str]:
        argv = [str(self.rom), "--frames", "60", "120", "--out-dir", str(self.out)]
        argv += ["--mesen2-bin", str(self.mesen2), "--neser-bin", str(self.neser)]
        argv += ["--mesen2-home", str(self.home), *extra]
        saved = dict(os.environ)
        os.environ.update({**self.env, **(env or {})})
        stdout = io.StringIO()
        try:
            with contextlib.redirect_stdout(stdout):
                code = main(argv)
        finally:
            os.environ.clear()
            os.environ.update(saved)
        return code, stdout.getvalue()

    def logged(self, program: str) -> list[str]:
        return [line for line in self.log.read_text().splitlines() if line.startswith(program + " ")]

    def test_one_mesen2_run_captures_every_frame(self) -> None:
        code, out = self.run_main()
        self.assertEqual(code, 0, out)
        self.assertEqual(len(self.logged("mesen2")), 1)
        self.assertEqual(self.logged("capture-frames"), ["capture-frames 60,120"])

    def test_mesen2_runs_on_its_own_rom_and_its_save_is_removed(self) -> None:
        self.run_main()
        self.run_main()
        runs = self.logged("mesen2")
        self.assertEqual(len(runs), 2)
        roms = [next(a for a in run.split()[1:] if a.endswith(".nes")) for run in runs]
        self.assertEqual(len({Path(r).name for r in roms}), 2, roms)
        self.assertTrue(all(Path(r).name != "kirby.nes" for r in roms), roms)
        # The second run started on no save from the first, and only the user's own save is left.
        befores = [line for line in self.log.read_text().splitlines() if line.startswith("saves-before")]
        self.assertEqual(befores, ["saves-before other-game.sav"] * 2)
        self.assertEqual(sorted(p.name for p in (self.home / "Saves").iterdir()), ["other-game.sav"])

    def test_a_frame_mesen2_did_not_save_is_reported_and_the_rest_compared(self) -> None:
        code, out = self.run_main(env={"FAKE_SKIP_FRAMES": "60"})
        self.assertEqual(code, 2)
        self.assertIn("frame 60: capture failed: Mesen2 saved no screenshot", out)
        self.assertIn("frame 120: 0 differing pixels", out)

    def test_a_neser_failure_on_one_frame_does_not_stop_the_rest(self) -> None:
        code, out = self.run_main(env={"FAKE_NESER_FAILS_AT": "60", "FAKE_NESER_DIFFERS": "1"})
        self.assertEqual(code, 2)
        self.assertIn("frame 60: capture failed: NESER saved no screenshot (exit 101)", out)
        self.assertIn("frame 120: 1 differing pixels", out)
        # The cartridge report still comes from the NESER run that worked.
        self.assertIn("NESER:  Hardware: NES (PAL)", out)

    def test_neser_runs_on_its_own_copy_with_an_empty_config(self) -> None:
        self.run_main()
        runs = self.logged("neser")
        self.assertEqual(len(runs), 2)
        for run in runs:
            args = run.split()[1:]
            self.assertIn("--headless", args)
            self.assertEqual(args[args.index("--nes-palette") + 1], "mesen")
            config = Path(args[args.index("--config") + 1])
            self.assertNotEqual(Path(args[-1]).name, "kirby.nes")
            self.assertEqual(config.read_text() if config.exists() else "", "")

    def test_mesen2_gets_the_system_flags_and_capture_script(self) -> None:
        self.run_main("--no-game-database")
        args = self.logged("mesen2")[0].split()[1:]
        for flag in [*NES_MESEN2_FLAGS, "--testRunner", "--enableStdout", "--nes.DisableGameDatabase=true"]:
            self.assertIn(flag, args)
        self.assertTrue(args[-1].endswith("mesen2_capture.lua"))

    def test_report_prints_both_emulators_decisions(self) -> None:
        _, out = self.run_main()
        self.assertIn("Mesen2: [iNes] Mapper: 4 Sub: 0", out)
        self.assertIn("Mesen2: [DB] Mapper: 118 Sub: 0", out)
        self.assertIn("NESER:  Loaded rom with CRC32: 12345678, mapper=4", out)
        self.assertIn("NESER:  Hardware: NES (PAL)", out)
        self.assertNotIn("[DB] Initialized", out)
        # The cartridge report is printed once, not once per frame.
        self.assertEqual(out.count("[iNes] Mapper"), 1)

    def test_identical_frames_exit_zero_and_keep_the_pngs(self) -> None:
        code, out = self.run_main()
        self.assertEqual(code, 0)
        self.assertIn("frame 60: 0 differing pixels", out)
        self.assertIn("frame 120: 0 differing pixels", out)
        for name in ("neser-60.png", "mesen2-60.png", "neser-120.png", "mesen2-120.png"):
            self.assertTrue((self.out / name).is_file(), name)

    def test_stale_binary_is_warned_about_before_any_frame_is_compared(self) -> None:
        os.utime(self.neser, (1_000_000_000, 1_000_000_000))
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_700_000_000):
            code, out = self.run_main()
        self.assertEqual(code, 0, out)
        self.assertIn("WARNING: NESER binary", out)
        self.assertLess(out.index("WARNING"), out.index("frame 60:"))

    def test_fresh_binary_prints_no_warning(self) -> None:
        with mock.patch("scripts.reference_capture.compare_mesen2.build_input_commit_time", return_value=1_000_000_000):
            _, out = self.run_main()
        self.assertNotIn("WARNING", out)

    def test_differing_frames_exit_one(self) -> None:
        code, out = self.run_main(env={"FAKE_NESER_DIFFERS": "1"})
        self.assertEqual(code, 1)
        self.assertIn("frame 60: 1 differing pixels", out)

    def test_lua_error_is_reported(self) -> None:
        code, out = self.run_main(env={"FAKE_LUA_ERROR": "1"})
        self.assertEqual(code, 2)
        self.assertIn("AllowIoOsAccess", out)

    def test_failed_capture_into_a_reused_out_dir_is_not_a_match(self) -> None:
        # A rerun must not diff the previous run's PNG (nr-ocx review).
        self.assertEqual(self.run_main()[0], 0)
        code, out = self.run_main(env={"FAKE_LUA_ERROR": "1"})
        self.assertEqual(code, 2)
        self.assertNotIn("differing pixels", out)

    def test_missing_binary_is_a_capture_failure(self) -> None:
        for flag in ("--mesen2-bin", "--neser-bin"):
            with self.subTest(flag=flag):
                code, out = self.run_main(flag, str(Path(self.tmp.name) / "nonexistent"))
                self.assertEqual(code, 2)
                self.assertNotIn("differing pixels", out)

    def test_frames_saved_before_a_hung_mesen2_is_killed_are_still_compared(self) -> None:
        # Python kills Mesen2 at the wall-clock limit; what it saved by then still counts (#3435 review).
        with mock.patch("scripts.reference_capture.compare_mesen2.mesen2_wall_clock_limit", return_value=3):
            code, out = self.run_main(env={"FAKE_HANG_AFTER": "60"})
        self.assertEqual(code, 2)
        self.assertIn("frame 60: 0 differing pixels", out)
        self.assertIn("frame 120: capture failed: Mesen2", out)

    def test_the_wall_clock_limit_follows_the_derived_timeout(self) -> None:
        with mock.patch("subprocess.run", wraps=__import__("subprocess").run) as run:
            self.run_main()
        caps = [call.kwargs["timeout"] for call in run.call_args_list if "FakeMesen" in str(call.args[0][0])]
        self.assertEqual(caps, [mesen2_timeout_for([60, 120]) + 60])

    def test_frames_before_the_first_are_refused(self) -> None:
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            self.run_main("--frames", "0")
        self.assertFalse(self.log.exists())

    def test_mesen2_timeout_is_derived_from_the_frames(self) -> None:
        self.run_main()
        args = self.logged("mesen2")[0].split()[1:]
        self.assertIn(f"--timeout={mesen2_timeout_for([60, 120])}", args)

    def test_extra_mesen2_arg_replaces_the_derived_timeout(self) -> None:
        self.run_main("--mesen2-arg=--timeout=60")
        args = self.logged("mesen2")[0].split()[1:]
        self.assertEqual([a for a in args if a.startswith("--timeout=")], ["--timeout=60"])

    def test_mesen2_output_that_is_not_utf8_is_compared(self) -> None:
        # TMNT Tournament Fighters' header prints a 0x80 byte (nr-fbpv).
        code, out = self.run_main(env={"FAKE_NON_UTF8": "1"})
        self.assertEqual(code, 0, out)
        self.assertIn("frame 60: 0 differing pixels", out)

    def test_extra_mesen2_arg_replaces_a_pinned_port(self) -> None:
        self.run_main("--mesen2-arg=--nes.port2.type=Zapper")
        args = self.logged("mesen2")[0].split()[1:]
        self.assertIn("--nes.port2.type=Zapper", args)
        self.assertNotIn("--nes.port2.type=NesController", args)


if __name__ == "__main__":
    unittest.main()
