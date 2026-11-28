import { test, expect, type Page } from "@playwright/test";
import { expectCentred } from "../helpers/layout.helpers";
import { openApp } from "../helpers/lifecycle.helpers";

// Every window-style dialog of the web frontend opens in the middle of the window, at any size
// (nr-7l3c). The sheets that are drawn against an edge are not windows and are not checked here:
// Settings from the right and the phone's ⋯ sheet. Play together's bottom sheet on a phone is
// checked below only to stay at the bottom, since the centring rule must not reach it.
// "End playing together?" needs two players connected, so play-together's own spec checks it.

const WINDOW_SIZES = [
    { width: 1280, height: 800 },
    { width: 1920, height: 1080 },
    { width: 900, height: 1100 }
];

/** The smallest LoROM with a DSP-1 cartridge header, as the core's own tests build it. */
function dspRom() {
    const rom = Buffer.alloc(0x10000);
    rom.write("SNES TEST ROM        ", 0x7fc0, "latin1");
    rom[0x7fc0 + 0x15] = 0x20;
    rom[0x7fc0 + 0x16] = 0x03;
    rom[0x7fc0 + 0x17] = 0x07;
    rom[0x7fc0 + 0x1c] = 0x34;
    rom[0x7fc0 + 0x1d] = 0x12;
    rom[0x7fc0 + 0x1e] = 0xcb;
    rom[0x7fc0 + 0x1f] = 0xed;
    rom[0x7fc0 + 0x3d] = 0x80;
    rom[0] = 0xea;
    return rom;
}

test.describe("Dialogs open centred", () => {
    for (const size of WINDOW_SIZES) {
        const at = `${size.width}×${size.height}`;

        test(`Given a ${at} window, when Play together opens, then it is in the middle of the window`, async ({ page }) => {
            await page.setViewportSize(size);
            await openApp(page);
            await page.locator("#netplay-open").click();
            const panel = page.locator("#netplay-panel");
            await expect(panel).toBeVisible();
            await expectCentred(page, panel);
        });

        test(`Given a ${at} window, when Keys and controls opens, then it is in the middle of the window`, async ({ page }) => {
            await page.setViewportSize(size);
            await openApp(page);
            await page.locator("#help-open").click();
            const panel = page.locator("#help-panel");
            await expect(panel).toBeVisible();
            await expectCentred(page, panel);
        });

        test(`Given a ${at} window, when a game asks for its firmware, then the dialog is in the middle of the window`, async ({ page }) => {
            await page.setViewportSize(size);
            await page.goto("/");
            await page.locator("#rom").setInputFiles({ name: "Pilotwings.sfc", mimeType: "application/octet-stream", buffer: dspRom() });
            const modal = page.locator("#snes-firmware-modal");
            await expect(modal).toBeVisible();
            await expectCentred(page, modal.locator(".modal-box"));
        });

        test(`Given a ${at} window, when the autorun dialog opens, then it is in the middle of the window`, async ({ page }) => {
            await page.setViewportSize(size);
            await openApp(page);
            // Its place on screen is the dialog's own, whichever control opens it.
            await page.locator("#autorun-modal").evaluate((dialog: HTMLDialogElement) => dialog.showModal());
            await expectCentred(page, page.locator("#autorun-modal .modal-box"));
        });
    }

    // A page longer than the window has a scrollbar wherever scrollbars take room (Linux, Windows;
    // not macOS's overlay ones). daisyUI keeps that strip reserved while its .modal is open, which
    // put the firmware and autorun dialogs half a scrollbar left of the middle (nr-7l3c, CI).
    const OPENERS = [
        { what: "Play together", box: "#netplay-panel", open: (page: Page) => page.locator("#netplay-open").click() },
        { what: "Keys and controls", box: "#help-panel", open: (page: Page) => page.locator("#help-open").click() },
        {
            what: "the autorun dialog",
            box: "#autorun-modal .modal-box",
            open: (page: Page) => page.locator("#autorun-modal").evaluate((dialog: HTMLDialogElement) => dialog.showModal())
        },
        {
            what: "the firmware dialog",
            box: "#snes-firmware-modal .modal-box",
            open: (page: Page) => page.locator("#snes-firmware-modal").evaluate((dialog: HTMLDialogElement) => dialog.showModal())
        }
    ];
    for (const opener of OPENERS) {
        test(`Given a page longer than the window, when ${opener.what} opens, then it is in the middle of the window`, async ({ page }) => {
            await page.setViewportSize({ width: 900, height: 1100 });
            await openApp(page);
            await page.evaluate(() => {
                document.body.style.minHeight = "300vh";
            });
            await opener.open(page);
            await expect(page.locator(opener.box)).toBeVisible();
            await expectCentred(page, page.locator(opener.box));
        });
    }

    test("Given a phone, when Keys and controls opens, then it is in the middle of the screen", async ({ page }) => {
        await page.setViewportSize({ width: 390, height: 844 });
        await openApp(page);
        await page.locator("#help-open").click();
        const panel = page.locator("#help-panel");
        await expect(panel).toBeVisible();
        await expectCentred(page, panel);
    });

    test("Given a phone, when Play together opens, then it is still a sheet along the bottom of the screen", async ({ page }) => {
        await page.setViewportSize({ width: 390, height: 844 });
        await openApp(page);
        await page.locator("#netplay-open").click();
        const panel = page.locator("#netplay-panel");
        await expect(panel).toBeVisible();
        await expect
            .poll(async () => {
                const b = (await panel.boundingBox())!;
                return { left: Math.round(b.x), width: Math.round(b.width), bottom: Math.round(b.y + b.height) };
            })
            .toEqual({ left: 0, width: 390, bottom: 844 });
    });
});
