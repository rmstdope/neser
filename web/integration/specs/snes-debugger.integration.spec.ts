import { test, expect, Page } from "@playwright/test";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { closeSettings, openApp, openSettings, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalSnesRomBytes } from "../helpers/snes_rom.helpers";

// The minimal ROM runs `nop` at $00:8000, then spins on `bra` at $00:8001, with no interrupt enabled.

async function loadSnesRom(page: Page) {
    await page.locator("#rom").setInputFiles({
        name: "debugger.sfc",
        mimeType: "application/octet-stream",
        buffer: makeMinimalSnesRomBytes(),
    });
    await waitForRunningState(page);
}

/** Runs the game and opens the debugger with F5. */
async function openSnesDebugger(page: Page) {
    await loadSnesRom(page);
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

    test("Given an SNES game that never enables its timer interrupt, when Run to IRQ is pressed, then the waiting card shows until F5 stops the game where it is, and the panel's × closes it", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to IRQ…");
        await expect(card.locator("p")).toHaveText([
            "The game runs on until the next IRQ event or a breakpoint.",
            "Pause (F5) stops it where it is.",
        ]);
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
