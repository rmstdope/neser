import { test, expect, Page } from "@playwright/test";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { closeSettings, openApp, openSettings, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalSnesRomBytes, makeSnesTimerRomBytes } from "../helpers/snes_rom.helpers";

// The minimal ROM runs `nop` at $00:8000, then spins on `bra` at $00:8001, with no interrupt enabled.

async function loadSnesRom(page: Page, rom: Buffer = makeMinimalSnesRomBytes()) {
    await page.locator("#rom").setInputFiles({
        name: "debugger.sfc",
        mimeType: "application/octet-stream",
        buffer: rom,
    });
    await waitForRunningState(page);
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

        await expect(panel.locator(".debugger-controls-upper button")).toHaveText(["Continue (F5)", "Step over (F10)", "Step into (F11)", "PPU Viewer"]);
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
        await loadSnesRom(page);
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
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        // About five seconds of countdown, then a V target past the last scanline.
        const panel = await openSnesDebugger(page, makeSnesTimerRomBytes({ delay: 40, vtime: 0x1FF }));
        const first = panel.locator(".gba-dbg-below > .dbg-wait-card p").first();
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(first).toHaveClass("dbg-wait-why");
        await expect(first).toHaveText("The game runs on until the next IRQ event or a breakpoint.", { timeout: 30000 });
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
});
