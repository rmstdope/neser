import { deflateRawSync } from "node:zlib";
import { expect, it } from "vitest";
import { parseAutorunFile } from "./autorun_file";

// ── parseAutorunFile ──────────────────────────────────────────────────────────

it("parseAutorunFile returns checkpointCount and frameCount for valid file", async () => {
    const file = {
        version: 2,
        frames: [{ player1: 0, player2: 0 }, { player1: 1, player2: 0 }],
        checkpoints: [
            { frame_index: 0, screen_crc: 0, state_bytes: [] },
            { frame_index: 1, screen_crc: 0, state_bytes: [] }
        ]
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    const info = await parseAutorunFile(bytes);
    expect(info.checkpointCount).toBe(2);
    expect(info.frameCount).toBe(2);
    expect(info.version).toBe(2);
});

it("parseAutorunFile throws for invalid JSON", async () => {
    const bytes = new TextEncoder().encode("not json");
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/parse|invalid|JSON/i);
});

it("parseAutorunFile throws for unsupported version", async () => {
    const file = { version: 99, frames: [], checkpoints: [] };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/version/i);
});


it("parseAutorunFile returns correct frameCount for v3 RLE file", async () => {
    const file = {
        version: 3,
        frames: [
            { player1: 0, player2: 0, repeat: 3 },
            { player1: 1, player2: 0, repeat: 1 }
        ],
        checkpoints: [{ frame_index: 3, screen_crc: 0, state_bytes: [] }]
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    const info = await parseAutorunFile(bytes);
    expect(info.version).toBe(3);
    expect(info.frameCount).toBe(4); // 3 + 1 = 4 total frames
    expect(info.checkpointCount).toBe(1);
});

it("parseAutorunFile accepts both v2 and v3 formats", async () => {
    // v2 file
    const v2 = {
        version: 2,
        frames: [{ player1: 0, player2: 0 }, { player1: 1, player2: 0 }],
        checkpoints: []
    };
    const v2bytes = new TextEncoder().encode(JSON.stringify(v2));
    const v2info = await parseAutorunFile(v2bytes);
    expect(v2info.frameCount).toBe(2);

    // v3 file
    const v3 = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 2 }, { player1: 1, player2: 0, repeat: 1 }],
        checkpoints: []
    };
    const v3bytes = new TextEncoder().encode(JSON.stringify(v3));
    const v3info = await parseAutorunFile(v3bytes);
    expect(v3info.frameCount).toBe(3);
});

it("parseAutorunFile throws for v3 frame with non-numeric repeat", async () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: "abc" }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws for v3 frame with negative repeat", async () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: -1 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws for v3 frame with non-integer repeat", async () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 1.5 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/Invalid repeat/i);
});

it("parseAutorunFile throws when v3 total frames exceed maximum", async () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 10_000_001 }],
        checkpoints: []
    };
    const bytes = new TextEncoder().encode(JSON.stringify(file));
    await expect(parseAutorunFile(bytes)).rejects.toThrow(/exceeds maximum/i);
});

it("parseAutorunFile lists each checkpoint's frame, for the Start at list", async () => {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 900 }],
        checkpoints: [
            { frame_index: 299, screen_crc: 0, state_bytes: [] },
            { frame_index: 599, screen_crc: 0, state_bytes: [] },
            { frame_index: 899, screen_crc: 0, state_bytes: [] }
        ]
    };
    const info = await parseAutorunFile(new TextEncoder().encode(JSON.stringify(file)));
    expect(info.checkpointFrames).toEqual([299, 599, 899]);
});

it("parseAutorunFile gives no checkpoint frames for a run without checkpoints", async () => {
    const file = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 10 }], checkpoints: [] };
    expect((await parseAutorunFile(new TextEncoder().encode(JSON.stringify(file)))).checkpointFrames).toEqual([]);
});

// ── the console a run was recorded on (nr-516e.2) ─────────────────────────────

