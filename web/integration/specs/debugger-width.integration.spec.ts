import { test, expect, Page, Locator } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { loadRomFromFileInput, openApp, waitForRunningState } from "../helpers/lifecycle.helpers";

// The web debugger widens with a wide browser window (nr-k631): it fills the room beside the
// picture, and inside it the code column widens first until its lines are whole.

const GBA_ROM = path.join("roms", "gba", "automated_tests", "armwrestler", "armwrestler-gba-fixed.gba");
const ACID_DIR = path.join("roms", "gb", "automated_tests", "acid");

async function loadFile(page: Page, file: string) {
    await page.locator("#rom").setInputFiles({
        name: path.basename(file),
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), file)),
    });
    await waitForRunningState(page);
}

async function pressF5(page: Page) {
    await page.locator("#screen").focus();
    await page.keyboard.press("F5");
    const panel = page.locator("#debugger-panel");
    await expect(panel.locator("#gdbg-continue, #dbg-continue").first()).toBeVisible();
    return panel;
}

/** At 780 px tall the GBA picture's default zoom is about 760 px wide, the acceptance's example. */
async function openGba(page: Page, width: number, height = 780) {
    await page.setViewportSize({ width, height });
    await openApp(page);
    await loadFile(page, GBA_ROM);
    const panel = await pressF5(page);
    await expect(panel.locator(".gba-dbg-mem-line")).toHaveCount(16);
    // A few traced instructions, so CPU Trace holds real lines.
    for (let i = 0; i < 4; i++) await page.keyboard.press("F11");
    await expect(panel.locator("#gdbg-trace")).not.toContainText("No instructions traced yet");
    return panel;
}

async function openGb(page: Page, width: number, fileName: string) {
    await page.setViewportSize({ width, height: 1000 });
    await openApp(page);
    await loadFile(page, path.join(ACID_DIR, fileName));
    const panel = await pressF5(page);
    for (let i = 0; i < 4; i++) await panel.locator("#dbg-step-into").click();
    await expect(panel.locator(".gb-dbg-hex-row").first()).toBeVisible();
    return panel;
}

