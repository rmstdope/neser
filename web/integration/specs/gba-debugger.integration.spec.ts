import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";

const ROM = path.join("roms", "gba", "automated_tests", "armwrestler", "armwrestler-gba-fixed.gba");

async function loadGbaRom(page: Page) {
    await page.locator("#rom").setInputFiles({
        name: "armwrestler-gba-fixed.gba",
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), ROM)),
    });
    await waitForRunningState(page);
}

/** Runs the game for a moment, so it sits in its main loop, then opens the debugger with F5. */
async function openGbaDebugger(page: Page) {
    await loadGbaRom(page);
    await page.waitForTimeout(1000);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#gdbg-continue")).toBeVisible();
    return panel;
}

test.describe("The debugger with a GBA game", () => {
    test("Given a GBA game, when F5 is pressed, then the panel opens paused; a Frame breakpoint stops the game there, and after a reload it is kept and stops it again", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openGbaDebugger(page);

        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▸ Breakpoints (0)");
        await expect(panel.locator("#gdbg-trace")).toContainText("No instructions traced yet");
        await expect(panel.locator("#gdbg-ppu")).toBeDisabled();
        await expect(panel.locator(".disasm-current")).toHaveCount(1);

        await page.keyboard.press("F11");
        await expect(panel.locator("#gdbg-trace")).not.toContainText("No instructions traced yet");

        // A frame a little ahead: the game reaches it again after a reload.
        const frame = Number(/Frame: (\d+)/.exec((await panel.textContent()) ?? "")![1]) + 3;
        await panel.locator("#gdbg-bp-toggle").click();
        await panel.locator("#gdbg-bp-kind").selectOption({ label: "Frame" });
        await panel.locator("#gdbg-bp-value").fill(String(frame));
        await panel.locator("#gdbg-bp-value").press("Enter");
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");

        // Focus is in the value box, which keeps its keys, so Continue is clicked.
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator(".gba-dbg-hit")).toHaveText(`Paused at breakpoint: Frame ${frame}`);
        await expect(panel).toContainText(`Frame: ${frame}`);

        // A fresh page: only what this browser kept comes back.
        await openApp(page);
        // The kept breakpoint stops the game again on its own, and the panel opens for it.
        await loadGbaRom(page);
        await expect(panel.locator(".gba-dbg-hit")).toHaveText(`Paused at breakpoint: Frame ${frame}`);
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");
        await expect(panel.locator(".gba-dbg-bp-label")).toHaveText(`Frame ${frame}`);

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });
});
