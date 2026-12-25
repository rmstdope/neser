import { test, expect, Page } from "@playwright/test";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { closeSettings, openApp, openSettings, releaseCapturedMouse, waitForPausedState, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalSnesRomBytes, makeSnesTimerRomBytes } from "../helpers/snes_rom.helpers";

// The minimal ROM runs `nop` at $00:8000, then spins on `bra` at $00:8001, with no interrupt enabled.

async function loadSnesRom(page: Page, rom: Buffer = makeMinimalSnesRomBytes(), stopsAtOnce = false) {
    await page.locator("#rom").setInputFiles({
        name: "debugger.sfc",
        mimeType: "application/octet-stream",
        buffer: rom,
    });
    // A breakpoint the browser kept stops the game at once, and the controls show that stop (nr-4k3v).
    // Loading captured the mouse either way; waitForRunningState gives it back, but a stopped game
    // needs its own Escape, or wherever Chromium grants the lock (CI's Linux) every later click lands
    // on the game instead of the panel and times out (nr-157p).
    if (stopsAtOnce) {
        await waitForPausedState(page);
        await releaseCapturedMouse(page);
    } else await waitForRunningState(page);
}

/**
 * Ticks a box in the panel and waits until the panel is drawn again, which it is once the change
 * is kept in the browser: the core answers from its worker, a turn after the tick (nr-99pa.9.6).
 */
async function checkAndWaitForTheRedraw(box: ReturnType<Page["locator"]>) {
    const ticked = await box.elementHandle();
    await box.check();
    await expect.poll(() => ticked!.evaluate((el) => el.isConnected)).toBe(false);
}

/** Runs the game and opens the debugger with F5. */
async function openSnesDebugger(page: Page, rom?: Buffer) {
    await loadSnesRom(page, rom);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#gdbg-continue")).toBeVisible();
    return panel;
}

