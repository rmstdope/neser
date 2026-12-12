# nemu64-test

`n64-systemtest.z64` is [thelemmy/nemu64-test](https://github.com/thelemmy/nemu64-test) (MIT,
see `LICENSE`), built from commit `9a8b9f7d94ee2f6f57d7feed70c98c22cdc30e6c` with `nust64` 0.4.1 on nightly-2026-07-16
(the toolchain its `rust-toolchain.toml` names), with the `timing` and `cycle` feature sets as well as
the default `base` (nr-99pa.10.1):

```sh
cargo +stable install nust64 --version 0.4.1 --locked
cargo run --release --features timing,cycle
```

The ROM's last lines say which sets it holds: `n64-systemtest 3.0.0 (base=1 timing=1 cycle=1
cp0-hazards=0)`. Built without `--features`, the same commit gives the earlier ROM byte for byte
(SHA-256 `e82d071444e886d27506a06cf974f8564cf816d2946e40a59eaf496f17b63977`); this one is
`a1737b7d988891040478077f889ac287d127f6e36850236b1e551cdf0b354b8a`.

The ROM prints `Running <test>...` and each failure through ISViewer, and ends with
`Finished in ... Base: Failed N of M tests`.

- `cp0_tests.txt`: the tests of the groups the CPU's CP0 work owns (nr-qwhh.3): address errors,
  exception instructions, the cache tests (nr-qwhh.13, nr-tdsc), jumps, overflow, privilege, startup, TLB (32 and 64 bit), traps,
  arithmetic, COP0, COP unusable and reverse-endian mode. One name per line.
- `memory_map_tests.txt`: the tests of the memory map's groups (nr-qwhh.5): cartridge reads,
  writes and PI DMA to RDRAM, MI repeat mode, PIF RAM, RDRAM and its registers, and SP memory
  accesses (not the RSP's DMA, which is nr-qwhh.6's). Startup is in the list above.
- `known_failures.txt`: the tests of the lists here that still fail, each with the bead that owns the
  fix (`<bead><TAB><name>`). `src/n64/integration_tests/nemu64.rs` fails when a listed test passes
  (remove it here) and when an unlisted one fails.

- `rsp_tests.txt`: the RSP's tests (nr-qwhh.6): every `RSP ...` test (scalar unit, vector unit and its
  per-opcode and accumulator tests, the reciprocal tables), every `SP ...` register, interrupt and
  semaphore test, and the `spmem: DMA ...` tests. `RSP STATUS: start-valid` is not in it: it only tests
  the RDP's freeze flag, which is nr-qwhh.7's.

- `rdp_tests.txt`: the RDP's interface and status tests (nr-qwhh.7).
- `timing_tests.txt`: the tests of the `timing` feature set (nr-99pa.10.1): the CPU's instruction,
  cache, uncached-access and interlock costs, Count, Random and Compare, and the RSP Timing tests.
- `cycle_tests.txt`: the tests of the `cycle` feature set (nr-99pa.10.1): a branch in a delay slot,
  an exception fired through CTC1, and self-modifying code within a basic block.

The timing tests of Count, Random, Compare, MTC0, likely branches and exceptions (nr-99pa.10.6), the cache line fills (nr-99pa.10.3), the multiply and
divide unit, the FPU's operations and its register dependencies (nr-99pa.10.2), and the cycle tests (nr-pbte)
pass. Most of the rest fail until nr-99pa.10's other parts (nr-99pa.10.4 and .5) and nr-dcce make them pass;
each is in `known_failures.txt` with the bead that owns it. The filled-triangle RDP
tests (`experimental_rdp`), and the `cop0hazard` and `poorly_understood_quirk` sets, are not built.
