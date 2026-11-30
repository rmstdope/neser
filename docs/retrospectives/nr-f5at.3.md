# nr-f5at.3 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-11-30
- **PR:** #3473

## Two GBA wasm tests that never touched the debugger turned red once new wasm tests were added

**What happened.** After adding three `wasm_gba_*` debugger tests to `src/frontends/web/wasm_tests.rs`,
`wasm-pack test --headless --chrome --no-default-features --features wasm -- wasm_gba` failed in
`wasm_gba_no_rom_renders_opaque_black_frame` and `wasm_gba_no_rom_renders_native_rgb_frame`
with "Cannot perform %TypedArray%.prototype.set on a detached or out-of-bounds ArrayBuffer".
**Why.** Both tests did `gba.render_frame_rgba().to_vec()`. `render_frame_*` returns a zero-copy
`Uint8Array` view into wasm memory, and `to_vec` allocates the `Vec` in wasm memory before it
copies. When that allocation grows the heap, the view detaches. The new tests ran first
(alphabetically) and left the heap at a size where the next 150 KB allocation had to grow it.
**Cost.** About ten minutes of reading. The fix copies through JS first
(`js_sys::Uint8Array::new(view).to_vec()`, the `copied` helper).
**Prevent by.** Route every wasm test that reads a `render_frame_*` view through the `copied`
helper in `wasm_tests.rs`. Several NES tests still call `.to_vec()` on a view directly (for
example `render_frame_rgba_returns_expected_size`), and they will break the same way once the heap
happens to sit at the edge.
**Seen before.** none found

## The GBA debugger module was compiled out of wasm, so the plan's "reuse the desktop controller" needed an unplanned change

**What happened.** The first wasm clippy run after wiring `WasmGba` to `GbaDebuggerController`
failed with "could not find `debugging` in `gba`". `src/gba/mod.rs` gated `pub mod debugging`
with `#[cfg(not(target_arch = "wasm32"))]`, and `Gba::cpu()` and the `ASM=` trace line had matching
gates. Host builds with `--all-features` compile the `wasm` feature, so the host tests were green
and only the wasm target showed it.
**Why.** The gate dates from the start of the GBA debugger (issue #2218's "WASM build" acceptance)
and was never lifted. The module's doc comment said so, but the plan was written from the module's
public surface, not its doc comment.
**Cost.** One extra round of edits in `gba.rs`; small.
**Prevent by.** When a plan reuses a core module from the web frontend, run
`cargo clippy --target wasm32-unknown-unknown --no-default-features --features wasm` on the first
increment that touches `src/frontends/web/`, not only at the gate.
**Seen before.** none found
