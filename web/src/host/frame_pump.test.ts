import { describe, expect, it } from "vitest";

import { createFramePump } from "./frame_pump";

/** A host answer the test settles by hand, as a worker's would arrive later. */
function later<T>() {
    let resolve!: (value: T) => void;
    let reject!: (error: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

describe("the frame pump", () => {
    it("asks for no second frame while one is on its way", async () => {
        const pump = createFramePump();
        const first = later<string>();
        let asked = 0;
        const ask = () => {
            asked++;
            return first.promise;
        };
        expect(pump.busy()).toBe(false);
        const arriving = pump.fetch(ask, () => true);
        expect(pump.busy()).toBe(true);
        expect(pump.fetch(ask, () => true)).toBeNull();
        expect(asked).toBe(1);
        first.resolve("frame 1");
        expect(await arriving).toEqual({ delivered: "frame 1" });
        expect(pump.busy()).toBe(false);
        const second = pump.fetch(() => Promise.resolve("frame 2"), () => true);
        expect(await second).toEqual({ delivered: "frame 2" });
    });

    it("hands on nothing when the game stopped or paused while the frame was on its way", async () => {
        const pump = createFramePump();
        const answer = later<string>();
        let live = true;
        const arriving = pump.fetch(() => answer.promise, () => live);
        live = false;
        answer.resolve("frame");
        expect(await arriving).toEqual({ delivered: null });
        // The next frame may be asked for once that one arrived.
        expect(pump.fetch(() => Promise.resolve("next"), () => true)).not.toBeNull();
    });

    it("lets the next frame be asked for after one that failed", async () => {
        const pump = createFramePump();
        const answer = later<string>();
        const arriving = pump.fetch(() => answer.promise, () => true);
        answer.reject(new Error("emulation error"));
        await expect(arriving).rejects.toThrow("emulation error");
        expect(pump.fetch(() => Promise.resolve("next"), () => true)).not.toBeNull();
    });
});
