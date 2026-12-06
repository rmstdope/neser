# nr-gk8b — PPUDATA read buffer differs from Mesen2 on m004.0

## What happened
`timing_trace io` on `m004.0.nes` differed from Mesen2 in one value: line 114046, the first
`R $2007` after `W $2006 24 / 0F` (clk=863633) returned `00` in NESER and `20` in Mesen2.

## Why
The buffer logic is the same in both and matches NESdev "PPU registers" (PPUDATA read: a read
below $3F00 returns the buffer and refills it from v; `$2006` writes leave it alone). The
buffer held the byte at $2C10, read by the ROM's earlier `R $2007` pair at clk 833776/833780
under the `$A000 = 00` arrangement (the ROM's `$200F`=AA / `$240F`=BB probe shows 0 is the
arrangement where `$2000` and `$2800` share a table). That cell is in the nametable bank the
ROM's power-on clear misses: the clear writes 2048 `20`s from `$2000`, which under the
iNES header's horizontal arrangement all land in one bank. Mesen2 reads `20` in all of
`$2010/$2410/$2810/$2C10` by frame 10 (probe via `emu.memType.nesPpuMemory`), so its MMC3
starts with the other arrangement; NESER starts with the header's, and the other bank holds
its power-on value, 0. NESdev "MMC3" gives `$A000` no power-on value, so the arrangement
before the first `$A000` write is unspecified and the ROM reads an unwritten cell.

## Cost
One investigation; no code change. Verdict: NESER-correct (a read of unwritten, unspecified
state). Not changed, since honouring the header is what hardware boards with fixed wiring and
every other mapper do. `test_ppudata_first_read_after_address_write_returns_the_stale_buffer`
pins the buffer behaviour the bead asked about.

## Prevent by
A verification ROM that reads nametable RAM should write the cell first. Not established:
whether the ROM's read of $2C10 is intended to check anything (it is the `$2007` auto-increment
probe), so no ROM change is made here.

## Seen before
nothing like it yet
