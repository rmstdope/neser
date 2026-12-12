# nr-99pa.10.4 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-12
- **PR:** #3753

## The game jam's title mask failed again on a timing change

**What happened.** `CI=1 cargo test --release --lib -- n64::integration_tests::homebrew` failed in
`the_game_jams_eeprom_save_is_found_again_on_the_next_boot` with 298 differing pixels: the random
title character drawn after this change was a dinosaur whose tail reaches past the mask that
nr-99pa.10.3 had widened.
**Why.** The test compares two boots whose characters are drawn from the RDP clock, and the mask is
fitted to the characters seen so far.
**Cost.** A second full run of the homebrew tests and two temporary dumps of the screens, about half
an hour.
**Prevent by.** `src/n64/integration_tests/homebrew.rs` comparing only what no character can cover
(the title words and the side margins), or making both boots draw the same character; a bead for
whoever next touches the test. Running the CI command from the plan's *Validation*, as nr-99pa.10.3
advised, did catch it before hand-over.
**Seen before:** nr-99pa.10.3, nr-99pa.10.2, nr-dcce.

## A test ROM zeroes the cartridge timing registers, which the write busy formula relied on

**What happened.** nemu64-test's `cart-writing: check PI.STATUS IOBUSY` failed once a status read
cost 22 cycles: the ROM leaves every PI domain register 0, so a cartridge write was busy for 9
cycles. The formula also gave 176 RCP cycles for a retail header where the hardware measures 134.
**Why.** The busy time had no fixed part and no measurement behind it.
**Cost.** One temporary trace of the writes.
**Prevent by.** nr-99pa.10.5 running `./scripts/test-dir.sh src/n64` right after its first cost goes
in, as nr-99pa.10.3 advised.
**Seen before:** nr-99pa.10.3 (the same test, the same 9-cycle busy time).
