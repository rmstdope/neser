# nr-n6se — a test that had never run against its mapper sat behind a stale ROM

- **Implementer:** Wolverine
- **PR:** #3798

## What happened

Rebuilding the 210 stale mapper verification ROMs turned `m009.0` red: `test_prg_banking.s` checks
a second switchable 8 KiB slot by default, and MMC2 has one. nr-x0zt had seen the failure and read
it as a committed ROM that could not be reproduced.

## Why

A change to a shared source under `tests/` added checks for every 8 KiB mapper, and only the ROMs
rebuilt with it ever ran them. The others kept passing on their old binaries.

## Cost

Small: one flag in `defs/m009.0_defs.inc` and one frame CRC (`m045.0`, a second marker from
nr-x0zt's nametable write).

## Prevent by

`scripts/check_mapper_roms.py`, now in the gate and CI, with the `mapper-verification-roms` skill's
step 8 saying to rebuild and commit every ROM a shared source reaches.

## Seen before

`nr-q969`, `nr-x0zt`, `nr-cniu`.