test.describe("The debugger with an SNES game", () => {
    test("Given an SNES game, when F5 is pressed, then the panel opens paused with the desktop's 65816 words; a PC breakpoint stops the game, names itself, and after a reload is kept and stops it again", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);

        await expect(panel.locator(".debugger-controls-upper button")).toHaveText(["Continue (F5)", "Step over (F10)", "Step into (F11)", "SPC700", "PPU Viewer"]);
        await expect(panel.locator(".debugger-controls-lower button")).toHaveText([
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "Run to IRQ",
        ]);
        await expect(panel.locator("#gdbg-ppu")).toHaveAttribute("aria-pressed", "false");
        await expect(panel.locator(".debugger-disasm-title").first()).toHaveText("Disassembly — emulation · A 8-bit · X/Y 8-bit");
        await expect(panel.locator("#gdbg-trace")).toHaveText("No instructions traced yet");
        await expect(panel.locator(".disasm-current")).toHaveCount(1);
        await expect(panel.locator(".snes-dbg-reg-line")).toHaveCount(10);
        await expect(panel).toContainText("Widths: A 8-bit · X/Y 8-bit");
        await expect(panel.locator("#gdbg-mem-region option")).toHaveText(["WRAM", "Cartridge", "Save RAM", "I/O"]);

        await page.keyboard.press("F11");
        await expect(panel.locator("#gdbg-trace")).not.toHaveText("No instructions traced yet");

        await panel.locator("#gdbg-bp-toggle").click();
        await panel.locator("#gdbg-bp-value").fill("008001");
        await panel.locator("#gdbg-bp-value").press("Enter");
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");
        await expect(panel.locator(".gba-dbg-bp-label")).toHaveText("PC=008001");

        // The spin returns to $008001 at once: Continue leaves it, and the next pass stops there.
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator(".gba-dbg-hit")).toHaveText("Paused at breakpoint: PC=008001");
        await page.keyboard.press("F11");
        await expect(panel.locator(".gba-dbg-hit")).toHaveCount(0);

        // A fresh page: only what this browser kept comes back, and stops the game on its own.
        await openApp(page);
        await loadSnesRom(page, makeMinimalSnesRomBytes(), true);
        await expect(panel.locator(".gba-dbg-hit")).toHaveText("Paused at breakpoint: PC=008001");
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given an SNES game, when Continue is pressed, then the panel stays open with the last stop dimmed and F10 and F11 idle, until Pause stops it where it is", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        await expect(panel.locator(".dbg-header-title")).toHaveText("Debugger");

        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator("#gdbg-continue")).toBeFocused();
        await expect(panel.locator("#gdbg-step-over")).toBeDisabled();
        await expect(panel.locator("#gdbg-step-into")).toBeDisabled();
        await expect(panel.locator("[data-gdbg-run='4']")).toBeEnabled();
        await expect(panel.locator(".dbg-run-line")).toHaveText("Running. Pause (F5) stops it where it is.");
        await expect(panel.locator(".gba-dbg-below")).toHaveCSS("opacity", "0.5");
        await expect(panel.locator(".dbg-header")).toHaveCSS("opacity", "1");
        await waitForRunningState(page);

        const lastStop = await panel.locator(".gba-dbg-below").textContent();
        await page.keyboard.press("F10");
        await page.keyboard.press("F11");
        // A step would stop the game and draw the panel again: give one the time to.
        await page.waitForTimeout(300);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        expect(await panel.locator(".gba-dbg-below").textContent()).toBe(lastStop);

        await page.keyboard.press("F5");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(panel.locator("#gdbg-continue")).toBeFocused();
        await expect(panel.locator("#gdbg-step-over")).toBeEnabled();
        await expect(panel.locator(".dbg-run-line")).toHaveCount(0);
        await expect(panel.locator(".gba-dbg-below")).toHaveCSS("opacity", "1");

        // A Run to pressed while the game runs lands on its event.
        await page.keyboard.press("F5");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await panel.locator("[data-gdbg-run='0']").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given an SNES game stopped at a breakpoint, when it is reset, then the panel stays open on the restarted game's first instruction with the breakpoint kept and nothing from before", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        await panel.locator("#gdbg-bp-toggle").click();
        await panel.locator("#gdbg-bp-value").fill("008001");
        await panel.locator("#gdbg-bp-value").press("Enter");
        await panel.locator("#gdbg-continue").click();
        const hit = panel.locator(".gba-dbg-hit");
        await expect(hit).toHaveText("Paused at breakpoint: PC=008001");

        const restarted = async () => {
            await expect(panel.locator(".disasm-current")).toContainText("008000:");
            await expect(hit).toHaveCount(0);
            await expect(panel.locator(".debugger-disasm-title").first()).toHaveText("Disassembly — emulation · A 8-bit · X/Y 8-bit");
            await expect(panel.locator("#gdbg-trace")).toHaveText("No instructions traced yet");
            await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");
        };

        // Straight from the breakpoint, so its line is on screen when Reset is pressed.
        await page.keyboard.press("Control+r");
        await restarted();
        // Held until the person moves it on.
        await page.waitForTimeout(300);
        await restarted();
        await page.keyboard.press("F11");
        await expect(panel.locator(".disasm-current")).toContainText("008001:");
        await expect(panel.locator("#gdbg-trace .debugger-trace-row")).toHaveCount(1);

        // The Reset menu, and the keys straight after it.
        await page.locator("#reset-menu").click();
        await page.locator(".choice-menu [role='menuitem']").nth(1).click();
        await expect(page.locator(".neser-toast").filter({ hasText: "Hard reset" })).toBeVisible();
        await restarted();
        await page.keyboard.press("F11");
        await expect(panel.locator("#gdbg-trace .debugger-trace-row")).toHaveCount(1);

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given a Run to on its way, when Reset is pressed, then it is dropped and the panel shows the restarted game paused; with the panel closed, Reset leaves it closed and the game running", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card).toBeVisible();

        await page.locator("#reset").click();
        await expect(card).toHaveCount(0);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(panel.locator(".disasm-current")).toContainText("008000:");
        await expect(panel.locator("#gdbg-trace")).toHaveText("No instructions traced yet");
        // Past the card's half second: nothing is waited for any more.
        await page.waitForTimeout(700);
        await expect(card).toHaveCount(0);
        // F5 never closes the panel (nr-fqll): the × does.
        await panel.locator("#dbg-close").click();
        await expect(panel).toBeHidden();

        await page.locator("#reset").click();
        await expect(panel).toBeHidden();
        // The game runs: opening the debugger again finds it past its first instruction.
        await expect(async () => {
            await page.keyboard.press("F5");
            await expect(panel.locator(".disasm-current")).toContainText("008001:", { timeout: 1000 });
        }).toPass();

        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given an SNES game running under the open panel, when it is reset, then the panel keeps showing the last stop and the game runs on", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        await page.keyboard.press("F11");
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        const lastStop = await panel.locator(".gba-dbg-below").textContent();

        await page.locator("#reset").click();
        // A redraw would happen at once: give it the time to show.
        await page.waitForTimeout(300);

        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-run-line")).toHaveCount(1);
        expect(await panel.locator(".gba-dbg-below").textContent()).toBe(lastStop);
        await waitForRunningState(page);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given an SNES game that never enables its timer interrupt, when Run to IRQ is pressed, then the waiting card says the timer is off until F5 stops the game where it is, and the panel's × closes it", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to IRQ…");
        await expect(card.locator("p")).toHaveText([
            "The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.",
            "Pause (F5) stops it where it is.",
        ]);
        await expect(card.locator("p.dbg-wait-why")).toHaveCSS("color", "rgb(245, 212, 154)");
        await page.waitForTimeout(600);
        await expect(card).toBeVisible();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");

        await page.keyboard.press("F5");
        await expect(panel).toBeVisible();
        await expect(card).toHaveCount(0);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await page.waitForTimeout(700);
        await expect(card).toHaveCount(0);

        await panel.getByRole("button", { name: "Close debugger" }).click();
        await expect(panel).toBeHidden();
        await expect(page.locator("#screen")).toBeFocused();
        await waitForRunningState(page);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given an SNES game running under the open panel, when the bug button is pressed, then the panel closes and the game runs on", async ({ page }) => {
        await openApp(page);
        await openSettings(page, "Developer");
        await page.getByLabel("Show debugger button").check();
        await closeSettings(page);
        const panel = await openSnesDebugger(page);
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");

        await page.locator("#debugger-open").click();
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
    });

    test("Given an SNES game that never reads $4211, when Run to IRQ is pressed twice, then each press stops at the next timer match", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        await loadSnesRom(page, makeSnesTimerRomBytes({ delay: 1, vtime: 0 }));
        // The frame counter shows once frames have run: F5 pressed before the first one holds a
        // game still on line 0 (nr-obnm).
        await expect(page.locator("#fps-counter")).toBeVisible();
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        const panel = page.locator("#debugger-panel");
        const position = async () => {
            const text = (await panel.textContent())!.replace(/\u00a0/g, " ");
            return { frame: Number(/Frame: (\d+)/.exec(text)![1]), scanline: Number(/Scanline: (\d+)/.exec(text)![1]) };
        };
        await expect(panel.locator("#gdbg-continue")).toBeVisible();
        // F5 holds the game as VBlank begins, never on the timer's line 0.
        expect((await position()).scanline).not.toBe(0);

        await panel.locator("[data-gdbg-run='4']").click();
        // The frame number rises as VBlank begins, so a first match can keep the one F5 showed.
        await expect.poll(async () => (await position()).scanline).toBe(0);
        const first = await position();
        await panel.locator("[data-gdbg-run='4']").click();
        // The first match left TIMEUP raised; this press stops at the next frame's.
        await expect.poll(position).toEqual({ frame: first.frame + 1, scanline: 0 });

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given the timer-off card is showing, when the game turns the timer on without reaching a match, then the card goes back to the usual words", async ({ page }) => {
        // The countdown is emulated time, which runs slower than real time when parallel workers share
        // the machine (nr-kj0x), so this one gets more than the usual 45 s.
        test.setTimeout(150_000);
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        // About five seconds of countdown, then a V target past the last scanline.
        const panel = await openSnesDebugger(page, makeSnesTimerRomBytes({ delay: 40, vtime: 0x1FF }));
        const first = panel.locator(".gba-dbg-below > .dbg-wait-card p").first();
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(first).toHaveClass("dbg-wait-why");
        await expect(first).toHaveText("The game runs on until the next IRQ event or a breakpoint.", { timeout: 120_000 });
        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given an SNES game's panel is closed, when F10 is pressed, then the panel opens and steps, and the Breakpoints fold is remembered apart from the GBA panel's", async ({ page }) => {
        await openApp(page);
        await loadSnesRom(page);
        await page.locator("#screen").focus();
        await page.keyboard.press("F10");
        const panel = page.locator("#debugger-panel");
        await expect(panel.locator("#gdbg-trace .debugger-trace-row")).toHaveCount(1);
        await panel.locator("#gdbg-bp-toggle").click();
        const kept = await page.evaluate(() => [localStorage.getItem("neser.snesBreakpointsOpen"), localStorage.getItem("neser.gbaBreakpointsOpen")]);
        expect(kept).toEqual(["open", null]);
    });

    // The boot ROM answers $AA $BB and then spins at $FFCF, waiting for a game that never talks to it.
    test("Given the SPC700 view, when an SPC700 breakpoint stops the game, then the panel switches to it from the 65816's open viewer, and leaving the SPC700 brings the viewer back; its lists are kept across a reload", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const spc = panel.locator("#gdbg-spc700");
        const ppu = panel.locator("#gdbg-ppu");
        const viewer = panel.locator(".gppu-overlay");

        await ppu.click();
        await expect(viewer).toBeVisible();
        await spc.click();
        await expect(spc).toHaveAttribute("aria-pressed", "true");
        await expect(ppu).toHaveAttribute("aria-pressed", "false");
        await expect(viewer).toHaveCount(0);
        await expect(panel.locator(".debugger-controls-lower button")).toHaveText([
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
        ]);
        await expect(panel.locator(".debugger-disasm-title")).toHaveText(["Disassembly", "CPU Trace"]);
        await expect(panel.locator(".disasm-current")).toHaveText(/^[0-9A-F]{4}: /);
        await expect(panel.locator(".snes-dbg-reg-line")).toHaveCount(10);
        await expect(panel.locator(".snes-dbg-reg-line").last()).toHaveText(/State:.Running/);
        await expect(panel.locator("#gdbg-mem-region option")).toHaveText(["Audio RAM", "Sound registers (DSP)"]);
        await expect(panel.locator("#gdbg-mem-addr")).toHaveValue("0000");

        await page.keyboard.press("F11");
        await expect(panel.locator("#gdbg-trace .debugger-trace-row")).toHaveText(/^[0-9A-F]{4}: /);

        await panel.locator("#gdbg-mem-region").selectOption("1");
        await expect(panel.locator(".gba-dbg-mem-line")).toHaveCount(8);
        await panel.locator("#gdbg-mem-addr").fill("80");
        await panel.locator("#gdbg-mem-addr").press("Enter");
        await expect(panel.locator(".gba-dbg-error")).toHaveText("Invalid");

        await panel.locator("#gdbg-watch-addr").fill("00F4");
        await panel.locator("#gdbg-watch-addr").press("Enter");
        await panel.locator("#gdbg-bp-toggle").click();
        await panel.locator("#gdbg-bp-value").fill("FFCF");
        await panel.locator("#gdbg-bp-value").press("Enter");
        await expect(panel.locator(".gba-dbg-bp-label")).toHaveText("PC=FFCF");

        // Back on the 65816, with the viewer as it was; the SPC700's breakpoint is still armed.
        await spc.click();
        await expect(viewer).toBeVisible();
        await expect(ppu).toHaveAttribute("aria-pressed", "true");
        await panel.locator("#gdbg-continue").click();
        const hit = panel.locator(".gba-dbg-hit");
        await expect(hit).toHaveText("Paused at breakpoint: PC=FFCF");
        await expect(spc).toHaveAttribute("aria-pressed", "true");
        await expect(viewer).toHaveCount(0);
        await expect(panel.locator(".disasm-current")).toContainText("FFCF:");
        await spc.click();
        await expect(viewer).toBeVisible();
        await expect(hit).toHaveCount(0);

        // Switched off, so a closed panel stays closed; reopening starts on the 65816.
        await spc.click();
        await panel.locator("[data-gdbg-bp-enable='0']").uncheck();
        await panel.locator("#dbg-close").click();
        await expect(panel).toBeHidden();
        await page.keyboard.press("F5");
        await expect(spc).toHaveAttribute("aria-pressed", "false");
        await expect(viewer).toBeVisible();
        await spc.click();
        await checkAndWaitForTheRedraw(panel.locator("[data-gdbg-bp-enable='0']"));

        await openApp(page);
        await loadSnesRom(page, makeMinimalSnesRomBytes(), true);
        await expect(hit).toHaveText("Paused at breakpoint: PC=FFCF");
        await expect(spc).toHaveAttribute("aria-pressed", "true");
        await expect(panel.locator(".gba-dbg-bp-label")).toHaveText("PC=FFCF");
        await expect(panel.locator("[data-gdbg-watch-addr='0']")).toHaveValue("00F4");
        await spc.click();
        await expect(panel.locator(".gba-dbg-bp-empty")).toHaveText("No breakpoints");

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given the SPC700 view under a running game, when the views are switched and Run to IRQ is pressed on a stopped game, then each shows the last stop, Pause keeps the SPC700 and the card says what it waits for", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const spc = panel.locator("#gdbg-spc700");
        const below = panel.locator(".gba-dbg-below");
        await spc.click();
        await expect(spc).toHaveAttribute("aria-pressed", "true");
        // The step is the game host's to make: read the stop once it is drawn (nr-99pa.9.6).
        const beforeStep = (await panel.locator(".snes-dbg-reg-lines").textContent()) ?? "";
        await page.keyboard.press("F11");
        await expect(panel.locator(".snes-dbg-reg-lines")).not.toHaveText(beforeStep);
        const spcStop = await panel.locator(".snes-dbg-reg-lines").textContent();

        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await spc.click();
        await expect(spc).toHaveAttribute("aria-pressed", "false");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator("#gdbg-step-into")).toBeDisabled();
        await expect(panel.locator(".dbg-run-line")).toHaveCount(1);
        await spc.click();
        await expect(spc).toHaveAttribute("aria-pressed", "true");
        await expect(below).toHaveCSS("opacity", "0.5");
        expect(await panel.locator(".snes-dbg-reg-lines").textContent()).toBe(spcStop);

        await page.keyboard.press("F5");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(spc).toHaveAttribute("aria-pressed", "true");

        // This game never turns its timer interrupt on, so a Run to IRQ keeps waiting.
        await spc.click();
        await expect(spc).toHaveAttribute("aria-pressed", "false");
        await panel.locator("[data-gdbg-run='4']").click();
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to IRQ…");
        await expect(card.locator("p").last()).toHaveText("Pause (F5) stops it where it is.");
        // The controls show the Run to as running; their Pause stops it, as Pause (F5) does.
        await expect(page.locator("#pause")).toHaveText("Pause");
        await page.locator("#pause").click();
        await expect(card).toHaveCount(0);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await waitForPausedState(page);

        // A narrow window: the buttons wrap inside the panel, and Memory rows wrap between halves.
        await page.setViewportSize({ width: 390, height: 844 });
        const overflow = await panel.evaluate((el) => el.scrollWidth - el.clientWidth);
        expect(overflow).toBeLessThanOrEqual(0);

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given the PPU Viewer is open, when the Breakpoints row is opened and used, then it sits above the viewer, pushes it down, works, and the list scrolls after about six rows (nr-l2t7)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const viewer = panel.locator(".gppu-overlay");
        const toggle = panel.locator("#gdbg-bp-toggle");

        await panel.locator("#gdbg-ppu").click();
        await expect(viewer).toBeVisible();
        await expect(toggle).toHaveText(/^▸ Breakpoints \(0\)$/);
        const folded = (await viewer.boundingBox())!;
        const row = (await toggle.boundingBox())!;
        expect(row.y + row.height).toBeLessThanOrEqual(folded.y + 1);

        await toggle.click();
        await expect(toggle).toHaveText("▾ Breakpoints (0)");
        await expect(panel.locator(".gba-dbg-bp-empty")).toHaveText("No breakpoints");
        const opened = (await viewer.boundingBox())!;
        expect(opened.y).toBeGreaterThan(folded.y);
        expect(opened.y + opened.height).toBeCloseTo(folded.y + folded.height, 0);

        for (let i = 0; i < 6; i++) {
            await panel.locator("#gdbg-bp-value").fill(`00800${i}`);
            await panel.locator("#gdbg-bp-value").press("Enter");
        }
        await expect(toggle).toHaveText("▾ Breakpoints (6)");
        // Up to about six rows every row shows: the list does not scroll yet.
        expect(await panel.locator(".gba-dbg-bp-list").evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
        for (let i = 6; i < 9; i++) {
            await panel.locator("#gdbg-bp-value").fill(`00800${i}`);
            await panel.locator("#gdbg-bp-value").press("Enter");
        }
        await expect(toggle).toHaveText("▾ Breakpoints (9)");
        await expect(viewer).toBeVisible();
        const list = panel.locator(".gba-dbg-bp-list");
        const scrolls = await list.evaluate((el) => el.scrollHeight > el.clientHeight);
        expect(scrolls).toBe(true);
        const rows = await panel.locator(".gba-dbg-bp-row").first().boundingBox();
        expect((await list.boundingBox())!.height).toBeLessThan(rows!.height * 7);
        await expect(panel.locator("#gdbg-bp-add")).toBeInViewport();
        await expect(panel.locator(".gba-dbg-bp-row").last()).toBeInViewport();

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given an SNES game, when the debugger opens, continues, stops and closes, then the game controls and the debugger always agree on whether it runs (nr-4k3v)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const cont = panel.locator("#gdbg-continue");

        // Opening stops the game: the controls say Resume, as for any pause.
        await waitForPausedState(page);
        await expect(cont).toHaveText("Continue (F5)");

        // Resume on the controls is Continue (F5).
        await page.locator("#pause").click();
        await waitForRunningState(page);
        await expect(cont).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-run-line")).toHaveText("Running. Pause (F5) stops it where it is.");
        await expect(panel.locator("#gdbg-step-over")).toBeDisabled();

        // Pause on the controls is Pause (F5): stopped, fresh, steps usable.
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await expect(cont).toHaveText("Continue (F5)");
        await expect(panel.locator("#gdbg-step-over")).toBeEnabled();
        await expect(panel.locator(".dbg-run-line")).toHaveCount(0);

        // Continue in the debugger leaves no second pause behind.
        await cont.click();
        await waitForRunningState(page);
        await expect(cont).toHaveText("Pause (F5)");

        // A stop the game reaches by itself turns the controls to Resume, as the reload cases show;
        // a step from a stop keeps them there.
        await page.keyboard.press("F5");
        await waitForPausedState(page);
        await panel.locator("#gdbg-step-into").click();
        await waitForPausedState(page);

        // Closing from a stop lets the game run on, and the controls go back to Pause.
        await page.locator("#dbg-close").click();
        await waitForRunningState(page);
        await expect(panel).toBeHidden();
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });

    test("Given a game paused on the controls, when the debugger opens and Continue is pressed, then the game runs and no second pause is left; closing from a stop does the same (nr-4k3v)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        await loadSnesRom(page);
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        const panel = page.locator("#debugger-panel");
        const cont = panel.locator("#gdbg-continue");
        await expect(cont).toHaveText("Continue (F5)");
        await waitForPausedState(page);

        await cont.click();
        await waitForRunningState(page);
        await expect(cont).toHaveText("Pause (F5)");

        // Paused on the controls again with the panel closed, then opened and closed from a stop.
        await page.locator("#dbg-close").click();
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        await expect(cont).toHaveText("Continue (F5)");
        await page.locator("#dbg-close").click();
        await waitForRunningState(page);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });
});
