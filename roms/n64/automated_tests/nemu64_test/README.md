# nemu64-test

`n64-systemtest.z64` is [thelemmy/nemu64-test](https://github.com/thelemmy/nemu64-test) (MIT,
see `LICENSE`), built from commit `9a8b9f7d94ee2f6f57d7feed70c98c22cdc30e6c` with `nust64` 0.4.1 on nightly-2026-07-16:

```sh
cargo +stable install nust64 --version 0.4.1 --locked
cargo run --release
```

The ROM prints `Running <test>...` and each failure through ISViewer, and ends with
`Finished in ... Base: Failed N of M tests`.

- `cp0_tests.txt`: the tests of the groups the CPU's CP0 work owns (nr-qwhh.3): address errors,
  exception instructions, the cache tests (nr-qwhh.13, nr-tdsc), jumps, overflow, privilege, startup, TLB (32 and 64 bit), traps,
  arithmetic, COP0, COP unusable and reverse-endian mode. One name per line.
- `memory_map_tests.txt`: the tests of the memory map's groups (nr-qwhh.5): cartridge reads,
  writes and PI DMA to RDRAM, MI repeat mode, PIF RAM, RDRAM and its registers, and SP memory
  accesses (not the RSP's DMA, which is nr-qwhh.6's). Startup is in the list above.
- `known_failures.txt`: the tests of those two lists that still fail, each with the bead that owns the
  fix (`<bead><TAB><name>`). `src/n64/integration_tests/nemu64.rs` fails when a listed test passes
  (remove it here) and when an unlisted one fails.

The other groups (RSP, RDP, SP registers and DMA) belong to later beads and are not asserted.
