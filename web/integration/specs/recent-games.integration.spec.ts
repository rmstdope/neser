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

/** The share of a card picture's pixels that are near white. */
const whiteShare = (page: Page, src: string) =>
    page.evaluate(async (url) => {
        const img = new Image();
        img.src = url;
        await img.decode();
        const canvas = document.createElement("canvas");
        canvas.width = img.width;
        canvas.height = img.height;
        const context = canvas.getContext("2d")!;
        context.drawImage(img, 0, 0);
        const { data } = context.getImageData(0, 0, img.width, img.height);
        let white = 0;
        for (let i = 0; i < data.length; i += 4) if (data[i] > 200 && data[i + 1] > 200 && data[i + 2] > 200) white++;
        return white / (data.length / 4);
    }, src);

test.describe("Continue playing", () => {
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
        await expect(card.locator(".recent-card-when")).toHaveText("Today");
        await expect(card.locator(".sys-badge")).toHaveText("NES");
        await expect(card.locator("img")).toHaveAttribute("src", /^data:image\/png;base64,/);
        // The picture keeps to its frame, whatever the console's shape.
        const frame = (await card.locator(".recent-card-picture").boundingBox())!;
        expect(Math.abs(frame.width / frame.height - 16 / 11)).toBeLessThan(0.02);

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
        expect(await whiteShare(page, (await picture.getAttribute("src"))!)).toBeGreaterThan(0.5);
    });
});
