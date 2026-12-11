import { describe, expect, it } from "vitest";

import { createFrameGate } from "./frame_gate";

describe("the frame gate", () => {
    it("lets one frame through at a time", () => {
        const gate = createFrameGate();
        expect(gate.begin()).toBe(true);
        expect(gate.begin()).toBe(false);
        gate.end();
        expect(gate.begin()).toBe(true);
    });

    it("lets the next frame through once the one on its way has arrived, even if it failed", async () => {
        const gate = createFrameGate();
        expect(gate.begin()).toBe(true);
        await Promise.reject(new Error("emulation error")).catch(() => undefined).finally(() => gate.end());
        expect(gate.begin()).toBe(true);
    });
});
