import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { closeSettings, openApp, openSettings, waitForPausedState, waitForRunningState } from "../helpers/lifecycle.helpers";

const ACID_DIR = path.join("roms", "gb", "automated_tests", "acid");

async function loadGbRom(page: Page, fileName: string) {
    await page.locator("#rom").setInputFiles({
        name: fileName,
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), ACID_DIR, fileName)),
    });
    await waitForRunningState(page);
}

/** Opens the app with the bug button on, runs `fileName` and opens the debugger with F5. */
async function openGbDebugger(page: Page, fileName = "dmg-acid2.gb") {
    await openApp(page);
    await openSettings(page, "Developer");
    await page.getByLabel("Show debugger button").check();
    await closeSettings(page);
    await loadGbRom(page, fileName);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#dbg-continue")).toBeVisible();
    return panel;
}

async function frameNumber(panel: ReturnType<Page["locator"]>) {
    const text = await panel.locator(".debugger-regs-block").textContent();
    return Number(/Frame: (\d+)/.exec(text ?? "")![1]);
}

/** Waits out animation frames: the game's frame loop runs on them. */
async function waitForAnimationFrames(page: Page, count: number) {
    await page.evaluate(
        (frames) =>
            new Promise<void>((done) => {
                const next = (left: number) => (left === 0 ? done() : requestAnimationFrame(() => next(left - 1)));
                next(frames);
            }),
        count,
    );
}

