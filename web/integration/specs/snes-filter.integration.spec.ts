import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import {
    loadRomFromFileInput,
    openApp,
    waitForPausedState,
    waitForRunningState,
    pickNext
} from "../helpers/lifecycle.helpers";
import { makeMinimalSnesRomBytes } from "../helpers/snes_rom.helpers";

const FILTER_SELECTOR = "#filter-toggle";

async function loadSnesRom(page: Page) {
    await page.locator("#rom").setInputFiles({
        name: "filter.sfc",
        mimeType: "application/octet-stream",
        buffer: makeMinimalSnesRomBytes()
    });
    await waitForRunningState(page);
}

test.describe("SNES screen filters (nr-gtx)", () => {
    test("Given the first SNES game on the page, then it starts on None and Filter and F4 cycle None, NTSC, CRT, also while paused", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: None");

        await pickNext(page, filter);
        await expect(filter).toHaveText("Filter: NTSC");
        await pickNext(page, filter);
        await expect(filter).toHaveText("Filter: CRT");
        await pickNext(page, filter);
        await expect(filter).toHaveText("Filter: None");

        await filter.blur();
        await page.keyboard.press("F4");
        await expect(filter).toHaveText("Filter: NTSC");

        await page.locator("#pause").click();
        await waitForPausedState(page);
        await pickNext(page, filter);
        await expect(filter).toHaveText("Filter: CRT");
        await filter.blur();
        await page.keyboard.press("F4");
        await expect(filter).toHaveText("Filter: None");
    });

    test("Given an SNES game after an untouched NES game, then it keeps the NES game's NTSC", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(filter).toHaveText("Filter: NTSC");

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: NTSC");
    });

    test("Given an SNES game after a Game Boy game on its own look, then it starts on None", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);

        await page.locator("#rom").setInputFiles({
            name: "dmg-acid2.gb",
            mimeType: "application/octet-stream",
            buffer: readFileSync(path.join(process.cwd(), "roms", "gb", "automated_tests", "acid", "dmg-acid2.gb"))
        });
        await waitForRunningState(page);
        await expect(filter).toHaveText("Filter: Game Boy");

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: None");
    });

    // nr-7r8k: the SNES game's None is the Game Boy's too, and used to carry back, with Grey.
    test("Given a Game Boy game, an SNES game, then the same Game Boy game, then it is back on the Game Boy look and DMG Green", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);
        const palette = page.locator("#palette-cycle");
        const loadGbRom = async () => {
            await page.locator("#rom").setInputFiles({
                name: "dmg-acid2.gb",
                mimeType: "application/octet-stream",
                buffer: readFileSync(path.join(process.cwd(), "roms", "gb", "automated_tests", "acid", "dmg-acid2.gb"))
            });
            await waitForRunningState(page);
        };

        await loadGbRom();
        await expect(filter).toHaveText("Filter: Game Boy");
        await expect(palette).toHaveText("Palette: DMG Green");

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: None");

        await loadGbRom();
        await expect(filter).toHaveText("Filter: Game Boy");
        await expect(palette).toHaveText("Palette: DMG Green");
    });

    // nr-5cdb: with the Game Boy filter off, the core started the palette on Grey.
    test("Given a Game Boy game left on None and DMG Green, an SNES game, then the same Game Boy game, then it is back on None and DMG Green", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);
        const palette = page.locator("#palette-cycle");
        const loadGbRom = async () => {
            await page.locator("#rom").setInputFiles({
                name: "dmg-acid2.gb",
                mimeType: "application/octet-stream",
                buffer: readFileSync(path.join(process.cwd(), "roms", "gb", "automated_tests", "acid", "dmg-acid2.gb"))
            });
            await waitForRunningState(page);
        };

        await loadGbRom();
        await expect(palette).toHaveText("Palette: DMG Green");
        while ((await filter.textContent()) !== "Filter: None") await pickNext(page, filter);
        await expect(palette).toHaveText("Palette: DMG Green");

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: None");

        await loadGbRom();
        await expect(filter).toHaveText("Filter: None");
        await expect(palette).toHaveText("Palette: DMG Green");
    });

    test("Given a first NES ROM that fails to load, then the first SNES game still starts on None", async ({ page }) => {
        await openApp(page);
        const filter = page.locator(FILTER_SELECTOR);

        await page.locator("#rom").setInputFiles({
            name: "broken.nes",
            mimeType: "application/octet-stream",
            buffer: Buffer.from("not a ROM")
        });
        await expect(page.locator("#status")).toHaveText("No NES game header was found; the file may be damaged or not an NES game.");

        await loadSnesRom(page);
        await expect(filter).toHaveText("Filter: None");
    });
});
