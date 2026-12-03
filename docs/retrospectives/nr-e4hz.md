# nr-e4hz — retrospective

- **Implementer:** Shadowcat
- **Date:** 2026-12-03
- **PR:** see the bead's closing reason

## Tracing under Mesen2's NMI rule still needs a source patch to `timing_trace`

**What happened.** The bead is measured with `compare_mesen2 --neser-arg=--nes-debug-nmi-rule=mesen2`. Finding the CPU divergence needed `timing_trace nmi`/`exec` under the same rule, and `timing_trace` still has no switch for it. I patched `BranchNmiRule`'s `#[default]` (which the config default reads) and `Cpu::new` for every trace build, and reverted both before committing.
**Why.** The prevention recorded in nr-0njv (a `--nes-debug-nmi-rule` argument on `timing_trace`) has not been built, and no open bead tracks it.
**Cost.** Three extra rebuilds and the care of keeping a debug patch out of the commits; no wrong turn this time, because nr-0njv's file said where the config default lives.
**Prevent by.** The `--nes-debug-nmi-rule` argument on `timing_trace` that nr-0njv proposes, named in `scripts/reference_capture/README.md`, "Tracing against Mesen2".
**Seen before.** nr-0njv.

## The local MesenCE checkout is not the Mesen2 that makes the reference captures

**What happened.** To explain why Mesen2 drew backdrop where NESER drew stale background on line 238, I read `~/repos/MesenCE/Core/NES/NesPpu.cpp`. There, nothing shifts the background shifters while rendering is off and the high plane shifts in 1s, which cannot produce the capture. Upstream `SourMesen/Mesen2` `NesPpu.cpp` (2.1.1-era) shifts on every visible dot whatever the rendering state and shifts in 0s for both planes, which matches the capture. The two files also disagree on the `$2004` sprite-fetch read.
**Why.** MesenCE's PPU was rewritten after 2.1.1, as nr-hzgo found; the capture binary is 2.1.1.
**Cost.** About twenty minutes reasoning about code the reference binary does not run, and one throwaway experiment.
**Prevent by.** nr-hzgo's prevention, which no open bead tracked: `nes-hardware-research`, step 4, now says to read the 2.1.1-era file (`git -C ~/repos/MesenCE show ad548465:Core/NES/NesPpu.cpp`, or upstream `SourMesen/Mesen2`), not MesenCE's head. Changed in this PR, as CLAUDE.md's Retrospectives rule asks.
**Seen before.** nr-hzgo.
