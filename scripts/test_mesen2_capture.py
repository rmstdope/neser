"""Frame alignment of scripts/reference_capture/mesen2_capture.lua against NESER (nr-mxn).

The committed Mesen2 capture script must save the same frame as ``neser --headless
--frames N`` for every N in ``CAPTURE_FRAMES``, all in one run (nr-beae). A static screen
cannot show a one-frame offset, so each case samples animated content at frames where it
differs from both neighbours: the capture must equal NESER frame N at 0 px and differ from
frames N-1 and N+1. Several frames per ROM, because a capture that races Mesen2's
video-decode thread is wrong only some of the time, and mostly on a loaded machine.

Opt-in: set ``NESER_MESEN2_CAPTURE_TEST=1``. It needs the Mesen2 release binary and a
release NESER build of the tree under test (``cargo build --release --bin neser``); the
gate builds no release binary, so an automatic run would test whatever stale build is on
disk. Point ``MESEN2_BIN`` / ``NESER_BIN`` at the binaries when they are not in the
default places (``/Applications/Mesen.app`` and ``target/release/neser``).

The committed script is run unchanged except for a prepended shim. The shim replaces
``io.open`` so each PNG reaches stdout as hex, after its path, and ``os.getenv`` so the
frames come from the test. Mesen2's own ``AllowIoOsAccess`` setting, which is global and shared with
every other session, is left alone.

``TestMesen2CaptureWithoutFileAccess`` (nr-hg7) checks the script's other promise: with
Mesen2's file access off it prints one line naming ``AllowIoOsAccess`` and exits 1 at load
instead of sitting until the timeout. Its shim sets ``io`` and ``os`` to nil, which is what
Mesen2 does with the setting off, so it too leaves the setting alone. It needs Mesen2 but
no NESER build.
"""

import os
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from scripts.diff_screenshots import Screenshot, diff_pixels, load_screenshot
from scripts.reference_capture.compare_mesen2 import (
    COMMON_MESEN2_FLAGS,
    NES_MESEN2_FLAGS,
    SNES_MESEN2_FLAGS,
    mesen2_timeout_for,
    mesen2_wall_clock_limit,
    wait_for_other_mesen2,
)

REPO = Path(__file__).resolve().parent.parent
SCRIPT = REPO / "scripts" / "reference_capture" / "mesen2_capture.lua"
MESEN2 = Path(os.environ.get("MESEN2_BIN", "/Applications/Mesen.app/Contents/MacOS/Mesen"))
NESER = Path(os.environ.get("NESER_BIN", str(REPO / "target" / "release" / "neser")))

SHIM = """
io = { open = function(path, mode)
  return { write = function(self, data)
      local hex = {}
      for i = 1, #data do hex[i] = string.format("%02X", string.byte(data, i)) end
      print("PNG_HEX " .. path .. " " .. table.concat(hex))
    end, close = function(self) end }
end }
os = os or {}
os.getenv = function(k)
  if k == "CAPTURE_FRAMES" then return "__FRAMES__" end
  if k == "CAPTURE_OUT" then return "frame-{frame}" end
end
"""

# (rom, NESER flags, Mesen2 flags, frames), each frame one where the content differs
# from both neighbouring frames.
CASES = [
    (
        # Alternates two images every frame, so it pins the parity of the frame; no NES
        # ROM in roms/ changes monotonically and also matches Mesen2 at 0 px.
        "roms/nes/automated_tests/nmi_sync/demo_ntsc.nes",
        ["--nes-palette", "mesen"],
        NES_MESEN2_FLAGS,
        (61, 64, 67, 120, 300),
    ),
    (
        "roms/snes/automated_tests/snes_test_roms/undisbeliever-ppu-window/window-precalculated-single.sfc",
        [],
        SNES_MESEN2_FLAGS,
        (61, 72, 73, 120, 300),
    ),
]


def neser_frame(rom: Path, flags: list[str], frame: int, out_dir: Path) -> Screenshot:
    out = out_dir / f"neser_{frame}.png"
    cmd = [str(NESER), "--headless", "--frames", str(frame), "--output", str(out), *flags]
    subprocess.run([*cmd, str(rom)], check=True, capture_output=True, timeout=120)
    return load_screenshot(out)


def mesen2_captures(rom: Path, flags: list[str], frames: tuple[int, ...], out_dir: Path) -> dict[int, Screenshot]:
    """Every frame of ``frames``, captured in one Mesen2 run."""
    script = out_dir / "capture.lua"
    script.write_text(SHIM.replace("__FRAMES__", ",".join(map(str, frames))) + SCRIPT.read_text())
    timeout = [f"--timeout={mesen2_timeout_for(list(frames))}"]
    wait_for_other_mesen2(MESEN2, timeout)
    cmd = [str(MESEN2), *COMMON_MESEN2_FLAGS, *timeout, *flags]
    run = subprocess.run(
        [*cmd, str(rom), str(script)], capture_output=True, text=True, timeout=mesen2_wall_clock_limit(timeout)
    )
    captures = {}
    for line in run.stdout.splitlines():
        if line.startswith("PNG_HEX frame-"):
            name, data = line.removeprefix("PNG_HEX ").split(" ", 1)
            png = out_dir / f"mesen2_{name}.png"
            png.write_bytes(bytes.fromhex(data))
            captures[int(name.removeprefix("frame-"))] = load_screenshot(png)
    if sorted(captures) != sorted(frames):
        raise AssertionError(
            f"Mesen2 printed screenshots of {sorted(captures)}, not {frames}; stdout was:\n{run.stdout}"
        )
    return captures


