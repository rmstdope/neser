# nr-qwhh.24

## The bead's acceptance was larger than the one blocker it named

**What happened.** The bead named compressed ELF segments as why the Game Jam ROM did not boot. With
them loading, the game then needed a cartridge EEPROM, runs at about 60% of real time in a release
build, and its minigames are many menus deep.

**Why.** Nothing could be known past the first blocker until it was gone; "playable on the desktop"
was written into the same bead as the boot.

**Cost.** The bead went back to the navigator for scope with the boot done. Each headless attempt
at a minigame took 3 to 8 minutes, as `n64_run` only screenshots at the end of a run.

**Prevent by.** Filing "boots" and "is playable at speed" as separate beads when nobody has seen the
program run; a `n64_run` option for screenshots along one run.

**Seen before.** Not found in `docs/retrospectives/`.

## No MIPS toolchain for libdragon's compressors

**What happened.** The aPLib and Shrinkler tests needed libdragon's decompressors and compressed
streams. There is no MIPS gcc, and building libdragon's tools was refused by the session's
permission classifier.

**Why.** Downloaded code is not built unasked.

**Cost.** Writing test-side encoders and assembling the decompressors with LLVM by hand-rewriting
pseudo-instructions (`src/n64/boot_decompressors/README.md`).

**Prevent by.** Nothing needed unless the fixtures must be regenerated; then a MIPS toolchain.

**Seen before.** Not found.
