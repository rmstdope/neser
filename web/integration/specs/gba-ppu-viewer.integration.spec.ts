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

/** F5 with the game focused: the panel opens paused. */
async function pressF5(page: Page) {
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#gdbg-continue")).toBeVisible();
    return panel;
}

const viewer = (panel: ReturnType<Page["locator"]>) => panel.locator(".gppu-overlay");

/** Under the waiting card, the open viewer is one opaque sheet, and only what it shows is dimmed. */
async function expectSolidAndDimmed(panel: ReturnType<Page["locator"]>) {
    await expect(panel.locator(".gba-dbg-below")).toHaveClass(/dbg-waiting/);
    await expect(viewer(panel)).toHaveCSS("opacity", "1");
    await expect(viewer(panel)).toHaveCSS("background-color", "rgb(9, 15, 25)");
    const children = await viewer(panel).locator(":scope > *").all();
    expect(children.length).toBeGreaterThan(0);
    for (const child of children) await expect(child).toHaveCSS("opacity", "0.35");
}

/** What a person sees at the card's centre is the card, not the viewer drawn over it. */
async function expectCardOnTop(page: Page, panel: ReturnType<Page["locator"]>) {
    const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
    const b = (await card.boundingBox())!;
    const onCard = await page.evaluate(
        ([x, y]) => document.elementFromPoint(x, y)?.closest(".dbg-wait-card") !== null,
        [b.x + b.width / 2, b.y + b.height / 2],
    );
    expect(onCard).toBe(true);
}

