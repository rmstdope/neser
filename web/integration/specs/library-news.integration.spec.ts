import { expect, test, type Page } from "@playwright/test";
import { pretendGraphicsCard } from "../helpers/graphics.helpers";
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
    // The wave is what a browser with a graphics card gets (nr-rznu).
    test.beforeEach(async ({ page }) => {
        await pretendGraphicsCard(page);
    });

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

// A browser that draws in software, as the one these tests run in does, stalls under hundreds of
// bobbing letters (nr-rznu). It shows the same news as one straight line, where the wave rode.
test.describe("the release news in a browser that draws in software", () => {
    async function drawnNews(page: Page) {
        await expect(page.locator("#library-news span").first()).toBeAttached();
        return page.evaluate(() => {
            const news = document.querySelector<HTMLElement>("#library-news")!;
            const style = getComputedStyle(news);
            return {
                spans: news.children.length,
                moving: news.getAnimations({ subtree: true }).map((a) => (a as CSSAnimation).animationName),
                duration: style.animationDuration,
                offsetTop: news.offsetTop,
                height: news.offsetHeight,
                width: news.scrollWidth,
                look: [style.fontFamily, style.fontSize, style.fontWeight, style.color, style.textShadow],
                cardHeight: document.querySelector<HTMLElement>("#library-drop")!.offsetHeight
            };
        });
    }

    for (const width of [360, 1280]) {
        test(`at ${width} px the news is one straight line in the wave's place, speed and glow`, async ({ page, browser }) => {
            await page.setViewportSize({ width, height: 800 });
            await openApp(page);
            const glide = await drawnNews(page);

            const context = await browser.newContext({ viewport: { width, height: 800 } });
            const waving = await context.newPage();
            await pretendGraphicsCard(waving);
            await openApp(waving);
            const wave = await drawnNews(waving);
            await context.close();

            expect(glide.spans).toBe(1);
            expect(glide.moving).toEqual(["news-scroll"]);
            expect(wave.spans).toBeGreaterThan(100);
            expect(glide.duration).toBe(wave.duration);
            expect(glide.offsetTop).toBe(wave.offsetTop);
            expect(glide.height).toBe(wave.height);
            expect(glide.cardHeight).toBe(wave.cardHeight);
            expect(Math.abs(glide.width - wave.width)).toBeLessThanOrEqual(2);
            expect(glide.look).toEqual(wave.look);
        });
    }

    test("with reduced motion it is still words above the heading, not a gliding line", async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await page.setViewportSize({ width: 390, height: 844 });
        await openApp(page);

        await expect(page.locator("#library-news span")).toHaveCSS("display", "inline");
        expect((await drawnNews(page)).moving).toEqual([]);
        const news = (await page.locator("#library-news").boundingBox())!;
        const heading = (await page.locator("#library-title").boundingBox())!;
        expect(news.y + news.height).toBeLessThanOrEqual(heading.y);
    });
});
