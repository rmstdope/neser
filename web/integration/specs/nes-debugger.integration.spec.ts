import { test, expect } from "@playwright/test";
import { startFromBundledRom } from "../helpers/lifecycle.helpers";

// The NES debugger follows the same rules as the other consoles' (nr-m2ea.3).
test.describe("The NES web debugger", () => {
    test("Given an NES game running with the panel closed, when F10 is pressed, then the panel opens and the CPU Trace has the step", async ({ page }) => {
        await startFromBundledRom(page);
        const panel = page.locator("#debugger-panel");
        await expect(panel).toBeHidden();

        await page.keyboard.press("F10");

        await expect(panel.locator("#dbg-continue")).toHaveText("Continue (F5)");
        await expect(panel.locator(".debugger-trace-row").first()).toBeVisible();
    });
});
