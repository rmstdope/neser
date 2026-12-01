import { expect, test, type Page } from "@playwright/test";
import { closeSettings, loadRomFromFileInput, loadSnesRomFromFileInput, openApp, openSettings, releaseCapturedMouse, waitForRunningState } from "../helpers/lifecycle.helpers";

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

/** Where a button's hint (its ::after box) lands, from its own box, the hint's resolved offsets and any transform. */
async function tipBox(page: Page, selector: string) {
    return page.locator(selector).evaluate((el) => {
        const box = el.getBoundingClientRect();
        const tip = getComputedStyle(el, "::after");
        // A centred hint is moved back by half its width with a transform.
        const shift = tip.transform === "none" ? 0 : new DOMMatrixReadOnly(tip.transform).m41;
        const left = box.left + parseFloat(tip.left) + shift;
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

/** The shown counter is whole: it starts after the badge and the name end, never painted over them. */
async function expectCounterClearOfTitle(page: Page) {
    const r = await page.evaluate(() => {
        const right = (id: string) => document.getElementById(id)!.getBoundingClientRect().right;
        return { counter: document.getElementById("fps-counter")!.getBoundingClientRect().left, badge: right("game-system"), name: right("game-name") };
    });
    expect(r.counter, "the counter starts after the badge").toBeGreaterThanOrEqual(r.badge);
    expect(r.counter, "the counter starts after the name").toBeGreaterThanOrEqual(r.name);
}

/** The speed counter, once a game has run long enough to fill it in. */
async function counterShown(page: Page) {
    const counter = page.locator("#fps-counter");
    await expect(counter).toBeVisible({ timeout: 5000 });
    return counter;
}

/** The counter's chip is one line tall and lies within the top bar. */
async function expectCounterOneLineInBar(page: Page) {
    const counter = await counterShown(page);
    const { chip, bar, lineHeight } = await counter.evaluate((el) => {
        const r = el.getBoundingClientRect();
        const b = el.closest("header")!.getBoundingClientRect();
        return {
            chip: { top: r.top, bottom: r.bottom, height: r.height, scroll: el.scrollHeight },
            bar: { top: b.top, bottom: b.bottom },
            lineHeight: parseFloat(getComputedStyle(el).lineHeight) || parseFloat(getComputedStyle(el).fontSize) * 1.5,
        };
    });
    expect(chip.top, "the counter starts inside the bar").toBeGreaterThanOrEqual(bar.top);
    expect(chip.bottom, "the counter ends inside the bar").toBeLessThanOrEqual(bar.bottom);
    expect(chip.scroll, "the counter's text is one line").toBeLessThan(lineHeight * 2);
}

/** The text a person sees on the counter (only the shown one of its two texts). */
async function shownCounterText(page: Page) {
    return page.locator("#fps-counter").evaluate((el) =>
        [...el.children].filter((c) => getComputedStyle(c).display !== "none").map((c) => c.textContent).join("")
    );
}

/** Fakes a relayed Play together chip, as play_together.ts draws one. */
async function fakeRelayedChip(page: Page) {
    await page.locator("#netplay-open").evaluate((button) => {
        const span = (cls: string, text = "") => {
            const s = document.createElement("span");
            s.className = cls;
            s.textContent = text;
            return s;
        };
        const dot = span("netplay-dot");
        dot.dataset.tone = "good";
        button.removeAttribute("data-icon");
        (button as HTMLElement).dataset.tone = "good";
        button.replaceChildren(dot, span("netplay-chip-long", "Connected · Relayed · "), span("netplay-chip-short", "↪ "), "120 ms");
        button.setAttribute("aria-label", "Connected · Relayed · 120 ms");
        (button as HTMLElement).dataset.chipTip = "Connected · Relayed · 120 ms";
    });
}

/** A running NES game with the Debugger button switched on, in a window of the given width (an SNES game has no Debugger). */
async function runGameWithDebugger(page: Page, width: number) {
    await page.setViewportSize({ width, height: 700 });
    await openApp(page);
    await openSettings(page, "Developer");
    await page.getByLabel("Show debugger button").check();
    await closeSettings(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    await releaseCapturedMouse(page);
    await expect(page.locator("#debugger-open")).toBeVisible();
}

/** The bar's gap between items and its left and right edges, in px. */
async function barSpacing(page: Page) {
    return page.locator("header.app-topbar").evaluate((el) => {
        const s = getComputedStyle(el);
        return { gap: parseFloat(s.columnGap), left: parseFloat(s.paddingLeft), right: parseFloat(s.paddingRight) };
    });
}

async function startRecording(page: Page) {
    await page.locator("#record-open").click();
    await page.getByRole("button", { name: "● Start recording" }).click();
    await expect(page.locator("#record-open")).toHaveAttribute("data-tone", "rec");
}

const WITH_DEBUGGER = ["#debugger-open", ...BUTTONS];

/** Fakes a replay on the Record chip, as record_run.ts draws one. */
async function fakeReplayChip(page: Page) {
    await page.locator("#record-open").evaluate((button) => {
        const arrow = document.createElement("span");
        arrow.className = "record-arrow";
        arrow.textContent = "▶ ";
        arrow.setAttribute("aria-hidden", "true");
        const long = (text: string) => {
            const s = document.createElement("span");
            s.className = "netplay-chip-long";
            s.textContent = text;
            return s;
        };
        button.removeAttribute("data-icon");
        (button as HTMLElement).dataset.tone = "rep";
        button.replaceChildren(arrow, long("Replaying "), "00:12", long(" / 1:05"));
        button.setAttribute("aria-label", "Replaying 00:12 / 1:05");
        (button as HTMLElement).dataset.chipTip = "Replaying 00:12 / 1:05";
    });
}

/** The words a hovered element's hint shows. */
async function hintText(page: Page, selector: string) {
    await page.locator(selector).hover();
    return page.locator(selector).evaluate((el) => getComputedStyle(el, "::after").content.replace(/^"|"$/g, ""));
}

/** What of a chip shows: its visible children's boxes, by class or text. */
async function shownParts(page: Page, selector: string) {
    return page.locator(selector).evaluate((el) =>
        [...el.childNodes]
            .map((n) => {
                if (n instanceof HTMLElement) {
                    const r = n.getBoundingClientRect();
                    return r.width > 0 && r.height > 0 ? n.className || n.textContent : null;
                }
                const range = document.createRange();
                range.selectNode(n);
                const r = range.getBoundingClientRect();
                return r.width > 0 ? n.textContent : null;
            })
            .filter((part) => part !== null)
    );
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

    test("Given a window between 760 and 800 px, then the NESER word is hidden while the N mark, the file name and the buttons' words stay", async ({ page }) => {
        await page.setViewportSize({ width: 790, height: 700 });
        await runGame(page);

        await expect(page.locator(".neser-logo-word")).toBeHidden();
        await expect(page.locator(".neser-logo-mark")).toBeVisible();
        await expect(page.locator("#game-file")).toBeVisible();
        await expectWords(page);
    });

    test("Given a running game, when the window is resized across 800 px, then the NESER word switches at once, both ways", async ({ page }) => {
        await page.setViewportSize({ width: 810, height: 700 });
        await runGame(page);
        await expect(page.locator(".neser-logo-word")).toBeVisible();

        await page.setViewportSize({ width: 790, height: 700 });
        await expect(page.locator(".neser-logo-word")).toBeHidden();

        await page.setViewportSize({ width: 810, height: 700 });
        await expect(page.locator(".neser-logo-word")).toBeVisible();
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
        await page.waitForFunction(() => document.getElementById("fps-counter")!.style.display === "");
        await expect(page.locator("#fps-counter"), "the counter has no room and hides whole").toBeHidden();
    });

    test("Given a running game in a 500 px window, then the speed counter is the short counter on one line inside the bar, and the game's name shows", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);

        await expectCounterOneLineInBar(page);
        expect(await shownCounterText(page)).toMatch(/^\d+ fps$/);
        expect(await widthOf(page, "#game-name"), "the game's name has room").toBeGreaterThan(10);
        await expectCounterClearOfTitle(page);
        await expectBarFits(page);
    });

    test("Given a three-digit rate in a 500 px window, then the short counter is still clear of the badge and the name", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);
        await counterShown(page);

        // The chip is redrawn every second, so inject and measure in one go, after the bar has fitted it.
        const r = await page.evaluate(async () => {
            document.querySelector("#fps-counter .fps-short")!.textContent = "144 fps";
            await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
            const chip = document.getElementById("fps-counter")!;
            const right = (id: string) => document.getElementById(id)!.getBoundingClientRect().right;
            return { text: chip.querySelector(".fps-short")!.textContent, left: chip.getBoundingClientRect().left, badge: right("game-system"), name: right("game-name") };
        });
        expect(r.text, "the three-digit rate is what was measured").toBe("144 fps");
        expect(r.left, "the counter starts after the badge").toBeGreaterThanOrEqual(r.badge);
        expect(r.left, "the counter starts after the name").toBeGreaterThanOrEqual(r.name);
    });

    test("Given the short counter, when it is pointed at, then its hint is the full counter, inside the window", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);
        const counter = await counterShown(page);

        await expect(counter).toHaveAttribute("data-tip", /^\d+\.\d fps \| emu \d+\.\dms \| gl \d+\.\dms$/);
        await counter.hover();
        const tip = await counter.evaluate((el) => {
            const box = el.getBoundingClientRect();
            const after = getComputedStyle(el, "::after");
            const left = box.left + parseFloat(after.left);
            return { content: after.content, left, right: left + parseFloat(after.width) };
        });
        expect(tip.content, "the hint is the full counter").toMatch(/fps \| emu .*ms \| gl .*ms/);
        expect(tip.left, "the hint starts inside the window").toBeGreaterThanOrEqual(0);
        expect(tip.right, "the hint ends inside the window").toBeLessThanOrEqual(500);
    });

    test("Given a window wider than 1000 px, then the counter is today's full counter on one line, with no hint", async ({ page }) => {
        await page.setViewportSize({ width: 1100, height: 700 });
        await runGame(page);

        await expectCounterOneLineInBar(page);
        expect(await shownCounterText(page)).toMatch(/^\d+\.\d fps \| emu \d+\.\dms \| gl \d+\.\dms$/);
        const counter = page.locator("#fps-counter");
        await counter.hover();
        expect(await counter.evaluate((el) => getComputedStyle(el, "::after").content)).toBe("none");
    });

    test("Given a running game, when the window is resized across 1000 px, then the counter switches at once, both ways", async ({ page }) => {
        await page.setViewportSize({ width: 1020, height: 700 });
        await runGame(page);
        await counterShown(page);
        expect(await shownCounterText(page)).toContain("|");

        await page.setViewportSize({ width: 980, height: 700 });
        expect(await shownCounterText(page)).toMatch(/^\d+ fps$/);

        await page.setViewportSize({ width: 1020, height: 700 });
        expect(await shownCounterText(page)).toContain("|");
    });

    test("Given a long game name in a 500 px window, then the name ends in an ellipsis and the counter stays whole", async ({ page }) => {
        await page.setViewportSize({ width: 500, height: 700 });
        await runGame(page);
        await counterShown(page);
        await page.locator("#game-name").evaluate((el) => (el.textContent = "The Legend of Zelda: A Link to the Past and Four Swords"));

        const name = await page.locator("#game-name").evaluate((el) => ({ cut: el.scrollWidth > el.clientWidth, width: el.clientWidth }));
        expect(name.cut, "the name is cut short").toBe(true);
        expect(name.width, "some of the name still shows").toBeGreaterThan(10);
        await expect(page.locator("#fps-counter"), "the counter is not hidden whole").not.toHaveClass(/fps-gone/);
        await expectCounterClearOfTitle(page);
        await expectCounterOneLineInBar(page);
        await expectBarFits(page);
    });

    for (const width of [761, 900, 1001, 1040]) {
        test(`Given the Debugger button, a relayed Play together chip and a recording in a ${width} px window, then nothing runs past the window`, async ({ page }) => {
            await page.setViewportSize({ width, height: 700 });
            await openApp(page);
            await openSettings(page, "Developer");
            await page.getByLabel("Show debugger button").check();
            await closeSettings(page);
            await loadRomFromFileInput(page);
            await waitForRunningState(page);
            await releaseCapturedMouse(page);
            await page.locator("#record-open").click();
            await page.getByRole("button", { name: "● Start recording" }).click();
            await expect(page.locator("#record-open")).toHaveAttribute("data-tone", "rec");
            await fakeRelayedChip(page);
            // Filled in, but with every chip on it may have no room left and be hidden whole.
            await page.waitForFunction(() => document.getElementById("fps-counter")!.style.display === "");
            // The counter is fitted to the bar once it has settled, a frame after the chips change.
            await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

            await expectBarFits(page, ["#debugger-open", ...BUTTONS]);
            const badge = (await page.locator("#game-system").boundingBox())!;
            const bug = (await page.locator("#debugger-open").boundingBox())!;
            expect(badge.x + badge.width, "the badge ends before the first button").toBeLessThanOrEqual(bug.x);
            // One read, so the counter's redraw every second cannot land between the check and the measure.
            const counter = await page.locator("#fps-counter").evaluate((el) => {
                const right = (id: string) => document.getElementById(id)!.getBoundingClientRect().right;
                const box = el.getBoundingClientRect();
                return { shown: getComputedStyle(el).display !== "none", left: box.left, right: box.right, badge: right("game-system"), name: right("game-name") };
            });
            if (counter.shown) {
                expect(counter.left, "the counter starts after the badge").toBeGreaterThanOrEqual(counter.badge);
                expect(counter.left, "the counter starts after the name").toBeGreaterThanOrEqual(counter.name);
                expect(counter.right, "a shown counter ends before the first button").toBeLessThanOrEqual(bug.x);
            }
        });
    }

    // nr-836u: just above 1000 px the full counter did not fit, was hidden keeping its slot's width,
    // and the name never got that room, so the bar showed neither name nor counter.
    for (const { width, relayed } of [
        { width: 1001, relayed: false },
        { width: 1001, relayed: true },
        { width: 1050, relayed: true },
        { width: 1100, relayed: true },
    ]) {
        test(`Given the Debugger button and a recording${relayed ? " and a relayed Play together chip" : ""} in a ${width} px window, then the game's name shows and a speed counter shows`, async ({ page }) => {
            await page.setViewportSize({ width, height: 700 });
            await openApp(page);
            await openSettings(page, "Developer");
            await page.getByLabel("Show debugger button").check();
            await closeSettings(page);
            await loadRomFromFileInput(page);
            await waitForRunningState(page);
            await releaseCapturedMouse(page);
            await page.locator("#record-open").click();
            await page.getByRole("button", { name: "● Start recording" }).click();
            await expect(page.locator("#record-open")).toHaveAttribute("data-tone", "rec");
            if (relayed) await fakeRelayedChip(page);
            await page.waitForFunction(() => document.getElementById("fps-counter")!.style.display === "");
            await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

            expect(await widthOf(page, "#game-name"), "the game's name has room").toBeGreaterThan(20);
            const counter = page.locator("#fps-counter");
            await expect(counter, "a speed counter shows").toBeVisible();
            await expect(counter, "the counter is not hidden whole").not.toHaveClass(/fps-gone/);
            expect(await shownCounterText(page)).toMatch(/^(\d+ fps|\d+\.\d fps \| emu \d+\.\dms \| gl \d+\.\dms)$/);
            await expectCounterClearOfTitle(page);
            const bug = (await page.locator("#debugger-open").boundingBox())!;
            const box = (await counter.boundingBox())!;
            expect(box.x + box.width, "the counter ends before the first button").toBeLessThanOrEqual(bug.x);
            await expectBarFits(page, ["#debugger-open", ...BUTTONS]);
        });
    }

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

    // nr-m4cl, moved up by nr-14iz: below 480 px the bar tightens, by window width alone.
    test("Given the Debugger button and a running game in a 340 px window, then every button is on screen 4 px apart, the badge is whole, and the page does not scroll sideways", async ({ page }) => {
        await runGameWithDebugger(page, 340);

        await expectBarFits(page, WITH_DEBUGGER);
        expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
        for (const selector of WITH_DEBUGGER) expect(await widthOf(page, selector), selector).toBeCloseTo(36, 0);
        const badge = (await page.locator("#game-system").boundingBox())!;
        const bug = (await page.locator("#debugger-open").boundingBox())!;
        expect(badge.x + badge.width, "the badge ends before the first button").toBeLessThanOrEqual(bug.x);
        await expect(page.locator(".neser-logo-mark")).toBeVisible();
    });

    // nr-14iz: the very-narrow switch moved up to just below 480 px, where the widest bar (the
    // Debugger, a recording, a relayed Play together chip and the SNES badge) fits with its words.
    for (const width of [390, 450, 470, 479]) {
        test(`Given the Debugger button, a recording and a relayed Play together chip in a ${width} px window, then the bar is 4 px apart, both chips are dots, and everything fits`, async ({ page }) => {
            await runGameWithDebugger(page, width);
            await startRecording(page);
            await fakeRelayedChip(page);
            await page.locator("#game-system").evaluate((el) => (el.textContent = "SNES"));

            expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
            const icon = await widthOf(page, "#settings-open");
            expect(await widthOf(page, "#netplay-open")).toBeCloseTo(icon, 0);
            expect(await widthOf(page, "#record-open")).toBeCloseTo(icon, 0);
            expect(await shownParts(page, "#netplay-open")).toEqual(["netplay-dot"]);
            expect(await shownParts(page, "#record-open")).toEqual(["record-dot"]);
            await expectBarFits(page, WITH_DEBUGGER);
        });
    }

    test("Given the Debugger button off and only a recording in a 450 px window, then the bar tightens too and Record is its dot, by window width alone", async ({ page }) => {
        await page.setViewportSize({ width: 450, height: 700 });
        await runGame(page);
        await startRecording(page);

        expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
        expect(await widthOf(page, "#record-open")).toBeCloseTo(await widthOf(page, "#settings-open"), 0);
        expect(await shownParts(page, "#record-open")).toEqual(["record-dot"]);
        await expectBarFits(page);
    });

    test("Given the Debugger button, a recording, a relayed Play together chip and the SNES badge in a 480 px window, then the bar keeps its 8 px gaps, 12 px edges and the chips' words, and everything fits", async ({ page }) => {
        await runGameWithDebugger(page, 480);
        await startRecording(page);
        await fakeRelayedChip(page);
        await page.locator("#game-system").evaluate((el) => (el.textContent = "SNES"));

        expect(await barSpacing(page)).toEqual({ gap: 8, left: 12, right: 12 });
        const icon = await widthOf(page, "#settings-open");
        expect(await widthOf(page, "#netplay-open")).toBeGreaterThan(icon + 10);
        expect(await widthOf(page, "#record-open")).toBeGreaterThan(icon + 10);
        await expectBarFits(page, WITH_DEBUGGER);
    });

    test("Given the Debugger button off and an SNES game (the widest badge) in a 340 px window, then the bar tightens too and the badge is whole", async ({ page }) => {
        await page.setViewportSize({ width: 340, height: 700 });
        await openApp(page);
        await loadSnesRomFromFileInput(page);
        await waitForRunningState(page);
        await releaseCapturedMouse(page);
        await expect(page.locator("#game-system")).toHaveText("SNES");

        expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
        await expectBarFits(page);
        const badge = (await page.locator("#game-system").boundingBox())!;
        const first = (await page.locator("#netplay-open").boundingBox())!;
        expect(badge.x + badge.width, "the badge ends before the first button").toBeLessThanOrEqual(first.x);
    });

    /** Hovers each selector and checks its whole hint lies inside the window. */
    async function expectHintsInside(page: Page, selectors: string[]) {
        const width = page.viewportSize()!.width;
        for (const selector of selectors) {
            await page.locator(selector).hover();
            const tip = await tipBox(page, selector);
            expect(tip.left, `${selector}'s hint starts inside the window`).toBeGreaterThanOrEqual(0);
            expect(tip.right, `${selector}'s hint ends inside the window`).toBeLessThanOrEqual(width);
        }
    }

    test("Given the Debugger button in a 340 px window, when each button is pointed at, then its whole hint shows inside the window", async ({ page }) => {
        await runGameWithDebugger(page, 340);
        await expectHintsInside(page, WITH_DEBUGGER);
    });

    test("Given the Debugger button, a recording and a relayed Play together chip in a 450 px window, when each is pointed at, then its whole hint shows inside the window", async ({ page }) => {
        await runGameWithDebugger(page, 450);
        await startRecording(page);
        await fakeRelayedChip(page);
        await expectHintsInside(page, WITH_DEBUGGER);
    });

    test("Given no game in a 450 px window, when each button is pointed at, then its whole hint shows inside the window, Record's reason too", async ({ page }) => {
        await page.setViewportSize({ width: 450, height: 700 });
        await openApp(page);
        await expect(page.locator("#record-open")).toHaveAttribute("aria-disabled", "true");
        expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
        await expectHintsInside(page, BUTTONS);
    });

    test("Given a recording with the Debugger button in a 390 px window, then Record is a button-sized red dot whose hint is the time, and a screen reader hears the same name", async ({ page }) => {
        await runGameWithDebugger(page, 390);
        await startRecording(page);

        const record = page.locator("#record-open");
        expect(await widthOf(page, "#record-open")).toBeCloseTo(await widthOf(page, "#settings-open"), 0);
        expect(await shownParts(page, "#record-open")).toEqual(["record-dot"]);
        await expect(record).toHaveAccessibleName(/^Recording \d\d:\d\d$/);
        expect(await hintText(page, "#record-open")).toMatch(/^Recording \d\d:\d\d$/);
        await expectBarFits(page, WITH_DEBUGGER);
    });

    test("Given a replay with the Debugger button in a 390 px window, then Record is a button-sized ▶ whose hint is the time and length", async ({ page }) => {
        await runGameWithDebugger(page, 390);
        await fakeReplayChip(page);

        expect(await widthOf(page, "#record-open")).toBeCloseTo(await widthOf(page, "#settings-open"), 0);
        expect(await shownParts(page, "#record-open")).toEqual(["record-arrow"]);
        expect(await hintText(page, "#record-open")).toBe("Replaying 00:12 / 1:05");
        await expect(page.locator("#record-open")).toHaveAccessibleName("Replaying 00:12 / 1:05");
        await expectBarFits(page, WITH_DEBUGGER);
    });

    test("Given a recording and a relayed Play together chip with the Debugger button in a 390 px window, then both are dots, the hint is the full words, and everything fits", async ({ page }) => {
        await runGameWithDebugger(page, 390);
        await startRecording(page);
        await fakeRelayedChip(page);

        const icon = await widthOf(page, "#settings-open");
        expect(await widthOf(page, "#netplay-open")).toBeCloseTo(icon, 0);
        expect(await widthOf(page, "#record-open")).toBeCloseTo(icon, 0);
        expect(await shownParts(page, "#netplay-open")).toEqual(["netplay-dot"]);
        expect(await hintText(page, "#netplay-open")).toBe("Connected · Relayed · 120 ms");
        await expect(page.locator("#netplay-open")).toHaveAccessibleName("Connected · Relayed · 120 ms");
        await expectBarFits(page, WITH_DEBUGGER);
    });

    test("Given a recording in a 480 px window, then the chip is as today, wider than a button, and its hint is Record", async ({ page }) => {
        await runGameWithDebugger(page, 480);
        await startRecording(page);

        expect(await widthOf(page, "#record-open")).toBeGreaterThan(await widthOf(page, "#settings-open") + 10);
        expect(await hintText(page, "#record-open")).toBe("Record");
    });

    test("Given a recording, when the window is resized across 480 px, then the spacing and the chip switch at once, both ways", async ({ page }) => {
        await runGameWithDebugger(page, 490);
        await startRecording(page);
        const icon = await widthOf(page, "#settings-open");

        await page.setViewportSize({ width: 470, height: 700 });
        expect(await barSpacing(page)).toEqual({ gap: 4, left: 8, right: 8 });
        expect(await widthOf(page, "#record-open")).toBeCloseTo(icon, 0);

        await page.setViewportSize({ width: 490, height: 700 });
        expect(await barSpacing(page)).toEqual({ gap: 8, left: 12, right: 12 });
        expect(await widthOf(page, "#record-open")).toBeGreaterThan(icon + 10);
    });
});
