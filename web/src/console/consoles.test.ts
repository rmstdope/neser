import { describe, expect, it } from "vitest";
import { CONSOLE_KINDS, CONSOLES } from "./consoles";

describe("the console table", () => {
    it("gives GBA games their own looks and starts them on None", () => {
        expect(CONSOLES.gba.filterFamily).toBe("gba");
        expect(CONSOLES.gba.defaultFilter).toBe("stock");
    });

    it("has exactly one row per console kind", () => {
        expect(Object.keys(CONSOLES).sort()).toEqual([...CONSOLE_KINDS].sort());
    });

    it("carries no ROM extensions: those come from the wasm table", () => {
        for (const kind of CONSOLE_KINDS) {
            expect("extensions" in CONSOLES[kind]).toBe(false);
        }
    });

    it("shows help for at least one player on every console", () => {
        for (const kind of CONSOLE_KINDS) {
            expect(CONSOLES[kind].playerKeyBindings.length).toBeGreaterThan(0);
        }
    });

    it("lists the Super Nintendo's second player, on the keys the web binds (I/J/K/L, P B, O A, 9 Select, 0 Start)", () => {
        expect(CONSOLES.snes.playerKeyBindings[1]).toBe("I/J/K/L: D-Pad\nP: B\nO: A\n9: Select\n0: Start");
    });

    it("names only the Game Boy Advance's own buttons, on the desktop's keys (R B, T A, Q L, E R)", () => {
        expect(CONSOLES.gba.playerKeyBindings).toEqual(["W/A/S/D: D-Pad\nR: B\nT: A\nQ: L\nE: R\n4: Select\n5: Start"]);
    });

    it("puts B on the left key and A on the right for both NES players and the Game Boy (R B, T A; O B, P A)", () => {
        expect(CONSOLES.nes.playerKeyBindings).toEqual([
            "W/A/S/D: D-Pad\nR: B\nT: A\n4: Select\n5: Start",
            "I/J/K/L: D-Pad\nO: B\nP: A\n9: Select\n0: Start",
        ]);
        expect(CONSOLES.gb.playerKeyBindings).toEqual(["W/A/S/D: D-Pad\nR: B\nT: A\n4: Select\n5: Start"]);
    });
});
