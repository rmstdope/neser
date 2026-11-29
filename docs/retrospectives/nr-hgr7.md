# nr-hgr7 — retrospective

- **Implementer:** Storm
- **Date:** 2026-11-29
- **PR:** #3441

## The acceptance took the wrong side of a read-path disagreement

**What happened.** The bead asked for a bus-path test that "sees the prot_reg bank" at mapper 292's
$8000-$9FFF. In other words, it treated `read_prg` as the truth and the CPU bus as the bug. The
NESdev page for Mapper 292 says the opposite: PRG banking is plain MMC3, and its Errata says "the
PRG-ROM bank at CPU $8000-$9FFF is not determined by any extra register". The bus was right, and
`read_prg` and its two tests carried FCEUX's older model. The description had flagged that the
routing "should be confirmed against the spec first", but the acceptance line was already written
as if it had been.
**Why.** When the two read paths disagree, the earlier cases (199, 121) were bus bugs. The sweep
assumed this third case was one too, and wrote the acceptance before the spec check it called for.
**Cost.** One question to the navigator to replace the acceptance. Building it as written would
have put a spec violation on the CPU bus of a working game.
**Prevent by.** A refactoring or bug bead built on a disagreement between two implementations
names the specification's answer (page and revision) in its acceptance. Until someone checks, it
says "the side the spec backs", never one side. This belongs in the architect's filing step
(`.cerebro/cerebro/agents/architect.md`).
**Seen before.** none found.
