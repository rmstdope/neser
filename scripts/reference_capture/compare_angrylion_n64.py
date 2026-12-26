"""Replay an N64 ROM's RDP commands through angrylion and compare with NESER's pixels (nr-yhds).

angrylion-rdp-plus is the tie-break between NESER and ares ("The tie-break" in
``scripts/reference_capture/README.md``). NESER runs the ROM up to the first Sync Full and dumps the
commands with RDRAM before and after them (``n64_run --rdp-dump``); angrylion runs the same commands
on the same RDRAM; every colour image the list draws into is compared pixel by pixel, before the
video interface.

angrylion's source is not in the tree (it carries the MAME licence): the first run fetches the
pinned commit into ``target/angrylion/`` and builds it with ``cc`` and ``c++``.

Usage::

    python -m scripts.reference_capture.compare_angrylion_n64 [--pixels N] [NAME|ROM ...]

NAME is a Krom RDP ROM in ``roms/n64/automated_tests/krom_rdp``; without one, all of them run.
Exit status 0 when NESER and angrylion agree on every pixel, 1 when they differ or a ROM could not
be compared.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from pathlib import Path
from typing import NamedTuple

from scripts.reference_capture.compare_ares_n64 import RDP_DIR

ROOT = Path(__file__).resolve().parents[2]
REPOSITORY = "https://github.com/ata4/angrylion-rdp-plus"
COMMIT = "9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc"
BUILD_DIR = ROOT / "target" / "angrylion" / COMMIT[:7]
MAIN = Path(__file__).with_name("angrylion_replay.c")

SET_SCISSOR, FILL_RECTANGLE, SET_MASK_IMAGE, SET_COLOR_IMAGE = 0x2D, 0x36, 0x3E, 0x3F
TRIANGLES = range(0x08, 0x10)
TEXTURE_RECTANGLES = (0x24, 0x25)


class Target(NamedTuple):
    """A colour image the list draws into: ``size`` is the RDP's (1 = 8, 2 = 16, 3 = 32 bpp)."""

    address: int
    width: int
    size: int
    rows: int
    #: The list also names it as its Z buffer (Set Mask Image).
    z_buffer: bool = False


class Difference(NamedTuple):
    """A pixel on which the two disagree."""

    x: int
    y: int
    neser: int
    angrylion: int


def command_words(op: int) -> int:
    """How many 64-bit words the command with opcode ``op`` takes."""
    if op in TRIANGLES:
        return 4 + (8 if op & 4 else 0) + (8 if op & 2 else 0) + (2 if op & 1 else 0)
    return 2 if op in TEXTURE_RECTANGLES else 1


def targets(commands: Sequence[int]) -> list[Target]:
    """The colour images ``commands`` draw into, as tall as the tallest scissor each was drawn with."""
    found: dict[tuple[int, int, int], int] = {}
    image: tuple[int, int, int] | None = None
    z_buffers = set()
    rows = 0
    at = 0
    while at < len(commands):
        word = commands[at]
        op = word >> 56 & 0x3F
        if op == SET_COLOR_IMAGE:
            image = (word & 0xFF_FFFF, (word >> 32 & 0x3FF) + 1, word >> 51 & 3)
        elif op == SET_MASK_IMAGE:
            z_buffers.add(word & 0xFF_FFFF)
        elif op == SET_SCISSOR:
            # The bottom edge is in quarter lines.
            rows = ((word & 0xFFF) + 3) // 4
        elif image and (op in TRIANGLES or op in TEXTURE_RECTANGLES or op == FILL_RECTANGLE):
            found[image] = max(found.get(image, 0), rows)
        at += command_words(op)
    return [Target(*image, rows, image[0] in z_buffers) for image, rows in found.items()]


