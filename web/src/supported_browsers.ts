/**
 * The oldest browsers the page supports, as Vite's `build.target` takes them (vite.config.ts).
 *
 * They are Vite 8's default, "baseline widely available", pinned here so that a Vite upgrade
 * cannot move the project's floor unnoticed. The README names them.
 */
export const SUPPORTED_BROWSERS = ["chrome111", "edge111", "firefox114", "safari16.4", "ios16.4"];

/**
 * The first version of each browser with WebAssembly SIMD128, which the browser build requires
 * (`+simd128` in .cargo/config.toml): wasm has no run-time feature detection, so a browser
 * without it cannot load the module at all.
 */
export const SIMD128_SINCE: Record<string, number> = {
  chrome: 91,
  edge: 91,
  firefox: 89,
  safari: 16.4,
  ios: 16.4,
};
