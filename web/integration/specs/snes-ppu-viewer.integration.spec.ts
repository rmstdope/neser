import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeMinimalSnesRomBytes } from "../helpers/snes_rom.helpers";

const ROM = path.join(
    "roms", "snes", "automated_tests", "snes_test_roms", "PeterLemon", "SNES-PPU-BGMAP", "8x8", "4BPP",
    "8x8BGMap4BPP32x328PAL", "8x8BGMap4BPP32x328PAL.sfc",
);

async function loadSnesRom(page: Page, name = "bgmap.sfc", buffer = readFileSync(path.join(process.cwd(), ROM))) {
    await page.locator("#rom").setInputFiles({ name, mimeType: "application/octet-stream", buffer });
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

/** Lets the page draw `count` frames, one emulated frame at most to each. */
const runFrames = (page: Page, count: number) =>
    page.evaluate(
        (n) => new Promise<void>((done) => {
            const next = (left: number) => (left === 0 ? done() : requestAnimationFrame(() => next(left - 1)));
            next(n);
        }),
        count,
    );

/** Runs the game for 60 frames, so it has set its video up, then opens the viewer. */
async function openViewer(page: Page) {
    await openApp(page);
    await loadSnesRom(page);
    await runFrames(page, 60);
    const panel = await pressF5(page);
    await panel.locator("#gdbg-ppu").click();
    return panel;
}

const viewer = (panel: ReturnType<Page["locator"]>) => panel.locator(".gppu-overlay");

/** Whether a canvas shows more than one colour. */
const drawn = (page: Page, selector: string) =>
    page.locator(selector).evaluate((el) => {
        const canvas = el as HTMLCanvasElement;
        const data = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height).data;
        const colours = new Set<string>();
        for (let i = 0; i < data.length && colours.size < 2; i += 4) colours.add(data.slice(i, i + 3).join());
        return colours.size > 1;
    });

/** A picture keeps the shape of what it draws, however wide the panel makes it. */
async function expectInShape(page: Page, selector: string) {
    const shape = await page.locator(selector).evaluate((el) => {
        const canvas = el as HTMLCanvasElement;
        const box = canvas.getBoundingClientRect();
        return { shown: (box.width - 2) / (box.height - 2), drawn: canvas.width / canvas.height };
    });
    expect(shape.shown / shape.drawn).toBeCloseTo(1, 1);
}

