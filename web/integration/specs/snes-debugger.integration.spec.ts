import { test, expect, Page } from "@playwright/test";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";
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
        await expect(panel.locator(".disasm-current")).toContainText("008000:");
        await expect(panel.locator("#gdbg-trace")).toHaveText("No instructions traced yet");
        // Past the card's half second: nothing is waited for any more.
        await page.waitForTimeout(700);
        await expect(card).toHaveCount(0);
        await page.keyboard.press("F5");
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

    test("Given an SNES game that never enables its timer interrupt, when Run to IRQ is pressed, then the waiting card shows until Continue closes the panel", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openSnesDebugger(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to IRQ…");
        await expect(card.locator("p").first()).toHaveText("The game runs on until the next IRQ event or a breakpoint.");
        await page.waitForTimeout(600);
        await expect(card).toBeVisible();

        await panel.locator("#gdbg-continue").click();
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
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
