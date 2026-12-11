import { test, expect } from "@playwright/test";
import {
    loadGbaRomFromFileInput,
    loadRomFromFileInput,
    openApp,
    startFromBundledRom,
    waitForIdleState,
    waitForRunningState,
    waitForPausedState
} from "../helpers/lifecycle.helpers";

const ESSENTIAL_CONTROL_SELECTORS = ["#library", "#library-choose", "#library-list"];
const START_BUTTON_SELECTOR = "#start";
const PAUSE_BUTTON_SELECTOR = "#pause";
const STOP_BUTTON_SELECTOR = "#stop";
const RESET_BUTTON_SELECTOR = "#reset";
const SAVE_STATE_BUTTON_SELECTOR = "#save-state";
const LOAD_STATE_BUTTON_SELECTOR = "#load-state";

test.describe("Phase 1 critical path lifecycle", () => {
    test("Given app is opened, when shell loads, then essential controls and idle status are visible", async ({ page }) => {
        await openApp(page);

        for (const selector of ESSENTIAL_CONTROL_SELECTORS) {
            await expect(page.locator(selector)).toBeVisible();
        }
        // With no game yet, the library shows instead of the picture and its control bar.
        await expect(page.locator("#screen")).toBeHidden();
        await expect(page.locator(PAUSE_BUTTON_SELECTOR)).toBeHidden();
        await expect(page.locator(START_BUTTON_SELECTOR)).toBeHidden();
        // The status line holds a message only when there is one; while idle it is empty.
        await expect(page.locator("#status")).toBeAttached();

        await waitForIdleState(page);
    });

    test("Given bundled ROM exists, when it is selected from bundled list, then emulator enters running state", async ({ page }) => {
        await startFromBundledRom(page);

        await waitForRunningState(page);
        await expect(page.locator(START_BUTTON_SELECTOR)).toBeDisabled();
    });

    test("Given emulator is running, when Pause/Resume is toggled, then paused and running states alternate", async ({ page }) => {
        await startFromBundledRom(page);

        await page.locator(PAUSE_BUTTON_SELECTOR).click();
        await waitForPausedState(page);

        await page.locator(PAUSE_BUTTON_SELECTOR).click();
        await waitForRunningState(page);
    });

    test("Given a running game, when it is paused and resumed within one frame, then a single frame loop carries on", async ({ page }) => {
        // Each frame loop emulates and draws a whole frame per animation frame. On CI's software
        // renderer a frame takes long enough for a pause and a resume (Settings, Help, the
        // pause button) to land inside one; every extra loop then doubled the work until the
        // browser stopped answering ("Failed to find browser context", nr-oi18).
        await startFromBundledRom(page);
        await waitForRunningState(page);

        // From here frames are handed out by hand: the loop's next request lands in a queue.
        await page.evaluate(() => {
            const w = window as unknown as { __frames: FrameRequestCallback[] };
            w.__frames = [];
            window.requestAnimationFrame = (callback) => w.__frames.push(callback);
        });
        const pendingFrames = () => page.evaluate(() => (window as unknown as { __frames: FrameRequestCallback[] }).__frames.length);
        // A frame comes back from the game host as a promise (nr-99pa.9.1), so the loop asks for
        // the next one once that has settled: the count is taken a task later.
        const runOneFrame = () =>
            page.evaluate(async () => {
                const w = window as unknown as { __frames: FrameRequestCallback[] };
                const due = w.__frames;
                w.__frames = [];
                const now = performance.now();
                due.forEach((callback) => callback(now));
                await new Promise((resolve) => setTimeout(resolve, 0));
                return w.__frames.length;
            });
        await expect.poll(pendingFrames).toBe(1);

        await page.evaluate(() => {
            const pause = document.querySelector<HTMLButtonElement>("#pause")!;
            pause.click();
            pause.click();
        });

        expect(await runOneFrame()).toBe(1);
        expect(await runOneFrame()).toBe(1);
    });

    test("Given a ROM is loaded, when each emulation control is hit-tested while enabled, then nothing covers it", async ({ page }) => {
        // The DaisyUI drawer once intercepted pointer events here. Each button is checked while it is
        // enabled, so the element at its centre must be the button itself: a disabled DaisyUI button
        // has pointer-events: none and would let any cover pass as its container.
        const expectUncovered = async (selector: string) => {
            const button = page.locator(selector);
            await expect(button).toBeEnabled();
            await button.scrollIntoViewIfNeeded();
            const hitsItself = await button.evaluate((el) => {
                const box = el.getBoundingClientRect();
                const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
                return hit !== null && (hit === el || el.contains(hit));
            });
            expect(hitsItself, `${selector} is covered by another element`).toBe(true);
        };

        await startFromBundledRom(page);
        for (const selector of [PAUSE_BUTTON_SELECTOR, RESET_BUTTON_SELECTOR, STOP_BUTTON_SELECTOR, SAVE_STATE_BUTTON_SELECTOR]) {
            await expectUncovered(selector);
        }

        await page.locator(SAVE_STATE_BUTTON_SELECTOR).click();
        await expect(page.locator("#save-state-section")).toHaveAttribute("data-save-state", "saved", { timeout: 5000 });
        await expectUncovered(LOAD_STATE_BUTTON_SELECTOR);

        await page.locator(STOP_BUTTON_SELECTOR).click();
        await waitForIdleState(page);
        await expectUncovered(START_BUTTON_SELECTOR);
    });

    test("Given emulator is running, when Stop is clicked, then app returns to idle-safe state", async ({ page }) => {
        await startFromBundledRom(page);

        await page.locator(STOP_BUTTON_SELECTOR).click();

        await waitForIdleState(page);
        await expect(page.locator(START_BUTTON_SELECTOR)).toBeEnabled();
    });

    test("Given emulator is running, when Reset is clicked, then session resets while emulation remains active", async ({ page }) => {
        await startFromBundledRom(page);

        await page.locator(RESET_BUTTON_SELECTOR).click();

        await expect(page.locator(START_BUTTON_SELECTOR)).toBeDisabled();
    });

    test("Given no ROM has been started, when page loads, then save/load state controls are disabled", async ({ page }) => {
        await openApp(page);

        await expect(page.locator(SAVE_STATE_BUTTON_SELECTOR)).toBeDisabled();
        await expect(page.locator(LOAD_STATE_BUTTON_SELECTOR)).toBeDisabled();
    });

    test("Given a GBA ROM is loaded, when a NES ROM is loaded afterwards, then both sessions can run without reload", async ({ page }) => {
        await openApp(page);

        await loadGbaRomFromFileInput(page);
        await waitForRunningState(page);

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(page.locator(START_BUTTON_SELECTOR)).toBeDisabled();
    });

    test("Given a GBA ROM is running, when Reset is clicked, then emulation remains active", async ({ page }) => {
        const webGlErrors: string[] = [];
        page.on("console", (msg) => {
            const text = msg.text();
            if (text.includes("GL_INVALID_OPERATION")) {
                webGlErrors.push(text);
            }
        });
        await openApp(page);

        await loadGbaRomFromFileInput(page);
        await waitForRunningState(page);

        await page.locator(RESET_BUTTON_SELECTOR).click();

        await waitForRunningState(page);
        await expect(page.locator(PAUSE_BUTTON_SELECTOR)).toHaveText("Pause");
        await expect(page.locator(START_BUTTON_SELECTOR)).toBeDisabled();
        expect(webGlErrors).toHaveLength(0);
    });

    test("Given a GBA ROM is running, when another GBA ROM is loaded, then the new session runs without page reload", async ({ page }) => {
        const webGlErrors: string[] = [];
        page.on("console", (msg) => {
            const text = msg.text();
            if (text.includes("GL_INVALID_OPERATION")) {
                webGlErrors.push(text);
            }
        });
        await openApp(page);

        await loadGbaRomFromFileInput(page, "first.gba");
        await waitForRunningState(page);

        await loadGbaRomFromFileInput(page, "second.gba");
        await waitForRunningState(page);

        await expect(page.locator(START_BUTTON_SELECTOR)).toBeDisabled();
        expect(webGlErrors).toHaveLength(0);
    });

    test("Given a GBA ROM is loaded, when the canvas is resized, then the GBA aspect ratio is preserved", async ({ page }) => {
        await openApp(page);

        await loadGbaRomFromFileInput(page);
        await waitForRunningState(page);

        const canvasSize = await page.locator("#screen").evaluate((canvas) => {
            if (!(canvas instanceof HTMLCanvasElement)) {
                throw new Error("Expected #screen to be a canvas");
            }
            return { width: canvas.width, height: canvas.height };
        });

        expect(canvasSize.width / canvasSize.height).toBeCloseTo(240 / 160, 2);
    });
});