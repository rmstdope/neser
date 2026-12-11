import { describe, expect, it } from "vitest";
import viteConfig from "../../vite.config";
import { SIMD128_SINCE, SUPPORTED_BROWSERS } from "./supported_browsers";

/** `"safari16.4"` → `["safari", [16, 4]]`. */
function parse(target: string): [string, number[]] {
  const match = /^([a-z]+)(\d+(?:\.\d+)*)$/.exec(target);
  if (!match) throw new Error(`not a browser target: ${target}`);
  return [match[1], match[2].split(".").map(Number)];
}

/** Whether version `a` is at least version `b`, part by part (16.10 is newer than 16.4). */
function atLeast(a: number[], b: number[]): boolean {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const [x, y] = [a[i] ?? 0, b[i] ?? 0];
    if (x !== y) return x > y;
  }
  return true;
}

describe("the oldest supported browsers", () => {
  it("each have WebAssembly SIMD128, which the browser build requires", () => {
    for (const target of SUPPORTED_BROWSERS) {
      const [browser, version] = parse(target);
      const since = SIMD128_SINCE[browser];
      expect(since, `${browser} has no SIMD128 version on record`).toBeDefined();
      expect(atLeast(version, parse(`${browser}${since}`)[1]), `${target} is older than SIMD128 in ${browser}`).toBe(
        true
      );
    }
  });

  it("are the targets the page is built for", () => {
    expect(viteConfig.build?.target).toEqual(SUPPORTED_BROWSERS);
  });

  it("compare versions part by part", () => {
    expect(atLeast([16, 10], [16, 4])).toBe(true);
    expect(atLeast([16, 3], [16, 4])).toBe(false);
    expect(atLeast([111], [91])).toBe(true);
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
