# nr-42hg — retrospective

## The dev wasm build hid a memory-growth bug

**What happened:** The black card did not reproduce on the dev wasm build (`pnpm run build:wasm:dev`). Eject, Library, a GB swap, a reload and a forced allocation of six `WasmSnes` from the console all kept the picture. It reproduced at once on the release build (`pnpm run build:wasm`), which the verifier had used.

**Why:** The bug needs wasm memory to grow during one particular call (the trial core in `tryLoad`). Whether that call grows memory depends on how much memory the page already holds, and the two builds hold different amounts. My forced allocation ran a whole frame before the eject, so the frame loop refreshed `lastFrame` first.

**Cost:** About fifteen minutes of browser runs that could not reproduce, plus a second wasm build.

**Prevent by:** Reproduce a verifier's web finding on the build the verifier ran (`pnpm run build` / `build:wasm`, as `verify-neser` serves it), not the dev build. A line in `fix-bug`'s reproduction step, or in `verify-neser`'s bug log, naming the build would do.

**Seen before:** Nothing like it in `docs/retrospectives/`.

## Vite answers a wrong ROM path with index.html

**What happened:** Fetching `/@fs/<tree>/roms/.../Rings.sfc` and an N64 path that do not exist returned 200 and 24,995 bytes: the app's `index.html`. Handed to `#rom`, the "ROM" silently did nothing. That looked like a load path that ignores a file picked during play.

**Why:** Vite's SPA fallback serves `index.html` for unknown paths instead of a 404.

**Cost:** Two misleading runs, and a wrong lead about loading over a running game.

**Prevent by:** `verify-neser`'s *Load a ROM without a file picker* snippet could check `r.headers.get("content-type")` or the size before handing the bytes over.

**Seen before:** Nothing like it in `docs/retrospectives/`.
