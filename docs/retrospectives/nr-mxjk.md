# nr-mxjk — retrospective

- **Implementer:** Bishop
- **Date:** 2026-11-29
- **PR:** #3450

## A Mesen2 behaviour was quoted as agreeing with the change when its reset state disagreed

**What happened.** I read Mesen2's `JyCompany.h` for the `$D003` write handler (`_chrBlockMode = (value & 0x20) == 0`). From that alone I concluded that Mesen2 masks CHR to 256 KiB at power-on, and wrote it into the bug note and the PR body as support for wiring the CHR half of `$D003`. The cold review asked whether that was true. The same file's `Reset()` sets `_chrBlockMode = false`, so Mesen2 leaves CHR unmasked until the first `$D003` write. As built, the change would have masked CHR on 90/160/209/211 games that never write `$D003`, where Mesen2 does not, and no golden in `roms/` could have caught it.
**Why.** A register's write path tells you what one write does. Its power-on state lives in the constructor or reset, and I did not read that. The spec page does not give `$D003`'s power-on value, so "register value 0" was an assumption, not the spec.
**Cost.** One review round: I removed the CHR half and its test, filed nr-zugk, and corrected the bug note and the PR body.
**Prevent by.** `nes-hardware-research`, step 4 (Mesen2 as implementation reference): when a Mesen2 register's behaviour is cited, read its value in the mapper's `Reset()`/`InitMapper()` as well as the write handler, and treat a register whose power-on value the spec does not give as a decision to state in the bead, not as zero.
**Seen before.** none found
