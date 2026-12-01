import { expect, test, type Page } from "@playwright/test";
import { openApp, startFromBundledRom } from "../helpers/lifecycle.helpers";

// The library in a very narrow window (nr-6vz5): at about 340 px the drop card and the bundled ROM
// list fit the window and the page never scrolls sideways. Below about 380 px, where the top bar
// already tightens (nr-m4cl, the same `max-width: 380px` query), the library tightens too; above
// it nothing changes.

const NARROW = { width: 340, height: 800 };
const CARDS = ["#library-drop", ".library-side"];

/** Each card lies inside the window, within the page margin on both sides, and nothing scrolls across. */
async function expectLibraryFits(page: Page, margin: number) {
    const width = page.viewportSize()!.width;
    for (const selector of CARDS) {
        const box = (await page.locator(selector).boundingBox())!;
        expect(box.x, `${selector} starts at the page margin`).toBeCloseTo(margin, 0);
        expect(box.x + box.width, `${selector} ends at the page margin`).toBeCloseTo(width - margin, 0);
    }
    const scrollsAcross = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
    expect(scrollsAcross, "the page scrolls sideways").toBe(false);
}

/** The box of an element, which must lie wholly inside the window. */
async function expectInsideWindow(page: Page, selector: string) {
    const width = page.viewportSize()!.width;
    const box = (await page.locator(selector).first().boundingBox())!;
    expect(box.x, `${selector} starts inside the window`).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width, `${selector} ends inside the window`).toBeLessThanOrEqual(width);
}

/** The computed styles the agreed tightening changes. */
async function libraryMetrics(page: Page) {
    return page.evaluate(() => {
        const style = (selector: string) => getComputedStyle(document.querySelector(selector)!);
        const hero = style("#library-drop");
        const side = style(".library-side");
        return {
            heroPadding: hero.paddingLeft,
            heroRadius: hero.borderTopLeftRadius,
            heroMinHeight: hero.minHeight,
            heading: style("#library-title").fontSize,
            sidePadding: side.paddingLeft,
            sideRadius: side.borderTopLeftRadius,
            gap: style(".library").rowGap
        };
    });
}

test.describe("the library in a very narrow window", () => {
    test("at 340 px with no game the drop card and the ROM list fit, inside 12 px margins", async ({ page }) => {
        await page.setViewportSize(NARROW);
        await openApp(page);
        await expect(page.locator(".library-item").first()).toBeVisible({ timeout: 15_000 });

        await expectLibraryFits(page, 12);
        await expectInsideWindow(page, "#library-choose");
        await expectInsideWindow(page, ".library-item");
    });

    test("below 380 px the cards tighten as agreed", async ({ page }) => {
        await page.setViewportSize({ width: 379, height: 800 });
        await openApp(page);

        expect(await libraryMetrics(page)).toEqual({
            heroPadding: "16px",
            heroRadius: "16px",
            heroMinHeight: "240px",
            heading: "20px",
            sidePadding: "12px",
            sideRadius: "16px",
            gap: "14px"
        });
    });

    test("from just above 380 px the library is as it was", async ({ page }) => {
        await page.setViewportSize({ width: 381, height: 800 });
        await openApp(page);

        expect(await libraryMetrics(page)).toEqual({
            heroPadding: "22px",
            heroRadius: "22px",
            heroMinHeight: "280px",
            heading: "22px",
            sidePadding: "18px",
            sideRadius: "18px",
            gap: "28px"
        });
        await expectLibraryFits(page, 16);
    });

    test("opened over a running game at 340 px it fits, Back to the game included", async ({ page }) => {
        await page.setViewportSize(NARROW);
        await startFromBundledRom(page);
        await page.locator("#library-open").click();
        await expect(page.locator("#library-back")).toBeVisible();

        await expectLibraryFits(page, 12);
        await expectInsideWindow(page, "#library-back");
    });

    test("the error card and the empty search line stay inside the window at 340 px", async ({ page }) => {
        await page.setViewportSize(NARROW);
        await openApp(page);
        await page.locator("#rom").setInputFiles({ name: "a-rather-long-file-name-that-is-not-a-game.txt", mimeType: "text/plain", buffer: Buffer.from("not a game") });
        await expect(page.locator("#library-error")).toBeVisible();
        await page.locator("#library-search").fill("nothing-is-called-this-at-all");
        await expect(page.locator(".library-empty")).toBeVisible();

        await expectLibraryFits(page, 12);
        await expectInsideWindow(page, "#library-error");
        await expectInsideWindow(page, "#library-error-choose");
        await expectInsideWindow(page, ".library-empty");
    });

    test("with reduced motion the release news wraps inside the drop card at 340 px", async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await page.setViewportSize(NARROW);
        await openApp(page);

        await expectLibraryFits(page, 12);
        await expectInsideWindow(page, "#library-news");
    });
});
