import { test, expect, Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { collectBrowserErrors } from "../helpers/browser-errors.helpers";
import {
    openApp,
    openSettings,
    startFromBundledRom,
    waitForPausedState,
    waitForRunningState,
    loadRomFromFileInput,
    loadGbaRomFromFileInput,
    loadSnesRomFromFileInput
} from "../helpers/lifecycle.helpers";

const RECORD_BUTTON = "#record-open";
const RECORD_PANEL = "#record-panel";
const DEBUGGER_PANEL_SELECTOR = "#debugger-panel";

/** A saved run of `seconds` (at the NES's 60 frames a second) with checkpoints after 5 and 10 seconds. */
function runFile(seconds: number) {
    const payload = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: seconds * 60 }],
        checkpoints: [
            { frame_index: 299, screen_crc: 10, state_bytes: [] },
            { frame_index: 599, screen_crc: 20, state_bytes: [] }
        ]
    };
    return Buffer.from(JSON.stringify(payload), "utf8");
}

/** An NES game opened from a file, running: the game a run can be recorded on. */
async function runGameFromFile(page: Page) {
    await openApp(page);
    await loadRomFromFileInput(page);
    await waitForRunningState(page);
}

/** A Game Boy game opened from a file, running (nr-516e.2). */
async function runGbGameFromFile(page: Page) {
    await openApp(page);
    await page.locator("#rom").setInputFiles({
        name: "dmg-acid2.gb",
        mimeType: "application/octet-stream",
        buffer: readFileSync(path.join(process.cwd(), "roms", "gb", "automated_tests", "acid", "dmg-acid2.gb"))
    });
    await waitForRunningState(page);
}

/** A run recorded on a Game Boy: its last checkpoint's state names the console. */
function gbRunFile(seconds: number) {
    const state = [...Buffer.from(JSON.stringify({ version: 1, bus: { bus_type: "Dmg" } }), "utf8")];
    const payload = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: seconds * 60 }],
        checkpoints: [{ frame_index: seconds * 60 - 1, screen_crc: 0, state_bytes: state }]
    };
    return Buffer.from(JSON.stringify(payload), "utf8");
}

async function chooseRun(page: Page, name: string, buffer: Buffer) {
    await page.locator(`${RECORD_PANEL} input[type="file"]`).setInputFiles({ name, mimeType: "application/json", buffer });
}

