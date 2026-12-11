import { describe, expect, it } from "vitest";
import { SIMD128_SINCE, SUPPORTED_BROWSERS } from "./supported_browsers";

/** `"safari16.4"` → `["safari", 16.4]`. */
function parse(target: string): [string, number] {
  const match = /^([a-z]+)(\d+(?:\.\d+)?)$/.exec(target);
  if (!match) throw new Error(`not a browser target: ${target}`);
  return [match[1], Number(match[2])];
}

describe("the oldest supported browsers", () => {
  it("each have WebAssembly SIMD128, which the browser build requires", () => {
    for (const target of SUPPORTED_BROWSERS) {
      const [browser, version] = parse(target);
      const since = SIMD128_SINCE[browser];
      expect(since, `${browser} has no SIMD128 version on record`).toBeDefined();
      expect(version, `${target} is older than SIMD128 in ${browser}`).toBeGreaterThanOrEqual(since);
    }
  });

  it("name Chrome, Edge, Firefox and Safari on macOS and iOS", () => {
    expect(SUPPORTED_BROWSERS.map((target) => parse(target)[0]).sort()).toEqual([
      "chrome",
      "edge",
      "firefox",
      "ios",
      "safari",
    ]);
  });
});