test.describe("The debugger with a Game Boy game", () => {
    test("Given the Game Boy panel, when its × is clicked while the game runs under it, then the panel closes and the game runs on", async ({ page }) => {
        const panel = await openGbDebugger(page);
        await panel.locator("#dbg-continue").click();
        await expect(panel.locator("#dbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-header-title")).toHaveText("Debugger");
        await expect(panel.locator(".dbg-header")).toHaveCSS("opacity", "1");
        await panel.getByRole("button", { name: "Close debugger" }).click();
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
    });

    test("Given a Game Boy game, when F5 is pressed, then the panel opens paused with only the buttons that work, steps, and runs on until the bug button closes it", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        const panel = await openGbDebugger(page);
        await expect(page.locator("#debugger-open")).toBeVisible();
        await expect(page.locator("#debugger-open")).toHaveAttribute("aria-pressed", "true");

        await expect(panel.locator(".debugger-controls-upper button")).toHaveText(["Continue (F5)", "Step over (F10)", "Step into (F11)", "Show PPU Viewer"]);
        await expect(panel.locator(".debugger-controls-lower button")).toHaveText(["Run to next frame", "Run to VBlank", "Run to STAT", "Run to Timer"]);
        await expect(panel.locator(".gb-dbg-section-title")).toHaveText(["Breakpoints", "Disassembly", "CPU Trace", "Registers", "Memory Watch", "Memory"]);
        await expect(panel.locator(".debugger-regs-block")).toContainText("AF: ");
        await expect(panel.locator(".debugger-regs-block")).toContainText(/IME: (ON|OFF) {2}State: (RUN|HALT)/);
        await expect(panel.locator(".disasm-current")).toHaveCount(1);
        await expect(panel.locator(".debugger-trace-block")).toHaveText("No instructions traced yet");

        // The picture holds still while the panel is open.
        const frame = await frameNumber(panel);
        await page.waitForTimeout(300);
        expect(await frameNumber(panel)).toBe(frame);

        await page.keyboard.press("F11");
        await expect(panel.locator(".debugger-trace-row")).toHaveCount(1);
        await page.keyboard.press("F10");
        await expect.poll(() => panel.locator(".debugger-trace-row").count()).toBeGreaterThanOrEqual(2);

        // F5 lets the game run on and leaves the panel open (nr-fqll); only the bug button closes it.
        await page.keyboard.press("F5");
        await expect(panel).toBeVisible();
        await expect(panel.locator("#dbg-continue")).toHaveText("Pause (F5)");
        await page.locator("#debugger-open").click();
        await expect(panel).toBeHidden();
        await expect(page.locator("#debugger-open")).toHaveAttribute("aria-pressed", "false");
        await waitForRunningState(page);
        expect(consoleErrors).toHaveLength(0);
        expect(pageErrors).toHaveLength(0);
    });

    test("Given a frame breakpoint and a watch, when the game runs on, then it stops there, and both come back after a reload", async ({ page }) => {
        const panel = await openGbDebugger(page);

        // A bad value is refused under its box and stays to be fixed.
        await panel.locator("#dbg-gb-bp-value").fill("zz");
        await panel.locator("#dbg-gb-bp-value").press("Enter");
        await expect(panel.locator(".gb-dbg-breakpoints .debugger-error")).toHaveText("Invalid value");
        await expect(panel.locator("#dbg-gb-bp-value")).toHaveValue("zz");

        const target = (await frameNumber(panel)) + 20;
        await panel.locator("#dbg-gb-bp-kind").selectOption("frame");
        await panel.locator("#dbg-gb-bp-value").fill(String(target));
        await panel.locator("#dbg-gb-bp-value").press("Enter");
        await expect(panel.locator(".gb-dbg-bp-text")).toHaveText([`FRM=${target}`]);
        await expect(panel.locator(".gb-dbg-breakpoints .debugger-error")).toHaveCount(0);

        await panel.locator("#dbg-gb-watch-add-input").fill("ZZ");
        await panel.locator("#dbg-gb-watch-add").click();
        await expect(panel.locator(".debugger-error")).toHaveText(["Invalid"]);
        await panel.locator("#dbg-gb-watch-add-input").fill("FF40");
        await panel.locator("#dbg-gb-watch-add-input").press("Enter");
        await expect(panel.locator(".debugger-watch-value")).toHaveText([/^= [0-9A-F]{2}$/]);

        await panel.locator("#dbg-continue").click();
        await expect(panel).toBeVisible();
        // Twenty frames take longer than the default five seconds on a loaded machine.
        await expect(panel.locator("#dbg-continue")).toHaveText("Continue (F5)", { timeout: 20_000 });
        expect(await frameNumber(panel)).toBe(target);
        await expect(panel.locator(".disasm-current")).toHaveCount(1);

        await page.reload();
        await openGbDebuggerAgain(page);
        await expect(panel.locator(".gb-dbg-bp-text")).toHaveText([`FRM=${target}`]);
        await expect(panel.locator("#dbg-gb-watch-addr-0")).toHaveValue("FF40");
    });

    test("Given a breakpoint the game reaches within a frame of Continue, when Continue is pressed, then the panel opens again stopped there, and the bug button still toggles it", async ({ page }) => {
        // Verification of nr-qfwm.1 found the panel never reappeared when a breakpoint was hit
        // again straight after Continue (WR=FF40 on dmg-acid2); a cycle breakpoint a few hundred
        // cycles on stops inside that same first frame on any game.
        const panel = await openGbDebugger(page);
        const cyclesNow = async () => Number(/Cycles: (\d+)/.exec((await panel.locator(".debugger-regs-block").textContent()) ?? "")![1]);
        const target = (await cyclesNow()) + 500;
        await panel.locator("#dbg-gb-bp-kind").selectOption("cycle");
        await panel.locator("#dbg-gb-bp-value").fill(String(target));
        await panel.locator("#dbg-gb-bp-value").press("Enter");
        await expect(panel.locator(".gb-dbg-bp-text")).toHaveText([`CYC=${target}`]);

        await panel.locator("#dbg-continue").click();
        await expect(panel).toBeVisible();
        await expect(page.locator("#debugger-open")).toHaveAttribute("aria-pressed", "true");
        await expect.poll(cyclesNow).toBeGreaterThanOrEqual(target);
        await expect(panel.locator(".disasm-current")).toHaveCount(1);

        // The bug button closes it, and with nothing left to stop at, opens it again.
        await page.locator("#debugger-open").click();
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
        await page.locator("#debugger-open").click();
        await expect(panel).toBeVisible();
        await expect(page.locator("#debugger-open")).toHaveAttribute("aria-pressed", "true");
    });

    test("Given a Run to Timer that never lands, when F5 is pressed, then the Run to is dropped and the game stops where it is", async ({ page }) => {
        // dmg-acid2 never enables the timer interrupt, so the run-to is still on its way.
        const panel = await openGbDebugger(page);
        const frame = await frameNumber(panel);
        await panel.locator("#dbg-gb-run-to-timer").click();
        await expect(panel.locator("#dbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-wait-card")).toBeVisible();
        // The card comes from a timer, and a loaded machine can show it before a single frame has run.
        await waitForAnimationFrames(page, 5);
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        await expect(panel).toBeVisible();
        await expect(page.locator("#debugger-open")).toHaveAttribute("aria-pressed", "true");
        await expect(panel.locator("#dbg-continue")).toHaveText("Continue (F5)");
        await expect(panel.locator(".dbg-wait-card")).toHaveCount(0);
        await expect(panel.locator(".dbg-run-line")).toHaveCount(0);
        // Stopped where it is, with fresh values, and held there: nothing runs on freely.
        const stopped = await frameNumber(panel);
        expect(stopped).toBeGreaterThan(frame);
        await page.waitForTimeout(500);
        expect(await frameNumber(panel)).toBe(stopped);
        await expect(panel.locator(".gb-dbg-bp-row")).toHaveCount(0);
    });

    test("Given the panel open and stopped, when Continue is pressed, then the game runs on under the dimmed last stop until Pause stops it where it is", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        const panel = await openGbDebugger(page);
        const button = panel.locator("#dbg-continue");
        const line = panel.locator(".dbg-run-line");
        const stop = await panel.locator(".debugger-regs-block").textContent();
        const frame = await frameNumber(panel);

        await button.focus();
        await button.press("Enter");
        await expect(panel).toBeVisible();
        await expect(button).toHaveText("Pause (F5)");
        await expect(button).toBeFocused();
        await expect(panel.locator("#dbg-step-over")).toBeDisabled();
        await expect(panel.locator("#dbg-step-into")).toBeDisabled();
        await expect(panel.locator("#dbg-gb-run-to-vblank")).toBeEnabled();
        await expect(line).toHaveText("Running. Pause (F5) stops it where it is.");
        await expect(panel.locator(".gb-dbg-below")).toHaveCSS("opacity", "0.5");
        await expect(panel.locator(".debugger-controls")).toHaveCSS("opacity", "1");
        await waitForRunningState(page);
        // Nothing refreshes live: the last stop stays as it was, and F10/F11 wait with the greyed steps.
        const traced = await panel.locator(".debugger-trace-row").count();
        await page.locator("#screen").focus();
        await page.keyboard.press("F10");
        await page.keyboard.press("F11");
        await page.waitForTimeout(300);
        await expect(panel.locator(".debugger-regs-block")).toHaveText(stop!);
        await expect(panel.locator(".debugger-trace-row")).toHaveCount(traced);
        await expect(button).toHaveText("Pause (F5)");
        // Space on the focused Pause button pauses only the game, never pressing the button.
        await button.focus();
        await page.keyboard.press("Space");
        await waitForPausedState(page);
        await expect(button).toHaveText("Pause (F5)");
        await page.keyboard.press("Space");
        await waitForRunningState(page);

        // The game's own Pause: the line says so.
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await expect(line.locator(".dbg-wait-paused")).toHaveText("Paused");
        await expect(line.locator(".dbg-run-text")).toHaveText("The game is paused. When it resumes, it runs freely. Pause (F5) stops it where it is.");
        await page.locator("#pause").click();
        await waitForRunningState(page);
        await expect(line.locator(".dbg-wait-paused")).toHaveCount(0);

        // Pause stops it where it is, at full brightness with fresh values; focus stays on the button.
        await button.focus();
        await button.press("Enter");
        await expect(button).toHaveText("Continue (F5)");
        await expect(button).toBeFocused();
        await expect(line).toHaveCount(0);
        await expect(panel.locator(".gb-dbg-below")).toHaveCSS("opacity", "1");
        await expect(panel.locator("#dbg-step-over")).toBeEnabled();
        expect(await frameNumber(panel)).toBeGreaterThan(frame);

        // A Run to pressed while running runs on from wherever the game is to that event.
        await button.press("Enter");
        await expect(button).toHaveText("Pause (F5)");
        await waitForRunningState(page);
        await panel.locator("#dbg-run-next-frame").click();
        await expect(button).toHaveText("Continue (F5)");
        await expect(panel.locator(".disasm-current")).toHaveCount(1);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given a Run to Timer that never lands, when half a second passes, then a waiting card sits over the dimmed stop; pausing says so, the steps are greyed, and Pause stops it", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        // dmg-acid2 never starts its timer, so the run to Timer waits for ever.
        const panel = await openGbDebugger(page);
        const card = panel.locator(".gb-dbg-below > .dbg-wait-card");
        const stop = await panel.locator(".debugger-regs-block").textContent();
        await panel.locator("#dbg-gb-run-to-timer").click();
        await expect(card).toBeVisible();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to Timer…");
        await expect(card.locator("p")).toHaveText([
            "The game runs on until the next Timer event or a breakpoint.",
            "Pause (F5) stops it where it is.",
        ]);
        await expect(card.locator("button")).toHaveCount(0);
        // The old stop stays under it, dimmed.
        await expect(panel.locator(".debugger-regs-block")).toHaveText(stop!);
        await expect(panel.locator(".gb-dbg-below")).toHaveClass(/dbg-waiting/);
        await expect(panel.locator(".gb-dbg-body")).toHaveCSS("opacity", "0.35");

        await page.locator("#pause").click();
        await waitForPausedState(page);
        await expect(card.locator(".dbg-wait-paused")).toHaveText("Paused");
        await expect(card.locator("p").first()).toHaveText(
            "The game is paused. When it resumes, it runs on until the next Timer event or a breakpoint.",
        );
        await page.locator("#pause").click();
        await waitForRunningState(page);
        await expect(card.locator(".dbg-wait-paused")).toHaveCount(0);

        await expect(panel.locator("#dbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator("#dbg-step-into")).toBeDisabled();
        await expect(panel.locator(".dbg-run-line")).toHaveCount(0);
        await panel.locator("#dbg-continue").click();
        await expect(card).toHaveCount(0);
        await expect(panel.locator(".gb-dbg-below")).not.toHaveClass(/dbg-waiting/);
        await expect(panel.locator(".disasm-current")).toHaveCount(1);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given a Run to next frame, when it lands within half a second, then no waiting card ever shows", async ({ page }) => {
        const panel = await openGbDebugger(page);
        const frame = await frameNumber(panel);
        await panel.locator("#dbg-run-next-frame").click();
        await expect.poll(() => frameNumber(panel)).toBe(frame + 1);
        await page.waitForTimeout(700);
        await expect(panel.locator(".dbg-wait-card")).toHaveCount(0);
    });

    test("Given the Memory fold closed, when the page is reloaded, then it stays closed; picking a region jumps to its start", async ({ page }) => {
        const panel = await openGbDebugger(page, "cgb-acid2.gbc");
        await expect(panel.locator("#dbg-gb-mem-addr")).toHaveValue("C000");
        await panel.locator("#dbg-gb-mem-region").selectOption("VRAM");
        await expect(panel.locator("#dbg-gb-mem-addr")).toHaveValue("8000");
        await expect(panel.locator(".gb-dbg-hex-row").first()).toHaveText(/^8000: /);
        await panel.locator("#dbg-gb-mem-next").click();
        await expect(panel.locator("#dbg-gb-mem-addr")).toHaveValue("8010");
        await panel.locator("#dbg-gb-mem-addr").fill("ff4");
        await panel.locator("#dbg-gb-mem-addr").press("Enter");
        await expect(panel.locator(".gb-dbg-hex-row").first()).toHaveText(/^0FF0: /);
        await expect(panel.locator("#dbg-gb-mem-region")).toHaveValue("ROM");
        await panel.locator("#dbg-gb-mem-addr").fill("12345");
        await panel.locator("#dbg-gb-mem-go").click();
        await expect(panel.locator("#dbg-gb-memory .debugger-error")).toHaveText("Invalid");
        await expect(panel.locator("#dbg-gb-mem-addr")).toHaveValue("12345");

        await panel.locator("#dbg-gb-memory > summary").click();
        await expect(panel.locator("#dbg-gb-memory")).not.toHaveAttribute("open", "");
        // The browser tells the page a fold changed a moment after the click.
        await expect.poll(() => page.evaluate(() => localStorage.getItem("neser.gbDebugger.folds"))).toContain('"memory":false');
        await page.reload();
        await openGbDebuggerAgain(page, "cgb-acid2.gbc");
        await expect(panel.locator("#dbg-gb-memory")).not.toHaveAttribute("open", "");
        await expect(panel.locator("#dbg-gb-breakpoints")).toHaveAttribute("open", "");
    });

    test("Given a phone-wide window, when the debugger opens, then it docks under the picture and Registers sit under the code", async ({ page }) => {
        await page.setViewportSize({ width: 420, height: 900 });
        const panel = await openGbDebugger(page);
        const picture = (await page.locator("#screen").boundingBox())!;
        const dock = (await panel.boundingBox())!;
        expect(dock.y).toBeGreaterThanOrEqual(picture.y + picture.height);
        const code = (await panel.locator(".debugger-disasm").boundingBox())!;
        const regs = (await panel.locator(".debugger-regs").boundingBox())!;
        expect(regs.y).toBeGreaterThanOrEqual(code.y + code.height - 1);
    });
});

/** After a reload: the bug button is still on; opens the same game and its debugger. */
async function openGbDebuggerAgain(page: Page, fileName = "dmg-acid2.gb") {
    await openApp(page);
    await loadGbRom(page, fileName);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    await expect(page.locator("#debugger-panel #dbg-continue")).toBeVisible();
}