def differences(neser: bytes, angrylion: bytes, target: Target) -> list[Difference]:
    """The pixels of ``target`` on which two big-endian RDRAM images differ."""
    if target.size == 0:
        raise ValueError("a 4 bpp colour image")
    if target.rows == 0:
        raise ValueError(f"drawn with no scissor set, so no pixel to compare: {target}")
    step = 1 << (target.size - 1)
    end = target.address + target.width * target.rows * step
    if end > min(len(neser), len(angrylion)):
        raise ValueError(f"{target} ends past RDRAM")
    found = []
    for at in range(target.address, end, step):
        ours, theirs = neser[at : at + step], angrylion[at : at + step]
        if ours != theirs:
            y, x = divmod((at - target.address) // step, target.width)
            found.append(Difference(x, y, int.from_bytes(ours), int.from_bytes(theirs)))
    return found


def run(command: list[str | Path], **options: object) -> None:
    subprocess.run([str(part) for part in command], check=True, **options)  # type: ignore[call-overload]


def build_replay(build_dir: Path = BUILD_DIR) -> Path:
    """The replay binary, fetching angrylion and building it when needed."""
    binary = build_dir / "angrylion_replay"
    if binary.exists() and binary.stat().st_mtime >= MAIN.stat().st_mtime:
        return binary
    source = build_dir / "source"
    core = source / "src" / "core"
    if not (core / "n64video.c").exists():
        print(f"fetching {REPOSITORY} at {COMMIT[:7]} into {source}", file=sys.stderr)
        source.mkdir(parents=True, exist_ok=True)
        run(["git", "init", "--quiet", source])
        run(["git", "-C", source, "fetch", "--quiet", "--depth", "1", REPOSITORY, COMMIT])
        run(["git", "-C", source, "checkout", "--quiet", "FETCH_HEAD"])
    objects = [build_dir / name for name in ("n64video.o", "parallel.o", "replay.o")]
    run(["cc", "-O2", "-w", "-c", core / "n64video.c", "-o", objects[0]])
    run(["c++", "-O2", "-w", "-std=c++14", "-c", core / "parallel.cpp", "-o", objects[1]])
    run(["cc", "-O2", "-Wall", "-I", core, "-c", MAIN, "-o", objects[2]])
    run(["c++", *objects, "-lpthread", "-o", binary])
    return binary


def dump(rom: Path, out: Path, steps: int | None = None) -> None:
    """Have NESER run ``rom`` up to its first Sync Full and write the list and RDRAM into ``out``."""
    command: list[str | Path] = [
        "cargo",
        "run",
        "--release",
        "--quiet",
        "--bin",
        "n64_run",
        "--",
        rom,
        "--rdp-dump",
        out,
    ]
    if steps is not None:
        command += ["--steps", str(steps)]
    run(command, cwd=ROOT)


def compare(replay: Path, rom: Path, work: Path, steps: int | None = None) -> list[tuple[Target, list[Difference]]]:
    """Each colour image ``rom``'s first list draws into, with the pixels that differ."""
    dump(rom, work, steps)
    run([replay, work / "rdram-before.bin", work / "commands.bin", work / "angrylion.bin"])
    raw = (work / "commands.bin").read_bytes()
    commands = [int.from_bytes(raw[at : at + 8]) for at in range(0, len(raw), 8)]
    neser = (work / "rdram-after.bin").read_bytes()
    other = (work / "angrylion.bin").read_bytes()
    drawn = targets(commands)
    if not drawn:
        raise RuntimeError(f"{rom.name}: the first list draws nothing")
    return [(target, differences(neser, other, target)) for target in drawn]


def rom_path(name: str) -> Path:
    """``name`` as a file, else as a Krom RDP ROM."""
    path = Path(name)
    if not path.is_file():
        path = RDP_DIR / f"{name}.N64"
    if not path.is_file():
        raise SystemExit(f"no ROM {name}: neither a file nor a name in {RDP_DIR}")
    return path.resolve()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n")[0])
    parser.add_argument("--pixels", type=int, default=10, help="differing pixels to list for each image")
    parser.add_argument("--steps", type=int, help="CPU steps to reach the first Sync Full in (n64_run's --steps)")
    parser.add_argument("roms", nargs="*", help="Krom RDP ROM names or ROM files")
    args = parser.parse_args(argv)
    roms = [rom_path(name) for name in args.roms or sorted(p.stem for p in RDP_DIR.glob("*.N64"))]
    replay = build_replay()
    status = 0
    for rom in roms:
        with tempfile.TemporaryDirectory() as tmp:
            try:
                images = compare(replay, rom, Path(tmp), args.steps)
            except (subprocess.CalledProcessError, RuntimeError, ValueError) as error:
                print(f"{rom.stem}: not compared: {error}")
                status = 1
                continue
            for target, found in images:
                bits = 8 << (target.size - 1)
                print(
                    f"{rom.stem}: {len(found)} of {target.width * target.rows} pixels differ "
                    f"({target.width}x{target.rows}, {bits} bpp at {target.address:#08x}"
                    f"{', the Z buffer' if target.z_buffer else ''})"
                )
                for d in found[: args.pixels]:
                    digits = bits // 4
                    print(f"  ({d.x}, {d.y}): NESER {d.neser:0{digits}x}, angrylion {d.angrylion:0{digits}x}")
                status |= bool(found)
    return status


if __name__ == "__main__":
    sys.exit(main())
