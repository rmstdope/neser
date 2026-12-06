# Krom's CPUTest (CP1, the FPU)

Prebuilt ROMs from <https://github.com/PeterLemon/N64> (`CPUTest/CP1`, commit as in
`../krom_cputest/README.md`), Unlicense (see `LICENSE`): `CP1ABS`, `CP1ADD`, `CP1CEIL`, `CP1CVT`,
`CP1DIV`, `CP1FLOOR`, `CP1MUL`, `CP1NEG`, `CP1ROUND`, `CP1SQRT`, `CP1SUB`, `CP1TRUNC`, the sixteen
compares `CP1C<cond>` (`CPUTest/CP1/C/<cond>`) and `COP1FullMode`. Each draws one PASS (green) or
FAIL (red) row per check at x = 528, except `COP1FullMode`, which prints register contents.
`src/n64/integration_tests/krom_cp1.rs` runs them headless; the expected PASS counts are the
number of PASS prints in each ROM's source, and `COP1FullMode`'s frame buffer is pinned by a hash
after comparing it with the console screenshot beside its source.

Left out on purpose: `TIMINGNTSC` (cycle timing) and `FPUCompare` (the same compares once more,
one ROM per condition, on single precision only).
