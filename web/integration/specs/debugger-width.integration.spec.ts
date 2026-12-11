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

async function openNes(page: Page, width: number, height = 1000) {
    await page.setViewportSize({ width, height });
    await openApp(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
    const panel = await pressF5(page);
    for (let i = 0; i < 4; i++) {
        // Each step is drawn before the next, and before the panel is measured or typed into: the
        // game host answers a turn later (nr-99pa.9.6), and its drawing replaces the panel.
        const step = await panel.locator("#dbg-step-into").elementHandle();
        await step!.click();
        await expect.poll(() => step!.evaluate((el) => el.isConnected)).toBe(false);
    }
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

// Only the PRG-ROM hexdump's 16 rows scroll sideways when the right column is too narrow for a whole
// row (nr-93jv): at 1280x800 with the debugger at its 600 px floor each row runs about 132 px past it.
test.describe("The NES debugger's PRG-ROM hexdump rows scroll sideways on their own (nr-93jv)", () => {
    const ROWS = ".debugger-hexdump-block";
    /** Everything else in the right column, which never moves sideways. */
    const STILL = [".debugger-regs-block", ".debugger-hexdump-controls", ".debugger-hexdump-title", ".debugger-oam-title", ".debugger-watch-title"];

    // A redraw replaces the rows, so these read them through the panel, which stays: a locator that
    // resolves the rows and then evaluates on them can land on rows a redraw has already removed,
    // and those read 0 sideways (nr-21wx).
    async function rows(panel: Locator) {
        return panel.evaluate((root, selector) => {
            const el = root.querySelector(selector)!;
            return {
                left: el.scrollLeft,
                max: el.scrollWidth - el.clientWidth,
                overflowX: getComputedStyle(el).overflowX,
            };
        }, ROWS);
    }

    async function scrollRowsRight(panel: Locator) {
        await panel.evaluate((root, selector) => {
            const el = root.querySelector(selector)!;
            el.scrollLeft = el.scrollWidth;
        }, ROWS);
        return (await rows(panel)).left;
    }

    async function xs(panel: Locator) {
        const out: number[] = [];
        for (const selector of STILL) out.push((await box(panel.locator(selector).first())).x);
        return out;
    }

    /**
     * The rows a person cannot see: those the rows' box is too short for, or that are not what is
     * drawn at their own place once the column is scrolled to them. A box squeezed to no height
     * still holds 16 rows and still scrolls sideways, so neither of those says they show. It leaves
     * the column scrolled up or down to the last row; the rows' sideways place stays as it was.
     */
    async function hiddenRows(panel: Locator) {
        return panel.evaluate((root, selector) => {
            const el = root.querySelector(selector)!;
            const place = el.scrollLeft;
            const hidden = [...el.children].filter((row) => {
                row.scrollIntoView({ block: "nearest" });
                // Bringing a row into view may move the rows sideways too: put them back.
                el.scrollLeft = place;
                const own = el.getBoundingClientRect();
                const line = row.getBoundingClientRect();
                const inside = line.top >= own.top - 1 && line.bottom <= own.top + el.clientHeight + 1;
                const drawn = document.elementFromPoint(own.left + 4, line.top + line.height / 2);
                return !inside || drawn === null || !row.contains(drawn);
            });
            return hidden.length;
        }, ROWS);
    }

    test("Given a 1280x800 window and an NES game, when the debugger opens, then all 16 rows show, with Sprites (OAM) under them", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        await expect(panel.locator(`${ROWS} > span`)).toHaveCount(16);

        const own = await box(panel.locator(ROWS));
        const oam = await box(panel.locator(".debugger-oam-title"));
        expect(oam.y).toBeGreaterThanOrEqual(own.y + own.height - 0.5);
        expect(await hiddenRows(panel)).toBe(0);
    });

    test("Given a 1280x800 window and an NES game, when the debugger opens, then only the 16 rows scroll sideways, starting at the left", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        await expect(panel.locator(`${ROWS} > span`)).toHaveCount(16);

        const r = await rows(panel);
        expect(r.overflowX).toBe("auto");
        expect(r.max).toBeGreaterThan(0);
        expect(r.left).toBe(0);
        expect(await sidewaysOverflow(panel)).toEqual([`span.${ROWS.slice(1)}`]);
    });

    test("Given a 1280x800 window and an NES game, when the rows are scrolled right, then every row's characters show and nothing else in the right column moves", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        const before = await xs(panel);

        expect(await scrollRowsRight(panel)).toBeGreaterThan(0);

        // Each row's text now ends inside the rows' own box: its characters |....| are in view.
        const cut = await panel.locator(ROWS).evaluate((el) => {
            const edge = el.getBoundingClientRect().right;
            const text = document.createRange();
            return [...el.children].filter((row) => {
                text.selectNodeContents(row);
                // A row is a fraction of a pixel wider than the whole pixels it scrolls by.
                return text.getBoundingClientRect().right > edge + 1;
            }).length;
        });
        expect(cut).toBe(0);
        expect(await hiddenRows(panel)).toBe(0);
        expect(await xs(panel)).toEqual(before);
        expect(await panel.locator(".debugger-regs-scroll").evaluate((el) => el.scrollLeft)).toBe(0);
    });

    test("Given the rows scrolled right, when Step into, Step over, +16, -16, Go, Run to next frame, Run to next scanline, Run to NMI and Run to IRQ redraw them, then they keep their sideways place", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        // Part of the way: the column's width follows the code beside it, so a redraw can leave less
        // to scroll, and the browser then pulls a place at the far end back.
        const place = 60;
        await panel.evaluate((root, args) => { root.querySelector(args.selector)!.scrollLeft = args.left; }, { selector: ROWS, left: place });
        expect((await rows(panel)).left).toBe(place);

        for (const id of ["#dbg-step-into", "#dbg-step-over", "#dbg-hexdump-next", "#dbg-hexdump-prev", "#dbg-hexdump-go", "#dbg-run-next-frame", "#dbg-run-next-scanline", "#dbg-run-to-nmi", "#dbg-run-to-irq"]) {
            await panel.locator(id).click();
            await expect(panel.locator(`${ROWS} > span`)).toHaveCount(16);
            expect((await rows(panel)).left, `after ${id}`).toBe(place);
            expect(await hiddenRows(panel), `after ${id}`).toBe(0);
        }
    });

    test("Given the rows scrolled right, when the × closes the debugger and F5 opens it again, then the rows start at the left", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        expect(await scrollRowsRight(panel)).toBeGreaterThan(0);

        await panel.locator("#dbg-close").click();
        await expect(panel).toBeHidden();
        await pressF5(page);

        expect((await rows(panel)).left).toBe(0);
    });

    test("Given a wrong address, when Go is pressed and the rows are scrolled right, then the red message sits outside the rows and does not move", async ({ page }) => {
        const panel = await openNes(page, 1280, 800);
        await panel.locator("#dbg-hexdump-base").fill("1234");
        await panel.locator("#dbg-hexdump-go").click();
        const message = panel.locator(".debugger-hexdump-error");
        await expect(message).toHaveText("Address must be in 8000-FFFF");
        expect(await message.evaluate((el, sel) => el.closest(sel) === null, ROWS)).toBe(true);

        const x = (await box(message)).x;
        expect(await scrollRowsRight(panel)).toBeGreaterThan(0);
        expect((await box(message)).x).toBe(x);
    });

    test("Given a 2400-px window and an NES game, when the debugger opens, then the whole row fits and the rows have no sideways scroll bar", async ({ page }) => {
        const panel = await openNes(page, 2400);
        expect((await rows(panel)).max).toBeLessThanOrEqual(0);
        expect(await hiddenRows(panel)).toBe(0);
        expect(await sidewaysOverflow(panel)).toEqual([]);
    });
});

