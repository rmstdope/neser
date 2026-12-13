# nr-99pa.15 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-13
- **PR:** #3763

## Pre-decoding the RSP's IMEM bought far less than the research document estimated

**What happened.** `docs/n64/performance-architecture.md` 8.1.1 expected the pre-decoded RSP to be
"at least as large a win" as SIMD. Built as the bead describes, the first two forms made the RSP
slower; the one that ships takes 7 to 12% less RSP time in Chrome and none natively in
`n64_bench`.

**Why.** The estimate counted everything outside the vector unit as fetch and decode that
pre-decoding could remove. MIPS fields are a few shifts, which the host does beside the rest.
Nobody had measured the decode on its own.

**Cost.** About two hours of throwaway prototypes before a plan could be written.

**Prevent by.** `.claude/skills/write-bead/SKILL.md`: a bead whose acceptance is a speed gain
names the measurement the estimate rests on, or says it is unmeasured.

**Seen before:** nr-99pa.14 (the decoded entry alone gained nothing for the CPU), nr-99pa.13.

## The same code timed 3 to 6% apart in two binaries

**What happened.** Replaying one recording through `neser::n64::rsp::replay` from a small example
showed 3 to 6% less RSP time natively than main's build, three runs each, alternating.
`n64_bench --rsp`, two runs each, showed none.

**Why.** Not established. Both call the same library code; they differ in the binary that fat LTO
builds around it.

**Cost.** The native gain cannot be claimed, and the pull request has to explain both figures.

**Prevent by.** `docs/n64/performance-architecture.md` 2.4: say that a native difference of a few
percent in `n64_bench` can come from how the binary was compiled, so it is confirmed by the browser
figure or by a second binary before it is believed.

**Seen before:** none found.
