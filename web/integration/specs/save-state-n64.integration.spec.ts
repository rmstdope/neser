import { expect, test, type Page } from "@playwright/test";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalN64RomBytes } from "../helpers/n64_rom.helpers";

const SAVE_STATE_SECTION_SELECTOR = "#save-state-section";
const SAVE_STATE_BUTTON_SELECTOR = "#save-state";
const LOAD_STATE_BUTTON_SELECTOR = "#load-state";
const TOAST_SELECTOR = ".neser-toast";

async function openN64Game(page: Page) {
    await page.locator("#rom").setInputFiles({
        name: "looper.z64",
        mimeType: "application/octet-stream",
        buffer: makeMinimalN64RomBytes(),
    });
    await waitForRunningState(page);
}

test.describe("Nintendo 64 save states (nr-yjxh.4)", () => {
    test("Given an N64 game is running, when Save and Load are used, then they work as for the other consoles and the state outlives a reload", async ({
        page,
    }) => {
        await openApp(page);
        await openN64Game(page);

        const saveStateSection = page.locator(SAVE_STATE_SECTION_SELECTOR);
        const saveButton = page.locator(SAVE_STATE_BUTTON_SELECTOR);
        const loadButton = page.locator(LOAD_STATE_BUTTON_SELECTOR);

        await expect(saveButton).toBeEnabled();
        await expect(page.getByText("Save states are not available for Nintendo 64 games yet")).toHaveCount(0);
        await expect(loadButton).toBeDisabled();

        await saveButton.click();
        await expect(page.locator(TOAST_SELECTOR).filter({ hasText: "State saved" })).toBeVisible({ timeout: 10_000 });
        await expect(saveStateSection).toHaveAttribute("data-save-state", "saved", { timeout: 10_000 });
        await expect(loadButton).toBeEnabled();

        await loadButton.click();
        await expect(page.locator(TOAST_SELECTOR).filter({ hasText: "State loaded" })).toBeVisible({ timeout: 10_000 });
        await expect(saveStateSection).toHaveAttribute("data-save-state", "loaded", { timeout: 10_000 });

        await openApp(page);
        await openN64Game(page);
        await expect(loadButton).toBeEnabled({ timeout: 10_000 });
    });
});
