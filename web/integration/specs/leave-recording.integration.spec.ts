import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { openApp, loadRomFromFileInput, waitForPausedState, waitForRunningState } from "../helpers/lifecycle.helpers";

// Opening another game while a run records asks first (nr-3cgc; docs/ui/nr-3cgc-states.html).

const RECORD_BUTTON = "#record-open";
const WINDOW = "#leave-recording";
const SAVE = "Save and open";
const DISCARD = "Throw away and open";
const KEEP = "Keep recording";
const BUNDLED = "test/cpu.nes";
/** How long a check waits when parallel workers starve the page. */
const LOADED_MACHINE = 30_000;

const gbRom = () => readFileSync(path.join(process.cwd(), "roms", "gb", "automated_tests", "acid", "dmg-acid2.gb"));
const nesRom = () => readFileSync(path.join(process.cwd(), "roms", "nes", "automated_tests", "blargg_nes_cpu_test5", "cpu.nes"));

/** The NES test ROM opened from a file and recorded from the Record window: the chip reads Recording. */
async function recordGame(page: Page) {
    await page.route("**/roms/roms.json", (route) => route.fulfill({ json: { roms: [BUNDLED] } }));
    await page.route(`**/roms/${BUNDLED}`, (route) => route.fulfill({ body: nesRom(), contentType: "application/octet-stream" }));
    await openApp(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    await page.locator(RECORD_BUTTON).click();
    await page.getByRole("button", { name: "● Start recording" }).click();
    await expect(page.locator(RECORD_BUTTON)).toHaveText(/^Recording \d\d:\d\d$/);
}

/** Another game chosen through the game-file input. */
async function chooseGbFile(page: Page) {
    await page.locator("#rom").setInputFiles({ name: "dmg-acid2.gb", mimeType: "application/octet-stream", buffer: gbRom() });
}

/**
 * Starts noting every toast as it appears. A toast is up for a few seconds and the game's opening can
 * block the page for longer than that on a loaded machine (nr-kj0x), so looking later can miss it.
 */
async function noteToasts(page: Page) {
    await page.evaluate(() => {
        const seen: string[] = ((window as unknown as { __toasts: string[] }).__toasts = []);
        new MutationObserver((records) => {
            for (const record of records) {
                for (const node of record.addedNodes) {
                    if (node instanceof HTMLElement && node.matches(".neser-toast")) seen.push(node.textContent ?? "");
                }
            }
        }).observe(document.body, { childList: true, subtree: true });
    });
}

/** The toasts noted since [noteToasts]. */
function toasts(page: Page) {
    return page.evaluate(() => (window as unknown as { __toasts: string[] }).__toasts.join("|"));
}

async function expectAsking(page: Page, newGame: string) {
    const window = page.locator(WINDOW);
    await expect(window).toBeVisible();
    await expect(window.getByRole("heading")).toHaveText("You're recording a run");
    await expect(window).toContainText(`Opening ${newGame} ends the recording of cpu.`);
    await expect(window.getByRole("button")).toHaveText([SAVE, DISCARD, KEEP]);
    await expect(window.getByRole("button", { name: SAVE })).toBeFocused();
}

test.describe("Opening another game while a run records", () => {
    test("Given a recording, when another game is chosen in the file picker, then the game pauses and the window asks; Keep recording carries on recording", async ({ page }) => {
        await recordGame(page);
        await chooseGbFile(page);

        await expectAsking(page, "dmg-acid2");
        await waitForPausedState(page);
        // The game is paused, so the time spent in the window doesn't count.
        const clockWhenAsked = await page.locator(RECORD_BUTTON).textContent();
        await page.waitForTimeout(2_500);
        await expect(page.locator(RECORD_BUTTON)).toHaveText(clockWhenAsked!);

        let downloaded = false;
        page.on("download", () => (downloaded = true));
        await page.getByRole("button", { name: KEEP }).click();

        await expect(page.locator(WINDOW)).toBeHidden();
        await expect(page.locator("#game-name")).toHaveText("cpu");
        await expect(page.locator(RECORD_BUTTON)).toHaveText(/^Recording \d\d:\d\d$/);
        await expect(page.locator("#screen")).toBeFocused();
        await waitForRunningState(page);
        expect(downloaded).toBe(false);
    });

    test("Given the window, when Escape is pressed, then it means Keep recording", async ({ page }) => {
        await recordGame(page);
        await chooseGbFile(page);
        await expectAsking(page, "dmg-acid2");

        await page.keyboard.press("Escape");

        await expect(page.locator(WINDOW)).toBeHidden();
        await expect(page.locator(RECORD_BUTTON)).toHaveText(/^Recording \d\d:\d\d$/);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given the window, when Save and open is pressed, then the run downloads as Eject saves it and the chosen game starts", async ({ page }) => {
        test.setTimeout(90_000);
        await recordGame(page);
        await chooseGbFile(page);
        await expectAsking(page, "dmg-acid2");

        await noteToasts(page);
        const download = page.waitForEvent("download");
        await page.getByRole("button", { name: SAVE }).click();
        expect((await download).suggestedFilename()).toBe("cpu.autorun");

        // Opening the game keeps the main thread busy for ~10 s when several browsers share the machine
        // (nr-kj0x), and the window's close only finishes painting once it is free again.
        await expect(page.locator(WINDOW)).toBeHidden({ timeout: LOADED_MACHINE });
        await expect.poll(() => toasts(page)).toContain("Run saved: cpu.autorun");
        await expect(page.locator("#game-name")).toHaveText("dmg-acid2", { timeout: LOADED_MACHINE });
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
        await waitForRunningState(page);
    });

    test("Given the window, when Throw away and open is pressed, then nothing is saved, Recording cancelled shows and the chosen game starts", async ({ page }) => {
        await recordGame(page);
        await chooseGbFile(page);
        await expectAsking(page, "dmg-acid2");
        await noteToasts(page);

        let downloaded = false;
        page.on("download", () => (downloaded = true));
        await page.getByRole("button", { name: DISCARD }).click();

        await expect(page.locator(WINDOW)).toBeHidden({ timeout: LOADED_MACHINE });
        await expect.poll(() => toasts(page)).toContain("Recording cancelled");
        await expect(page.locator("#game-name")).toHaveText("dmg-acid2", { timeout: LOADED_MACHINE });
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
        await waitForRunningState(page);
        expect(downloaded).toBe(false);
    });

    test("Given the library opened over the recorded game, when a game is picked there, then the window shows over it and Keep recording goes back to the game", async ({ page }) => {
        await recordGame(page);
        await page.locator("#library-open").click();
        await expect(page.locator("main.app-main")).toHaveAttribute("data-view", "library");
        await page.locator(`.library-item[data-path="${BUNDLED}"]`).click();

        await expectAsking(page, "cpu");
        await page.getByRole("button", { name: KEEP }).click();

        await expect(page.locator(WINDOW)).toBeHidden();
        await expect(page.locator("main.app-main")).toHaveAttribute("data-view", "game");
        await expect(page.locator(RECORD_BUTTON)).toHaveText(/^Recording \d\d:\d\d$/);
        await expect(page.locator("#screen")).toBeFocused();
        await waitForRunningState(page);
    });

    test("Given a recording, when a game is picked in the library's Continue playing row, then the window asks", async ({ page }) => {
        await recordGame(page);
        await page.locator("#library-open").click();
        await page.getByRole("button", { name: "Play cpu again" }).click();

        await expectAsking(page, "cpu");
    });

    test("Given a recording, when a game file is dropped on the page, then the window asks", async ({ page }) => {
        await recordGame(page);
        const bytes = [...gbRom()];
        await page.evaluate((data) => {
            const transfer = new DataTransfer();
            transfer.items.add(new File([new Uint8Array(data)], "dmg-acid2.gb"));
            document.dispatchEvent(new DragEvent("drop", { dataTransfer: transfer, bubbles: true, cancelable: true }));
        }, bytes);

        await expectAsking(page, "dmg-acid2");
    });

    test("Given a replay, when another game is chosen, then nothing asks and the replay just stops", async ({ page }) => {
        await openApp(page);
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator(RECORD_BUTTON).click();
        const run = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 30 * 60 }], checkpoints: [] };
        await page.locator('#record-panel input[type="file"]').setInputFiles({ name: "cpu.autorun", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(run)) });
        await page.getByRole("button", { name: "▶ Replay" }).click();
        await expect(page.locator(RECORD_BUTTON)).toHaveAttribute("data-tone", "rep");

        await chooseGbFile(page);

        await expect(page.locator("#game-name")).toHaveText("dmg-acid2", { timeout: LOADED_MACHINE });
        await expect(page.locator(WINDOW)).toBeHidden();
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
    });

    test("Given a narrow window, then the three buttons stack one per line in the agreed order", async ({ page }) => {
        await page.setViewportSize({ width: 360, height: 740 });
        await recordGame(page);
        await chooseGbFile(page);
        await expect(page.locator(WINDOW)).toBeVisible();

        const boxes = await Promise.all([SAVE, DISCARD, KEEP].map((name) => page.locator(WINDOW).getByRole("button", { name }).boundingBox()));
        const [save, discard, keep] = boxes.map((b) => b!);
        expect(discard.y).toBeGreaterThanOrEqual(save.y + save.height);
        expect(keep.y).toBeGreaterThanOrEqual(discard.y + discard.height);
        expect(Math.abs(save.width - keep.width)).toBeLessThan(1);
        expect(Math.abs(save.x - discard.x)).toBeLessThan(1);
    });
});
