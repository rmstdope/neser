import { expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const sources = readdirSync(__dirname, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts") && !file.endsWith(".test.ts"))
    .map((file) => readFileSync(join(__dirname, file), "utf8"))
    .join("\n");

// nr-39zx: the status line shows errors only. Words handed to the call that clears it would read
// as shown text, and agreements and browser tests get written against a line that stays blank.
it("no call that clears the status line carries text", () => {
    const calls = [...sources.matchAll(/(?<!function )\bclearStatus\(([^)]*)\)/g)];

    expect(calls.length).toBeGreaterThan(0);
    expect(calls.map((call) => call[1]).filter((argument) => argument !== "")).toEqual([]);
});

it("setStatus takes an error and nothing that could make it anything else", () => {
    expect(sources).toMatch(/function setStatus\(error: string\)/);
});
