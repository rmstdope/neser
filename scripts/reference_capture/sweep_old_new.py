"""Sweep a ROM library for what a NESER change did to the picture (nr-kqnc).

    python -m scripts.reference_capture.sweep_old_new --old OLD_NESER --new NEW_NESER \\
        --roms DIR --frames 300 600 3600 [--out-dir DIR] [--jobs N] [--no-mesen2]

Validating a CPU/APU/PPU timing change against the whole library is this one command. It
captures every ROM under ``--roms`` at every ``--frames`` checkpoint with both binaries, lists
the ROMs whose frames changed, then hands only those to ``compare_mesen2`` with the new binary:
a NES ROM under both NMI rules (the default, then ``--nes-debug-nmi-rule=mesen2``), a SNES ROM
once. The NESER flags, the empty config and the fresh-copy-per-run rule all come from
``compare_mesen2``; nothing here copies them, so a confound is fixed there once.

Exit status: 0 no ROM changed, 1 a ROM changed (or a Mesen2 comparison differs), 2 a capture
failed. ``--no-mesen2`` stops after the list of changed ROMs.
"""

import argparse
import os
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

from scripts.diff_screenshots import load_screenshot
from scripts.reference_capture import compare_mesen2
from scripts.reference_capture.compare_mesen2 import (
    NESER_FLAGS,
    SYSTEMS,
    capture_neser,
    compare,
    system_for,
)

NMI_RULE_MESEN2 = "--nes-debug-nmi-rule=mesen2"


def find_roms(directory: Path) -> list[Path]:
    """Every ROM compare_mesen2 can compare under ``directory``, in path order."""
    return sorted(path for path in directory.rglob("*") if path.is_file() and path.suffix.lower() in SYSTEMS)


def changed_frames(rom: Path, frames: list[int], old: Path, new: Path, work: Path) -> list[int]:
    """The ``frames`` at which the two binaries draw ``rom`` differently.

    Raises ``CaptureFailed`` (or ``OSError``/timeout from the run) when a binary saves nothing.
    """
    flags = NESER_FLAGS[system_for(rom)]
    changed = []
    for frame in frames:
        old_png, new_png = work / f"old-{frame}.png", work / f"new-{frame}.png"
        capture_neser(rom, frame, old_png, old, flags, work)
        capture_neser(rom, frame, new_png, new, flags, work)
        before, after = load_screenshot(old_png), load_screenshot(new_png)
        if (before.width, before.height, before.pixels) != (after.width, after.height, after.pixels):
            changed.append(frame)
    return changed


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="python -m scripts.reference_capture.sweep_old_new",
        description="List the ROMs an old and a new NESER draw differently, then compare those with Mesen2.",
    )
    parser.add_argument("--old", type=Path, required=True, help="NESER binary before the change")
    parser.add_argument("--new", type=Path, required=True, help="NESER binary after the change")
    parser.add_argument("--roms", type=Path, required=True, help="directory searched for .nes, .sfc and .smc ROMs")
    parser.add_argument("--frames", type=compare_mesen2.first_frame_or_later, nargs="+", required=True)
    parser.add_argument(
        "--out-dir", type=Path, help="where the Mesen2 comparisons write (default: a temporary directory)"
    )
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1, help="ROMs captured at once")
    parser.add_argument("--no-mesen2", action="store_true", help="only list the changed ROMs")
    parser.add_argument("--mesen2-arg", action="append", default=[], help="extra Mesen2 argument (repeatable)")
    parser.add_argument("--no-game-database", action="store_true", help="passed on to compare_mesen2")
    return parser.parse_args(argv)


def mesen2_comparisons(rom: Path, name: Path, args: argparse.Namespace, out_root: Path) -> int:
    """compare_mesen2 on ``rom`` with the new binary, under each NMI rule that applies."""
    rules = [[], [NMI_RULE_MESEN2]] if system_for(rom) == "nes" else [[]]
    worst = 0
    for rule in rules:
        argv = ["x", "--frames", *map(str, args.frames), "--neser-bin", str(args.new)]
        argv += [f"--neser-arg={flag}" for flag in rule] + [f"--mesen2-arg={flag}" for flag in args.mesen2_arg]
        argv += ["--no-game-database"] if args.no_game_database else []
        namespace = compare_mesen2.parse_args(argv)
        out_dir = out_root / name / ("mesen2-nmi" if rule else "default-nmi")
        out_dir.mkdir(parents=True, exist_ok=True)
        print(f"== {name} ({'--nes-debug-nmi-rule=mesen2' if rule else 'default NMI rule'})")
        worst = max(worst, compare(rom, args.frames, out_dir, namespace))
    return worst


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    roms = find_roms(args.roms)
    print(f"Sweeping {len(roms)} ROMs at frames {' '.join(map(str, args.frames))}")
    worst = 0
    changed: list[tuple[Path, list[int]]] = []

    with tempfile.TemporaryDirectory(prefix="sweep-old-new-") as tmp:

        def one(rom: Path) -> tuple[Path, list[int] | str]:
            work = Path(tmp) / str(abs(hash(rom)))
            work.mkdir()
            try:
                return rom, changed_frames(rom, args.frames, args.old, args.new, work)
            except Exception as failure:  # one bad ROM must not end a library sweep
                return rom, f"{type(failure).__name__}: {failure}"

        with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
            futures = [pool.submit(one, rom) for rom in roms]
            for done, _ in enumerate(as_completed(futures), 1):
                print(f"[{done}/{len(roms)}] captured", end="\r", file=sys.stderr, flush=True)
            results = [future.result() for future in futures]
    print(file=sys.stderr)

    for rom, result in results:
        name = rom.relative_to(args.roms)
        if isinstance(result, str):
            print(f"{name}: capture failed: {result}")
            worst = 2
        elif result:
            print(f"changed: {name} frames {' '.join(map(str, result))}")
            changed.append((rom, result))
            worst = max(worst, 1)
    print(f"{len(changed)} of {len(roms)} ROMs changed")

    if changed and not args.no_mesen2:
        out_root = args.out_dir or Path(tempfile.mkdtemp(prefix="sweep-mesen2-"))
        for rom, _ in changed:
            worst = max(worst, mesen2_comparisons(rom, rom.relative_to(args.roms), args, out_root))
    return worst


if __name__ == "__main__":
    sys.exit(main())
