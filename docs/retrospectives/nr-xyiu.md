# nr-xyiu — retrospective

- **Implementer:** Shadowcat
- **Date:** 2026-12-02
- **PR:** #3557

## A log window chosen by NMI entry number missed the frame it was meant to cover

**What happened.** The Three Stooges first differs at frame 1135. I logged the CPU's PPU and
mapper writes between NMI entries 1131 and 1137 and found nothing: that window was at CPU clock
~44.1M, while frame 1135 is at ~33.8M (1135 × 29780.5). The game runs with NMI disabled for long
stretches, so NMI entry *n* drifts hundreds of frames away from frame *n*.

**Why.** `scripts/reference_capture/README.md` "Tracing against Mesen2" says to compare by NMI entry
or by clock, never per frame event, but it never says how to turn a checkpoint frame number from
`compare_mesen2` into a window. NMI entry number looks like the natural mapping, and it is wrong
whenever a game turns NMI off.

**Cost.** Two wasted Mesen2 and NESER log runs, about 15 minutes.

**Prevent by.** In `scripts/reference_capture/README.md` "Tracing against Mesen2", one line: a frame
number N from `compare_mesen2` is at CPU clock ≈ N × 29780.5 (NTSC). Pick the NMI entries from the
NMI clock log by that clock, never by N.

**Seen before.** none found

## The tracing kit has no register-write log, so every cause needed throwaway patches

**What happened.** The NMI log and exec trace found *where* Blades of Steel and Mortal Kombat
Trilogy drift (a branch on a `$4017` / `$4015` read), but not *why*. Each cause needed a log of
register reads and writes with clock and value on both sides: an ad-hoc Mesen2 Lua script, and an
`eprintln!` patched into `Cpu::read`/`Cpu::write` in a throwaway `timing_trace` build (rebuilt three
times, about 5 minutes each). The same log found the Three Stooges `$2007` write during rendering.

**Why.** `timing_trace` writes only `nmi` and `exec` traces. Nothing logs bus accesses with values,
which is the step after "which instruction branched differently".

**Cost.** About 20 minutes of rebuilds, plus the risk of committing a patched file (each patch was
reverted with `git checkout` straight after the build).

**Prevent by.** A `timing_trace io --from-clock A --to-clock B` mode that writes `R|W <addr> <value>
clk=<clock>` for `$2000-$4017` and mapper writes, with its Mesen2 twin in
`scripts/reference_capture/`, both in the format `diff_timing_traces` reads. Also a
`--nes-debug-nmi-rule` argument for `timing_trace`, so a Mesen2-rule trace no longer needs a
rebuild that edits `BranchNmiRule`'s default.

**Seen before.** none found