// Working out which zoom steps fit measures a hidden replica, never the live picture (nr-mafw): the
// live canvas is written only with the size a click chose, so the debugger beside it never narrows.
test.describe("Zoom availability is measured without resizing the live picture (nr-mafw)", () => {
    test("Given the NES debugger open, when + and - are clicked, then the live canvas's CSS width only ever holds the sizes before and after the click", async ({ page }) => {
        await openNes(page, 1700, 1000);
        await page.evaluate(() => {
            const canvas = document.getElementById("screen") as HTMLCanvasElement;
            const seen: string[] = [];
            (window as unknown as { __widths: string[] }).__widths = seen;
            new MutationObserver((records) => {
                for (const r of records) seen.push(r.oldValue ?? "");
            }).observe(canvas, { attributes: true, attributeFilter: ["style"], attributeOldValue: true });
        });
        const width = () => page.locator("#screen").evaluate((el) => (el as HTMLElement).style.width);

        for (const button of ["#screen-minus", "#screen-plus"]) {
            const before = await width();
            await page.evaluate(() => { (window as unknown as { __widths: string[] }).__widths.length = 0; });
            await page.locator(button).click();
            const after = await width();
            expect(after, `${button} changed the picture`).not.toBe(before);
            const written = await page.evaluate(() => (window as unknown as { __widths: string[] }).__widths);
            const widths = new Set(written.map((style) => /width:\s*([^;]+);/.exec(style)?.[1] ?? ""));
            for (const w of widths) expect([before, after]).toContain(w);
        }
    });
});
