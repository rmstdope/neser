# Krom's CPUTest (integer core)

Prebuilt ROMs from <https://github.com/PeterLemon/N64> (`CPUTest/CPU`, commit
`7085543e4a19d8c539fc9e0a4d2869e788b4ed4b`), Unlicense (see `LICENSE`). Each ROM draws one row per
check, ending in PASS (green font) or FAIL (red font) at x = 528. `src/n64/integration_tests/krom_cpu.rs`
runs them headless and counts the rows in the RDRAM frame buffer.

`LL_LLD_SC_SCD` (`CPUTest/CPU/LOADSTORE`, same commit; uses MTC0 and ERET) was added by nr-qwhh.3 and
draws its PASS at x = 560.

Left out on purpose: `CPUTIMINGNTSC` (cycle timing).
