import { expect, test, type Page } from "@playwright/test";
import { openApp } from "../helpers/lifecycle.helpers";

// The release news has a strip of its own across the top of the drop card (nr-tpd9): at no width,
// and at no point of its wave, does a letter reach the heading. Where the card has no room above
// the heading it grows; where it has, nothing changes.

// One period of the `news-wave` keyframes, which put a letter at its lowest half way through.
const WAVE_MS = 2400;

/** Holds every letter at one phase of its wave and returns where the letters, the heading and the card then are. */
async function holdWave(page: Page, phase: number) {
    // The app draws the letters once its script has run, after the card is already showing.
    await expect(page.locator("#library-news span").first()).toBeAttached();
    return page.evaluate(
        ({ period, phase }) => {
            const letters = [...document.querySelectorAll("#library-news span")];
            for (const letter of letters) {
                const [wave] = letter.getAnimations();
                const delay = Number(wave.effect!.getTiming().delay);
                wave.pause();
                wave.currentTime = delay + period * (phase + Math.ceil(Math.abs(delay) / period));
            }
            const boxes = letters.map((letter) => letter.getBoundingClientRect());
            return {
                letters: boxes.length,
                highest: Math.min(...boxes.map((box) => box.top)),
                lowest: Math.max(...boxes.map((box) => box.bottom)),
                heading: document.querySelector("#library-title")!.getBoundingClientRect().top,
                card: document.querySelector("#library-drop")!.getBoundingClientRect().top
            };
        },
        { period: WAVE_MS, phase }
    );
}

test.describe("the release news above the library's heading", () => {
    for (const width of [340, 360, 380, 381, 400, 440, 485, 500, 800, 1280]) {
        test(`at ${width} px no letter of the waving news reaches the heading`, async ({ page }) => {
            await page.setViewportSize({ width, height: 800 });
            await openApp(page);

            const low = await holdWave(page, 0.5);
            expect(low.letters).toBeGreaterThan(0);
            expect(low.lowest).toBeLessThanOrEqual(low.heading);

            const high = await holdWave(page, 0);
            expect(high.highest).toBeGreaterThanOrEqual(high.card);
            // The wave still swings its full 24 px.
            expect(low.lowest - high.lowest).toBeCloseTo(24, 0);
        });
    }

    for (const { width, cardHeight } of [
        { width: 800, cardHeight: 280 },
        { width: 1280, cardHeight: 330 }
    ]) {
        test(`at ${width} px, where there is already room, the card and the news are where they were`, async ({ page }) => {
            await page.setViewportSize({ width, height: 800 });
            await openApp(page);

            const card = (await page.locator("#library-drop").boundingBox())!;
            expect(card.height).toBeCloseTo(cardHeight, 0);
            const newsTop = await page.locator("#library-news").evaluate((news) => (news as HTMLElement).offsetTop);
            expect(newsTop).toBe(34);
        });
    }

    test("with reduced motion no strip is reserved: the card keeps its own padding on top", async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await page.setViewportSize({ width: 340, height: 800 });
        await openApp(page);

        await expect(page.locator("#library-drop")).toHaveCSS("padding-top", "16px");
    });
});
