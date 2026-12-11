import { test, expect } from "@playwright/test";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { startFromBundledRom, waitForRunningState } from "../helpers/lifecycle.helpers";

test.describe("the game runs off the page's main thread (nr-99pa.9.6)", () => {
    test("Given a game started, then its core runs in the game host's one worker, and the page plays it as before", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        // Counts the frames the page asks of a worker: they must keep coming from there.
        await page.addInitScript(() => {
            const w = window as unknown as { __framesAskedOfWorker: number };
            w.__framesAskedOfWorker = 0;
            const post = Worker.prototype.postMessage;
            Worker.prototype.postMessage = function (this: Worker, message: unknown, ...rest: unknown[]) {
                const request = (message as { request?: { type?: string } } | null)?.request;
                if (request?.type === "runFrame") w.__framesAskedOfWorker++;
                return (post as (...args: unknown[]) => void).call(this, message, ...rest);
            } as typeof post;
        });
        await startFromBundledRom(page);
        await waitForRunningState(page);

        const workers = page.workers();
        expect(workers).toHaveLength(1);
        expect(workers[0].url()).toMatch(/game_worker[^/]*\.js/);
        const asked = () => page.evaluate(() => (window as unknown as { __framesAskedOfWorker: number }).__framesAskedOfWorker);
        const first = await asked();
        expect(first).toBeGreaterThan(0);
        // Frames keep coming: a count, not a rate, since a loaded machine runs the game slower.
        await expect.poll(asked).toBeGreaterThan(first + 10);

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });
});
