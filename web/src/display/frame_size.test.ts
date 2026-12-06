import { describe, expect, it } from "vitest";
import { frameSizeChange } from "./frame_size";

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
