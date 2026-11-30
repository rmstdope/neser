# nr-gm0c — retrospective

## `test-dir.sh src/frontends/web` matches no test

**What happened.** The plan's *Validation* named `./scripts/test-dir.sh src/gba/debugging src/frontends/web`, following CLAUDE.md's advice to run it on the changed directories. It stopped with `test-dir: src/frontends/web matches no test under 'cargo test --all-features --lib'`, although that directory holds the `wasm_gba_ppu_viewer` tests this bead added.

**Why.** `test-dir.sh` turns a path into a module filter (`src/frontends/web` → `frontends::web::`). `src/lib.rs` mounts every `src/frontends/web/*.rs` file at the crate root with `#[path]` (`pub mod wasm_gba_ppu_viewer;`), so their tests are `wasm_gba_ppu_viewer::tests::…` and the filter matches none of them. The zero-match guard (nr-5ku) caught this instead of passing silently.

**Cost.** One failed validation run and a plan amendment, about five minutes.

**Prevent by.** `scripts/test-dir.sh`: map `src/frontends/web/<file>.rs`, or the whole directory, to the root module names `src/lib.rs` gives them. Or say in CLAUDE.md, *Running tests by directory*, that the web frontend's Rust tests run by module name (`cargo test --all-features --lib wasm_gba_ppu_viewer`).

**Seen before.** No.

## A review fix was pushed with the gate red

**What happened.** After the review I ran the fast gate, the commit and the push in one shell line joined with `;`. The gate failed on an unused import (`screen_outline`, now used only by the wasm tests), but the commit and push still ran, so PR head 58bc34f3 was red for a few minutes until 2edae77a fixed it.

**Why.** `;` does not stop on failure. The earlier gate runs had used `&&`.

**Cost.** One red head on the PR and an extra commit, about five minutes. The head was never handed to `ship`.

**Prevent by.** `produce-bead`, *Building*: chain the gate and the push with `&&` (`gate && git commit … && git push`), never `;`, so a red gate cannot reach the pull request.

**Seen before.** No.