@unittest.skipUnless(os.environ.get("NESER_MESEN2_CAPTURE_TEST") == "1", "opt-in, see docstring")
@unittest.skipUnless(MESEN2.is_file() and shutil.which("pgrep"), "Mesen2 binary not found")
@unittest.skipUnless(NESER.is_file(), "release NESER binary not found (cargo build --release)")
class TestMesen2CaptureFrameAlignment(unittest.TestCase):
    def test_capture_frame_n_is_neser_frame_n_on_animated_content(self) -> None:
        for rom_path, neser_flags, mesen2_flags, frames in CASES:
            with tempfile.TemporaryDirectory() as tmp:
                rom, out_dir = REPO / rom_path, Path(tmp)
                captures = mesen2_captures(rom, mesen2_flags, frames, out_dir)
                for frame in frames:
                    with self.subTest(rom=rom.name, frame=frame):
                        diffs = {
                            n: diff_pixels(neser_frame(rom, neser_flags, n, out_dir), captures[frame])
                            for n in (frame - 1, frame, frame + 1)
                        }
                        self.assertEqual(diffs[frame], 0, f"differing pixels by NESER frame: {diffs}")
                        self.assertNotEqual(diffs[frame - 1], 0, f"frame must animate: {diffs}")
                        self.assertNotEqual(diffs[frame + 1], 0, f"frame must animate: {diffs}")


class TestMesen2SnesFlags(unittest.TestCase):
    """The SNES reference flags plug in the controllers NESER plugs in by default (nr-0an).

    Mesen2's testRunner otherwise takes the ports from the user's ``settings.json``, where
    port 2 may be empty. Super Bomberman 3 reads which pads are connected and plays its
    attract demo differently for an empty port 2, so a comparison that leaves the ports to
    the settings file differs by a lag frame at frame 3000 with no emulation difference.
    NESER's defaults are a standard pad in each port (``SnesConfig::default``, pinned by
    ``controller_ports_default_to_standard``). The flags live in
    ``scripts/reference_capture/compare_mesen2.py``, the comparison command (nr-ocx).
    """

    def test_both_ports_hold_a_standard_controller(self) -> None:
        self.assertIn("--snes.port1.type=SnesController", SNES_MESEN2_FLAGS)
        self.assertIn("--snes.port2.type=SnesController", SNES_MESEN2_FLAGS)


# Mesen2 with "AllowIoOsAccess": false leaves the globals io and os nil (measured on 2.1.1,
# nr-hg7), so this shim reproduces that state without touching the shared settings.json.
NO_FILE_ACCESS_SHIM = "io = nil\nos = nil\n"


@unittest.skipUnless(os.environ.get("NESER_MESEN2_CAPTURE_TEST") == "1", "opt-in, see docstring")
@unittest.skipUnless(MESEN2.is_file() and shutil.which("pgrep"), "Mesen2 binary not found")
class TestMesen2CaptureWithoutFileAccess(unittest.TestCase):
    def test_stops_at_load_naming_the_setting(self) -> None:
        rom = REPO / CASES[0][0]
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "capture.lua"
            script.write_text(NO_FILE_ACCESS_SHIM + SCRIPT.read_text())
            wait_for_other_mesen2(MESEN2)
            cmd = [str(MESEN2), "--testRunner", "--enableStdout", "--timeout=30", str(rom), str(script)]
            start = time.monotonic()
            run = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
            elapsed = time.monotonic() - start
        named = [line for line in run.stdout.splitlines() if "AllowIoOsAccess" in line]
        self.assertEqual(len(named), 1, f"one line naming the setting; stdout was:\n{run.stdout}")
        self.assertEqual(run.returncode, 1)
        self.assertLess(elapsed, 25, "must stop at load, not run until the 30 s timeout")


# os.getenv answering nothing is a run started without CAPTURE_OUT and CAPTURE_FRAMES.
NO_ENVIRONMENT_SHIM = "os.getenv = function(k) return nil end\n"


@unittest.skipUnless(os.environ.get("NESER_MESEN2_CAPTURE_TEST") == "1", "opt-in, see docstring")
@unittest.skipUnless(MESEN2.is_file() and shutil.which("pgrep"), "Mesen2 binary not found")
class TestMesen2CaptureWithoutOutput(unittest.TestCase):
    def test_stops_at_load_naming_the_variables(self) -> None:
        # Without CAPTURE_OUT the script would fail at its first frame and sit until --timeout.
        rom = REPO / CASES[0][0]
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "capture.lua"
            script.write_text(NO_ENVIRONMENT_SHIM + SCRIPT.read_text())
            wait_for_other_mesen2(MESEN2)
            cmd = [str(MESEN2), "--testRunner", "--enableStdout", "--timeout=30", str(rom), str(script)]
            start = time.monotonic()
            run = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
            elapsed = time.monotonic() - start
        named = [line for line in run.stdout.splitlines() if "CAPTURE_OUT" in line and line.startswith("ERROR")]
        self.assertEqual(len(named), 1, f"one ERROR line naming CAPTURE_OUT; stdout was:\n{run.stdout}")
        self.assertEqual(run.returncode, 1)
        self.assertLess(elapsed, 25, "must stop at load, not run until the 30 s timeout")


if __name__ == "__main__":
    unittest.main()
