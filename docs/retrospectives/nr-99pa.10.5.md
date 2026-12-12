# nr-99pa.10.5 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-12
- **PR:** #3754

## A cycle test had never run the instruction it named

**What happened.** `tests_uncached`'s "an FPU load too" failed once a load after a load cost a
cycle more: it was still running the LW of the assertion before it. Its `Rig::cycles` writes the
program to RDRAM and warms the I-cache, which keeps a line it already holds, so every second
program of a test ran the first. LWC1 had COP1 unusable and would have trapped.
**Why.** `warm_icache` fetches, and a fetch of a valid line reads no memory.
**Cost.** One temporary trace of the instructions.
**Prevent by.** `Rig::cycles` now flushes the caches first. A new rig that writes a program over
an old one through the bus needs the same.
**Seen before:** nothing found.

## The game jam's title mask failed on a timing change, a fourth time

**What happened.** A tall character reached above the mask's top, behind the title's words.
**Why.** The mask was fitted to the characters seen so far.
**Cost.** Two runs of the release homebrew tests and a dump of the screens, about 20 minutes.
**Prevent by.** Done as nr-99pa.10.4 proposed: only the margins beside the character's column are
compared.
**Seen before:** nr-99pa.10.4, nr-99pa.10.3, nr-99pa.10.2, nr-dcce.

## The benchmark's report cannot show a part's own effect

**What happened.** The interlocks lower the instructions per frame by 2%, which the report's
one decimal ("0.8 M") hides. The three commits were built again with `report.rs` patched to two
decimals and run once more.
**Why.** `src/n64/bench/report.rs` prints millions with one decimal.
**Cost.** About 30 minutes, on top of five full runs.
**Prevent by.** Two decimals in *Waiting in idle loops*, agreed by the navigator or filed as a
bead, since it changes what the report prints.
**Seen before:** nr-99pa.10.2, .10.3 and .10.4 each patched it for their figures.

## Under load, a nine-minute wait loop outlived the tool call

**What happened.** With the load average near 190 (other agents building), a loop of nineteen
`bd heartbeat; sleep 30` rounds passed the 600-second tool limit and went to the background,
several times over, and the full gate took about an hour and a half.
**Why.** Each round took far longer than its 30 seconds; the loop counted rounds, not time.
**Cost.** A few stray background commands and their notices.
**Prevent by.** Bounding a wait loop by `$SECONDS` rather than by rounds, in `produce-bead`'s
*Waiting, without ending your run*.
**Seen before:** not established.
