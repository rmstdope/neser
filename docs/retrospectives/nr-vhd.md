# nr-vhd — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-02
- **PR:** (this pull request)

## The failed verification blamed the SPC7110; the cause was a reset that kept WRIO

**What happened.** The verifier's Far East of Eden Zero run stalled on the first story box and
suggested the decompression status, the data-ROM ports or the RTC. All three were innocent. The
loop was a wait on the V counter read through `$2137` (SLHV), which latches only while WRIO
(`$4201`) bit 7 is set. The game's built-in self-test writes `$00` to `$4201`; `Snes::reset` did
not restore it, so after the hard reset the player does next the latch stayed shut and the V
counter read a constant `$E7` for ever. Hardware's reset value is `$FF` (fullsnes "4201h - WRIO").

**Why.** `Snes::reset` carried a comment that neither reset path re-initialises PPU or input
registers; nobody had a game that needed it until this one's boot flow (self-test, reset, play).

**Cost.** One failed verification round and a long hunt: a scripted-input run of the ROM, a
register trace of the chip (showing multiplies and divides correct), WRAM watchpoints on `$1667`,
and a disassembly of the wait loop, before the V reads in the trace showed `E7/E6` repeating.

**Prevent by.** For a game that "hangs" with the CPU alive, disassemble the loop first and trace
the registers it reads, not the new subsystem's. A temporary `#[ignore]` test driving the real ROM
with scripted input and a reset (`runner_console` plus `set_button`/`reset`) reproduced it in
minutes; the verification skill could point at that recipe.

**Seen before.** none found.
