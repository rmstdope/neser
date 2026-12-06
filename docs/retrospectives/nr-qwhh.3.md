# nr-qwhh.3 retrospective

- **The test ROMs depend on the boot's leftovers, not just the architecture.** Krom's exception ROMs
  print `before` values and expect the state IPL3 leaves: Status 0x241000E0 (CU1, FR, 64-bit
  addressing), Cause.CE = 3, EPC/ErrorEPC/BadVAddr all ones, Context 0x007FFFF0, and a TLB no
  access matches. A TLB of zeroed entries matches VPN 0, so the first miss came back as
  "invalid" (vector 0x180) instead of a refill (0x80). The reference screenshots next to each ROM's
  source in PeterLemon/N64 are the hardware's answer; compare against them, not just PASS/FAIL.
- **Read the ROM's end marker from its output, not from memory.** nemu64-test ends with
  `Finished in ...`, not `Done! Tests:`; waiting for the wrong string ran the whole instruction
  budget and looked like a hang.
- **Ratchet instead of a blanket assertion** when a suite mixes groups of several beads:
  `known_failures.txt` names each remaining failure and its owning bead, and a test that starts
  passing fails the run until it is removed from the list.
