import { test, expect } from "@playwright/test";
import { DIALOG_OPENERS, expectCentred } from "../helpers/layout.helpers";
import { openApp } from "../helpers/lifecycle.helpers";

// The dialogs of dialog-centring.integration.spec.ts on a page longer than the window, with the
// scrollbar drawn and taking room, as on Linux and Windows desktops (nr-7l3c). Playwright hides
// scrollbars by default, so this file shows them; on macOS they are overlays and take none anyway.
// The page is in a new browser for this, which Playwright allows only at the top of a file.
test.use({ launchOptions: { args: ["--use-angle=swiftshader", "--use-gl=angle"], ignoreDefaultArgs: ["--hide-scrollbars"] } });

test.describe("Dialogs open centred beside a scrollbar that takes room", () => {
    for (const opener of DIALOG_OPENERS) {
        test(`Given a page longer than the window, when ${opener.what} opens, then it is in the middle of what is seen`, async ({ page }) => {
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
});
