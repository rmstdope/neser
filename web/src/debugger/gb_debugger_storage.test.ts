import { describe, expect, it } from "vitest";

import {
    readGbDebuggerFolds,
    readGbDebuggerGame,
    writeGbDebuggerFolds,
    writeGbDebuggerGame,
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
