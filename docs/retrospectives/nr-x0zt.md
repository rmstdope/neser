# nr-x0zt — rebuilding mapper ROMs: `make -j` corrupts them, and stale `make` hides it

## What happened
I rebuilt every ROM with `make -k -j8` after changing `tests/test_nametable.s`. About 50 binaries came out linked with another mapper's defs; a later serial `make` saw them as up to date and left them. The fast gate stayed green because the ROMs run only in `integration_tests::mapper_tests`; the review found 49 failures there. Separately, rebuilding `m009.0.nes` and `m045.0.nes` from unmodified main sources fails its own combined test (m009 fails test 6 "Indep"), so the committed binaries are not reproducible from main.

## Why
`ROM_RULE`/`COMBINED_RULE` in the Makefile write the per-ROM defs into one shared `bin/obj/mapper_config.inc`, so parallel recipes overwrite each other. `make` then trusts timestamps. The m009/m045 binaries were built from other sources or a different toolchain than main's.

## Cost
Two review rounds' worth of rework; the PR now rebuilds only m004.0's two ROMs.

## Prevent by
Add `.NOTPARALLEL` or a per-ROM include dir to the Makefile; note "never `make -j`, and `rm -rf bin/obj` plus touch the changed source before rebuilding" in the `mapper-verification-roms` skill; run `integration_tests::mapper_tests` after any ROM rebuild. Follow-ups: other ROMs still have the unwritten refill read (nr-x0zt left them): `test_four_screen.s` (m099, m151), `test_exram.s`, `test_nt_from_chr.s`, and the nametable ROMs of every other mapper, whose rebuild needs the m009/m045 binaries made reproducible first.

## Seen before
nothing like it yet
