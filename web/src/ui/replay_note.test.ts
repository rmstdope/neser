import { describe, expect, it } from "vitest";
import { replayFinishedNote } from "./replay_note";

describe("replayFinishedNote", () => {
    it("is the plain note when every checkpoint matched", () => {
        expect(replayFinishedNote(0, 3)).toBe("Replay finished.");
    });

    it("is the plain note for a run with no checkpoints", () => {
        expect(replayFinishedNote(0, 0)).toBe("Replay finished.");
    });

    it("names how many checkpoints did not match", () => {
        expect(replayFinishedNote(2, 5)).toBe("Replay finished: 2 of 5 checkpoints did not match.");
    });

    it("says checkpoint in the singular for one of one", () => {
        expect(replayFinishedNote(1, 1)).toBe("Replay finished: 1 of 1 checkpoint did not match.");
    });
});
