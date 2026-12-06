"""Diff a NESER timing trace against Mesen2's and name the first divergent line.

The traces come from `timing_trace` (NESER) and `scripts/reference_capture/mesen2_nmi_clock.lua`
or `mesen2_exec_trace.lua` (Mesen2): one line per NMI entry (``nmi=<n> pc=<hex> clk=<dec>``) or
per instruction (``pc=<hex> clk=<dec>``). Lines are compared by ordinal. The baseline is the
expected clock offset: the first pair's by default, or ``--baseline``. The first
divergence is the first line where the PC (or NMI number) differs, or where the offset leaves
the baseline and stays off it.

In an exec trace, an offset that leaves the baseline for one line and comes straight back
is a *stamp difference*, not a divergence; in an NMI log a line is a frame, so there it is
one. A stall that falls on an instruction boundary (NES OAM DMA, SNES DRAM refresh) can be
charged by one emulator to the instruction before the boundary and
by the other to the one after it. The totals still agree. These lines are listed, never
failed. See scripts/reference_capture/README.md, "Tracing against Mesen2".

Two more line kinds come from ``timing_trace io`` / ``mesen2_io_trace.lua`` and
``timing_trace ram`` / ``mesen2_ram_dump.lua`` (nr-bxlv): ``R|W <addr> <value> clk=<dec>``, one
per register or mapper access, and ``nmi=<n> clk=<dec> ram=<hex>``, CPU RAM at an NMI entry.
They are diffed the same way, and a divergence names the access or the first RAM address whose
value differs.

Usage::

    python -m scripts.diff_timing_traces neser.txt mesen.txt [--context 5] [--baseline N]

The baseline is the first pair's offset unless ``--baseline`` gives it, so a drift before
the first line is invisible without it.

Exit status: 0 when the traces match, 1 at a divergence, 2 when a file cannot be read or
holds no trace lines.
Lines that are not trace lines are ignored.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections.abc import Iterable
from dataclasses import dataclass, field
from typing import NamedTuple

_LINE = re.compile(r"^(?:nmi=(\d+) )?pc=([0-9A-Fa-f]+) clk=(\d+)\s*$")
_IO_LINE = re.compile(r"^([RW]) ([0-9A-Fa-f]{4}) ([0-9A-Fa-f]{2}) clk=(\d+)\s*$")
_RAM_LINE = re.compile(r"^nmi=(\d+) clk=(\d+) ram=((?:[0-9A-Fa-f]{2})*)\s*$")


class Line(NamedTuple):
    """One trace line: the instruction's address, its clock, and the NMI number if any."""

    pc: int
    clk: int
    nmi: int | None
    # "pc" for an instruction or NMI line, "R"/"W" for an io line (``pc`` is its address and
    # ``value`` the byte), "ram" for a RAM dump (``ram`` is its bytes).
    kind: str = "pc"
    value: int | None = None
    ram: bytes | None = None


def parse_lines(lines: Iterable[str]) -> list[Line]:
    """Parse every trace line, dropping anything else (load messages, blank lines)."""
    parsed = []
    for line in lines:
        text = line.strip()
        io_match = _IO_LINE.match(text)
        if io_match:
            kind, addr, value, clk = io_match.groups()
            parsed.append(Line(int(addr, 16), int(clk), None, kind, int(value, 16)))
            continue
        ram_match = _RAM_LINE.match(text)
        if ram_match:
            nmi, clk, ram = ram_match.groups()
            parsed.append(Line(0, int(clk), int(nmi), "ram", None, bytes.fromhex(ram)))
            continue
        match = _LINE.match(text)
        if match:
            nmi = int(match.group(1)) if match.group(1) is not None else None
            parsed.append(Line(int(match.group(2), 16), int(match.group(3)), nmi))
    return parsed


@dataclass
class DiffResult:
    """The baseline offset, the first divergence (index, why) if any, and the stamp differences."""

    baseline: int
    compared: int = 0
    divergence: int | None = None
    reason: str = ""
    stamp_differences: list[int] = field(default_factory=list)


