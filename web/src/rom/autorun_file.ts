const SUPPORTED_AUTORUN_VERSIONS = [2, 3];
const MAX_LOGICAL_FRAMES = 10_000_000;

/**
 * Parse an autorun file's bytes and return metadata about the recording.
 *
 * Accepts both v2 (per-frame entries) and v3 (RLE-encoded frames with `repeat` field).
 * For v3, the logical frame count is the sum of all `repeat` values.
 *
 * @param {Uint8Array} bytes - Raw bytes of a JSON-serialized AutorunFile.
 * @returns The version, the run's length in frames, and each checkpoint's frame (the Record
 *          window's Start at list, nr-5qo5).
 * Rejects with an Error if the bytes are not valid JSON or the version is unsupported.
 */
export type AutorunFileInfo = {
    version: number;
    frameCount: number;
    checkpointCount: number;
    checkpointFrames: number[];
    /** The console the run was recorded on (nr-516e.2). */
    system: RunSystem;
};

/**
 * The consoles a run can be recorded on: the hardware, not the web console that ran it, so the
 * Game Boy Color is its own (the console table's `gb` runs both Game Boys).
 */
const RUN_SYSTEMS = ["nes", "gb", "cgb", "gba", "snes"] as const;
export type RunSystem = (typeof RUN_SYSTEMS)[number];

/** The prefix of a checkpoint state stored deflated (`platform::autorun::PACKED_STATE_MAGIC`). */
const PACKED_STATE_MAGIC = [..."NSZ1"].map((c) => c.charCodeAt(0));

/** A packed state's JSON bytes: what follows the prefix, raw-deflated as `pack_state` writes it. */
async function inflate(deflated: Uint8Array): Promise<Uint8Array> {
    // A Response's body rather than Blob.stream(), which jsdom lacks (review of PR #3461).
    const stream = new Response(deflated as BodyInit).body!.pipeThrough(new DecompressionStream("deflate-raw"));
    return new Uint8Array(await new Response(stream).arrayBuffer());
}

/**
 * The console a run was recorded on, from the state its last checkpoint saved, inflated first
 * when it was packed (the Game Boy Advance and the Super Nintendo pack theirs, nr-gghl.2 and
 * nr-ughd.2): a Super Nintendo state holds `rom_identity`; a Game Boy Advance one `bus.ewram`; a
 * Game Boy state names its console in `bus.bus_type`; a packed state that does not inflate is a
 * Game Boy Advance run, as it was while only that console packed; any other run, every one saved
 * before the Game Boy could record included, is an NES run. The file format carries no system of
 * its own.
 */
async function runSystem(checkpoints: unknown[]): Promise<RunSystem> {
    const last = checkpoints[checkpoints.length - 1] as { state_bytes?: unknown } | undefined;
    const stored = last?.state_bytes;
    if (!Array.isArray(stored) || stored.length === 0) return "nes";
    let bytes: Uint8Array = Uint8Array.from(stored as number[]);
    if (PACKED_STATE_MAGIC.every((b, i) => bytes[i] === b)) {
        try {
            bytes = await inflate(bytes.subarray(PACKED_STATE_MAGIC.length));
        } catch {
            return "gba";
        }
    }
    try {
        const state = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes)) as {
            rom_identity?: unknown;
            bus?: { bus_type?: unknown; ewram?: unknown };
        } | null;
        if (state?.rom_identity !== undefined) return "snes";
        const bus = state?.bus;
        if (bus?.bus_type === "Dmg") return "gb";
        if (bus?.bus_type === "Cgb") return "cgb";
        if (bus?.ewram !== undefined) return "gba";
    } catch {
        // Not a JSON state: no other console's, so an NES run.
    }
    return "nes";
}

export async function parseAutorunFile(bytes: Uint8Array): Promise<AutorunFileInfo> {
    let obj: Record<string, unknown>;
    try {
        const text = new TextDecoder().decode(bytes);
        obj = JSON.parse(text);
    } catch (e: unknown) {
        throw new Error(`Failed to parse autorun file: ${e instanceof Error ? e.message : String(e)}`);
    }
    if (!SUPPORTED_AUTORUN_VERSIONS.includes(obj.version as number)) {
        throw new Error(
            `Unsupported autorun version: ${obj.version} (expected one of ${SUPPORTED_AUTORUN_VERSIONS.join(", ")})`
        );
    }
    const version = obj.version as number;
    let frameCount = 0;
    if (Array.isArray(obj.frames)) {
        if (version === 3) {
            // v3 uses RLE: each entry has a `repeat` count
            for (const f of obj.frames) {
                const repeat = Number((f as { repeat?: unknown }).repeat ?? 1);
                if (!Number.isFinite(repeat) || repeat < 1 || repeat !== Math.floor(repeat)) {
                    throw new Error(`Invalid repeat value in v3 autorun frame: ${JSON.stringify(f)}`);
                }
                frameCount += repeat;
                if (frameCount > MAX_LOGICAL_FRAMES) {
                    throw new Error(`Autorun file exceeds maximum of ${MAX_LOGICAL_FRAMES} logical frames`);
                }
            }
        } else {
            // v2: one entry per frame
            frameCount = obj.frames.length;
        }
    }
    const checkpoints: unknown[] = Array.isArray(obj.checkpoints) ? obj.checkpoints : [];
    const checkpointFrames = checkpoints.map((c) => Number((c as { frame_index?: unknown }).frame_index ?? 0));
    return {
        version,
        frameCount,
        checkpointCount: checkpoints.length,
        checkpointFrames,
        system: await runSystem(checkpoints)
    };
}
