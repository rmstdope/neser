# nr-goip — retrospective

- **Implementer:** Bishop
- **Date:** 2026-12-02
- **PR:** #3555

## Ten of the bead's fifteen ROMs were the kept NMI rule again

**What happened.** The bead listed 15 ROMs as split-line rendering differences. After the pattern-fetch fix, 10 of them matched Mesen2 at all 12 checkpoints only under `--nes-debug-nmi-rule mesen2`, which means what still differs is the NMI-on-a-taken-branch rule the navigator kept (nr-046, nr-3wg, nr-nb0). I traced Shinobi's frame 1500 down to an NMI taken one instruction apart in a `LDA/BEQ` wait loop before I thought to rerun with the flag.
**Why.** The flag exists now (nr-dt39), and the README names it as the first step, but the sweep that produced this group (nr-tu3, then nr-9pn) measured under NESER's default rule alone. Its table therefore mixed decided differences with new ones.
**Cost.** One NMI-clock log and one exec trace on Shinobi (about 20 minutes), and a bead scoped at 15 ROMs whose real defect touched 5.
**Prevent by.** `compare_mesen2` could print a second verdict line per frame under `--nes-debug-nmi-rule=mesen2` whenever a frame differs (scripts/reference_capture/compare_mesen2.py). A sweep table would then carry both columns, and a bead would list only the ROMs that still differ under Mesen2's rule.
**Seen before.** nr-nb0 (same rediscovery, which led to the flag), nr-sjt, nr-3wg, nr-8px, nr-3jh.