def diff_traces(a: list[Line], b: list[Line], baseline: int | None = None) -> DiffResult:
    """Compare two non-empty traces line by line.

    ``baseline`` is the expected clock offset; by default the first pair's. Pass it when the
    trace may start after a drift: 0 for the NES, or the offset of an ``exec --from-nmi 0``
    trace for the SNES.
    """
    result = DiffResult(baseline=a[0].clk - b[0].clk if baseline is None else baseline)
    for index, (left, right) in enumerate(zip(a, b, strict=False)):
        result.compared = index + 1
        if left.nmi != right.nmi:
            return _diverge(result, index, f"nmi {left.nmi} vs {right.nmi}")
        mismatch = _content_mismatch(left, right)
        if mismatch:
            return _diverge(result, index, mismatch)
        offset = left.clk - right.clk
        if offset == result.baseline:
            continue
        # One NMI-log line is a whole frame, so an excursion there is a real late entry.
        following = index + 1
        is_exec = left.nmi is None
        if is_exec and following < min(len(a), len(b)) and a[following].clk - b[following].clk == result.baseline:
            result.stamp_differences.append(index)
            continue
        return _diverge(result, index, f"clock offset {result.baseline} -> {offset}")
    if len(a) != len(b):
        shorter = "second" if len(a) > len(b) else "first"
        return _diverge(result, min(len(a), len(b)), f"the {shorter} trace ends here")
    return result


def _content_mismatch(left: Line, right: Line) -> str:
    """Why two lines at the same ordinal differ in what they say (not when); "" if they agree."""
    if left.kind == "ram" and right.kind == "ram":
        a, b = left.ram or b"", right.ram or b""
        differing = [i for i in range(max(len(a), len(b))) if a[i : i + 1] != b[i : i + 1]]
        if not differing:
            return ""
        first = differing[0]
        return f"ram ${first:04X}: {_byte_at(a, first)} vs {_byte_at(b, first)} ({len(differing)} bytes differ)"
    if left.kind != right.kind or left.pc != right.pc:
        if "pc" == left.kind == right.kind:
            return f"pc {left.pc:06X} vs {right.pc:06X}"
        return f"{_what(left)} vs {_what(right)}"
    if left.value != right.value:
        return f"{left.kind} ${left.pc:04X} value {left.value:02X} vs {right.value:02X}"
    return ""


def _byte_at(data: bytes, index: int) -> str:
    return f"{data[index]:02X}" if index < len(data) else "--"


def _what(line: Line) -> str:
    return f"{line.kind} ${line.pc:04X}" if line.kind in ("R", "W") else line.kind


def _diverge(result: DiffResult, index: int, reason: str) -> DiffResult:
    result.divergence = index
    result.reason = reason
    return result


def _format(line: Line | None) -> str:
    if line is None:
        return "<end of trace>"
    if line.kind in ("R", "W"):
        return f"{line.kind} {line.pc:04X} {line.value or 0:02X} clk={line.clk}"
    if line.kind == "ram":
        return f"nmi={line.nmi} clk={line.clk} ram=<{len(line.ram or b'')} bytes>"
    nmi = f"nmi={line.nmi} " if line.nmi is not None else ""
    return f"{nmi}pc={line.pc:06X} clk={line.clk}"


def format_report(a: list[Line], b: list[Line], result: DiffResult, context: int) -> str:
    """A one-line verdict, and at a divergence both traces side by side around it."""
    stamps = ""
    if result.stamp_differences:
        shown = ", ".join(str(index + 1) for index in result.stamp_differences[:10])
        more = " ..." if len(result.stamp_differences) > 10 else ""
        stamps = f" ({len(result.stamp_differences)} one-line stamp differences: lines {shown}{more})"
    if result.divergence is None:
        return f"match: {result.compared} lines, clock offset {result.baseline} throughout{stamps}"

    at = result.divergence
    lines = [f"first divergence at line {at + 1}: {result.reason}{stamps}"]
    for index in range(max(0, at - context), min(max(len(a), len(b)), at + context + 1)):
        left = a[index] if index < len(a) else None
        right = b[index] if index < len(b) else None
        offset = f"offset {left.clk - right.clk}" if left and right else ""
        marker = ">" if index == at else " "
        lines.append(f"{marker} {_format(left)} | {_format(right)} | {offset}".rstrip(" |"))
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("first", help="NESER's trace (timing_trace --out)")
    parser.add_argument("second", help="Mesen2's trace (TRACE_OUT)")
    parser.add_argument("--context", type=int, default=5, help="lines shown around a divergence")
    parser.add_argument(
        "--baseline",
        type=int,
        help="expected clock offset (default: the first pair's); 0 on the NES, the "
        "offset of an `exec --from-nmi 0` trace on the SNES",
    )
    args = parser.parse_args(argv)

    traces = []
    for path in (args.first, args.second):
        try:
            with open(path, encoding="utf-8") as handle:
                lines = parse_lines(handle)
        except (OSError, UnicodeDecodeError) as error:
            print(f"cannot read {path}: {error}", file=sys.stderr)
            return 2
        if not lines:
            print(f"{path} has no trace lines", file=sys.stderr)
            return 2
        traces.append(lines)

    result = diff_traces(traces[0], traces[1], args.baseline)
    print(format_report(traces[0], traces[1], result, args.context))
    return 0 if result.divergence is None else 1


if __name__ == "__main__":
    sys.exit(main())