/** A run whose last checkpoint holds `state` as its saved state, as the cores write it. */
function runWithState(state: unknown): Uint8Array {
    const stateBytes = state === undefined ? [] : [...new TextEncoder().encode(JSON.stringify(state))];
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 600 }],
        checkpoints: [
            { frame_index: 299, screen_crc: 0, state_bytes: [] },
            { frame_index: 599, screen_crc: 0, state_bytes: stateBytes }
        ]
    };
    return new TextEncoder().encode(JSON.stringify(file));
}

it("Given a Game Boy state in the last checkpoint, Then the run is a Game Boy run", async () => {
    expect((await parseAutorunFile(runWithState({ version: 1, bus: { bus_type: "Dmg" } }))).system).toBe("gb");
});

it("Given a Game Boy Color state in the last checkpoint, Then the run is a Game Boy Color run", async () => {
    expect((await parseAutorunFile(runWithState({ version: 1, bus: { bus_type: "Cgb" } }))).system).toBe("cgb");
});

it("Given an NES state, Then the run is an NES run", async () => {
    expect((await parseAutorunFile(runWithState({ version: 5, cpu: {}, ppu: {}, bus: {} }))).system).toBe("nes");
});

it("Given no state or one that is not JSON, Then the run counts as an NES run, as every run saved before was", async () => {
    expect((await parseAutorunFile(runWithState(undefined))).system).toBe("nes");
    const file = { version: 3, frames: [], checkpoints: [{ frame_index: 0, screen_crc: 0, state_bytes: [255, 0, 1] }] };
    expect((await parseAutorunFile(new TextEncoder().encode(JSON.stringify(file)))).system).toBe("nes");
    expect((await parseAutorunFile(new TextEncoder().encode(JSON.stringify({ version: 3, frames: [], checkpoints: [] })))).system).toBe("nes");
});

// ── a Game Boy Advance run (nr-gghl.2) ────────────────────────────────────────

/** A run whose last checkpoint holds `stateBytes` exactly. */
function runWithStateBytes(stateBytes: number[]): Uint8Array {
    const file = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 60 }], checkpoints: [{ frame_index: 59, screen_crc: 0, state_bytes: stateBytes }] };
    return new TextEncoder().encode(JSON.stringify(file));
}

it("Given a packed state that does not inflate, Then the run counts as a Game Boy Advance run, as before the Super Nintendo packed", async () => {
    const packed = [..."NSZ1"].map((c) => c.charCodeAt(0)).concat([0x78, 0x01, 0x02]);
    expect((await parseAutorunFile(runWithStateBytes(packed))).system).toBe("gba");
});

it("Given a plain Game Boy Advance state, Then the run is a Game Boy Advance run", async () => {
    expect((await parseAutorunFile(runWithState({ version: 1, cpu: {}, bus: { ewram: [0, 0], iwram: [] } }))).system).toBe("gba");
});

// ── a Super Nintendo run (nr-ughd.2) ──────────────────────────────────────────

/** A state packed as `platform::autorun::pack_state` packs it: `NSZ1`, then the raw-deflated bytes. */
function packedState(state: object): number[] {
    const json = new TextEncoder().encode(JSON.stringify(state));
    return [..."NSZ1"].map((c) => c.charCodeAt(0)).concat([...deflateRawSync(json)]);
}

const SNES_STATE = { version: 1, rom_identity: { mapping: "LoRom", crc32: 1 }, cpu: {}, bus: { wram: [0, 0] }, ppu: {} };

it("Given a plain Super Nintendo state, Then the run is a Super Nintendo run", async () => {
    expect((await parseAutorunFile(runWithState(SNES_STATE))).system).toBe("snes");
});

it("Given a packed Super Nintendo state, Then the run is a Super Nintendo run", async () => {
    expect((await parseAutorunFile(runWithStateBytes(packedState(SNES_STATE)))).system).toBe("snes");
});

it("Given a packed Game Boy Advance state, Then the run is still a Game Boy Advance run", async () => {
    expect((await parseAutorunFile(runWithStateBytes(packedState({ version: 1, cpu: {}, bus: { ewram: [0], iwram: [] } })))).system).toBe("gba");
});
