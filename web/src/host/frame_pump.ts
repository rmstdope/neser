/**
 * The frame loop asks the game host for one frame at a time (nr-99pa.9.1). With an answer on its
 * way, an animation frame that comes meanwhile asks for nothing: two frames in flight would run the
 * game twice as fast, as two loops once did (nr-oi18). A frame that arrives after the game stopped
 * or paused is not handed on, so nothing more is drawn or played.
 */
export interface FramePump {
    /** A frame is on its way: the loop waits for the next animation frame. */
    busy(): boolean;
    /**
     * Asks for a frame with `ask`, unless one is already on its way (then null, and nothing is
     * asked). Resolves to the frame, or to `delivered: null` when `live()` is false once it arrives.
     */
    fetch<T>(ask: () => Promise<T>, live: () => boolean): Promise<{ delivered: T | null }> | null;
}

export function createFramePump(): FramePump {
    let inFlight = false;
    return {
        busy: () => inFlight,
        fetch<T>(ask: () => Promise<T>, live: () => boolean) {
            if (inFlight) return null;
            inFlight = true;
            const arriving = (async () => {
                try {
                    const frame = await ask();
                    return { delivered: live() ? frame : null };
                } finally {
                    inFlight = false;
                }
            })();
            return arriving;
        },
    };
}
