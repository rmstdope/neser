import { describe, expect, it } from "vitest";
import { ownedFrame } from "./owned_frame";

describe("ownedFrame", () => {
    it("keeps its pixels when the wasm memory the view points into is detached", () => {
        const memory = new ArrayBuffer(16);
        const view = new Uint8Array(memory, 4, 8).fill(7);
        const frame = ownedFrame(view);
        // Growing wasm linear memory detaches the old buffer; transferring does the same.
        structuredClone(memory, { transfer: [memory] });
        expect(view.length).toBe(0);
        expect(Array.from(frame)).toEqual([7, 7, 7, 7, 7, 7, 7, 7]);
    });
});