test.describe("The PPU viewer with an SNES game", () => {
    test("Given an SNES game paused in the debugger, when PPU Viewer is pressed, then the five tabs show its video state, a step, a closed panel and another game keep the choices, and a reload forgets them", async ({ page }, testInfo) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        await loadSnesRom(page);
        await runFrames(page, 60);
        const panel = await pressF5(page);
        const toggle = panel.locator("#gdbg-ppu");
        await expect(toggle).toHaveAttribute("aria-pressed", "false");
        await expect(viewer(panel)).toHaveCount(0);

        await toggle.click();
        await expect(toggle).toHaveText("PPU Viewer");
        await expect(toggle).toHaveAttribute("aria-pressed", "true");
        await expect(viewer(panel).locator(".debugger-ppu-title")).toHaveText("SNES PPU Viewer");
        await expect(viewer(panel).locator(".gppu-tab")).toHaveText(["Tiles", "Backgrounds", "Sprites", "Palettes", "Screen"]);
        await expect(panel.locator(".debugger-controls-lower")).toBeVisible();
        const shot = (name: string) => panel.screenshot({ path: testInfo.outputPath(`${name}.png`) });

        // Tiles: the whole video memory, and the tile under the mouse.
        await expect(viewer(panel).locator(".gppu-caption")).toHaveText("Video memory 0000–7FFF");
        const readout = panel.locator("#gppu-readout");
        await expect(readout).toHaveText("Point at a tile to read its address.");
        expect(await drawn(page, "#sppu-tiles")).toBe(true);
        await expectInShape(page, "#sppu-tiles");
        await shot("tiles");
        await panel.locator("#sppu-tiles").hover({ position: { x: 20, y: 6 } });
        await expect(readout).toHaveText(/^Tile [0-9A-F]{3} · VRAM [0-9A-F]{4}$/);
        await panel.locator("#sppu-format-3").click();
        await expect(panel.locator("#gppu-pal-prev")).toBeDisabled();
        await expectInShape(page, "#sppu-tiles");
        await panel.locator("#sppu-format-1").click();

        // Backgrounds: the mode beside the layer buttons, the map and the outline's caption.
        await panel.locator("#gppu-tab-backgrounds").click();
        await expect(viewer(panel).locator(".gppu-mode")).toHaveText(/^· Mode [0-7]$/);
        await expect(viewer(panel).locator(".gppu-info")).toHaveText(/^BG1: \d+×\d+ · /);
        await expect(viewer(panel).locator(".gppu-caption")).toHaveText("Yellow outline: the part on screen now.");
        expect(await drawn(page, "#gppu-layer")).toBe(true);
        await expectInShape(page, "#gppu-layer");
        await shot("backgrounds");

        // Palettes: the one grid and a colour's value.
        await panel.locator("#gppu-tab-palettes").click();
        await expect(viewer(panel).locator(".gppu-swatch")).toHaveCount(256);
        await panel.locator("[data-index='129']").hover();
        await expect(readout).toHaveText(/^Sprites palette 0, colour 1 · CGRAM 81 · [0-9A-F]{4} · R=\d+ G=\d+ B=\d+$/);
        await shot("palettes");

        // Screen: both screens as composed, with read-only ticks.
        await panel.locator("#gppu-tab-screen").click();
        await expect(viewer(panel).locator(".gppu-half-title")).toHaveText(["Main screen", "Sub screen"]);
        expect(await drawn(page, "#sppu-screen-0")).toBe(true);
        await expectInShape(page, "#sppu-screen-0");
        await expect(viewer(panel).locator("#sppu-ticks-0 input").first()).toBeDisabled();
        await expect(viewer(panel).locator(".sppu-line").last()).toHaveText(/^Brightness: \d+ of 15$/);
        await shot("screen");

        // Sprites: pick one; a step shows the new state and keeps the pick.
        await panel.locator("#gppu-tab-sprites").click();
        await expect(viewer(panel).locator(".gppu-sprite-header")).toHaveText(/^128 sprites · \d+ on screen · small \d+×\d+, large \d+×\d+/);
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "0");
        await panel.locator("[data-sprite='5']").click();
        await expect(viewer(panel).locator(".gppu-detail-line").first()).toHaveText(/^Sprite 5 · /);
        await shot("sprites");
        await page.locator("#screen").focus();
        await page.keyboard.press("F11");
        await expect(panel.locator("#gppu-tab-sprites")).toHaveAttribute("aria-selected", "true");
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "5");

        // Continue and F5 leave the panel and the viewer open (nr-fqll).
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(viewer(panel)).toBeVisible();
        await page.keyboard.press("F5");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(viewer(panel)).toBeVisible();

        // The × closes the panel and the viewer with it; F5 brings both back as they were.
        await panel.locator("#dbg-close").click();
        await expect(panel).toBeHidden();
        await pressF5(page);
        await expect(toggle).toHaveAttribute("aria-pressed", "true");
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "5");

        // Another SNES game keeps the choices.
        await loadSnesRom(page, "other.sfc", makeMinimalSnesRomBytes());
        await pressF5(page);
        await expect(panel.locator("#gppu-tab-sprites")).toHaveAttribute("aria-selected", "true");
        await expect(viewer(panel).locator(".gppu-sprite.gppu-picked")).toHaveAttribute("data-sprite", "5");

        // Pressed again, it closes and the code shows.
        await toggle.click();
        await expect(viewer(panel)).toHaveCount(0);
        await expect(panel.locator(".disasm-current")).toBeVisible();

        // A reload forgets it all.
        await openApp(page);
        await loadSnesRom(page);
        await pressF5(page);
        await expect(viewer(panel)).toHaveCount(0);
        await toggle.click();
        await expect(panel.locator("#gppu-tab-tiles")).toHaveAttribute("aria-selected", "true");

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given a narrow window, when the viewer opens, then its tabs fit inside it, the sub screen stacks under the main screen and it scrolls", async ({ page }, testInfo) => {
        await page.setViewportSize({ width: 420, height: 800 });
        const panel = await openViewer(page);
        await panel.locator("#gppu-tab-screen").click();
        // Measured once each tab is drawn, which the game host answers a turn later (nr-99pa.9.6).
        await expect(panel.locator("#gppu-tab-screen")).toHaveAttribute("aria-selected", "true");
        const box = (await viewer(panel).boundingBox())!;
        for (const inside of await viewer(panel).locator(".gppu-tab, .sppu-screen, .sppu-line").all()) {
            const b = (await inside.boundingBox())!;
            expect(b.x).toBeGreaterThanOrEqual(box.x - 0.5);
            expect(b.x + b.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
        }
        const [main, sub] = await viewer(panel).locator(".sppu-screen").all();
        const m = (await main.boundingBox())!;
        expect((await sub.boundingBox())!.y).toBeGreaterThanOrEqual(m.y + m.height);
        await expect(viewer(panel).locator(".gppu-body")).toHaveCSS("overflow-y", "auto");
        await expectInShape(page, "#sppu-screen-0");
        await panel.screenshot({ path: testInfo.outputPath("screen-narrow.png") });
        await panel.locator("#gppu-tab-palettes").click();
        await expect(panel.locator("#gppu-tab-palettes")).toHaveAttribute("aria-selected", "true");
        const grid = (await viewer(panel).locator(".sppu-palettes").boundingBox())!;
        expect(grid.x + grid.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
        await panel.screenshot({ path: testInfo.outputPath("palettes-narrow.png") });
    });

    test("Given a wide window, when the Screen tab is shown, then the two screens sit side by side", async ({ page }) => {
        await page.setViewportSize({ width: 1600, height: 900 });
        const panel = await openViewer(page);
        await panel.locator("#gppu-tab-screen").click();
        // Measured once the tab is drawn, which the game host answers a turn later (nr-99pa.9.6).
        await expect(panel.locator("#gppu-tab-screen")).toHaveAttribute("aria-selected", "true");
        const [main, sub] = await viewer(panel).locator(".sppu-screen").all();
        expect((await sub.boundingBox())!.y).toBeCloseTo((await main.boundingBox())!.y, 0);
    });

    test("Given the viewer open on a game with no timer interrupt, when Run to IRQ waits, then the card covers the viewer", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        const panel = await openViewer(page);
        await panel.locator("[data-gdbg-run='4']").click();
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to IRQ…");
        await expect(panel.locator(".gba-dbg-below")).toHaveClass(/dbg-waiting/);
        const b = (await card.boundingBox())!;
        const onCard = await page.evaluate(
            ([x, y]) => document.elementFromPoint(x, y)?.closest(".dbg-wait-card") !== null,
            [b.x + b.width / 2, b.y + b.height / 2],
        );
        expect(onCard).toBe(true);
        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });
});
