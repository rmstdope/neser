import { test, expect, Page } from "@playwright/test";
import { startFromBundledRom, waitForRunningState } from "../helpers/lifecycle.helpers";

/**
 * Lets a spec make the core panic for real, as a core bug does: when armed, the next NES frame
 * first calls the core's own Reset on a console with no cartridge, which panics in Rust ("No
 * cartridge mapped") and traps the wasm call. The core's exports are wrapped as the module is
 * instantiated, since a production build keeps the module out of reach. The core runs in the game
 * host's worker (nr-99pa.9.6), whose scope a page's init script never reaches, so the wrap is put
 * in front of the worker's own script as it is served.
 */
function wrapCoreForPanic() {
    const w = self as unknown as { __neserPanicNextFrame?: boolean };
    type Exports = Record<string, unknown>;
    const wrap = (exports: Exports): Exports => {
        const frame = exports.wasmnes_render_frame_rgba as ((...args: unknown[]) => unknown) | undefined;
        const create = exports.wasmnes_new as (() => number) | undefined;
        const reset = exports.wasmnes_reset as ((ptr: number, soft: number) => void) | undefined;
        if (!frame || !create || !reset) return exports;
        return {
            ...exports,
            wasmnes_render_frame_rgba: (...args: unknown[]) => {
                if (w.__neserPanicNextFrame) {
                    w.__neserPanicNextFrame = false;
                    reset(create(), 1);
                }
                return frame(...args);
            }
        };
    };
    const wrapResult = <T,>(result: T): T => {
        // wasm-bindgen tells a bare Instance by instanceof, which a wrapped copy fails.
        if (result instanceof WebAssembly.Instance) throw new Error("armCorePanic wraps only {instance, module} results");
        const instance = (result as { instance: WebAssembly.Instance }).instance;
        return { ...result, instance: { exports: wrap(instance.exports as Exports) } } as T;
    };
    const instantiate = WebAssembly.instantiate;
    WebAssembly.instantiate = (async (...args: Parameters<typeof instantiate>) =>
        wrapResult(await instantiate(...args))) as typeof instantiate;
    const streaming = WebAssembly.instantiateStreaming;
    WebAssembly.instantiateStreaming = (async (...args: Parameters<typeof streaming>) =>
        wrapResult(await streaming(...args))) as typeof streaming;
}

async function armCorePanic(page: Page) {
    await page.route(/\/game_worker[^/]*\.js(\?.*)?$/, async (route) => {
        const response = await route.fetch();
        await route.fulfill({ response, body: `(${wrapCoreForPanic.toString()})();\n${await response.text()}` });
    });
}

/** Makes the next frame panic, in the worker that runs the core. */
async function panicNextFrame(page: Page) {
    const [worker] = page.workers();
    await worker.evaluate(() => {
        (self as unknown as { __neserPanicNextFrame?: boolean }).__neserPanicNextFrame = true;
    });
}

/** Page errors and console errors that say the core panicked or ran without its game. */
function watchForCoreFailures(page: Page): string[] {
    const failures: string[] = [];
    const record = (text: string) => {
        if (/cartridge|unreachable|panicked|recursive use/i.test(text)) failures.push(text);
    };
    page.on("pageerror", (error) => record(error.message));
    page.on("console", (message) => {
        if (message.type() === "error") record(message.text());
    });
    return failures;
}

/** The control bar's Reset after the overlay's: it resets whatever the console now holds. */
async function resetFromControlBar(page: Page) {
    await page.keyboard.press("Escape");
    await page.locator("#reset").click();
    // A few frames of the reset game, for a console without a cartridge to panic on.
    await page.waitForTimeout(500);
}

test.describe("the stopped game's Reset (nr-0o0n)", () => {
    test("Given a game whose core panicked, when the overlay's Reset is pressed, then the same game runs again and a further Reset does not panic", async ({ page }) => {
        await armCorePanic(page);
        const failures = watchForCoreFailures(page);
        await startFromBundledRom(page);
        await panicNextFrame(page);
        const overlay = page.locator("#game-error");
        await expect(overlay).toBeVisible({ timeout: 15_000 });
        await expect(overlay.locator("#game-error-text")).toContainText("Emulation error");
        failures.length = 0;

        await overlay.locator("#game-error-reset").click();
        await expect(overlay).toBeHidden();
        await waitForRunningState(page);
        await resetFromControlBar(page);

        await expect(overlay).toBeHidden();
        await waitForRunningState(page);
        expect(failures).toEqual([]);
    });

    test("Given a running game, when the overlay's Reset is pressed, then the same game runs on its fresh console and a further Reset does not panic", async ({ page }) => {
        const failures = watchForCoreFailures(page);
        await startFromBundledRom(page);
        // The overlay is hidden over a running game; its Reset is clicked from script, as the
        // report did. It must not leave the console without its game.
        await page.evaluate(() => document.getElementById("game-error-reset")!.click());
        await waitForRunningState(page);
        await resetFromControlBar(page);

        await expect(page.locator("#game-error")).toBeHidden();
        await waitForRunningState(page);
        expect(failures).toEqual([]);
    });
});
