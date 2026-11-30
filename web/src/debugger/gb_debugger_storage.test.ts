import { describe, expect, it } from "vitest";

import {
    readGbDebuggerFolds,
    readGbDebuggerGame,
    writeGbDebuggerFolds,
    writeGbDebuggerGame,
    readGbPpuViewerUi,
    writeGbPpuViewerUi,
} from "./gb_debugger_storage";

function memoryStorage(): Pick<Storage, "getItem" | "setItem"> {
    const items = new Map<string, string>();
    return {
        getItem: (key) => items.get(key) ?? null,
        setItem: (key, value) => void items.set(key, value),
    };
}

const refusing: Pick<Storage, "getItem" | "setItem"> = {
    getItem: () => { throw new Error("denied"); },
    setItem: () => { throw new Error("denied"); },
};

describe("a game's breakpoints and watches", () => {
    it("come back for the same game only", () => {
        const storage = memoryStorage();
        writeGbDebuggerGame(storage, "tetris.gb", { breakpoints: "pc 0x0150 enabled", watches: "watch 0xC000" });
        expect(readGbDebuggerGame(storage, "tetris.gb")).toEqual({ breakpoints: "pc 0x0150 enabled", watches: "watch 0xC000" });
        expect(readGbDebuggerGame(storage, "zelda.gbc")).toBeNull();
    });

    it("are nothing when storage is missing, refuses, or holds something else", () => {
        expect(readGbDebuggerGame(null, "tetris.gb")).toBeNull();
        expect(readGbDebuggerGame(refusing, "tetris.gb")).toBeNull();
        expect(() => writeGbDebuggerGame(refusing, "tetris.gb", { breakpoints: "", watches: "" })).not.toThrow();
        const storage = memoryStorage();
        storage.setItem("neser.gbDebugger.game.tetris.gb", "not json");
        expect(readGbDebuggerGame(storage, "tetris.gb")).toBeNull();
        storage.setItem("neser.gbDebugger.game.tetris.gb", JSON.stringify({ breakpoints: 3 }));
        expect(readGbDebuggerGame(storage, "tetris.gb")).toBeNull();
    });
});

describe("the folds", () => {
    it("start open and are remembered", () => {
        const storage = memoryStorage();
        expect(readGbDebuggerFolds(storage)).toEqual({ breakpoints: true, memory: true });
        writeGbDebuggerFolds(storage, { breakpoints: false, memory: true });
        expect(readGbDebuggerFolds(storage)).toEqual({ breakpoints: false, memory: true });
    });

    it("start open without storage", () => {
        expect(readGbDebuggerFolds(null)).toEqual({ breakpoints: true, memory: true });
        expect(readGbDebuggerFolds(refusing)).toEqual({ breakpoints: true, memory: true });
        expect(() => writeGbDebuggerFolds(refusing, { breakpoints: true, memory: true })).not.toThrow();
    });
});

describe("the PPU viewer's choices", () => {
    it("are Tiles, 9800, sprite 0 and the first palette the very first time", () => {
        expect(readGbPpuViewerUi(memoryStorage())).toEqual({ tab: "tiles", map: 0, sprite: 0, palette: "BG 0" });
        expect(readGbPpuViewerUi(null)).toEqual({ tab: "tiles", map: 0, sprite: 0, palette: "BG 0" });
    });

    it("come back after a reload", () => {
        const storage = memoryStorage();
        writeGbPpuViewerUi(storage, { tab: "sprites", map: 1, sprite: 14, palette: "Sprites 3" });
        expect(readGbPpuViewerUi(storage)).toEqual({ tab: "sprites", map: 1, sprite: 14, palette: "Sprites 3" });
    });

    it("drop what cannot be a choice", () => {
        const storage = memoryStorage();
        storage.setItem("neser.gbDebugger.ppuViewer", JSON.stringify({ tab: "oam", map: 7, sprite: 99, palette: 3 }));
        expect(readGbPpuViewerUi(storage)).toEqual({ tab: "tiles", map: 0, sprite: 0, palette: "BG 0" });
        storage.setItem("neser.gbDebugger.ppuViewer", "{not json");
        expect(readGbPpuViewerUi(storage).tab).toBe("tiles");
    });

    it("are forgotten quietly by a browser that refuses storage", () => {
        expect(() => writeGbPpuViewerUi(refusing, { tab: "palettes", map: 0, sprite: 0, palette: "BGP" })).not.toThrow();
        expect(readGbPpuViewerUi(refusing).tab).toBe("tiles");
    });
});
