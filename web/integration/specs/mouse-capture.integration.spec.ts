import { expect, test, type Page } from "@playwright/test";
import { openApp, releaseCapturedMouse, waitForIdleState, waitForPausedState, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeDspSnesRomBytes, makeMinimalSnesRomBytes } from "../helpers/snes_rom.helpers";

// The web frontend captures the mouse for the game (pointer lock on the canvas) when a ROM is
// chosen and when the game is clicked, wherever the browser grants it: CI's Linux Chromium does,
// the macOS headless shell does not. While it is captured, no click can reach the sidebar: the
// browser routes every mouse event to the canvas. A player gets the pointer back with Escape.
// This spec pins that a player who clicked the game can still pause it (nr-dv5).
test.describe("Mouse capture", () => {
    test("Given the game captured the mouse, when the player pauses, then the pause reaches the sidebar", async ({ page }) => {
        await openApp(page);
        await page.locator("#rom").setInputFiles({
            name: "suite.sfc",
            mimeType: "application/octet-stream",
            buffer: makeMinimalSnesRomBytes()
        });
        await waitForRunningState(page);

        // A player clicks the game to play it; that captures the mouse where the browser allows.
        await page.locator("#screen").click();

        // Escape gives the pointer back; only then can the sidebar be clicked.
        await releaseCapturedMouse(page);
        await page.locator("#pause").click({ timeout: 5_000 });
        await waitForPausedState(page);
    });
});

/**
 * A browser that grants pointer lock only when the test says so. Chromium on CI grants it some
 * time after the page asks, before or after a game has finished loading, and the macOS headless
 * shell never does; this makes the moment the test's to choose, on every platform (nr-80h1).
 */
async function holdMouseCaptureGrant(page: Page) {
    await page.addInitScript(() => {
        let asked: Element | null = null;
        let locked: Element | null = null;
        const changed = () => document.dispatchEvent(new Event("pointerlockchange"));
        Object.defineProperty(Document.prototype, "pointerLockElement", { configurable: true, get: () => locked });
        Element.prototype.requestPointerLock = function (this: Element) {
            asked = this;
            return Promise.resolve();
        };
        Document.prototype.exitPointerLock = () => {
            if (!locked) return;
            locked = null;
            changed();
        };
        (window as any).grantMouseCapture = () => {
            if (!asked) throw new Error("the page never asked for the mouse");
            locked = asked;
            asked = null;
            changed();
        };
    });
}

const grantMouseCapture = (page: Page) => page.evaluate(() => (window as any).grantMouseCapture());
const mouseIsCaptured = (page: Page) => page.evaluate(() => document.pointerLockElement !== null);

const snesFile = (name: string, buffer: Buffer) => ({ name, mimeType: "application/octet-stream", buffer });

test.describe("Mouse capture granted late", () => {
    test.beforeEach(async ({ page }) => {
        await holdMouseCaptureGrant(page);
        await openApp(page);
    });

    test("Given a file that fails to load, when the browser grants the capture afterwards, then the mouse stays the player's", async ({ page }) => {
        await page.locator("#rom").setInputFiles(snesFile("junk.sfc", Buffer.alloc(100)));
        await expect(page.locator("#library-error-title")).toHaveText("junk can't start.");

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(false);
    });

    test("Given the capture was granted while the firmware was asked for, when the dialog is cancelled, then the mouse is the player's again", async ({ page }) => {
        const modal = page.locator("#snes-firmware-modal");
        await page.locator("#rom").setInputFiles(snesFile("Pilotwings.sfc", makeDspSnesRomBytes()));
        await expect(modal).toBeVisible({ timeout: 15_000 });
        await grantMouseCapture(page);

        await page.keyboard.press("Escape");

        await expect(modal).toBeHidden();
        await expect.poll(() => mouseIsCaptured(page)).toBe(false);
    });

    test("Given an ejected SNES game, when a file of no console is refused and the capture granted afterwards, then the mouse stays the player's", async ({ page }) => {
        await page.locator("#rom").setInputFiles(snesFile("suite.sfc", makeMinimalSnesRomBytes()));
        await expect(page.locator("#emulation-controls")).toHaveAttribute("data-emulation-state", "running", { timeout: 15_000 });
        await page.locator("#stop").click();
        await waitForIdleState(page);

        await page.locator("#rom").setInputFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("not a game") });
        await expect(page.locator("#library-error-title")).toHaveText("Couldn’t open “notes.txt”");

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(false);
    });

    test("Given a game that loads, when the browser grants the capture afterwards, then the game has the mouse", async ({ page }) => {
        await page.locator("#rom").setInputFiles(snesFile("suite.sfc", makeMinimalSnesRomBytes()));
        await expect(page.locator("#emulation-controls")).toHaveAttribute("data-emulation-state", "running", { timeout: 15_000 });

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(true);
    });

    const runSnesGame = async (page: Page, name: string) => {
        await page.locator("#rom").setInputFiles(snesFile(name, makeMinimalSnesRomBytes()));
        await expect(page.locator("#game-name")).toHaveText(name.replace(".sfc", ""), { timeout: 15_000 });
        await expect(page.locator("#emulation-controls")).toHaveAttribute("data-emulation-state", "running", { timeout: 15_000 });
    };

    test("Given an ejected game, when the browser grants the capture afterwards, then the mouse stays the player's", async ({ page }) => {
        await runSnesGame(page, "suite.sfc");
        await page.locator("#stop").click();
        await waitForIdleState(page);

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(false);
    });

    test("Given the player pressed Escape, when the browser grants the capture afterwards, then the mouse stays the player's", async ({ page }) => {
        await runSnesGame(page, "suite.sfc");
        await page.keyboard.press("Escape");

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(false);
    });

    test("Given the library opened over a game, when the browser grants the capture afterwards, then the mouse stays the player's", async ({ page }) => {
        await runSnesGame(page, "suite.sfc");
        await page.locator("#library-open").click();
        await expect(page.locator("#library")).toBeVisible();

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(false);
    });

    test("Given a running game, when another is chosen and the capture granted afterwards, then the new game has the mouse", async ({ page }) => {
        await runSnesGame(page, "first.sfc");
        await runSnesGame(page, "second.sfc");

        await grantMouseCapture(page);

        expect(await mouseIsCaptured(page)).toBe(true);
    });
});