test.describe("Phase 3 extended UX", () => {
    test("Given an NES game from a file, when Record is pressed, then the Record a run window opens with the game paused and Start recording focused", async ({ page }) => {
        await runGameFromFile(page);
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
        await page.locator(RECORD_BUTTON).click();

        await expect(page.locator(RECORD_PANEL)).toBeVisible();
        await expect(page.locator("#record-title")).toHaveText("Record a run");
        await expect(page.getByRole("button", { name: "● Start recording" })).toBeFocused();
        await waitForPausedState(page);
        await expect(page.getByRole("button", { name: "Choose a run…" })).toBeVisible();
        await expect(page.getByRole("button", { name: "▶ Replay" })).toHaveCount(0);

        await page.keyboard.press("Escape");
        await expect(page.locator(RECORD_PANEL)).toBeHidden();
        await expect(page.locator(RECORD_BUTTON)).toBeFocused();
        await waitForRunningState(page);
    });

    test("Given a run chosen in the window, then its length, Start at and Keep recording show, and another game's run is warned of", async ({ page }) => {
        await runGameFromFile(page);
        await page.locator(RECORD_BUTTON).click();
        await chooseRun(page, "other.autorun", runFile(12));

        await expect(page.locator(RECORD_PANEL)).toContainText("other.autorun · 0:12");
        await expect(page.locator(`${RECORD_PANEL} select option`)).toHaveText(["The beginning", "Checkpoint 1 · 0:05", "Checkpoint 2 · 0:10"]);
        await expect(page.locator(RECORD_PANEL)).toContainText("Keep recording when the replay ends");
        await expect(page.locator(RECORD_PANEL)).toContainText("⚠ This run was recorded on other.nes. It may not play correctly on");
        await expect(page.getByRole("button", { name: "▶ Replay" })).toBeEnabled();
        await expect(page.getByRole("button", { name: "Choose another…" })).toBeVisible();

        await chooseRun(page, "notes.txt", Buffer.from("hello", "utf8"));
        await expect(page.locator(RECORD_PANEL)).toContainText("Couldn’t read this file. Choose a run saved by NESER.");
        await expect(page.getByRole("button", { name: "▶ Replay" })).toBeDisabled();
    });

    test("Given a recording started from the window, then the top bar shows a red clock and nothing is on the picture, and Stop and save downloads the run", async ({ page }) => {
        await runGameFromFile(page);
        await page.locator(RECORD_BUTTON).click();
        await page.getByRole("button", { name: "● Start recording" }).click();

        await expect(page.locator(RECORD_PANEL)).toBeHidden();
        await expect(page.locator(RECORD_BUTTON)).toHaveAttribute("data-tone", "rec");
        await expect(page.locator(RECORD_BUTTON)).toHaveText(/^Recording \d\d:\d\d$/);
        await expect(page.locator("#rec-overlay")).toBeHidden();

        await page.locator(RECORD_BUTTON).click();
        await expect(page.locator("#record-title")).toHaveText("Recording");
        await expect(page.locator(RECORD_PANEL)).toContainText("Stop and save downloads the run as cpu.autorun.");
        await expect(page.getByRole("button", { name: "■ Stop and save" })).toBeFocused();
        const download = page.waitForEvent("download");
        await page.getByRole("button", { name: "■ Stop and save" }).click();
        expect((await download).suggestedFilename()).toBe("cpu.autorun");

        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
        await expect(page.locator(".neser-toast-container")).toContainText("Run saved: cpu.autorun");
        await waitForRunningState(page);
    });

    test("Given a run replayed from the window, then the top bar shows a green clock of its length, and Stop replay ends it", async ({ page }) => {
        await runGameFromFile(page);
        await page.locator(RECORD_BUTTON).click();
        await chooseRun(page, "cpu.autorun", runFile(30));
        await page.getByRole("button", { name: "▶ Replay" }).click();

        await expect(page.locator(RECORD_BUTTON)).toHaveAttribute("data-tone", "rep");
        await expect(page.locator(RECORD_BUTTON)).toHaveText(/^▶ Replaying \d\d:\d\d \/ 0:30$/);

        await page.locator(RECORD_BUTTON).click();
        await expect(page.locator("#record-title")).toHaveText("Replaying");
        await expect(page.locator(RECORD_PANEL)).toContainText("▶ Replaying cpu.autorun ·");
        await page.getByRole("button", { name: "■ Stop replay" }).click();
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
    });

    test("Given a run the window accepts but the game cannot play, when Replay is pressed, then the game plays on and the note says the file could not be read", async ({ page }) => {
        await runGameFromFile(page);
        await page.locator(RECORD_BUTTON).click();
        // The window reads only the version and length; the core also needs each checkpoint's state.
        const payload = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 600 }], checkpoints: [{ frame_index: 299 }] };
        await chooseRun(page, "cpu.autorun", Buffer.from(JSON.stringify(payload), "utf8"));
        await page.getByRole("button", { name: "▶ Replay" }).click();

        await expect(page.locator(".neser-toast-container")).toContainText("Couldn’t read this file. Choose a run saved by NESER.");
        await expect(page.locator(RECORD_BUTTON)).toHaveText("Record");
        await waitForRunningState(page);
    });

    test("Given a Keep-recording replay still in its recorded part, when the game is ejected, then nothing is saved", async ({ page }) => {
        await runGameFromFile(page);
        let downloads = 0;
        page.on("download", () => (downloads += 1));
        await page.locator(RECORD_BUTTON).click();
        await chooseRun(page, "cpu.autorun", runFile(30));
        await page.getByText("Keep recording when the replay ends").click();
        await page.getByRole("button", { name: "▶ Replay" }).click();
        await expect(page.locator(RECORD_BUTTON)).toHaveAttribute("data-tone", "rep");

        await page.locator("#stop").click();
        await expect(page.locator("#stop")).toBeDisabled();
        await expect(page.locator(".neser-toast-container")).not.toContainText("Run saved");
        expect(downloads).toBe(0);
    });

    test("Given a bundled test game, then Record is greyed in place and its tip says why", async ({ page }) => {
        await startFromBundledRom(page);
        const record = page.locator(RECORD_BUTTON);
        await expect(record).toHaveAttribute("aria-disabled", "true");
        await expect(record).toHaveAttribute("data-tip", "Recording works for games opened from a file.");
        // Playwright will not press an aria-disabled button, so the press is sent as the page would get it.
        await record.dispatchEvent("click");
        await expect(page.locator(RECORD_PANEL)).toBeHidden();
        await record.focus();
        await expect(record).toBeFocused();
    });

    test("Given a Game Boy game from a file, when a run is recorded and saved, then it downloads under the game's name and replays from the window", async ({ page }) => {
        test.slow(); // loads, records a second, saves and replays: the longest journey here
        await runGbGameFromFile(page);
        const record = page.locator(RECORD_BUTTON);
        await expect(record).not.toHaveAttribute("aria-disabled", "true");
        await record.click();
        await page.getByRole("button", { name: "● Start recording" }).click();
        await expect(record).toHaveAttribute("data-tone", "rec");
        await expect(record).toHaveText(/^Recording 00:0[1-9]$/, { timeout: 10_000 });

        await record.click();
        await expect(page.locator(RECORD_PANEL)).toContainText("Stop and save downloads the run as dmg-acid2.autorun.");
        const download = page.waitForEvent("download");
        await page.getByRole("button", { name: "■ Stop and save" }).click();
        const saved = await download;
        expect(saved.suggestedFilename()).toBe("dmg-acid2.autorun");
        const bytes = readFileSync(await saved.path());
        // Saved in the desktop's binary form, so it also plays there (nr-ybmc).
        expect(bytes.subarray(0, 6).toString("latin1")).toBe("NESRA3");

        await record.click();
        await chooseRun(page, "dmg-acid2.autorun", bytes);
        await expect(page.locator(`${RECORD_PANEL} [data-tone]`)).toHaveCount(0);
        await page.getByRole("button", { name: "▶ Replay" }).click();
        await expect(record).toHaveAttribute("data-tone", "rep");
        await expect(record).toHaveText(/^▶ Replaying \d\d:\d\d \/ 0:0\d$/);
    });

    test("Given an NES game, when a Game Boy run is chosen, then it is refused in red and Replay stays greyed", async ({ page }) => {
        await runGameFromFile(page);
        await page.locator(RECORD_BUTTON).click();
        await chooseRun(page, "Tetris.autorun", gbRunFile(10));
        await expect(page.locator(RECORD_PANEL)).toContainText("This run was recorded on a Game Boy game, so it can’t be replayed on an NES game.");
        await expect(page.getByRole("button", { name: "▶ Replay" })).toBeDisabled();
        await expect(page.locator(RECORD_PANEL)).not.toContainText("Keep recording");
    });

    test("Given a Game Boy Advance game from a file, when a run is recorded and saved, then it replays on that game and is refused by an NES game", async ({ page }) => {
        test.slow(); // loads, records, saves, replays, then loads an NES game: the longest journey here
        await openApp(page);
        await loadGbaRomFromFileInput(page);
        await waitForRunningState(page);
        const record = page.locator(RECORD_BUTTON);
        await expect(record).not.toHaveAttribute("aria-disabled", "true");

        await record.click();
        await page.getByRole("button", { name: "● Start recording" }).click();
        await expect(record).toHaveAttribute("data-tone", "rec");
        // A loaded machine runs the GBA slowly, so the clock is not waited on (nr-gghl.2).
        await expect(record).toHaveText(/^Recording \d\d:\d\d$/);
        await record.click();
        await expect(page.locator(RECORD_PANEL)).toContainText("Stop and save downloads the run as suite.autorun.");
        const download = page.waitForEvent("download");
        await page.getByRole("button", { name: "■ Stop and save" }).click();
        const saved = await download;
        expect(saved.suggestedFilename()).toBe("suite.autorun");
        const run = readFileSync(await saved.path());
        await expect(record).toHaveText("Record");

        await record.click();
        await chooseRun(page, "suite.autorun", run);
        await expect(page.locator(RECORD_PANEL)).toContainText(/suite\.autorun · 0:0\d/);
        await expect(page.locator(`${RECORD_PANEL} [data-tone]`)).toHaveCount(0);
        await page.getByRole("button", { name: "▶ Replay" }).click();
        // The run is as long as the page took to save it, so it is played to its end rather than watched.
        await expect(page.locator(".neser-toast-container")).toContainText("Replay finished.", { timeout: 30_000 });
        await expect(record).toHaveText("Record");

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await record.click();
        await chooseRun(page, "suite.autorun", run);
        await expect(page.locator(`${RECORD_PANEL} [data-tone="err"]`)).toHaveText(
            "This run was recorded on a Game Boy Advance game, so it can’t be replayed on an NES game."
        );
        await expect(page.getByRole("button", { name: "▶ Replay" })).toBeDisabled();
        await expect(page.locator(`${RECORD_PANEL} select`)).toHaveCount(0);
    });

    test("Given a Super Nintendo game from a file, when a run is recorded and saved, then it replays on that game and is refused by an NES game", async ({ page }) => {
        test.slow(); // loads, records, saves, replays, then loads an NES game
        await openApp(page);
        await loadSnesRomFromFileInput(page);
        await waitForRunningState(page);
        const record = page.locator(RECORD_BUTTON);
        await expect(record).not.toHaveAttribute("aria-disabled", "true");

        await record.click();
        await page.getByRole("button", { name: "● Start recording" }).click();
        await expect(record).toHaveAttribute("data-tone", "rec");
        await expect(record).toHaveText(/^Recording \d\d:\d\d$/);
        await record.click();
        await expect(page.locator(RECORD_PANEL)).toContainText("Stop and save downloads the run as game.autorun.");
        const download = page.waitForEvent("download");
        await page.getByRole("button", { name: "■ Stop and save" }).click();
        const saved = await download;
        expect(saved.suggestedFilename()).toBe("game.autorun");
        const run = readFileSync(await saved.path());
        await expect(record).toHaveText("Record");

        await record.click();
        await chooseRun(page, "game.autorun", run);
        await expect(page.locator(RECORD_PANEL)).toContainText(/game\.autorun · 0:0\d/);
        await expect(page.locator(`${RECORD_PANEL} [data-tone]`)).toHaveCount(0);
        await page.getByRole("button", { name: "▶ Replay" }).click();
        // The run is as long as the page took to save it, so it is played to its end rather than watched.
        await expect(page.locator(".neser-toast-container")).toContainText("Replay finished.", { timeout: 30_000 });
        await expect(record).toHaveText("Record");

        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await record.click();
        await chooseRun(page, "game.autorun", run);
        await expect(page.locator(`${RECORD_PANEL} [data-tone="err"]`)).toHaveText(
            "This run was recorded on a Super Nintendo game, so it can’t be replayed on an NES game."
        );
        await expect(page.getByRole("button", { name: "▶ Replay" })).toBeDisabled();
        await expect(page.locator(`${RECORD_PANEL} select`)).toHaveCount(0);
    });

    test("Given the settings, then no autorun control is left there", async ({ page }) => {
        await openApp(page);
        await openSettings(page, "Developer");
        await expect(page.locator("#settings-panel")).not.toContainText(/autorun/i);
    });

    test("Given a game is running, when H is pressed, then the keys and controls panel opens with the game paused, and H closes it", async ({ page }) => {
        await startFromBundledRom(page);
        const panel = page.locator("#help-panel");
        await expect(panel).toBeHidden();

        await page.locator("#screen").focus();
        await page.keyboard.press("h");
        await expect(panel).toBeVisible();
        await expect(panel.locator("#help-title")).toHaveText("Keys and controls");
        await waitForPausedState(page);
        const debuggerRow = panel.locator(".help-shortcut").filter({ hasText: "Debugger" });
        await expect(debuggerRow.locator("kbd")).toHaveText(["F5"]);
        await expect(debuggerRow).toContainText("Debugger: open, pause, continue");
        await expect(panel.locator("#help-chips button")).toHaveText(["NES · Player 1", "Player 2", "GB", "GBA", "SNES", "N64"]);
        await expect(panel.locator("#help-chips button").first()).toHaveAttribute("aria-pressed", "true");
        await expect(panel.locator("#help-gamepad-note")).toHaveText("Plug in a gamepad and press any button to use it instead.");
        await expect(panel.locator('#help-pad [data-button="B"] kbd')).toHaveText(["R"]);
        await expect(panel.locator('#help-pad [data-button="A"] kbd')).toHaveText(["T"]);
        await panel.locator("#help-chips button", { hasText: "Player 2" }).click();
        await expect(panel.locator('#help-pad [data-button="B"] kbd')).toHaveText(["O"]);
        await expect(panel.locator('#help-pad [data-button="A"] kbd')).toHaveText(["P"]);

        await page.keyboard.press("h");
        await expect(panel).toBeHidden();
        await waitForRunningState(page);
    });

    test("Given no game, when ? is pressed in the top bar, then the panel shows any system's controller, and Esc closes it", async ({ page }) => {
        await openApp(page);
        await page.locator("#help-open").click();
        const panel = page.locator("#help-panel");
        await expect(panel).toBeVisible();
        await panel.locator("#help-chips button", { hasText: /^GBA$/ }).click();
        await expect(panel.locator("#help-chips button")).toHaveText(["GBA · Player 1", "NES", "GB", "SNES", "N64"]);
        await expect(panel.locator('#help-pad [data-button="L"] kbd')).toHaveText(["Q"]);
        await expect(panel.locator('#help-pad [data-button="R"] kbd')).toHaveText(["E"]);
        await expect(panel.locator('#help-pad [data-button="X"]')).toHaveCount(0);

        // The Super Nintendo's second player has keys too.
        await panel.locator("#help-chips button", { hasText: /^SNES$/ }).click();
        await panel.locator("#help-chips button", { hasText: "Player 2" }).click();
        await expect(panel.locator('#help-pad [data-button="B"] kbd')).toHaveText(["P"]);

        // The Nintendo 64 is the last of the others; its chip shows its one player and its drawing (nr-yjxh.3).
        await panel.locator("#help-chips button", { hasText: /^N64$/ }).click();
        await expect(panel.locator("#help-chips button")).toHaveText(["N64 · Player 1", "NES", "GB", "GBA", "SNES"]);
        await expect(panel.locator("#help-pad")).toHaveAttribute("data-layout", "n64");
        await expect(panel.locator('#help-pad [data-button="Analog stick"] kbd')).toHaveText(["W", "A", "S", "D"]);
        await expect(panel.locator('#help-pad [data-button="Z"] kbd')).toHaveText(["Q"]);
        await expect(panel.locator("#help-stick-note")).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(panel).toBeHidden();
    });

    test("Given an NES game running, when F5 is pressed, then the panel opens stopped, and F5 then continues and pauses with the panel left open", async ({ page }) => {
        const { consoleErrors, pageErrors } = collectBrowserErrors(page);

        await startFromBundledRom(page);

        const debuggerPanel = page.locator(DEBUGGER_PANEL_SELECTOR);

        await expect(debuggerPanel).toBeHidden();

        await page.keyboard.press("F5");

        await expect(debuggerPanel).toBeVisible();
        await expect(debuggerPanel.locator("#dbg-continue")).toHaveText("Continue (F5)");

        await page.keyboard.press("F5");

        await expect(debuggerPanel).toBeVisible();
        await expect(debuggerPanel.locator("#dbg-continue")).toHaveText("Pause (F5)");
        await expect(debuggerPanel.locator("#dbg-step-over")).toBeDisabled();
        await expect(debuggerPanel.locator(".dbg-run-line")).toHaveText("Running. Pause (F5) stops it where it is.");
        await expect(debuggerPanel.locator(".debugger-body")).toHaveCSS("opacity", "0.5");
        await waitForRunningState(page);

        await page.keyboard.press("F5");
        await expect(debuggerPanel).toBeVisible();
        await expect(debuggerPanel.locator("#dbg-continue")).toHaveText("Continue (F5)");
        await expect(debuggerPanel.locator(".dbg-run-line")).toHaveCount(0);
        await expect(debuggerPanel.locator(".debugger-body")).toHaveCSS("opacity", "1");

        // The button pauses and continues too, and keeps focus as the NES panel is drawn again.
        const button = debuggerPanel.locator("#dbg-continue");
        await button.focus();
        await button.press("Enter");
        await expect(button).toHaveText("Pause (F5)");
        await expect(button).toBeFocused();
        await button.press("Enter");
        await expect(button).toHaveText("Continue (F5)");
        await expect(button).toBeFocused();

        expect(consoleErrors).toHaveLength(0);
        expect(pageErrors).toHaveLength(0);
    });

    test("Given an NES game running under the open panel, when Run to next frame is pressed, then it stops there and the CPU Trace goes on recording", async ({ page }) => {
        await startFromBundledRom(page);
        await page.keyboard.press("F5");
        const debuggerPanel = page.locator(DEBUGGER_PANEL_SELECTOR);
        await debuggerPanel.locator("#dbg-continue").click();
        await expect(debuggerPanel.locator("#dbg-continue")).toHaveText("Pause (F5)");

        await debuggerPanel.locator("#dbg-run-next-frame").click();
        await expect(debuggerPanel.locator("#dbg-continue")).toHaveText("Continue (F5)");
        const traced = debuggerPanel.locator(".debugger-trace-row");
        await expect(traced.first()).toBeVisible();
        await debuggerPanel.locator("#dbg-step-into").click();
        await expect(traced.first()).toBeVisible();
    });

    for (const { width, gamepad } of [
        { width: 390, gamepad: false },
        { width: 320, gamepad: false },
        { width: 780, gamepad: false },
        { width: 1280, gamepad: true },
        { width: 390, gamepad: true },
        { width: 320, gamepad: true },
    ]) {
        test(`Given a ${width}px window${gamepad ? " and a gamepad" : ""}, when the keys and controls panel shows each pad, then no two buttons overlap and the pad fits the panel`, async ({ page }) => {
            if (gamepad) {
                await page.addInitScript(() => {
                    const pad = { id: "Test pad", index: 0, connected: true, mapping: "standard", buttons: [], axes: [], timestamp: 0 };
                    Object.defineProperty(navigator, "getGamepads", { value: () => [pad, null, null, null] });
                });
            }
            await page.setViewportSize({ width, height: 844 });
            await openApp(page);
            await page.evaluate(() => (document.getElementById("help-open") as HTMLButtonElement).click());
            const panel = page.locator("#help-panel");
            await expect(panel).toBeVisible();
            if (gamepad) await expect(panel.locator("#help-pad .pad-gamepad")).toHaveText("Gamepad");
            for (const system of ["NES", "GBA", "SNES"]) {
                await panel.locator("#help-chips button", { hasText: new RegExp(`^${system}( · Player 1)?$`) }).click();
                // The pad is drawn once start-up has installed the key table; measure it only then.
                await expect(panel.locator("#help-pad .pad-button").first()).toBeVisible();
                const boxes = await panel.locator("#help-pad .pad-button, #help-pad .pad-gamepad").evaluateAll((els) =>
                    els.map((el) => {
                        const r = el.getBoundingClientRect();
                        return { name: (el as HTMLElement).dataset.button ?? "Gamepad", l: r.left, r: r.right, t: r.top, b: r.bottom };
                    })
                );
                const overlaps = boxes.flatMap((a, i) =>
                    boxes.slice(i + 1).filter((b) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b).map((b) => `${a.name}×${b.name}`)
                );
                expect(overlaps, system).toEqual([]);
                // A keyboard player's keys move to the list whenever the pad is shrunk, at any width (a
                // 780px window's two-column panel shrinks it too); a gamepad player never has one.
                const shrunk = await panel.locator("#help-pad").evaluate((el) => Number((el as HTMLElement).style.zoom) < 1);
                await expect(panel.locator("#help-pad-keys"), system).toBeVisible({ visible: shrunk && !gamepad });
                // Nothing in the panel runs past it, so it never scrolls sideways.
                const fits = await panel.evaluate((el) => el.scrollWidth <= el.clientWidth);
                expect(fits, system).toBe(true);
            }
        });
    }

    test("Given a 320px window, when the keys and controls panel opens, then the shrunk pad carries no keys and a list beneath it does, at full size", async ({ page }) => {
        await page.setViewportSize({ width: 320, height: 844 });
        await openApp(page);
        await page.evaluate(() => (document.getElementById("help-open") as HTMLButtonElement).click());
        const panel = page.locator("#help-panel");
        const list = panel.locator("#help-pad-keys");
        await expect(panel).toBeVisible();
        await panel.locator("#help-chips button", { hasText: /^NES( · Player 1)?$/ }).click();
        await expect(list).toBeVisible();
        await expect(panel.locator("#help-pad .pad-keys kbd").first()).toBeHidden();
        await expect(list.locator(".pad-key-label")).toHaveText(["D-Pad", "B", "A", "Select", "Start"]);
        await expect(list.locator(".pad-key-row").first().locator("kbd")).toHaveText(["W", "A", "S", "D"]);
        const height = (selector: string) => panel.locator(selector).first().evaluate((el) => el.getBoundingClientRect().height);
        expect(await height("#help-pad-keys kbd")).toBe(await height(".help-shortcut kbd"));
        const order = await panel.evaluate(() => {
            const bottom = (id: string) => document.getElementById(id)!.getBoundingClientRect();
            return bottom("help-pad").bottom <= bottom("help-pad-keys").top && bottom("help-pad-keys").bottom <= bottom("help-gamepad-note").top;
        });
        expect(order).toBe(true);
        expect(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);

        await panel.locator("#help-chips button", { hasText: /^SNES$/ }).click();
        await expect(list.locator(".pad-key-label")).toHaveText(["D-Pad", "B", "A", "X", "Y", "L", "R", "Select", "Start"]);

        // Widening the window past the pad's full size moves the keys back onto it, and back again.
        await page.setViewportSize({ width: 1280, height: 844 });
        await expect(list).toBeHidden();
        await expect(panel.locator('#help-pad [data-button="A"] kbd')).toBeVisible();
        await page.setViewportSize({ width: 320, height: 844 });
        await expect(list).toBeVisible();
        await expect(panel.locator('#help-pad [data-button="A"] kbd')).toBeHidden();
    });

    test("Given a 390px window and a gamepad, when the keys and controls panel opens, then there is no list and the Gamepad cap is full size", async ({ page }) => {
        await page.addInitScript(() => {
            const pad = { id: "Test pad", index: 0, connected: true, mapping: "standard", buttons: [], axes: [], timestamp: 0 };
            Object.defineProperty(navigator, "getGamepads", { value: () => [pad, null, null, null] });
        });
        await page.setViewportSize({ width: 390, height: 844 });
        await openApp(page);
        await page.evaluate(() => (document.getElementById("help-open") as HTMLButtonElement).click());
        const panel = page.locator("#help-panel");
        await expect(panel.locator("#help-pad .pad-gamepad")).toHaveText("Gamepad");
        await expect(panel.locator("#help-pad-keys")).toBeHidden();
        await expect(panel.locator("#help-gamepad-note")).toBeHidden();
        const height = (selector: string) => panel.locator(selector).first().evaluate((el) => el.getBoundingClientRect().height);
        expect(await height("#help-pad .pad-gamepad kbd")).toBeCloseTo(await height(".help-shortcut kbd"), 0);
    });
});
