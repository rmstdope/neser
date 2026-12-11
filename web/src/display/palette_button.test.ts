import { describe, expect, it } from "vitest";
import { paletteButtonVisible, cyclePaletteTo, gbShadePaletteShown, listPalettes, stablePaletteOrder } from "./palette_button";

const running = { running: true, paused: false };

describe("paletteButtonVisible", () => {
    it("is shown while an NES game is running", () => {
        expect(paletteButtonVisible({ kind: "nes", label: "Palette: Default", ...running })).toBe(true);
    });

    it("is shown while an original Game Boy game is running", () => {
        expect(paletteButtonVisible({ kind: "gb", label: "Palette: Grey", ...running })).toBe(true);
    });

    it("is hidden when no game is loaded", () => {
        expect(paletteButtonVisible({ kind: null, label: "", running: false, paused: false })).toBe(false);
    });

    it("is hidden for a Game Boy Color game, where F8 does nothing", () => {
        expect(paletteButtonVisible({ kind: "gb", label: "", ...running })).toBe(false);
    });

    it("is hidden for Super Nintendo and Game Boy Advance games", () => {
        for (const kind of ["snes", "gba"] as const) {
            expect(paletteButtonVisible({ kind, label: "Palette: Default", ...running })).toBe(false);
        }
    });

    it("stays in its place while paused (the app disables it, since no new frame would show the change)", () => {
        expect(paletteButtonVisible({ kind: "nes", label: "Palette: Default", running: true, paused: true })).toBe(true);
    });

    it("is hidden once the game has been stopped", () => {
        expect(paletteButtonVisible({ kind: "nes", label: "Palette: Default", running: false, paused: false })).toBe(false);
    });
});

describe("listing and choosing a palette by cycling", () => {
    const cycler = (names: string[], at = 0) => {
        let i = at;
        return { label: () => names[i], cycle: () => void (i = (i + 1) % names.length), at: () => i };
    };

    it("Given the core can only cycle, When its palettes are listed, Then all are named in order from the current one, and it ends where it began", () => {
        const source = cycler(["Default", "NesDev", "Smooth"], 1);
        expect(listPalettes(source)).toEqual(["NesDev", "Smooth", "Default"]);
        expect(source.at()).toBe(1);
    });

    it("Given a palette is picked, When cycled to, Then the core lands on it", () => {
        const source = cycler(["Default", "NesDev", "Smooth"]);
        expect(cyclePaletteTo(source, "Smooth")).toBe(true);
        expect(source.label()).toBe("Smooth");
    });

    it("Given a name the core does not have, When cycled to, Then it stops where it began and says so", () => {
        const source = cycler(["Default", "NesDev"]);
        expect(cyclePaletteTo(source, "Nope")).toBe(false);
        expect(source.label()).toBe("Default");
    });
});

describe("stablePaletteOrder", () => {
    it("Given the order first seen for a game, When the palettes are listed again from another one, Then they keep that order", () => {
        const first = ["Default", "NesDev", "Smooth", "Classic"];
        expect(stablePaletteOrder(first, ["Classic", "Default", "NesDev", "Smooth"])).toEqual(first);
    });

    it("Given no order yet, or a different set of palettes, When listed, Then the new listing becomes the order", () => {
        expect(stablePaletteOrder(null, ["A", "B"])).toEqual(["A", "B"]);
        expect(stablePaletteOrder(["A", "B"], ["A", "C"])).toEqual(["A", "C"]);
    });
});

describe("gbShadePaletteShown (nr-5cdb)", () => {
    const plain = { paletteLabel: "Palette: Pocket", isOriginalGame: true };

    it("is the palette of an original Game Boy game on the Game Boy", () => {
        expect(gbShadePaletteShown({ kind: "gb", isColor: false, picture: plain })).toBe("Palette: Pocket");
    });

    it("is null for an original game the Game Boy Color colourises, whose palettes are another list", () => {
        expect(gbShadePaletteShown({ kind: "gb", isColor: true, picture: { paletteLabel: "Palette: Brown", isOriginalGame: true } })).toBeNull();
    });

    it("is null for a Game Boy Color game, which has no palette", () => {
        expect(gbShadePaletteShown({ kind: "gb", isColor: true, picture: { paletteLabel: "", isOriginalGame: false } })).toBeNull();
    });

    it("is null for another console's game, and with no game", () => {
        expect(gbShadePaletteShown({ kind: "nes", isColor: false, picture: { paletteLabel: "Palette: Default", isOriginalGame: false } })).toBeNull();
        expect(gbShadePaletteShown(null)).toBeNull();
    });
});
