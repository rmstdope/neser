# nr-dcce — a merged change turned a test red that CI never ran

## What happened
nr-dcce made DPC_CLOCK advance. `homebrew::the_game_jams_eeprom_save_is_found_again_on_the_next_boot` compared the title frame of two boots pixel for pixel; after the change they differed in the title's character (5,655 px). It merged green and failed only at verification.

## Why
libdragon's `getentropy` mixes DP_CLOCK into its entropy pool on purpose, and the game picks its title character from it. With the clock stuck at 0 the character was constant; with a live clock the boot that reads a save takes different time and draws another character. CI's rust-test-run jobs never run `scripts/fetch_n64_homebrew.sh`, so the homebrew tests skip themselves there.

## Cost
A failed verification and a second producer pass.

## Prevent by
Run `scripts/fetch_n64_homebrew.sh` and `cargo test --release --all-features --lib n64::integration_tests::homebrew` before handing over any change to RCP/CPU timing. CI fetching the game and treating the skip as a failure is Psylocke's proposed follow-up task.

## Seen before
Nothing like it yet.
