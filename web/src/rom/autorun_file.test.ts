import { expect, it } from "vitest";
import { parseAutorunFile } from "./autorun_file";

// ── parseAutorunFile ──────────────────────────────────────────────────────────

it("parseAutorunFile returns checkpointCount and frameCount for valid file", () => {
    const file = {
        version: 2,
        frames: [{ player1: 0, player2: 0 }, { player1: 1, player2: 0 }],
        checkpoints: [
            { frame_index: 0, screen_crc: 0, state_bytes: [] },
            { frame_index: 1, screen_crc: 0, state_bytes: [] }
        ]
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    const info = parseAutorunFile(bytes);
    expect(info.checkpointCount).toBe(2);
    expect(info.frameCount).toBe(2);
    expect(info.version).toBe(2);
});

it("parseAutorunFile throws for invalid JSON", () => {
    const bytes = new TextEncoder().encode("not json");
    expect(() => parseAutorunFile(bytes)).toThrow(/parse|invalid|JSON/i);
});

it("parseAutorunFile throws for unsupported version", () => {
    const file = { version: 99, frames: [], checkpoints: [] };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    expect(() => parseAutorunFile(bytes)).toThrow(/version/i);
});


it("parseAutorunFile returns correct frameCount for v3 RLE file", () => {
    const file = {
        version: 3,
        frames: [
            { player1: 0, player2: 0, repeat: 3 },
            { player1: 1, player2: 0, repeat: 1 }
        ],
        checkpoints: [{ frame_index: 3, screen_crc: 0, state_bytes: [] }]
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    const info = parseAutorunFile(bytes);
    expect(info.version).toBe(3);
    expect(info.frameCount).toBe(4); // 3 + 1 = 4 total frames
    expect(info.checkpointCount).toBe(1);
});

it("parseAutorunFile accepts both v2 and v3 formats", () => {
    // v2 file
    const v2 = {
        version: 2,
        frames: [{ player1: 0, player2: 0 }, { player1: 1, player2: 0 }],
        checkpoints: []
    };
    const v2bytes = new TextEncoder().encode(JSON.stringify(v2));
    const v2info = parseAutorunFile(v2bytes);
    expect(v2info.frameCount).toBe(2);

    // v3 file
    const v3 = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 2 }, { player1: 1, player2: 0, repeat: 1 }],
        checkpoints: []
    };
    const v3bytes = new TextEncoder().encode(JSON.stringify(v3));
    const v3info = parseAutorunFile(v3bytes);
    expect(v3info.frameCount).toBe(3);
});

it("parseAutorunFile throws for v3 frame with non-numeric repeat", () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: "abc" }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    expect(() => parseAutorunFile(bytes)).toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws for v3 frame with negative repeat", () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: -1 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    expect(() => parseAutorunFile(bytes)).toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws for v3 frame with non-integer repeat", () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 1.5 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    expect(() => parseAutorunFile(bytes)).toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws when v3 total frames exceed maximum", () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 10_000_001 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    expect(() => parseAutorunFile(bytes)).toThrow(/exceeds maximum/i);
});

it("parseAutorunFile lists each checkpoint's frame, for the Start at list", () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 900 }],
        checkpoints: [
            { frame_index: 299, screen_crc: 0, state_bytes: [] },
            { frame_index: 599, screen_crc: 0, state_bytes: [] },
            { frame_index: 899, screen_crc: 0, state_bytes: [] }
        ]
    };
    const info = parseAutorunFile(new TextEncoder().encode(JSON.stringify(file)));
    expect(info.checkpointFrames).toEqual([299, 599, 899]);
});

it("parseAutorunFile gives no checkpoint frames for a run without checkpoints", () => {
    const file = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 10 }], checkpoints: [] };
    expect(parseAutorunFile(new TextEncoder().encode(JSON.stringify(file))).checkpointFrames).toEqual([]);
});
