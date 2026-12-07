#!/usr/bin/env python3
"""Release build optimised from a recorded run (profile-guided optimisation).

Builds an instrumented `pgo_train`, runs it over the ROMs below, and rebuilds `neser` and
`n64_run` with what that run recorded: the interpreters run markedly faster (nr-qwhh.30: the
N64 core needs it to keep the console's pace). The binaries land where a plain
`cargo build --release --target <triple>` puts them.

Needs `llvm-profdata`: `rustup component add llvm-tools`, or set LLVM_PROFDATA.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# (ROM, frames). Every system is here: code the training never runs is optimised as cold.
TRAINING: tuple[tuple[str, int], ...] = (
    ("roms/nes/automated_tests/full_palette/flowing_palette.nes", 600),
    ("roms/nes/automated_tests/oam_stress/oam_stress.nes", 600),
    ("roms/nes/automated_tests/apu_mixer/dmc.nes", 600),
    ("roms/gb/automated_tests/acid/dmg-acid2.gb", 600),
    ("roms/gb/automated_tests/acid/cgb-acid-hell.gbc", 600),
    ("roms/gba/automated_tests/armwrestler/armwrestler.gba", 600),
    ("roms/snes/automated_tests/snes_test_roms/PeterLemon/SNES-PPU-Mode7/RotZoom/RotZoom.sfc", 600),
    ("roms/n64/automated_tests/krom_sound/DoubleShotSTEREO16BIT.N64", 120),
    ("roms/n64/automated_tests/krom_rdp/RDPTex0And1.N64", 120),
)
# Fetched by scripts/fetch_n64_homebrew.sh, never committed: the best N64 training when present.
HOMEBREW = "roms/n64/homebrew/gamejam2024.z64"
HOMEBREW_FRAMES = 1800


def training_arguments(root: Path, exists: Callable[[Path], bool] = Path.is_file) -> list[str]:
    """`pgo_train`'s arguments: a frame count and a ROM, for each ROM."""
    runs = list(TRAINING)
    if exists(root / HOMEBREW):
        runs.append((HOMEBREW, HOMEBREW_FRAMES))
    return [arg for rom, frames in runs for arg in (str(frames), str(root / rom))]


def host_triple(rustc_verbose: str) -> str:
    for line in rustc_verbose.splitlines():
        if line.startswith("host: "):
            return line.removeprefix("host: ").strip()
    raise SystemExit("rustc -vV names no host")


def cargo_command(target: str, bins: list[str], flag: str, target_dir: Path) -> list[str]:
    """`cargo build --release` of `bins`, with `flag` added to the target's own rustflags."""
    command = ["cargo", "build", "--release", "--target", target, "--target-dir", str(target_dir)]
    for name in bins:
        command += ["--bin", name]
    return [*command, "--config", f"target.{target}.rustflags={json.dumps([flag])}"]


def profdata_path(sysroot: str, host: str) -> Path:
    suffix = ".exe" if "windows" in host else ""
    return Path(sysroot) / "lib" / "rustlib" / host / "bin" / f"llvm-profdata{suffix}"


def find_profdata(host: str) -> str:
    named = os.environ.get("LLVM_PROFDATA")
    if named:
        return named
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    tool = profdata_path(sysroot, host)
    if not tool.is_file():
        raise SystemExit("llvm-profdata not found: run `rustup component add llvm-tools` or set LLVM_PROFDATA")
    return str(tool)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", help="target triple (default: the host's)")
    parser.add_argument("--bin", action="append", help="binary to build (default: neser and n64_run)")
    args = parser.parse_args()
    if "RUSTFLAGS" in os.environ or "CARGO_ENCODED_RUSTFLAGS" in os.environ:
        raise SystemExit("unset RUSTFLAGS: it would replace the flags this build adds")
    host = host_triple(subprocess.check_output(["rustc", "-vV"], text=True))
    target = args.target or host
    profdata = find_profdata(host)

    target_dir = ROOT / "target"
    work = target_dir / "pgo"
    shutil.rmtree(work / "raw", ignore_errors=True)
    merged = work / "merged.profdata"

    generate = f"-Cprofile-generate={work / 'raw'}"
    subprocess.run(cargo_command(target, ["pgo_train"], generate, work / "build"), cwd=ROOT, check=True)
    suffix = ".exe" if "windows" in target else ""
    trainer = work / "build" / target / "release" / f"pgo_train{suffix}"
    subprocess.run([str(trainer), *training_arguments(ROOT)], cwd=ROOT, check=True)
    subprocess.run([profdata, "merge", "-o", str(merged), str(work / "raw")], check=True)
    use = f"-Cprofile-use={merged}"
    subprocess.run(cargo_command(target, args.bin or ["neser", "n64_run"], use, target_dir), cwd=ROOT, check=True)
    print(f"built into {target_dir / target / 'release'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
