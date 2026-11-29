# nr-cniu — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3437

## Eight VRC4 verification ROMs timed out once the mapper honoured their headers

**What happened.** The full gate failed 38 `test_mv_m021_*`, `m023_*` and `m025_*` tests. Each one timed out on the first `$6000` status-byte check. Their defs set `PRG_RAM_SHIFT = 0 ; No PRG-RAM for test`, while `common/shell.s` enables PRG-RAM and writes its status byte at `$6000`. The mapper's fixed 8 KiB store had answered regardless of the NES 2.0 header, so the ROMs had never been tested against what they declared.
**Why.** The defs were written with the header byte copied from a template that meant "this aspect does not test PRG-RAM", not "the board has none". m022.0, m024.0, m026.0 and m019.0 already say `PRG_RAM_SHIFT = 7 ; 8KB for status byte protocol`.
**Cost.** One full-gate run (about 10 minutes), plus finding the cause in the defs.
**Prevent by.** `mapper-verification-roms` step 5: a ROM that uses the `$6000` status-byte protocol must declare PRG-RAM in its header (`PRG_RAM_SHIFT >= 7`). A unit test over `defs/*.inc` could fail any defs file that lacks `CONSOLE_VERIFICATION = 1` and has `PRG_RAM_SHIFT = 0`.
**Seen before.** none found

## Rebuilding verification ROMs changes about 1000 code bytes, not just the edited header byte

**What happened.** After the defs change, `make -j8` in `roms/nes/automated_tests/mapper_verification` rewrote unrelated m001.5, m002.* and m003.* binaries (m002.0 differed already at byte 5, the PRG size), so I reverted them. A serial `make -B` of only the 38 VRC4 targets with cc65 V2.18 changed about 1000 code bytes per ROM besides header byte 10. The committed VRC4 binaries date from April (96f09e58), and shared `common/`/`tests/` sources have changed since (for example nr-x74 and nr-9h6 in September). CI runs the committed `bin/` files and never rebuilds them.
**Why.** Not established whether the drift comes from sources changed since without a rebuild, from a different cc65 version, or from both. Why the parallel make clobbered m002.0 was not established either.
**Cost.** About 15 minutes comparing binaries and choosing between a full rebuild and a header-byte patch.
**Prevent by.** A check in the gate that rebuilds the suite into a temporary directory and diffs it against `bin/`, with the expected cc65 version pinned in the Makefile's tool check. Until then, the `mapper-verification-roms` skill's step 8 should say to build only the affected targets, serially (`make -B <target>`), never `make -j`.
**Seen before.** none found

## The spec read for "is the RAM fixed?" missed VRC2's $6000 latch

**What happened.** The plan concluded that none of the seven boards needs `$6000` without RAM. The cold review found NESdev's VRC2 line, "CPU $6000-$6FFF: 1 bit latch, or 8 KiB PRG RAM bank (optional)". Contra (J) and Ganbare Goemon 2 (J) lock without that read-back, and their database rows say no PRG-RAM, so the refactor would have stopped both from booting.
**Why.** My research grepped each NESdev page for "PRG RAM"/"$6000" lines. I fetched the VRC6, N163, 254 and 347 pages but not VRC2/VRC4, and the latch line does not say "PRG RAM" first.
**Cost.** One review round, one fix commit and one more full gate.
**Prevent by.** A plan that takes RAM away from a board fetches every affected mapper's NESdev page and reads its whole `$6000-$7FFF` memory-map entry, not keyword hits. `produce-bead`'s plan heading *Known traps* is where a `.cerebro/traps.md` entry ("removing PRG-RAM can expose a latch or register that RAM was shadowing; VRC2's Microwire latch is one") would surface it.
**Seen before.** nr-i2x (the same database-row "no PRG-RAM" path exposing hidden behaviour)
