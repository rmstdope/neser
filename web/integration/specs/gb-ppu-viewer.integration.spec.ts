import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { closeSettings, openApp, openSettings, waitForRunningState } from "../helpers/lifecycle.helpers";

const ACID_DIR = path.join("roms", "gb", "automated_tests", "acid");
const COLOR_GAME = "cgb-acid2.gbc";
const PLAIN_GAME = "dmg-acid2.gb";

async function loadGbRom(page: Page, fileName: string) {
    await page.locator("#rom").setInputFiles({
        name: fileName,
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), ACID_DIR, fileName)),
    });
    await waitForRunningState(page);
}

/** Runs `fileName` and opens its debugger with F5; `firstTime` also turns the bug button on. */
async function openGbDebugger(page: Page, fileName: string, firstTime = true) {
    await openApp(page);
    if (firstTime) {
        await openSettings(page, "Developer");
        await page.getByLabel("Show debugger button").check();
        await closeSettings(page);
    }
    await loadGbRom(page, fileName);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#dbg-continue")).toBeVisible();
    return panel;
}

const viewer = (panel: ReturnType<Page["locator"]>) => panel.locator(".gb-ppu-overlay");

test.describe("The PPU viewer with a Game Boy game", () => {
    test("Given a Color game, when the viewer opens, then each tab shows its view and a step keeps the choices", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        const panel = await openGbDebugger(page, COLOR_GAME);
        const toggle = panel.locator("#dbg-toggle-ppu-viewer");
        await expect(toggle).toHaveText("Show PPU Viewer");
        await expect(viewer(panel)).toHaveCount(0);

        await toggle.click();
        await expect(toggle).toHaveText("Hide PPU Viewer");
        await expect(viewer(panel).locator(".debugger-ppu-title")).toHaveText("PPU Viewer");
        await expect(viewer(panel).locator(".gb-ppu-tab")).toHaveText(["Tiles", "Backgrounds", "Sprites", "Palettes"]);
        await expect(panel.locator(".debugger-controls-lower")).toBeVisible();

        // Tiles: both banks, a palette to step through, the tile under the mouse.
        await expect(viewer(panel).locator(".gb-ppu-bank-title")).toHaveText(["Bank 0", "Bank 1"]);
        await expect(panel.locator("#dbg-gb-ppu-pal-name")).toHaveText("BG 0");
        await panel.locator("#dbg-gb-ppu-pal-prev").click();
        await expect(panel.locator("#dbg-gb-ppu-pal-name")).toHaveText("Sprites 7");
        await panel.locator("#dbg-gb-ppu-pal-next").click();
        await panel.locator("#dbg-gb-ppu-pal-next").click();
        await expect(panel.locator("#dbg-gb-ppu-pal-name")).toHaveText("BG 1");
        const readout = panel.locator("#dbg-gb-ppu-readout");
        await expect(readout).toHaveText("Point at a tile to read its address.");
        await panel.locator("#dbg-gb-ppu-tiles-1").hover({ position: { x: 2, y: 2 } });
        await expect(readout).toHaveText("Tile 000 · bank 1 · 8000");
        await panel.locator("#dbg-gb-ppu-pal-name").hover();
        await expect(readout).toHaveText("Point at a tile to read its address.");

        // Backgrounds: one map at a time, the buttons naming what uses them.
        await panel.locator("#dbg-gb-ppu-tab-backgrounds").click();
        await expect(viewer(panel).locator(".gb-ppu-map-btn")).toHaveCount(2);
        await expect(viewer(panel).locator(".gb-ppu-map-btn").first()).toHaveText(/^9800 · /);
        await expect(viewer(panel).locator(".gb-ppu-info")).toHaveText(/^9800: /);
        await panel.locator("#dbg-gb-ppu-map-1").click();
        await expect(viewer(panel).locator(".gb-ppu-info")).toHaveText(/^9C00: /);
        await expect(panel.locator("#dbg-gb-ppu-map-1")).toHaveAttribute("aria-pressed", "true");

        // Sprites: 40 squares; a pick stays while the game is stepped.
        await panel.locator("#dbg-gb-ppu-tab-sprites").click();
        await expect(viewer(panel).locator(".gb-ppu-sprite-header")).toHaveText(/^40 sprites · \d+ on screen$/);
        await expect(viewer(panel).locator(".gb-ppu-sprite")).toHaveCount(40);
        await expect(panel.locator("#dbg-gb-ppu-sprite-0")).toHaveClass(/gb-ppu-picked/);
        await panel.locator("#dbg-gb-ppu-sprite-5").click();
        await expect(viewer(panel).locator(".gb-ppu-detail-line").first()).toHaveText(/^Sprite 5 · /);
        await page.locator("#screen").focus();
        await page.keyboard.press("F11");
        await expect(panel.locator(".debugger-trace-row")).toHaveCount(1);
        await expect(panel.locator("#dbg-gb-ppu-sprite-5")).toHaveClass(/gb-ppu-picked/);
        await expect(toggle).toHaveText("Hide PPU Viewer");

        // Palettes: two grids of eight rows of four.
        await panel.locator("#dbg-gb-ppu-tab-palettes").click();
        await expect(viewer(panel).locator(".gb-ppu-grid-title")).toHaveText(["Backgrounds", "Sprites"]);
        await expect(viewer(panel).locator(".gb-ppu-swatch")).toHaveCount(64);
        await viewer(panel).locator(".gb-ppu-swatch").first().hover();
        await expect(readout).toHaveText(/^Backgrounds palette 0, colour 0 · [0-9A-F]{4} · R=\d+ G=\d+ B=\d+$/);

        await toggle.click();
        await expect(viewer(panel)).toHaveCount(0);
        await expect(toggle).toHaveText("Show PPU Viewer");
        await expect(panel.locator(".disasm-current")).toHaveCount(1);
        expect(consoleErrors).toHaveLength(0);
        expect(pageErrors).toHaveLength(0);
    });

    test("Given choices made in the viewer, when the debugger closes and the page reloads, then the viewer opens closed and brings them back", async ({ page }) => {
        const panel = await openGbDebugger(page, COLOR_GAME);
        await panel.locator("#dbg-toggle-ppu-viewer").click();
        await panel.locator("#dbg-gb-ppu-tab-sprites").click();
        await panel.locator("#dbg-gb-ppu-sprite-7").click();

        // Closing the debugger (the bug button) closes the viewer with it.
        await page.locator("#debugger-open").click();
        await expect(panel).toBeHidden();
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        await expect(panel.locator("#dbg-toggle-ppu-viewer")).toHaveText("Show PPU Viewer");

        await page.reload();
        await openGbDebugger(page, COLOR_GAME, false);
        await expect(panel.locator("#dbg-toggle-ppu-viewer")).toHaveText("Show PPU Viewer");
        await expect(viewer(panel)).toHaveCount(0);
        await panel.locator("#dbg-toggle-ppu-viewer").click();
        await expect(viewer(panel).locator(".gb-ppu-tab[aria-selected='true']")).toHaveText("Sprites");
        await expect(panel.locator("#dbg-gb-ppu-sprite-7")).toHaveClass(/gb-ppu-picked/);
    });

    test("Given a plain game and a remembered Color palette, when the viewer opens, then it shows one bank in BGP and three grey rows", async ({ page }) => {
        await page.addInitScript(() => {
            localStorage.setItem("neser.gbDebugger.ppuViewer", JSON.stringify({ tab: "tiles", map: 0, sprite: 0, palette: "BG 5" }));
        });
        const panel = await openGbDebugger(page, PLAIN_GAME);
        await panel.locator("#dbg-toggle-ppu-viewer").click();
        await expect(viewer(panel).locator(".gb-ppu-bank-title")).toHaveCount(0);
        await expect(viewer(panel).locator("canvas.gb-ppu-tiles")).toHaveCount(1);
        await expect(panel.locator("#dbg-gb-ppu-pal-name")).toHaveText("BGP");
        await panel.locator("#dbg-gb-ppu-tiles-0").hover({ position: { x: 2, y: 2 } });
        await expect(panel.locator("#dbg-gb-ppu-readout")).toHaveText("Tile 000 · 8000");

        await panel.locator("#dbg-gb-ppu-tab-palettes").click();
        await expect(viewer(panel).locator(".gb-ppu-row-name")).toHaveText(["BGP", "OBP0", "OBP1"]);
        await viewer(panel).locator(".gb-ppu-swatch").first().hover();
        await expect(panel.locator("#dbg-gb-ppu-readout")).toHaveText(/^BGP colour 0 · shade \d · BGP=[0-9A-F]{2}$/);
    });

    test("Given a phone-wide window, when the viewer opens, then every tab fits its width and the banks stay side by side", async ({ page }) => {
        await page.setViewportSize({ width: 420, height: 900 });
        const panel = await openGbDebugger(page, COLOR_GAME);
        await panel.locator("#dbg-toggle-ppu-viewer").click();
        // Measured once drawn, which the game host answers a turn later (nr-99pa.9.6).
        await expect(panel.locator("#dbg-gb-ppu-tiles-1")).toBeVisible();
        const overlay = (await viewer(panel).boundingBox())!;
        expect(overlay.x + overlay.width).toBeLessThanOrEqual(420);
        const bank0 = (await panel.locator("#dbg-gb-ppu-tiles-0").boundingBox())!;
        const bank1 = (await panel.locator("#dbg-gb-ppu-tiles-1").boundingBox())!;
        expect(Math.abs(bank0.y - bank1.y)).toBeLessThan(2);
        expect(bank1.x).toBeGreaterThan(bank0.x + bank0.width - 1);
        for (const tab of ["tiles", "backgrounds", "sprites", "palettes"]) {
            await panel.locator(`#dbg-gb-ppu-tab-${tab}`).click();
            await expect(panel.locator(`#dbg-gb-ppu-tab-${tab}`)).toHaveAttribute("aria-selected", "true");
            const widest = await viewer(panel).evaluate((el) =>
                Math.max(...[...el.querySelectorAll("*")].map((child) => child.getBoundingClientRect().right)));
            expect(widest, tab).toBeLessThanOrEqual(overlay.x + overlay.width + 1);
        }
    });
});
