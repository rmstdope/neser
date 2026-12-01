import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import { openApp, waitForRunningState } from "../helpers/lifecycle.helpers";

const ROM = path.join("roms", "gba", "automated_tests", "armwrestler", "armwrestler-gba-fixed.gba");

async function loadGbaRom(page: Page) {
    await page.locator("#rom").setInputFiles({
        name: "armwrestler-gba-fixed.gba",
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), ROM)),
    });
    await waitForRunningState(page);
}

/** Runs the game and opens the debugger with F5. */
async function openGbaDebugger(page: Page) {
    await loadGbaRom(page);
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#gdbg-continue")).toBeVisible();
    return panel;
}

/**
 * Watches KEYINPUT, where the game reads its buttons: a bit is 0 while its button is down
 * (A is bit 0, Start bit 3, Right bit 4).
 */
async function watchKeyInput(page: Page) {
    const panel = await openGbaDebugger(page);
    await panel.locator("#gdbg-watch-size").selectOption("16");
    await panel.locator("#gdbg-watch-addr").fill("04000130");
    await panel.locator("#gdbg-watch-addr").press("Enter");
    await expect(panel.locator(".debugger-watch-value")).toHaveCount(1);
    // Focus off the box, so keys are the game's again.
    await page.locator("#screen").focus();
    return panel;
}

const NONE_DOWN = /03FF/;
const RIGHT_DOWN = /03EF/;
const A_DOWN = /03FE/;

