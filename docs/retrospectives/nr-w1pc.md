# nr-w1pc — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-11
- **PR:** #3733

## Every N64 game became "high resolution", and only the review noticed

**What happened.** The plan decided high resolution from the VI frame's size (`frame.width > 320`). Every test was green and the full gate passed, including a CPUADD test against its golden. The cold review then showed that a 320x240 ROM (`krom_rdp/CopyTextureRectangle16BPPRGBA16B320X240.N64`) was also shown at 640x480, with the VI's blended odd columns. That broke the agreed "normal-resolution picture unchanged".

**Why.** `Vi::scan_out` always returns the VI's 640-column output raster; a 320-pixel line fills it at two columns a pixel. I probed only CPUADD, a 640-wide ROM, before writing the plan, so the probe could not tell the frame's width from the width the game drew. Every 320x240 test fed `scale_to_screen` a synthetic 320-wide frame the VI never produces.

**Cost.** One more build round and a second full gate (about 10 minutes), plus a follow-up review.

**Prevent by.** In `src/n64/vi.rs`, the `scan_out` doc comment could state up front that the frame is always 640 wide and that the drawn width is X_SCALE's step (`Vi::columns_drawn`). Any test of what the console shows should run one normal-resolution ROM next to the high-resolution one through `N64Console` (as `a_320_wide_picture_keeps_the_normal_screen_on_the_console` now does), not synthetic frames alone.

**Seen before.** None found.

## A test-only `include_bytes!` of a ROM turned the full gate red

**What happened.** A wasm test embedded `roms/n64/automated_tests/krom_cputest/CPUADD.N64` with `include_bytes!` to prove a 640x480 frame reaches the page. Every Rust and wasm test passed, then `scripts/test_crate_package.py` (`test_package_carries_every_file_the_source_embeds`) failed the full gate: the published crate carries no ROMs.

**Why.** The package check scans every `include_*!` in `src/` textually, whatever its `cfg`. That is known (nr-ubcv, nr-81i7), but nothing at the wasm tests says so.

**Cost.** One full gate run (about 10 minutes) and a rewrite of the test around a test hook (`show_picture_for_test`).

**Prevent by.** A comment at the top of `src/frontends/web/wasm_tests.rs` saying that no file under `roms/` or `web/` may be embedded there, and that a ROM-driven check belongs in a native integration test. Or run `python -m unittest scripts.test_crate_package` in `gate-full.sh --fast`, so the fast gate catches it.

**Seen before.** nr-ubcv, nr-81i7 (the same check, a different embedded file). This is the third time.
