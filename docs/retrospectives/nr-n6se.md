# nr-n6se — a test that had never run against its mapper sat behind a stale ROM

- **Implementer:** Wolverine
- **PR:** #3798

## What happened

Rebuilding the 210 stale mapper verification ROMs turned `m009.0` red: `test_prg_banking.s` checks
a second switchable 8 KiB slot unless a defs file says otherwise, and MMC2 has one slot. nr-x0zt
had seen the failure and read it as a committed ROM that could not be reproduced.

## Why

`be3fd64e` (2026-03-18) replaced the test's `.if MAPPER_NUM <> 9` guard with the flag
`SKIP_SECOND_PRG_8K_SLOT_TESTS` and did not set it in `m009.0_defs.inc`. The `m009.0` ROMs were
last built the day before, so they kept passing.

## Cost

Small: one flag in `defs/m009.0_defs.inc` and one frame CRC (`m045.0`, a second marker from
nr-x0zt's nametable write).

## Prevent by

`scripts/check_mapper_roms.py`, now in the gate and CI, with the `mapper-verification-roms` skill's
step 8 saying to rebuild and commit every ROM a shared source reaches.

## Seen before

`nr-q969`, `nr-x0zt`, `nr-cniu`.
