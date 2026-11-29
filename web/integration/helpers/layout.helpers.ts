import { expect, type Locator, type Page } from "@playwright/test";
import { loadRomFromFileInput, waitForRunningState } from "./lifecycle.helpers";

/**
 * The box's centre is the centre of what the person sees of the page, to within a pixel of
 * rounding either way (nr-7l3c). That is the window less any scrollbar that takes room: a browser
 * centres a dialog beside such a bar, never under it.
 */
export async function expectCentred(page: Page, box: Locator) {
    await expect
        .poll(
            async () => {
                const b = (await box.boundingBox())!;
                // Measured from the bar a scrolling box draws, since the page's own clientWidth reads
                // the whole window while a daisyUI .modal hides the page's bar and keeps its strip.
                const seen = await page.evaluate(() => {
                    const probe = document.createElement("div");
                    probe.style.cssText = "position:absolute;top:0;width:100px;height:100px;overflow:scroll;visibility:hidden";
                    document.body.append(probe);
                    const bar = probe.offsetWidth - probe.clientWidth;
                    probe.remove();
                    const root = document.documentElement;
                    const scrollsDown = root.scrollHeight > innerHeight;
                    const scrollsAcross = root.scrollWidth > innerWidth;
                    return { width: innerWidth - (scrollsDown ? bar : 0), height: innerHeight - (scrollsAcross ? bar : 0) };
                });
                const off = (start: number, length: number, window: number) => Math.abs(start + length / 2 - window / 2);
                return Math.max(off(b.x, b.width, seen.width), off(b.y, b.height, seen.height));
            },
            { message: "distance in pixels from the centre of the window, beside any scrollbar" }
        )
        .toBeLessThanOrEqual(1);
}

/** The window-style dialogs, each with what opens it and the box that must sit in the middle. */
export const DIALOG_OPENERS = [
    { what: "Play together", box: "#netplay-panel", open: (page: Page) => page.locator("#netplay-open").click() },
    { what: "Keys and controls", box: "#help-panel", open: (page: Page) => page.locator("#help-open").click() },
    { what: "the Record window", box: "#record-panel", open: openRecordWindow },
    {
        what: "the firmware dialog",
        box: "#snes-firmware-modal .modal-box",
        open: (page: Page) => page.locator("#snes-firmware-modal").evaluate((dialog: HTMLDialogElement) => dialog.showModal())
    }
];

/** Opens the Record a run window as a player does: an NES game from a file, running, then Record. */
export async function openRecordWindow(page: Page) {
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    await page.locator("#record-open").click();
}
