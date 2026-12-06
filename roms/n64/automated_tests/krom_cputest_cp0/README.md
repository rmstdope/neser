# Krom's CPUTest (CP0 and exceptions)

Prebuilt ROMs from <https://github.com/PeterLemon/N64> (`CPUTest/CP0` and `CPUTest/Exceptions`,
commit as in `../krom_cputest/README.md`), Unlicense (see `LICENSE`). Each ROM draws PASS (green) or
FAIL (red) rows; `src/n64/integration_tests/krom_cp0.rs` runs them headless and counts them in the
frame buffer the ROM set up through the VI registers. The expected PASS counts are those of the
hardware screenshots next to each ROM's source in that repository.
