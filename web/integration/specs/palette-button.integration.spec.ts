import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import {
    loadGbaRomFromFileInput,
    loadRomFromFileInput,
    openApp,
    waitForIdleState,
    waitForPausedState,
    waitForRunningState,
    pickNext
} from "../helpers/lifecycle.helpers";

const PALETTE_BUTTON_SELECTOR = "#palette-cycle";
const TOAST_SELECTOR = ".neser-toast";
const ACID_DIR = path.join("roms", "gb", "automated_tests", "acid");

async function loadGbRom(page: Page, fileName: string) {
    await page.locator("#rom").setInputFiles({
        name: fileName,
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), ACID_DIR, fileName))
    });
    await waitForRunningState(page);
}

test.describe("Palette button (does what F8 does)", () => {
    test("Given an NES game, when Palette or F8 is pressed, then the label names the new palette and the toast shows", async ({ page }) => {
        await openApp(page);
        const palette = page.locator(PALETTE_BUTTON_SELECTOR);
        await expect(palette).toBeHidden();

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(palette).toBeVisible();
        await expect(palette).toHaveText("Palette: Default");
        await expect(palette).toHaveAttribute("aria-keyshortcuts", "F8");

        // Sits right after Filter and before Mute in the control bar.
        const order = await page.locator("#emulation-controls button").evaluateAll((els) =>
            els.filter((el) => (el as HTMLElement).offsetParent !== null).map((el) => el.id)
        );
        expect(order.slice(order.indexOf("filter-toggle"), order.indexOf("mute") + 1)).toEqual([
            "filter-toggle",
            "palette-cycle",
            "mute"
        ]);

        await pickNext(page, palette);
        await expect(palette).toHaveText("Palette: NesDev");
        await expect(page.locator(TOAST_SELECTOR).filter({ hasText: "Palette: NesDev" })).toBeVisible();
        await expect(palette).toBeFocused();

        await page.keyboard.press("F8");
        await expect(palette).toHaveText("Palette: Smooth");

        for (const name of ["Classic", "Composite Direct", "Mesen", "Default"]) {
            await pickNext(page, palette);
            await expect(palette).toHaveText(`Palette: ${name}`);
        }

        // Paused, it keeps its place in the bar but cannot be pressed: no new frame would show the change.
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await expect(palette).toBeVisible();
        await expect(palette).toBeDisabled();
        // F8 does what the button does, so it waits too.
        const pausedLabel = await palette.textContent();
        await page.keyboard.press("F8");
        await expect(palette).toHaveText(pausedLabel!);
        await page.locator("#pause").click();
        await expect(palette).toBeEnabled();

        await page.locator("#stop").click();
        await waitForIdleState(page);
        await expect(palette).toBeHidden();
    });

    test("Given games of each system, then it shows only where F8 changes something, with each game's starting palette or the Game Boy palette last shown", async ({ page }) => {
        await openApp(page);
        const palette = page.locator(PALETTE_BUTTON_SELECTOR);
        const filter = page.locator("#filter-toggle");

        // A Game Boy game starts under the Game Boy screen filter, whose starting palette is DMG Green.
        await loadGbRom(page, "dmg-acid2.gb");
        await expect(filter).toHaveText("Filter: Game Boy");
        await expect(palette).toHaveText("Palette: DMG Green");
        await pickNext(page, palette);
        await expect(palette).toHaveText("Palette: Pocket");

        // Another original Game Boy game under the filter comes back on the palette last shown,
        // not the filter's DMG Green (nr-5cdb).
        await loadGbRom(page, "dmg-acid2.gb");
        await expect(filter).toHaveText("Filter: Game Boy");
        await expect(palette).toHaveText("Palette: Pocket");

        // With the filter off the palette stays, and presses go on cycling.
        while ((await filter.textContent()) !== "Filter: None") await pickNext(page, filter);
        await expect(palette).toHaveText("Palette: Pocket");
        await pickNext(page, palette);
        await expect(palette).toHaveText("Palette: Light");
        await pickNext(page, palette);
        await expect(palette).toHaveText("Palette: Grey");
        await pickNext(page, palette);
        await pickNext(page, palette);
        await expect(palette).toHaveText("Palette: Pocket");

        // Another original Game Boy game straight after comes back on the palette last shown on
        // one, not its own starting palette (nr-5cdb).
        await loadGbRom(page, "dmg-acid2.gb");
        await expect(filter).toHaveText("Filter: None");
        await expect(palette).toHaveText("Palette: Pocket");

        await loadGbRom(page, "cgb-acid2.gbc");
        await expect(palette).toBeHidden();

        await loadGbaRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(palette).toBeHidden();
    });
});