test.describe("The debugger with a GBA game", () => {
    test("Given a paused GBA game, when keys are pressed and let go, then each step runs the game with the keys held then (nr-s1it)", async ({ page }) => {
        await openApp(page);
        const panel = await watchKeyInput(page);
        const keys = panel.locator(".debugger-watch-value");
        await page.keyboard.press("F11");
        await expect(keys).toHaveText(NONE_DOWN);

        await page.keyboard.down("d");
        await page.keyboard.press("F11");
        await expect(keys).toHaveText(RIGHT_DOWN);

        await page.keyboard.up("d");
        await page.keyboard.press("F11");
        await expect(keys).toHaveText(NONE_DOWN);
    });

    test("Given a key held when the GBA game pauses, when it is let go with focus in a debugger text box, then the game gets the release, and typing in the box presses nothing (nr-s1it)", async ({ page }) => {
        await openApp(page);
        const panel = await watchKeyInput(page);
        const keys = panel.locator(".debugger-watch-value");
        await page.keyboard.down("d");
        await page.keyboard.press("F11");
        await expect(keys).toHaveText(RIGHT_DOWN);

        await panel.locator("#gdbg-watch-addr").focus();
        await page.keyboard.up("d");
        // "t" is the GBA's A on the keyboard: typed into the box, it is only text.
        await page.keyboard.down("t");
        await panel.locator("#gdbg-step-into").click();
        await expect(keys).toHaveText(NONE_DOWN);
        await page.keyboard.up("t");
    });

    test("Given a running GBA game, when a key is held through Pause and Continue, then the game still sees it (nr-s1it)", async ({ page }) => {
        await openApp(page);
        const panel = await watchKeyInput(page);
        const keys = panel.locator(".debugger-watch-value");

        await page.locator("#screen").focus();
        await page.keyboard.down("t");
        await page.keyboard.press("F5");
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await page.keyboard.press("F5");
        await expect(keys).toHaveText(A_DOWN);
        await page.keyboard.up("t");
    });

    test("Given the GBA panel, when its × is clicked while the game runs under it, then the panel closes and the game runs on", async ({ page }) => {
        await openApp(page);
        const panel = await openGbaDebugger(page);
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-header-title")).toHaveText("Debugger");
        await expect(panel.locator(".dbg-header")).toHaveCSS("opacity", "1");
        await panel.getByRole("button", { name: "Close debugger" }).click();
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
    });

    test("Given a GBA game, when F5 is pressed, then the panel opens paused; a Frame breakpoint stops the game there, and after a reload it is kept and stops it again", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openGbaDebugger(page);

        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▸ Breakpoints (0)");
        await expect(panel.locator("#gdbg-trace")).toContainText("No instructions traced yet");
        await expect(panel.locator("#gdbg-ppu")).toBeEnabled();
        await expect(panel.locator(".disasm-current")).toHaveCount(1);

        await page.keyboard.press("F11");
        await expect(panel.locator("#gdbg-trace")).not.toContainText("No instructions traced yet");

        // A frame a little ahead: the game reaches it again after a reload.
        const frame = Number(/Frame: (\d+)/.exec((await panel.textContent()) ?? "")![1]) + 3;
        await panel.locator("#gdbg-bp-toggle").click();
        await panel.locator("#gdbg-bp-kind").selectOption({ label: "Frame" });
        await panel.locator("#gdbg-bp-value").fill(String(frame));
        await panel.locator("#gdbg-bp-value").press("Enter");
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");

        // Focus is in the value box, which keeps its keys, so Continue is clicked.
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator(".gba-dbg-hit")).toHaveText(`Paused at breakpoint: Frame ${frame}`);
        await expect(panel).toContainText(`Frame: ${frame}`);

        // A fresh page: only what this browser kept comes back.
        await openApp(page);
        // The kept breakpoint stops the game again on its own, and the panel opens for it.
        await loadGbaRom(page);
        await expect(panel.locator(".gba-dbg-hit")).toHaveText(`Paused at breakpoint: Frame ${frame}`);
        await expect(panel.locator("#gdbg-bp-toggle")).toHaveText("▾ Breakpoints (1)");
        await expect(panel.locator(".gba-dbg-bp-label")).toHaveText(`Frame ${frame}`);

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });

    test("Given a 1512-px-wide window, when the GBA debugger opens with Banked registers unfolded, then every register cell and every Banked line is fully visible without scrolling sideways (nr-ljut)", async ({ page }) => {
        await page.setViewportSize({ width: 1512, height: 860 });
        await openApp(page);
        const panel = await openGbaDebugger(page);
        await panel.locator("#gdbg-banked-toggle").click();
        await expect(panel.locator(".gba-dbg-banked")).toHaveCount(5);

        const cut = await panel.locator(".debugger-regs-scroll").evaluate((column) => {
            const edge = column.getBoundingClientRect().right;
            // The text's own extent: a block line's box is the column's width even when its text runs past it.
            const shown = (el: Element) => {
                const text = document.createRange();
                text.selectNodeContents(el);
                return text.getBoundingClientRect().right <= edge + 0.5;
            };
            return {
                cells: [...column.querySelectorAll(".gba-dbg-reg-cell")].filter((el) => !shown(el)).map((el) => el.textContent),
                lines: [...column.querySelectorAll(".gba-dbg-reg-line")].filter((el) => !shown(el)).map((el) => el.textContent),
                banked: [...column.querySelectorAll(".gba-dbg-banked")].filter((el) => !shown(el)).map((el) => el.textContent)
            };
        });
        expect(cut).toEqual({ cells: [], lines: [], banked: [] });
    });

    test("Given a 1512-px-wide window, when the GBA debugger opens, then all 16 bytes of every Memory row are fully visible without scrolling sideways (nr-yyph)", async ({ page }) => {
        await page.setViewportSize({ width: 1512, height: 860 });
        await openApp(page);
        const panel = await openGbaDebugger(page);
        await expect(panel.locator(".gba-dbg-mem-line")).toHaveCount(16);

        const cut = await panel.locator(".debugger-regs-scroll").evaluate((column) => {
            // The column's inner edge: a classic scrollbar would otherwise count as room.
            const edge = column.getBoundingClientRect().left + column.clientLeft + column.clientWidth;
            // The text's own extent: a block line's box is the column's width even when its text runs past it.
            const text = document.createRange();
            return [...column.querySelectorAll(".gba-dbg-mem-line")]
                .filter((el) => {
                    text.selectNodeContents(el);
                    return text.getBoundingClientRect().right > edge + 0.5;
                })
                .map((el) => el.textContent);
        });
        expect(cut).toEqual([]);
    });

    test("Given an 880-px window, where the debugger docks full width under the picture, then the registers keep four to a row, r0 to r3 across (nr-ljut)", async ({ page }) => {
        await page.setViewportSize({ width: 880, height: 900 });
        await openApp(page);
        const panel = await openGbaDebugger(page);
        const columns = await panel
            .locator(".gba-dbg-reg-grid")
            .evaluate((grid) => getComputedStyle(grid).gridTemplateColumns.split(" ").length);
        expect(columns).toBe(4);
    });
    test("Given armwrestler, which runs no timer, when Run to Timer is pressed, then the waiting card shows until Pause stops the game where it is", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openGbaDebugger(page);
        const card = panel.locator(".gba-dbg-below > .dbg-wait-card");
        await panel.locator("[data-gdbg-run='4']").click();
        await expect(card.locator(".dbg-wait-title")).toHaveText("Running to Timer…");
        await expect(card.locator("p")).toHaveText(["The game runs on until the next Timer event or a breakpoint.", "Pause (F5) stops it where it is."]);
        await page.waitForTimeout(600);
        await expect(card).toBeVisible();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator("#gdbg-step-over")).toBeDisabled();

        await panel.locator("#gdbg-continue").click();
        await expect(panel).toBeVisible();
        await expect(card).toHaveCount(0);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        await expect(panel.locator("#gdbg-step-over")).toBeEnabled();
        await page.waitForTimeout(700);
        await expect(card).toHaveCount(0);
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");

        // Continue runs it on under the dimmed stop, and a Run to pressed then runs on to its event.
        await panel.locator("#gdbg-continue").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Pause (F5)");
        await expect(panel.locator(".dbg-run-line")).toHaveText("Running. Pause (F5) stops it where it is.");
        await expect(panel.locator(".gba-dbg-below")).toHaveCSS("opacity", "0.5");
        await waitForRunningState(page);
        await panel.locator("[data-gdbg-run='0']").click();
        await expect(panel.locator("#gdbg-continue")).toHaveText("Continue (F5)");
        expect(consoleErrors).toEqual([]);
        expect(pageErrors).toEqual([]);
    });
    test("Given a Run to next frame, when it lands within half a second, then no waiting card ever shows over the new stop", async ({ page }) => {
        await openApp(page);
        const panel = await openGbaDebugger(page);
        const frame = () => panel.textContent().then((text) => Number(/Frame: (\d+)/.exec(text ?? "")![1]));
        const before = await frame();
        await panel.locator("[data-gdbg-run='0']").click();
        await expect.poll(frame).toBe(before + 1);
        await page.waitForTimeout(700);
        await expect(panel.locator(".dbg-wait-card")).toHaveCount(0);
        await expect(panel.locator(".gba-dbg-below")).not.toHaveClass(/dbg-waiting/);
    });

    test("Given the PPU Viewer is open, when the Breakpoints row is opened and used, then it sits above the viewer, pushes it down, works, and the list scrolls after about six rows (nr-l2t7)", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);
        await openApp(page);
        const panel = await openGbaDebugger(page);
        const viewer = panel.locator(".gppu-overlay");
        const toggle = panel.locator("#gdbg-bp-toggle");

        await panel.locator("#gdbg-ppu").click();
        await expect(viewer).toBeVisible();
        await expect(toggle).toHaveText(/^▸ Breakpoints \(0\)$/);
        const folded = (await viewer.boundingBox())!;
        const row = (await toggle.boundingBox())!;
        expect(row.y + row.height).toBeLessThanOrEqual(folded.y + 1);

        await toggle.click();
        await expect(toggle).toHaveText("▾ Breakpoints (0)");
        await expect(panel.locator(".gba-dbg-bp-empty")).toHaveText("No breakpoints");
        const opened = (await viewer.boundingBox())!;
        expect(opened.y).toBeGreaterThan(folded.y);
        expect(opened.y + opened.height).toBeCloseTo(folded.y + folded.height, 0);

        for (let i = 0; i < 6; i++) {
            await panel.locator("#gdbg-bp-value").fill(`00800${i}`);
            await panel.locator("#gdbg-bp-value").press("Enter");
        }
        await expect(toggle).toHaveText("▾ Breakpoints (6)");
        // Up to about six rows every row shows: the list does not scroll yet.
        expect(await panel.locator(".gba-dbg-bp-list").evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
        for (let i = 6; i < 9; i++) {
            await panel.locator("#gdbg-bp-value").fill(`00800${i}`);
            await panel.locator("#gdbg-bp-value").press("Enter");
        }
        await expect(toggle).toHaveText("▾ Breakpoints (9)");
        await expect(viewer).toBeVisible();
        const list = panel.locator(".gba-dbg-bp-list");
        const scrolls = await list.evaluate((el) => el.scrollHeight > el.clientHeight);
        expect(scrolls).toBe(true);
        const rows = await panel.locator(".gba-dbg-bp-row").first().boundingBox();
        expect((await list.boundingBox())!.height).toBeLessThan(rows!.height * 7);
        await expect(panel.locator("#gdbg-bp-add")).toBeInViewport();
        await expect(panel.locator(".gba-dbg-bp-row").last()).toBeInViewport();

        expect(pageErrors).toEqual([]);
        expect(consoleErrors).toEqual([]);
    });
});
