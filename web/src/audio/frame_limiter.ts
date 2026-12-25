/** The most frames made up after the game fell behind; more would be seen as fast-forward. */
const MAX_OWED_FRAMES = 2;

/**
 * Says when the next frame is due. Time the game fell behind is owed, up to two frames, and each
 * true answer runs one frame of it.
 */
export function createFrameLimiter(targetFps = 60) {
    let targetFrameMs = 1000 / targetFps;
    let lastTime: number | null = null;
    let accumulator = 0;
    // Tolerance to prevent frame skips from minor rAF jitter.
    // Without this, a 60Hz display targeting ~60fps can alternate between
    // "just under" and "just over" the threshold, halving effective FPS.
    const JITTER_TOLERANCE_MS = 1.5;
    return {
        shouldRender(timestamp: number) {
            if (typeof timestamp !== "number") {
                return true;
            }

            if (lastTime === null) {
                lastTime = timestamp;
                return true;
            }

            // Never backwards: the frame loop also asks between animation frames, at a later
            // time than the next animation frame's own (nr-obnm).
            const delta = Math.max(0, timestamp - lastTime);
            lastTime += delta;
            accumulator = Math.min(accumulator + delta, (1 + MAX_OWED_FRAMES) * targetFrameMs);

            if (accumulator < targetFrameMs - JITTER_TOLERANCE_MS) {
                return false;
            }

            // One frame is taken off what is owed and the rest is kept, a frame run early
            // included, so the game runs at exactly its own rate (nr-obnm).
            accumulator -= targetFrameMs;
            return true;
        },
        setTargetFps(nextFps: number) {
            if (!Number.isFinite(nextFps) || nextFps <= 0) {
                return;
            }
            const newTargetFrameMs = 1000 / nextFps;
            if (newTargetFrameMs === targetFrameMs) {
                return;
            }
            targetFrameMs = newTargetFrameMs;
            lastTime = null;
            accumulator = 0;
        },
        reset() {
            lastTime = null;
            accumulator = 0;
        }
    };
}
