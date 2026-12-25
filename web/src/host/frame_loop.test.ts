import { describe, expect, it } from "vitest";

import { createFrameLimiter } from "../audio/frame_limiter";
import { createSpeedWatch } from "../netplay/speed";
import { createFrameLoop } from "./frame_loop";

/**
 * A display refreshing at `hz` and a computer taking `cost` ms for each frame, on a clock of the
 * test's own: the animation frames and the finished frames happen in time order.
 */
function page(hz: number, cost: number | (() => number), target = 60, together = false) {
    let clock = 0;
    let events: { at: number; run: () => void }[] = [];
    const after = (at: number, run: () => void) => events.push({ at, run });
    const state = { live: true, hidden: false, ran: 0, asked: 0, pending: 0, busy: false };
    const reports: { at: number; asked: number }[] = [];
    const limiter = createFrameLimiter(target);
    // Playing together: the speed watch measures, and both games run at what it wants.
    const watch = createSpeedWatch(() => target);
    const speeds: (number | null)[] = [];
    const loop = createFrameLoop({
        requestFrame: (callback) => {
            state.pending++;
            const next = (Math.floor((clock * hz) / 1000 + 1e-6) + 1) * (1000 / hz);
            const fire = () => {
                // A hidden page gets no animation frames.
                if (state.hidden) return;
                state.pending--;
                callback(clock);
            };
            after(next, fire);
        },
        now: () => clock,
        hidden: () => state.hidden,
        live: () => state.live,
        busy: () => state.busy,
        limiter,
        onAnimationFrame: (at) => {
            reports.push({ at, asked: state.asked });
            if (!together) return;
            watch.animationFrame(at);
            const wanted = watch.wanted();
            if (wanted !== (speeds[speeds.length - 1] ?? null)) {
                speeds.push(wanted);
                limiter.setTargetFps(wanted ?? target);
            }
        },
        runFrame: () => {
            state.busy = true;
            state.asked++;
            if (together) watch.ran(1);
            return new Promise<boolean>((done) => {
                after(clock + (typeof cost === "number" ? cost : cost()), () => {
                    state.busy = false;
                    state.ran++;
                    done(true);
                });
            });
        },
    });
    /** Lets `ms` of the page's time pass. */
    async function pass(ms: number) {
        const until = clock + ms;
        for (;;) {
            events.sort((a, b) => a.at - b.at);
            if (events.length === 0 || events[0].at > until) break;
            const event = events.shift()!;
            clock = event.at;
            event.run();
            for (let i = 0; i < 5; i++) await null;
        }
        clock = until;
    }
    /** The frames a second run over the next `seconds`. */
    async function rate(seconds = 20) {
        const before = state.ran;
        await pass(seconds * 1000);
        return (state.ran - before) / seconds;
    }
    return { loop, state, pass, rate, reports, speeds };
}

describe("the frame loop", () => {
    it.each([
        [120, 15],
        [120, 16],
        [60, 16],
    ])("on a %iHz display a computer taking %ims a frame keeps full speed", async (hz, cost) => {
        const p = page(hz, cost);
        p.loop.schedule();
        expect(await p.rate()).toBeCloseTo(60, 0);
    });

    it("keeps full speed when frames are uneven but fast enough on average", async () => {
        let n = 0;
        const p = page(120, () => (n++ % 4 === 0 ? 24 : 13));
        p.loop.schedule();
        expect(await p.rate()).toBeCloseTo(60, 0);
    });

    // One frame for each refresh it takes, or part of one, would give 40.
    it.each([17, 18])("runs as fast as it can when a frame takes %ims, just over the game's own", async (cost) => {
        const p = page(120, cost);
        p.loop.schedule();
        expect(await p.rate()).toBeCloseTo(1000 / cost, 0);
    });

    it.each([60, 120, 144])("on a %iHz display a fast computer runs no faster than it should", async (hz) => {
        const p = page(hz, 3, 59.73);
        p.loop.schedule();
        const rate = await p.rate();
        expect(rate).toBeGreaterThan(59.5);
        expect(rate).toBeLessThan(59.85);
    });

    it("asks for nothing more on its own while the page is hidden", async () => {
        const p = page(120, 25);
        p.loop.schedule();
        await p.pass(1000);
        const before = p.state.asked;
        p.state.hidden = true;
        await p.pass(1000);
        expect(p.state.asked).toBe(before);
    });

    it("runs nothing on after a pause", async () => {
        const p = page(120, 25);
        p.loop.schedule();
        await p.pass(1000);
        p.state.live = false;
        const before = p.state.asked;
        await p.pass(1000);
        expect(p.state.asked).toBe(before);
        expect(p.state.pending).toBe(0);
    });

    it("has one animation frame asked for, however often it is asked to run", async () => {
        const p = page(120, 15);
        p.loop.schedule();
        p.loop.schedule();
        expect(p.state.pending).toBe(1);
        await p.pass(1000);
        p.loop.schedule();
        expect(p.state.pending).toBe(1);
    });

    it.each([
        [120, 19],
        [120, 20],
        [144, 19],
        [144, 20],
        [60, 19],
    ])("playing together on a %iHz display at %ims a frame, settles on one slower speed", async (hz, cost) => {
        const p = page(hz, cost, 60, true);
        p.loop.schedule();
        await p.pass(120_000);
        expect(p.speeds).toHaveLength(1);
        expect(p.speeds[0]).toBeLessThan(1000 / cost);
    });

    it("playing together, goes back to full speed once the computer keeps it again", async () => {
        let cost = 25;
        const p = page(120, () => cost, 60, true);
        p.loop.schedule();
        await p.pass(20_000);
        cost = 3;
        await p.pass(20_000);
        expect(p.speeds[p.speeds.length - 1]).toBeNull();
    });

    it("still tells of animation frames, each after some frame was asked for, while catching up", async () => {
        const p = page(60, 20);
        p.loop.schedule();
        await p.pass(1000);
        const told = p.reports.slice(1);
        expect(told.length).toBeGreaterThan(30);
        // Playing together measures the computer's speed by these (nr-ayk5.7): an interval with no
        // frame in it is dropped there, and would make the computer look faster than it is.
        for (let i = 1; i < told.length; i++) expect(told[i].asked).toBeGreaterThan(told[i - 1].asked);
    });
});