async function openNes(page: Page, width: number) {
    await page.setViewportSize({ width, height: 1000 });
    await openApp(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    const panel = await pressF5(page);
    for (let i = 0; i < 4; i++) await panel.locator("#dbg-step-into").click();
    return panel;
}

/**
 * The lines under `lineSelector` whose text runs past the inner right edge of their column
 * (`columnSelector`): a line's own box is the column's width even when its text runs past it,
 * so the text's extent is measured.
 */
async function cutLines(panel: Locator, columnSelector: string, lineSelector: string) {
    return panel.locator(columnSelector).first().evaluate((column, selector) => {
        const edge = column.getBoundingClientRect().left + column.clientLeft + column.clientWidth;
        const text = document.createRange();
        return [...column.querySelectorAll(selector)]
            .filter((el) => {
                text.selectNodeContents(el);
                return text.getBoundingClientRect().right > edge + 0.5;
            })
            .map((el) => el.textContent);
    }, lineSelector);
}

/** Every element in the panel that scrolls sideways or hides text past its right edge. */
async function sidewaysOverflow(panel: Locator) {
    return panel.evaluate((root) =>
        [root, ...root.querySelectorAll("*")]
            .filter((el) => {
                const style = getComputedStyle(el);
                if (style.overflowX === "visible") return false;
                return el.scrollWidth > el.clientWidth + 1;
            })
            .map((el) => `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`),
    );
}

/** Lines whose box is taller than one line: a Memory row that wrapped. */
async function wrappedLines(panel: Locator, lineSelector: string) {
    return panel.locator(lineSelector).evaluateAll((lines) =>
        lines.filter((el) => el.getBoundingClientRect().height > 1.5 * parseFloat(getComputedStyle(el).lineHeight)).length,
    );
}

async function box(locator: Locator) {
    const b = await locator.boundingBox();
    expect(b).not.toBeNull();
    return b!;
}

test.describe("The web debugger uses the width of a wide window (nr-k631)", () => {
    test("Given a 2400-px window and a GBA game, when the debugger opens, then it fills the window beside the picture, and Disassembly, CPU Trace and every Memory row are whole", async ({ page }) => {
        const panel = await openGba(page, 2400);

        // The picture sits at the left; the debugger runs from 20 px beside it to the window's gutter.
        const picture = await box(page.locator("#screen-wrap"));
        const stage = await box(page.locator(".game-stage"));
        const dbg = await box(panel);
        expect(Math.abs(stage.x + stage.width - (picture.x + picture.width))).toBeLessThanOrEqual(1);
        expect(Math.abs(dbg.x - (stage.x + stage.width) - 20)).toBeLessThanOrEqual(1);
        expect(Math.abs(2400 - 16 - (dbg.x + dbg.width))).toBeLessThanOrEqual(1);

        expect(await cutLines(panel, ".debugger-disasm", ".disasm-line, .disasm-current, .debugger-trace-row")).toEqual([]);
        expect(await cutLines(panel, ".debugger-regs-scroll", ".gba-dbg-mem-line")).toEqual([]);
        expect(await wrappedLines(panel, ".gba-dbg-mem-line")).toBe(0);
        expect(await sidewaysOverflow(panel)).toEqual([]);
    });

    test("Given a 1700-px window and a GBA game with the picture about 760 px wide, when the debugger opens, then Disassembly and CPU Trace are whole and no Registers line is cut", async ({ page }) => {
        const panel = await openGba(page, 1700);
        const picture = await box(page.locator("#screen"));
        expect(picture.width).toBeGreaterThan(700);
        expect(picture.width).toBeLessThan(820);

        expect(await cutLines(panel, ".debugger-disasm", ".disasm-line, .disasm-current, .debugger-trace-row")).toEqual([]);
        expect(await cutLines(panel, ".debugger-regs-scroll", ".gba-dbg-reg-cell, .gba-dbg-reg-line")).toEqual([]);
        expect(await sidewaysOverflow(panel)).toEqual([]);
    });

    test("Given a 1560-px window and a GBA game, when the debugger opens, then Disassembly and CPU Trace are whole first, while Memory rows still wrap between their halves for want of room", async ({ page }) => {
        const panel = await openGba(page, 1560);

        expect(await cutLines(panel, ".debugger-disasm", ".disasm-line, .disasm-current, .debugger-trace-row")).toEqual([]);
        expect(await cutLines(panel, ".debugger-regs-scroll", ".gba-dbg-reg-cell, .gba-dbg-reg-line, .gba-dbg-mem-half")).toEqual([]);
        expect(await wrappedLines(panel, ".gba-dbg-mem-line")).toBe(16);
    });

    test("Given a 2400-px window and an NES game, when the debugger opens, then Code and Trace are whole, the code column is the narrower, and the PRG-ROM hexdump rows are whole", async ({ page }) => {
        const panel = await openNes(page, 2400);

        expect(await cutLines(panel, ".debugger-disasm", ".disasm-block > *, .debugger-trace-row")).toEqual([]);
        expect(await cutLines(panel, ".debugger-regs-scroll", ".debugger-hexdump-block > span")).toEqual([]);
        const left = await box(panel.locator(".debugger-disasm"));
        const right = await box(panel.locator(".debugger-regs"));
        expect(left.width).toBeLessThan(right.width);
        expect(await sidewaysOverflow(panel)).toEqual([]);
    });

    for (const fileName of ["dmg-acid2.gb", "cgb-acid2.gbc"]) {
        test(`Given a 2400-px window and ${fileName}, when the debugger opens, then Disassembly, CPU Trace and Memory rows are whole`, async ({ page }) => {
            const panel = await openGb(page, 2400, fileName);

            expect(await cutLines(panel, ".debugger-disasm", ".disasm-line, .disasm-current, .debugger-trace-row")).toEqual([]);
            expect(await cutLines(panel, ".debugger-regs-scroll", ".gb-dbg-hex-row")).toEqual([]);
            expect(await sidewaysOverflow(panel)).toEqual([]);
        });
    }

    const TRANSPORT = ["#pause", "#reset", "#save-state", "#load-state", "#stop"];

    test("Given a 1700-px window and a GBA game, when the debugger opens, then the controls under the picture keep one row as wide as the picture, and Pause, Reset, Save, Load and Eject show only their icons, keeping their names and hover tips", async ({ page }) => {
        const panel = await openGba(page, 1700);
        const bar = page.locator(".control-bar");
        const picture = await box(page.locator("#screen-wrap"));
        const barBox = await box(bar);
        expect(Math.abs(barBox.width - picture.width)).toBeLessThanOrEqual(1);

        // One row: every visible control in the bar starts on the same line.
        const tops = await bar.locator("button:visible, input:visible").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().top + el.getBoundingClientRect().height / 2));
        expect(Math.max(...tops) - Math.min(...tops)).toBeLessThanOrEqual(4);

        const names = { "#pause": "Pause or resume emulation", "#reset": "Reset emulation", "#save-state": "Save", "#load-state": "Load", "#stop": "Eject game" };
        for (const id of TRANSPORT) {
            const button = page.locator(id);
            expect(await button.evaluate((el) => getComputedStyle(el).fontSize)).toBe("0px");
            await expect(button).toHaveAccessibleName(names[id as keyof typeof names]);
            await expect(button).toHaveAttribute("data-tip", /\S/);
        }

        // The debugger still starts right beside the picture.
        const dbg = await box(panel);
        expect(Math.abs(dbg.x - (picture.x + picture.width) - 20)).toBeLessThanOrEqual(1);
    });

    test("Given a 1700-px window and a GBA game with the debugger closed, then Pause, Reset, Save, Load and Eject keep their words", async ({ page }) => {
        await page.setViewportSize({ width: 1700, height: 780 });
        await openApp(page);
        await loadFile(page, GBA_ROM);
        await expect(page.locator("#debugger-panel")).toBeHidden();
        for (const id of TRANSPORT) {
            expect(await page.locator(id).evaluate((el) => getComputedStyle(el).fontSize)).not.toBe("0px");
        }
    });

    // Rule 1, "never takes so much that the Registers lines get cut", also where the Registers pane's
    // vertical scroll bar takes room: classic scroll bars (Windows 17 px; macOS with a mouse, and Linux,
    // 15). Headless Chrome draws none that take room, so a transparent 17 px right border, which takes
    // the same room at the pane's inner edge, stands in for one.
    for (const [width, height] of [
        [1280, 800],
        [1512, 860],
    ]) {
        test(`Given a ${width}x${height} window, a GBA game and a classic scroll bar beside Registers, when the debugger opens, then no Registers line is cut`, async ({ page }) => {
            const panel = await openGba(page, width, height);
            await page.addStyleTag({ content: ".debugger-regs-scroll { border-right: 17px solid transparent; }" });

            expect(await cutLines(panel, ".debugger-regs-scroll", ".gba-dbg-reg-cell, .gba-dbg-reg-line")).toEqual([]);
            expect(await panel.locator(".debugger-regs-scroll").evaluate((el) => el.scrollWidth > el.clientWidth + 1)).toBe(false);
        });
    }

    // Guards, not proof of the floor: NES and Game Boy Registers columns at 1280 px are far wider
    // than their floor; only the GBA tests above fail without the scroll bar's 17 px.
    for (const [console_, open] of [
        ["an NES game", (page: Page) => openNes(page, 1280)],
        ["a Game Boy game", (page: Page) => openGb(page, 1280, "dmg-acid2.gb")],
    ] as const) {
        test(`Given a 1280-px window, ${console_} and a classic scroll bar beside Registers, when the debugger opens, then no Registers line is cut, as before`, async ({ page }) => {
            const panel = await open(page);
            await page.addStyleTag({ content: ".debugger-regs-scroll { border-right: 17px solid transparent; }" });

            expect(await cutLines(panel, ".debugger-regs-scroll", ".debugger-regs-block")).toEqual([]);
        });
    }

    test("Given a 1280-px window, when the debugger opens, then it is at least as wide as today, min(600 px, 48 % of the window)", async ({ page }) => {
        const panel = await openGba(page, 1280);
        const dbg = await box(panel);
        expect(dbg.width).toBeGreaterThanOrEqual(Math.min(600, 0.48 * 1280) - 1);
    });
});
