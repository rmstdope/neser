import { describe, expect, it } from "vitest";
import { openGame, type GameSource, type OpenGameSteps } from "./open_game";

const BYTES = new Uint8Array([1, 2, 3]);
const FIRMWARE = new Uint8Array([4]);

/** A chosen file opening over a game under way: every step is noted, and `answers` changes one. */
function setup(source: Partial<GameSource> = {}, answers: Partial<OpenGameSteps> = {}) {
    const calls: string[] = [];
    const note =
        <T>(call: string, answer: T) =>
        () => {
            calls.push(call);
            return answer;
        };
    const steps: OpenGameSteps = {
        nameForErrors: (name) => {
            calls.push(`name ${name}`);
            return () => calls.push("name back");
        },
        takePicture: note("picture", undefined),
        refusesToLoad: note("try", Promise.resolve(false)),
        firmwareBeforeLeaving: note("firmware", Promise.resolve(FIRMWARE)),
        mayLeave: note("may leave", Promise.resolve(true)),
        grabPointer: note("pointer", undefined),
        isGame: note("is game", Promise.resolve(true)),
        refuse: note("refuse", undefined),
        leave: note("leave", undefined),
        start: note("start", Promise.resolve(true)),
        focus: note("focus", undefined),
        ...answers,
    };
    const opened: GameSource = {
        name: "Test.nes",
        fromFile: true,
        picked: true,
        read: note("read", Promise.resolve(BYTES)),
        unreadable: note("unreadable", undefined),
        ...source,
    };
    return { calls, open: () => openGame(opened, steps) };
}

describe("openGame", () => {
    it("reads, tries, asks and only then leaves the old game for the new one", async () => {
        const { calls, open } = setup();

        await open();

        expect(calls).toEqual([
            "name Test.nes",
            "read",
            "picture",
            "is game",
            "try",
            "firmware",
            "may leave",
            "pointer",
            "leave",
            "start",
            "focus",
        ]);
    });

    it("starts the bytes it read, saying where they came from, with the firmware already given", async () => {
        const started: unknown[] = [];
        const { open } = setup(
            {},
            {
                start: async (game, firmware) => {
                    started.push(game, firmware);
                    return true;
                },
            }
        );

        await open();

        expect(started).toEqual([{ name: "Test.nes", bytes: BYTES, fromFile: true }, FIRMWARE]);
    });

    it("asks nothing and leaves nothing for a game that cannot be read", async () => {
        const failure = new Error("HTTP 404");
        const told: unknown[] = [];
        const { calls, open } = setup({ read: () => Promise.reject(failure), unreadable: (error) => told.push(error) });

        await open();

        expect(told).toEqual([failure]);
        expect(calls).toEqual(["name Test.nes"]);
    });

    it("leaves the game under way alone when the trial refuses the file", async () => {
        const { calls, open } = setup({}, { refusesToLoad: async () => true });

        await open();

        expect(calls).toEqual(["name Test.nes", "read", "picture", "is game"]);
    });

    it("drops the pick, and its name, when the firmware dialog is cancelled", async () => {
        const { calls, open } = setup({}, { firmwareBeforeLeaving: async () => null });

        await open();

        expect(calls).toEqual(["name Test.nes", "read", "picture", "is game", "try", "name back"]);
    });

    it("drops the pick, and its name, when the game under way may not be left", async () => {
        const { calls, open } = setup({}, { mayLeave: async () => false });

        await open();

        expect(calls).toEqual(["name Test.nes", "read", "picture", "is game", "try", "firmware", "name back"]);
    });

    it("refuses a file that is no game before anything is tried, asked or left, and drops its name", async () => {
        const { calls, open } = setup({}, { isGame: async () => false });

        await open();

        expect(calls).toEqual(["name Test.nes", "read", "picture", "refuse", "name back"]);
    });

    it("tries and asks for a kept or bundled game as for a chosen one, before anything is left", async () => {
        const { calls, open } = setup({ picked: false });

        await open();

        expect(calls.slice(0, 8)).toEqual(["name Test.nes", "read", "picture", "is game", "try", "firmware", "may leave", "pointer"]);
    });

    it("drops the pick's name too when the game did not start", async () => {
        const { calls, open } = setup({}, { start: async () => false });

        await open();

        expect(calls.slice(-1)).toEqual(["name back"]);
    });

    it("leaves the focus alone when the game did not start", async () => {
        const { calls, open } = setup({}, { start: async () => false });

        await open();

        expect(calls).not.toContain("focus");
    });
});
