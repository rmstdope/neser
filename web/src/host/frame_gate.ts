/**
 * The frame loop asks the game host for one frame at a time (nr-99pa.9.1). With the host's answer
 * on its way, an animation frame that comes meanwhile asks for nothing: two frames in flight would
 * run the game twice as fast, as two loops once did (nr-oi18).
 */
export interface FrameGate {
    /** True when no frame is on its way; the caller then asks for one and calls `end` when it arrives. */
    begin(): boolean;
    end(): void;
}

export function createFrameGate(): FrameGate {
    let inFlight = false;
    return {
        begin() {
            if (inFlight) return false;
            inFlight = true;
            return true;
        },
        end() {
            inFlight = false;
        },
    };
}
