/**
 * The page's pace (nr-obnm): a frame is asked for when the frame limiter says one is due, on an
 * animation frame, and again as soon as one has arrived when more is owed. A frame that takes a
 * little longer than a refresh then costs the game nothing, as long as the computer is fast enough
 * on average.
 */
export interface FrameLoopDeps {
    requestFrame(callback: (timestamp: number) => void): void;
    /** The clock the animation frames' timestamps are read from. */
    now(): number;
    /** A hidden page gets no animation frames, and the game freezes with them. */
    hidden(): boolean;
    /** The game is running and not paused. */
    live(): boolean;
    /** A frame is on its way. */
    busy(): boolean;
    limiter: { shouldRender(timestamp: number): boolean };
    /**
     * An animation frame came. Told while no frame is on its way, or once one has arrived since it
     * was last told: a computer catching up has one on its way at every animation frame.
     */
    onAnimationFrame(timestamp: number): void;
    /** Reads the input a frame will run with. */
    poll(): void;
    /** Runs one frame; false when none ran. */
    runFrame(timestamp: number): Promise<boolean>;
}

export function createFrameLoop(deps: FrameLoopDeps) {
    let scheduled = false;
    let arrived = false;

    /**
     * Asks for the next animation frame unless one is already coming. A pause and a resume inside
     * one frame (Settings, Help, the pause button) found the loop's request still pending; asking
     * again started a second loop, and each extra one emulated and drew a whole frame more per
     * frame (nr-oi18).
     */
    function schedule() {
        if (scheduled) return;
        scheduled = true;
        deps.requestFrame((timestamp) => {
            scheduled = false;
            step(timestamp, true);
        });
    }

    function step(timestamp: number, animationFrame: boolean) {
        if (!deps.live()) return;
        if (animationFrame && (arrived || !deps.busy())) {
            arrived = false;
            deps.onAnimationFrame(timestamp);
        }
        if (deps.busy()) {
            schedule();
            return;
        }
        deps.poll();
        // The next animation frame is asked for now, while this one's frame is on its way from the
        // worker (nr-99pa.9.6).
        schedule();
        if (deps.limiter.shouldRender(timestamp)) void run(timestamp);
    }

    async function run(timestamp: number) {
        if (!(await deps.runFrame(timestamp))) return;
        arrived = true;
        schedule();
        // What is owed is asked for now rather than at the next animation frame.
        if (!deps.hidden()) step(deps.now(), false);
    }

    return { schedule };
}
