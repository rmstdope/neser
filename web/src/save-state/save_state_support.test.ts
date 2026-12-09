import { expect, it } from "vitest";
import { supportsWebSaveState } from "./save_state_support";

it("supports web save-state for NES, Game Boy, SNES and Nintendo 64 games", () => {
    expect(supportsWebSaveState("nes")).toBe(true);
    expect(supportsWebSaveState("gb")).toBe(true);
    expect(supportsWebSaveState("snes")).toBe(true);
    expect(supportsWebSaveState("n64")).toBe(true);
    expect(supportsWebSaveState("gba")).toBe(false);
    expect(supportsWebSaveState(null)).toBe(false);
});
