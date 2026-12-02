# nr-0hbd — retrospective

- **Implementer:** Nightcrawler
- **Date:** 2026-12-02
- **PR:** #3556

## A game-state drift with identical NMI clocks and identical RAM, and no tool to look further

**What happened.** The bead read Gauntlet's wrong attract-demo maze as a timing drift and named the
NMI clock log and a RAM comparison as the next step. Under `--nes-debug-nmi-rule mesen2`, the NMI
clock log (`timing_trace nmi`, with a local patch to set the rule) matched Mesen2 at all 2400 entries.
CPU RAM dumped at every NMI entry by both emulators also matched, except for three stack-page bytes,
two of which began to differ at NMIs 2344 and 2377. The only way forward was a per-instruction trace
of A/X/Y/P/SP over NMIs 2343–2345. It found the first differing value at an `LDA $2007` of `$2FE3`:
NESER's MMC3 `$A000` write had overridden the board's hardwired four-screen VRAM, so nametable 3
aliased another one. None of the three tools was in the repository. I wrote each as a throwaway
patch: an NMI-rule override and a RAM dump in `src/platform/timing_trace.rs` (which needed
`Bus::cpu_ram_ref`, `#[cfg(test)]` only), plus two variants of the Mesen2 Lua scripts.

**Why.** `timing_trace` always runs NESER's default NMI rule, and it writes only `pc`/`clk`. The
README's "Tracing against Mesen2" stops at clocks, so a divergence that runs through a value read
from hardware, with timing unchanged, is invisible to every documented tool. nr-046 had already
built a RAM-at-NMI dump by hand for the same reason.

**Cost.** About 30 minutes writing and debugging throwaway diagnostics. A `ram=`/register column
in the existing traces would have made it a few minutes.

**Prevent by.** Give `timing_trace` and its Lua partners (`scripts/reference_capture/`) a
`--nmi-rule` option, a RAM-at-NMI mode and register columns in the exec trace (Mesen2 omits P's
bit 5; NESER prints the registers after an instruction, Mesen2 before), and add a step to the README's
"Tracing against Mesen2": if clocks and RAM match, trace registers, since the drift came through a
hardware read (`$2007`, `$2002`, a mapper register).

**Seen before.** nr-046 (RAM dumped at every NMI by a hand-written Mesen2 Lua script), nr-4lq.
