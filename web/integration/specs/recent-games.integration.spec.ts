import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { loadRomFromFileInput, openApp, waitForIdleState, waitForRunningState } from "../helpers/lifecycle.helpers";

const SNES_ROMS = path.join(process.cwd(), "roms", "snes", "automated_tests", "snes_test_roms");

async function loadSnesRom(page: Page, file: string) {
    const buffer = readFileSync(path.join(SNES_ROMS, file));
    await page.locator("#rom").setInputFiles({ name: path.basename(file), mimeType: "application/octet-stream", buffer });
    await waitForRunningState(page);
}

/** Lets the page draw `count` frames. */
const runFrames = (page: Page, count: number) =>
    page.evaluate(
        (n) =>
            new Promise<void>((done) => {
                const next = (left: number) => (left === 0 ? done() : requestAnimationFrame(() => next(left - 1)));
                next(n);
            }),
        count
    );

/** The share of a card picture's pixels that are near white, or (`lit`) not near black. */
const pixelShare = (page: Page, src: string, kind: "white" | "lit") =>
    page.evaluate(
        async ({ url, lit }) => {
            const img = new Image();
            img.src = url;
            await img.decode();
            const canvas = document.createElement("canvas");
            canvas.width = img.width;
            canvas.height = img.height;
            const context = canvas.getContext("2d")!;
            context.drawImage(img, 0, 0);
            const { data } = context.getImageData(0, 0, img.width, img.height);
            let counted = 0;
            for (let i = 0; i < data.length; i += 4) {
                const [r, g, b] = [data[i], data[i + 1], data[i + 2]];
                if (lit ? r > 32 || g > 32 || b > 32 : r > 200 && g > 200 && b > 200) counted++;
            }
            return counted / (data.length / 4);
        },
        { url: src, lit: kind === "lit" }
    );

test.describe("Continue playing", () => {
    // Loading a game over another passes through the library, where every letter of the release news
    // animates by itself. Drawn in software, as in CI, that stalled the page for seconds and timed
    // the load out (nr-rcmo). Nothing here looks at the news.
    test.beforeEach(async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
    });

    test("Given a game was played, then the library keeps it with a picture across a reload, plays it again, and Clear forgets it", async ({ page }) => {
        await openApp(page);
        await expect(page.locator("#recent")).toBeHidden();

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        // Frames are drawn once the frame counter shows.
        await expect(page.locator("#fps-counter")).toBeVisible();
        await page.locator("#stop").click();
        await waitForIdleState(page);

        const card = page.getByRole("button", { name: "Play cpu again" });
        await expect(page.locator("#recent")).toBeVisible();
        await expect(card).toBeVisible();
        await expect(card.locator(".recent-card-date")).toHaveText("Today");
        await expect(card.locator(".recent-card-when .sys-badge")).toHaveText("NES");
        await expect(card.locator("img")).toHaveAttribute("src", /^data:image\/png;base64,/);
        // The picture keeps to its frame, whatever the console's shape.
        const frame = (await card.locator(".recent-card-picture").boundingBox())!;
        expect(Math.abs(frame.width / frame.height - 16 / 11)).toBeLessThan(0.02);
        // The whole screen shows, with bands, and the tag sits under the picture, not on it (nr-pt33).
        expect(await card.locator("img").evaluate((img) => getComputedStyle(img).objectFit)).toBe("contain");
        const tag = (await card.locator(".recent-card-when .sys-badge").boundingBox())!;
        expect(tag.y).toBeGreaterThanOrEqual(frame.y + frame.height);

        await page.reload();
        await expect(card).toBeVisible();
        await card.click();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");

        await page.locator("#stop").click();
        await waitForIdleState(page);
        await page.locator("#recent-clear").click();
        await expect(page.locator("#recent")).toBeHidden();
        await page.reload();
        await expect(page.locator("#recent")).toBeHidden();
    });

    // The page can be gone before the picture's database write commits, and Chromium then aborts
    // the write (nr-39ib): a starved CI runner did it once. A second tab keeping the database busy
    // holds the write back until the reload is done, every time.
    test("Given a game left by hiding the page while the database is busy, then its card still has a picture", async ({ page, context }) => {
        await openApp(page);
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(page.locator("#fps-counter")).toBeVisible();
        const other = await context.newPage();
        await other.goto("/roms/roms.json");
        await other.evaluate(
            () =>
                new Promise<void>((resolve, reject) => {
                    const request = indexedDB.open("neser-recent");
                    request.onerror = () => reject(request.error);
                    request.onblocked = () => reject(new Error("neser-recent is blocked"));
                    request.onsuccess = () => {
                        try {
                            const games = request.result.transaction("games", "readwrite").objectStore("games");
                            const w = window as Window & { releaseDatabase?: boolean };
                            const keepBusy = () => {
                                if (!w.releaseDatabase) games.count().onsuccess = keepBusy;
                            };
                            keepBusy();
                            resolve();
                        } catch (err) {
                            reject(err);
                        }
                    };
                })
        );
        await page.evaluate(() => {
            Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
            document.dispatchEvent(new Event("visibilitychange"));
        });
        await page.reload();
        await other.evaluate(() => {
            (window as Window & { releaseDatabase?: boolean }).releaseDatabase = true;
        });
        await expect(page.getByRole("button", { name: "Play cpu again" }).locator("img")).toHaveAttribute("src", /^data:image\/png;base64,/);
    });

    // Starting a SNES game builds a trial console first, which can grow the page's wasm memory and
    // empty the view the last frame was read through (nr-42hg): the card then stored a black picture.
    // It catches a late picture only while the trial core is what grows the memory; the guard that
    // refuses an emptied frame is pinned on its own in thumbnail.test.ts.
    test("Given tellinglys on its white title screen, when another SNES game is loaded over it, then its card keeps that white picture", async ({ page }) => {
        await openApp(page);
        await loadSnesRom(page, "tepples-tellinglys/tellinglys.sfc");
        await runFrames(page, 90);
        await loadSnesRom(page, "PeterLemon/SNES-PPU-Rings/Rings.sfc");
        await page.locator("#stop").click();
        await waitForIdleState(page);

        const picture = page.getByRole("button", { name: "Play tellinglys again" }).locator("img");
        await expect(picture).toHaveAttribute("src", /^data:image\/png;base64,/);
        expect(await pixelShare(page, (await picture.getAttribute("src"))!, "white")).toBeGreaterThan(0.5);
    });

    // The same through a large file of another console, as the bead met it: a 32 MB N64 file over cputest,
    // whose screen is a few lines of text on black (under 1% lit). Before nr-42hg its card was all black (nr-cuft).
    test("Given cputest running, when a 32 MB N64 file is loaded over it, then its card keeps its last screen", async ({ page }) => {
        await openApp(page);
        await loadSnesRom(page, "gilyon/cputest.sfc");
        await runFrames(page, 120);
        const rom = new Uint8Array(32 * 1024 * 1024);
        rom.set(readFileSync(path.join(process.cwd(), "roms", "n64", "automated_tests", "krom_rdp", "FillRectangle32BPP320X240.N64")));
        await page.locator("#rom").setInputFiles({ name: "big.z64", mimeType: "application/octet-stream", buffer: Buffer.from(rom) });
        await waitForRunningState(page);
        await page.locator("#stop").click();
        await waitForIdleState(page);

        const picture = page.getByRole("button", { name: "Play cputest again" }).locator("img");
        await expect(picture).toHaveAttribute("src", /^data:image\/png;base64,/);
        expect(await pixelShare(page, (await picture.getAttribute("src"))!, "lit")).toBeGreaterThan(0.002);
    });
});