test.describe("The PPU viewer with a GBA game", () => {
    test("Given a GBA game paused in the debugger, when PPU Viewer is pressed, then the four tabs show its video state, a step and Continue and Pause keep the choices, and a reload forgets them", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        await loadGbaRom(page);
        const panel = await pressF5(page);
        const toggle = panel.locator("#gdbg-ppu");

        await expect(toggle).toBeEnabled();
        await expect(toggle).toHaveAttribute("aria-pressed", "false");
        await expect(viewer(panel)).toHaveCount(0);

        await toggle.click();
        await expect(toggle).toHaveText("PPU Viewer");
        await expect(toggle).toHaveAttribute("aria-pressed", "true");
        await expect(viewer(panel).locator(".debugger-ppu-title")).toHaveText("GBA PPU Viewer");
        await expect(viewer(panel).locator(".gppu-tab")).toHaveText(["Tiles", "Backgrounds", "Sprites", "Palettes"]);
        await expect(panel.locator(".debugger-controls-lower")).toBeVisible();

        // Tiles: both halves, and the tile under the mouse.
        await expect(viewer(panel).locator(".gppu-half-title")).toHaveText(["Backgrounds (blocks 0–3)", "Sprites (blocks 4–5)"]);
        const readout = panel.locator("#gppu-readout");
        await expect(readout).toHaveText("Point at a tile to read its address.");
        await panel.locator("#gppu-tiles-0").hover({ position: { x: 20, y: 6 } });
        await expect(readout).toHaveText(/^Tile [0-9A-F]{3} · block [0-3] · 060[0-9A-F]{5}$/);
        await panel.locator("#gppu-colours-256").click();
        await expect(panel.locator("#gppu-pal-prev")).toBeDisabled();
        await panel.locator("#gppu-colours-16").click();

        // Backgrounds: the mode beside the layer buttons and the outline's caption.
        await panel.locator("#gppu-tab-backgrounds").click();
        await expect(viewer(panel).locator(".gppu-mode")).toHaveText(/^· Mode [0-5]$/);
        await expect(viewer(panel).locator(".gppu-caption")).toHaveText("Yellow outline: the part on screen now.");

        // Palettes: the two grids.
        await panel.locator("#gppu-tab-palettes").click();
        await expect(viewer(panel).locator(".gppu-grid-title")).toHaveText(["Backgrounds", "Sprites"]);
        await expect(viewer(panel).locator(".gppu-swatch")).toHaveCount(512);
        await panel.locator(".gppu-swatch").first().hover();
        await expect(readout).toHaveText(/^Backgrounds palette 0, colour 0 · [0-9A-F]{4} · R=\d+ G=\d+ B=\d+$/);

        // Sprites: pick one; a step shows the new state and keeps the pick.
        await panel.locator("#gppu-tab-sprites").click();
        await expect(viewer(panel).locator(".gppu-sprite-header")).toHaveText(/^128 sprites · \d+ on screen$/);
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "0");
        await panel.locator("[data-sprite='5']").click();
        await expect(viewer(panel).locator(".gppu-detail-line").first()).toHaveText(/^Sprite 5 · /);
        await page.locator("#screen").focus();
        await page.keyboard.press("F11");
        await expect(panel.locator("#gppu-tab-sprites")).toHaveAttribute("aria-selected", "true");
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "5");

        // Continue runs the game on under the panel and Pause stops it: the viewer and its choices stay (nr-fqll).
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(toggle).toHaveAttribute("aria-pressed", "true");
        await expect(panel.locator("#gppu-tab-sprites")).toHaveAttribute("aria-selected", "true");
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "5");

        // Pressed again, it closes and the code shows.
        await toggle.click();
        await expect(viewer(panel)).toHaveCount(0);
        await expect(toggle).toHaveAttribute("aria-pressed", "false");
        await expect(panel.locator(".disasm-current")).toBeVisible();

        // A reload forgets it all.
        await openApp(page);
        await loadGbaRom(page);
        await pressF5(page);
        await expect(viewer(panel)).toHaveCount(0);
        await toggle.click();
        await expect(panel.locator("#gppu-tab-tiles")).toHaveAttribute("aria-selected", "true");

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given a narrow window, when the viewer opens, then its tabs fit inside it and it scrolls", async ({ page }) => {
        await page.setViewportSize({ width: 420, height: 800 });
        await openApp(page);
        await loadGbaRom(page);
        const panel = await pressF5(page);
        await panel.locator("#gdbg-ppu").click();
        await panel.locator("#gppu-tab-palettes").click();
        // Measured once the tab is drawn, which the game host answers a turn later (nr-99pa.9.6).
        await expect(panel.locator("#gppu-tab-palettes")).toHaveAttribute("aria-selected", "true");
        const box = (await viewer(panel).boundingBox())!;
        for (const tab of await viewer(panel).locator(".gppu-tab").all()) {
            const t = (await tab.boundingBox())!;
            expect(t.x).toBeGreaterThanOrEqual(box.x - 0.5);
            expect(t.x + t.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
        }
        // The two grids stay side by side.
        const [left, right] = await viewer(panel).locator(".gppu-grid-block").all();
        expect((await right.boundingBox())!.y).toBeCloseTo((await left.boundingBox())!.y, 0);
        await expect(viewer(panel).locator(".gppu-body")).toHaveCSS("overflow-y", "auto");
    });

    test("Given the viewer open on armwrestler, which runs no timer, when Run to Timer waits, then the viewer dims as one solid sheet under the card, stays usable, closes to the dimmed code, reopens dimmed, and Pause brings it back to full brightness (nr-ivme, nr-fqll)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        await loadGbaRom(page);
        const panel = await pressF5(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("#gdbg-ppu").click();
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to Timer…");

        await expectSolidAndDimmed(panel);
        await expectCardOnTop(page, panel);

        // Still usable: a tab press is taken while the card is up.
        await panel.locator("#gppu-tab-palettes").click();
        await expect(panel.locator("#gppu-tab-palettes")).toHaveAttribute("aria-selected", "true");
        await expectSolidAndDimmed(panel);

        // Closed while waiting: the dimmed code and registers, as with the viewer never opened.
        await panel.locator("#gdbg-ppu").click();
        await expect(viewer(panel)).toHaveCount(0);
        await expect(panel.locator(".gba-dbg-body")).toHaveCSS("opacity", "0.35");
        await expect(card).toBeVisible();

        // Opened while waiting: it comes in already solid and dimmed, under the card.
        await panel.locator("#gdbg-ppu").click();
        await expectSolidAndDimmed(panel);
        await expectCardOnTop(page, panel);

        // Pause (F5) ends the wait: the card goes and the viewer is at full brightness.
        await page.locator("#screen").focus();
        await page.keyboard.press("F5");
        await expect(panel.locator(".dbg-wait-card")).toHaveCount(0);
        await expect(viewer(panel)).toHaveCSS("opacity", "1");
        for (const child of await viewer(panel).locator(":scope > *").all()) await expect(child).toHaveCSS("opacity", "1");

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given a narrow window and the viewer open, when Run to Timer waits, then the viewer stays solid and dimmed and the card fits inside it (nr-ivme)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await page.setViewportSize({ width: 420, height: 800 });
        await openApp(page);
        await loadGbaRom(page);
        const panel = await pressF5(page);
        await panel.locator("#gdbg-ppu").click();
        await panel.locator("[data-gdbg-run='4']").click();
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await expect(card).toBeVisible();
        await expectSolidAndDimmed(panel);
        const box = (await viewer(panel).boundingBox())!;
        const c = (await card.boundingBox())!;
        expect(c.x).toBeGreaterThanOrEqual(box.x - 0.5);
        expect(c.x + c.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });
});
