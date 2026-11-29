# nr-42pa — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-11-29
- **PR:** #3430

## The two PPU bus models were a dot apart, and nothing said so

**What happened.** The bead treated `rendering_bus_address` and the mapper hooks as two copies of one fact. They were not quite. The shadow was set on each fetch's first dot, and the mappers were told on the read dot. Unifying on the first dot (Mesen2's) failed `mmc3_test_2/4-scanline_timing` and its obsolete twin. Only a full release `nes::` run showed this. Unifying on the read dot passed everything.
**Why.** MMC3's IRQ timing in NESER is calibrated to the read-dot notification, while the nr-6wgi `$2007` behaviour was written against Mesen2's first-dot `_ppuBusAddress`. Neither doc named the other's dot.
**Cost.** One extra release build and suite run (about 8 minutes) before the plan could be written.
**Prevent by.** The `tick_bus` doc in `src/nes/ppu/ppu/tick.rs` now states which dot each fetch is driven on and why (the mmc3_test_2 measurement). A bead that moves a bus drive must run `cargo test --release --all-features --lib nes::integration_tests` before planning, not only `--skip-integration`.
**Seen before.** none found

## Notify-before-read was a contract no test pinned

**What happened.** The first green version notified the mapper after each fetch's CHR read. `tick_bus` ran after `tick_background`/`tick_sprites`. Every suite and the gate stayed green. The cold review found that mapper 165's deferred MMC2-style latch then reads the next tile's low plane from the stale bank.
**Why.** `Memory::read_chr` used to notify and read in one call, so the order was implicit. No mapper 165 ROM is in the integration suite, and the mapper's unit tests call the hooks directly.
**Cost.** One review round and a fix commit, plus a delta review.
**Prevent by.** `ppu::tests::test_every_rendering_fetch_reads_the_address_the_mapper_was_just_told` now pins the order and the address for every rendering fetch. A mapper whose hook side effect changes what `read_chr` returns needs a PPU-level test, not only a hook-level one.
**Seen before.** none found
