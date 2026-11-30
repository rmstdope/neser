import { expect, test, type Page } from "@playwright/test";
import { closeSettings, loadRomFromFileInput, openApp, openSettings, releaseCapturedMouse, waitForRunningState } from "../helpers/lifecycle.helpers";

// The top bar in a narrow window (nr-mykq): below about 760 px Play together, Record and Library
// lose their words together and become icons the size of Settings, the NESER word and the file
// name go, and every button keeps its room while the game's name gives way.

const BUTTONS = ["#netplay-open", "#record-open", "#library-open", "#settings-open", "#help-open"];
const NAMES = ["Play together", "Record", "Library", "Settings", "Keys and controls"];
const SHRINKING = ["#netplay-open", "#record-open", "#library-open"];

async function runGame(page: Page) {
    await openApp(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    await releaseCapturedMouse(page);
}

/** Every shown top-bar button lies wholly inside the window, and the page does not scroll sideways. */
async function expectBarFits(page: Page, selectors = BUTTONS) {
    const width = page.viewportSize()!.width;
    for (const selector of selectors) {
        const button = page.locator(selector);
        await expect(button, selector).toBeVisible();
        const box = (await button.boundingBox())!;
        expect(box.x, `${selector} starts inside the window`).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width, `${selector} ends inside the window`).toBeLessThanOrEqual(width);
    }
    const scrollsAcross = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
    expect(scrollsAcross, "the page scrolls sideways").toBe(false);
}

/** Where a button's hint (its ::after box) lands, from its own box and the hint's resolved offsets. */
async function tipBox(page: Page, selector: string) {
    return page.locator(selector).evaluate((el) => {
        const box = el.getBoundingClientRect();
        const tip = getComputedStyle(el, "::after");
        const left = box.left + parseFloat(tip.left);
        return { left, right: left + parseFloat(tip.width) };
    });
}

async function widthOf(page: Page, selector: string) {
    return (await page.locator(selector).boundingBox())!.width;
}

async function expectIcons(page: Page) {
    const icon = await widthOf(page, "#settings-open");
    for (const selector of SHRINKING) expect(await widthOf(page, selector), selector).toBeCloseTo(icon, 0);
}

async function expectWords(page: Page) {
    const icon = await widthOf(page, "#settings-open");
    for (const selector of SHRINKING) expect(await widthOf(page, selector), selector).toBeGreaterThan(icon + 20);
}

test.describe("The top bar in a narrow window", () => {
    test("Given a running game in a 500 px window, then every button is on screen as an icon the size of Settings, and the page does not scroll sideways", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);

        await expectBarFits(page);
        await expectIcons(page);
        await expect(page.locator(".neser-logo-word")).toBeHidden();
        await expect(page.locator("#game-file")).toBeHidden();
        await expect(page.locator("#game-system")).toBeVisible();
        await expect(page.locator("#game-name")).toBeVisible();
    });

    test("Given icon-only buttons, then each keeps its name for a screen reader, its hint, and the bar's Tab order", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);

        for (const name of NAMES) await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
        await expect(page.locator("#netplay-open")).toHaveAttribute("data-tip", "Play together with another browser");
        await expect(page.locator("#record-open")).toHaveAttribute("data-tip", "Record");
        await expect(page.locator("#library-open")).toHaveAttribute("data-tip", "Choose a game");
        await expect(page.locator("#settings-open")).toHaveAttribute("data-tip", "Settings");
        await expect(page.locator("#help-open")).toHaveAttribute("data-tip", "Keys and controls");

        await page.locator("#netplay-open").focus();
        for (const selector of BUTTONS.slice(1)) {
            await page.keyboard.press("Tab");
            await expect(page.locator(selector)).toBeFocused();
        }
    });

    test("Given a window wider than 760 px, then the buttons keep their words and the NESER word and file name show", async ({ page }) => {
        await page.setViewportSize({ width: 1000, height: 700 });
        await runGame(page);

        await expectWords(page);
        await expect(page.locator(".neser-logo-word")).toBeVisible();
        await expect(page.locator("#game-file")).toBeVisible();
        await expect(page.locator("#record-open")).toHaveAttribute("data-tip", "Record");
    });

    test("Given a running game, when the window is resized across 760 px, then the bar switches at once, both ways", async ({ page }) => {
        await page.setViewportSize({ width: 780, height: 700 });
        await runGame(page);
        await expectWords(page);

        await page.setViewportSize({ width: 740, height: 700 });
        await expectIcons(page);
        await expectBarFits(page);

        await page.setViewportSize({ width: 780, height: 700 });
        await expectWords(page);
    });

    test("Given no game in a 500 px window, then the buttons are icons on screen and Record is greyed with its reason", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await openApp(page);

        await expectBarFits(page);
        await expectIcons(page);
        await expect(page.locator("#game-title")).toBeHidden();
        const record = page.locator("#record-open");
        await expect(record).toHaveAttribute("aria-disabled", "true");
        await expect(record).toHaveAttribute("data-tip", "Start a game to record or replay a run.");
    });

    test("Given a recording in a 500 px window, then the Record chip shows its clock and every button stays on screen", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);
        await page.locator("#record-open").click();
        await page.getByRole("button", { name: "● Start recording" }).click();

        const record = page.locator("#record-open");
        await expect(record).toHaveAttribute("data-tone", "rec");
        await expect(record).toHaveAccessibleName(/^Recording \d\d:\d\d$/);
        expect(await widthOf(page, "#record-open")).toBeGreaterThan(await widthOf(page, "#settings-open"));
        await expectBarFits(page);
    });

    test("Given the Debugger button switched on in a 500 px window, then it sits before Play together and everything fits", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await openApp(page);
        await openSettings(page, "Developer");
        await page.getByLabel("Show debugger button").check();
        await closeSettings(page);
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await releaseCapturedMouse(page);

        await expectBarFits(page, ["#debugger-open", ...BUTTONS]);
        const bug = (await page.locator("#debugger-open").boundingBox())!;
        const together = (await page.locator("#netplay-open").boundingBox())!;
        expect(bug.x).toBeLessThan(together.x);
    });

    test("Given a running game in a 340 px window, then the system badge stays whole and every button is on screen", async ({ page }) => {
        await page.setViewportSize({ width: 340, height: 700 });
        await runGame(page);

        await expectBarFits(page);
        const badge = page.locator("#game-system");
        await expect(badge).toBeVisible();
        const badgeBox = (await badge.boundingBox())!;
        const first = (await page.locator("#netplay-open").boundingBox())!;
        expect(badgeBox.x + badgeBox.width, "the badge ends before the first button").toBeLessThanOrEqual(first.x);
        expect(badgeBox.width, "the badge is whole").toBeGreaterThan(20);
    });

    for (const width of [340, 500]) {
        test(`Given a ${width} px window, when each button is pointed at, then its whole hint shows inside the window`, async ({ page }) => {
            await page.setViewportSize({ width, height: 700 });
            await runGame(page);

            for (const selector of BUTTONS) {
                await page.locator(selector).hover();
                const tip = await tipBox(page, selector);
                expect(tip.left, `${selector}'s hint starts inside the window`).toBeGreaterThanOrEqual(0);
                expect(tip.right, `${selector}'s hint ends inside the window`).toBeLessThanOrEqual(width);
            }
        });
    }
});
