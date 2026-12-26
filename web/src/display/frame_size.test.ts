import { describe, expect, it } from "vitest";
import { followsFrameSize, frameSizeChange } from "./frame_size";

describe("frameSizeChange", () => {
    it("is null while the frame keeps its size", () => {
        expect(frameSizeChange({ width: 256, height: 224 }, { frame_width: () => 256, frame_height: () => 224 })).toBeNull();
    });

    it("reports the new size when a hi-res interlaced frame arrives", () => {
        expect(frameSizeChange({ width: 256, height: 224 }, { frame_width: () => 512, frame_height: () => 448 })).toEqual({
            width: 512,
            height: 448,
        });
    });

    it("is null for a core that has no varying frame size", () => {
        expect(frameSizeChange({ width: 256, height: 240 }, {})).toBeNull();
    });
});

describe("followsFrameSize", () => {
    it("is true for the consoles whose frame grows in high resolution", () => {
        expect(followsFrameSize("snes")).toBe(true);
        expect(followsFrameSize("n64")).toBe(true);
    });

    it("is false for the consoles whose frame keeps one size", () => {
        for (const kind of ["nes", "gb", "gba", undefined] as const) expect(followsFrameSize(kind)).toBe(false);
    });
});
