import { describe, expect, it } from "vitest";
import { createExperimentalNote, EXPERIMENTAL_NOTE, EXPERIMENTAL_NOTE_MS } from "./experimental_note";

function page() {
    const shown: { message: string; ms: number; dismissed: boolean }[] = [];
    const note = createExperimentalNote((message, ms) => {
        const entry = { message, ms, dismissed: false };
        shown.push(entry);
        return () => {
            entry.dismissed = true;
        };
    });
    return { note, shown };
}

describe("the Nintendo 64 experimental note (nr-yjxh.1)", () => {
    it("says it for 5 seconds, in the agreed words", () => {
        const { note, shown } = page();
        note.gameStarted();
        note.draw({ experimental: true, playing: true });
        expect(EXPERIMENTAL_NOTE_MS).toBe(5000);
        expect(shown).toEqual([
            { message: "Nintendo 64 support is experimental: this game runs below full frame rate.", ms: 5000, dismissed: false },
        ]);
        expect(EXPERIMENTAL_NOTE).toBe(shown[0].message);
    });

    it("shows once per game started, however often the page redraws", () => {
        const { note, shown } = page();
        note.gameStarted();
        for (let i = 0; i < 3; i++) note.draw({ experimental: true, playing: true });
        expect(shown).toHaveLength(1);
    });

    it("goes at once when the game stops and does not come back for that game", () => {
        const { note, shown } = page();
        note.gameStarted();
        note.draw({ experimental: true, playing: true });
        note.draw({ experimental: true, playing: false });
        expect(shown[0].dismissed).toBe(true);
        note.draw({ experimental: true, playing: true });
        expect(shown).toHaveLength(1);
    });

    it("shows again for the next Nintendo 64 game started", () => {
        const { note, shown } = page();
        note.gameStarted();
        note.draw({ experimental: true, playing: true });
        note.gameStarted();
        note.draw({ experimental: true, playing: true });
        expect(shown).toHaveLength(2);
        expect(shown[0].dismissed).toBe(true);
    });

    it("shows nothing for a game of another console", () => {
        const { note, shown } = page();
        note.gameStarted();
        note.draw({ experimental: false, playing: true });
        expect(shown).toEqual([]);
    });
});
