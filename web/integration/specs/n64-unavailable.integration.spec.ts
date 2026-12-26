import { expect, test } from "@playwright/test";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalN64RomBytes } from "../helpers/n64_rom.helpers";

test("Given an N64 game is running, then Play together and Record say they are not available yet", async ({ page }) => {
    await openApp(page);
    await page.locator("#rom").setInputFiles({ name: "looper.z64", mimeType: "application/octet-stream", buffer: makeMinimalN64RomBytes() });
    await waitForRunningState(page);

    const playTogether = page.locator("#netplay-open");
    await expect(playTogether).toHaveAttribute("aria-disabled", "true");
    await expect(playTogether).toHaveAttribute("data-tip", "Play together is not available for Nintendo 64 games yet");

    const record = page.locator("#record-open");
    await expect(record).toBeDisabled();
    await expect(record).toHaveAttribute("data-tip", "Recording runs is not available for Nintendo 64 games yet");
});
