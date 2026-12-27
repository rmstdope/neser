import { readFileSync } from "node:fs";
import path from "node:path";
import { test, expect, type Page } from "@playwright/test";
import { loadRomFromFileInput, startFromBundledRom, waitForIdleState, waitForPausedState, waitForRunningState } from "../helpers/lifecycle.helpers";
import { makeDspSnesRomBytes, makeMinimalSnesRomBytes } from "../helpers/snes_rom.helpers";
import { recordToasts, toastsShown } from "../helpers/toast.helpers";

const ESSENTIAL_CONTROL_SELECTORS = ["#library", "#library-choose", "#library-open", "#settings-open"];

/** Serves a library list of exactly `roms`, each with its bytes. */
async function serveBundledList(page: Page, roms: Record<string, Buffer>) {
    await page.route("**/roms/roms.json", (route) => route.fulfill({ json: { roms: Object.keys(roms) } }));
    for (const [name, body] of Object.entries(roms)) {
        await page.route(`**/roms/${name}`, (route) => route.fulfill({ body }));
    }
}

const notAGame = { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("not a game") };

test.describe("web app shell", () => {
    test("renders essential controls", async ({ page }) => {
        await page.goto("/");

        for (const selector of ESSENTIAL_CONTROL_SELECTORS) {
            await expect(page.locator(selector)).toBeVisible();
        }
        // Before a game runs the library shows, not the picture and its control bar.
        await expect(page.locator("#emulation-controls")).toBeHidden();
    });

    test("starts a picked game at once, names it in the top bar, and Eject returns to the library with it ready to start again", async ({ page }) => {
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await expect(page.locator("#library")).toBeHidden();
        await expect(page.locator("#pause")).toBeVisible();
        await expect(page.locator("#game-title")).toBeVisible();
        await expect(page.locator("#game-system")).not.toBeEmpty();

        await page.locator("#stop").click();
        await waitForIdleState(page);
        await expect(page.locator("#library")).toBeVisible();
        await expect(page.locator("#game-title")).toBeHidden();
        await expect(page.locator("#library-again-name")).toHaveText("cpu");
        await page.locator("#start").click();
        await waitForRunningState(page);
    });

    test("opens the library over a running game, which waits paused, and goes back with Back to the game or Esc", async ({ page }) => {
        await startFromBundledRom(page);

        await page.locator("#library-open").click();
        await expect(page.locator("#library")).toBeVisible();
        await waitForPausedState(page);
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);

        await page.locator("#library-open").click();
        await expect(page.locator("#library")).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
    });

    test("searches the bundled list and filters it by system", async ({ page }) => {
        await page.route("**/roms/roms.json", (route) =>
            route.fulfill({ json: { roms: ["nes/one.nes", "nes/two.nes", "gb/three.gb", "gbc/four.gbc"] } })
        );
        await page.goto("/");
        const items = page.locator(".library-item .library-item-name");
        await expect(items).toHaveText(["three", "four", "one", "two"]);
        await expect(page.locator("#library-count")).toHaveText("4");

        await page.locator("#library-search").fill("TW");
        await expect(items).toHaveText(["two"]);
        await page.locator("#library-search").fill("");
        await page.locator('#library-systems [data-system="gb"]').click();
        await expect(items).toHaveText(["three", "four"]);
        await page.locator("#library-search").fill("zzz");
        await expect(page.locator(".library-empty")).toHaveText("No GB test ROMs match “zzz”.");
        await page.locator('#library-systems [data-system="all"]').click();
        await expect(page.locator(".library-empty")).toHaveText("No test ROMs match “zzz”.");
    });

    test("loads a game file dropped anywhere on the page", async ({ page }) => {
        await page.goto("/");
        const bytes = [...readFileSync(path.join(process.cwd(), "roms", "nes", "automated_tests", "blargg_nes_cpu_test5", "cpu.nes"))];
        const dataTransfer = await page.evaluateHandle((data) => {
            const transfer = new DataTransfer();
            transfer.items.add(new File([new Uint8Array(data)], "dropped.nes"));
            return transfer;
        }, bytes);
        await page.dispatchEvent("body", "dragover", { dataTransfer });
        await expect(page.locator("#library-drop")).toHaveClass(/library-hero-drag/);
        await page.dispatchEvent("body", "drop", { dataTransfer });
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("dropped");
    });

    test("shows a refused file's message as one line in the theme's error colour, and no REC badge while idle", async ({ page }) => {
        await page.goto("/");
        await expect(page.locator("#rec-overlay")).toBeHidden();

        await page.locator("#rom").setInputFiles(notAGame);

        const alert = page.locator("#library-error");
        await expect(alert).toBeVisible();
        await expect(alert.locator("#library-error-title")).toHaveText("Couldn’t open “notes.txt”");
        await expect(alert.locator("#library-error-choose")).toHaveText("Choose another…");
        const status = page.locator("#status");
        await expect(status).toHaveText(".txt isn’t a game file NESER knows. Try a .nes, .gb, .gbc, .cgb, .gba, .sfc, .smc, .z64, .n64 or .v64 file.");
        await expect(status).toBeVisible();
        const box = (await status.boundingBox())!;
        // One message: the sentence now lists ten extensions, so on the test viewport it may wrap
        // to a second line, never a third and never a stacked second message.
        expect(box.height).toBeLessThan(60);
        expect(box.width).toBeGreaterThan(box.height * 3);
        await expect(status).toHaveCSS("color", "rgb(242, 113, 138)");
        // Readable: the error colours the words, never a box behind them.
        await expect(status).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    });

    test("Given no game yet, when a file is refused, then no Last game card names it", async ({ page }) => {
        await page.goto("/");

        await page.locator("#rom").setInputFiles(notAGame);

        await expect(page.locator("#library-error-title")).toHaveText("Couldn’t open “notes.txt”");
        await expect(page.locator("#library-again")).toBeHidden();
    });

    test("Given an ejected game, when a file is refused, then Last game still names it and starts it", async ({ page }) => {
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#stop").click();
        await waitForIdleState(page);

        await page.locator("#rom").setInputFiles(notAGame);

        await expect(page.locator("#library-error-title")).toHaveText("Couldn’t open “notes.txt”");
        await expect(page.locator("#library-again-name")).toHaveText("cpu");
        await page.locator("#start").click();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given an ejected game, when a file that fails to load is picked, then Last game still names the game that loaded", async ({ page }) => {
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#stop").click();
        await waitForIdleState(page);

        await page.locator("#rom").setInputFiles({ name: "junk.sfc", mimeType: "application/octet-stream", buffer: Buffer.alloc(100) });

        await expect(page.locator("#library-error-title")).toHaveText("junk can't start.");
        await expect(page.locator("#library-again-name")).toHaveText("cpu");
        await page.locator("#start").click();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given no game yet, when a file that fails to load is picked, then no Last game card names it", async ({ page }) => {
        await page.goto("/");

        await page.locator("#rom").setInputFiles({ name: "junk.sfc", mimeType: "application/octet-stream", buffer: Buffer.alloc(100) });

        await expect(page.locator("#library-error-title")).toHaveText("junk can't start.");
        await expect(page.locator("#library-again")).toBeHidden();
    });

    test("Given a running game, when a file that is no game is dropped, then a message says so and the game runs on (nr-6az1)", async ({ page }) => {
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);

        const dataTransfer = await page.evaluateHandle(() => {
            const transfer = new DataTransfer();
            transfer.items.add(new File(["not a game"], "notes.txt", { type: "text/plain" }));
            return transfer;
        });
        await page.dispatchEvent("body", "drop", { dataTransfer });

        await expect(page.locator(".neser-toast").filter({ hasText: ".txt isn’t a game file NESER knows." })).toBeVisible();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
        await page.locator("#stop").click();
        await expect(page.locator("#library-again-name")).toHaveText("cpu");
    });

    test("Given the library over a running game, when a file that is no game is chosen, then the card says so and Back returns to the game (nr-6az1)", async ({ page }) => {
        await startFromBundledRom(page);
        await page.locator("#library-open").click();

        await page.locator("#rom").setInputFiles(notAGame);

        await expect(page.locator("#library-error-title")).toHaveText("Couldn’t open “notes.txt”");
        // So that choosing the same file again is a change, and says so again.
        await expect(page.locator("#rom")).toHaveValue("");
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("accepts every supported ROM file in the file picker once start-up installs the wasm table", async ({ page }) => {
        await page.goto("/");

        await expect(page.locator("#rom")).toHaveAttribute(
            "accept",
            ".nes,.gb,.gbc,.cgb,.gba,.sfc,.smc,.z64,.n64,.v64,application/octet-stream"
        );
    });
});

test.describe("a ROM chosen before the wasm module has loaded", () => {
    test("starts once the module arrives instead of being rejected as unsupported", async ({ page }) => {
        let releaseWasm: () => void = () => {};
        const wasmHeld = new Promise<void>((resolve) => {
            releaseWasm = resolve;
        });
        await page.route("**/*.wasm", async (route) => {
            await wasmHeld;
            await route.continue();
        });
        await page.goto("/");
        await expect(page.locator("#library-choose")).toBeVisible();

        await loadRomFromFileInput(page);
        releaseWasm();

        await waitForRunningState(page);
        await expect(page.locator("#library-error")).toBeHidden();
    });
});

test.describe("the library over a running game", () => {
    const servedList = async (page: import("@playwright/test").Page, roms: string[]) =>
        page.route("**/roms/roms.json", (route) => route.fulfill({ json: { roms } }));

    test("Given a pick that fails to load, then the game under the library can still be returned to with Back or Esc", async ({ page }) => {
        await servedList(page, ["test/cpu.nes", "test/missing.nes"]);
        await page.route("**/roms/test/missing.nes", (route) => route.fulfill({ status: 404, body: "" }));
        await page.route("**/roms/test/cpu.nes", (route) =>
            route.fulfill({ body: readFileSync(path.join(process.cwd(), "roms", "nes", "automated_tests", "blargg_nes_cpu_test5", "cpu.nes")) })
        );
        await page.goto("/");
        await page.locator('.library-item[data-path="test/cpu.nes"]').click();
        await waitForRunningState(page);

        await page.locator("#library-open").click();
        await page.locator('.library-item[data-path="test/missing.nes"]').click();
        await expect(page.locator("#status")).toHaveText("Failed to load bundled ROM");
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);

        await page.locator("#library-open").click();
        await page.locator('.library-item[data-path="test/missing.nes"]').click();
        await expect(page.locator("#status")).toHaveText("Failed to load bundled ROM");
        await page.keyboard.press("Escape");
        await expect(page.locator("#library")).toBeHidden();
    });

    test("Given a running game under the library, when a file that fails to load is picked, then the game is still running and the error is shown (nr-h9m3)", async ({ page }) => {
        await startFromBundledRom(page);
        await page.locator("#library-open").click();

        await page.locator("#rom").setInputFiles({ name: "junk.sfc", mimeType: "application/octet-stream", buffer: Buffer.alloc(100) });

        await expect(page.locator("#library-error-title")).toHaveText("junk can't start.");
        await expect(page.locator("#status")).toHaveText("The file is 100 bytes; a Super Nintendo game is at least 32 KB.");
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given the start screen, when a broken NES file is chosen, then only the card says it can't start (nr-mztz)", async ({ page }) => {
        await recordToasts(page);
        await page.goto("/");

        await page.locator("#rom").setInputFiles({ name: "Broken Game.nes", mimeType: "application/octet-stream", buffer: Buffer.alloc(100) });

        await expect(page.locator("#library-error-title")).toHaveText("Broken Game can't start.");
        await expect(page.locator("#status")).toHaveText("No NES game header was found; the file may be damaged or not an NES game.");
        expect((await toastsShown(page)).filter((text) => text.includes("Cartridge load failed"))).toEqual([]);
    });

    for (const [name, reason] of [
        ["Broken Game.sfc", "The file is 100 bytes; a Super Nintendo game is at least 32 KB."],
        ["Broken Game.gb", "The file is 100 bytes; a Game Boy game is at least 32 KB."],
        ["Broken Game.gbc", "The file is 100 bytes; a Game Boy Color game is at least 32 KB."],
        ["Broken Game.gba", "The file is 100 bytes; a Game Boy Advance game is at least 192 bytes."],
    ] as const) {
        test(`Given the start screen, when ${name} is chosen and refused, then only the card says it can't start (nr-55w3)`, async ({ page }) => {
            await recordToasts(page);
            await page.goto("/");

            await page.locator("#rom").setInputFiles({ name, mimeType: "application/octet-stream", buffer: Buffer.alloc(100) });

            await expect(page.locator("#library-error-title")).toHaveText("Broken Game can't start.");
            await expect(page.locator("#status")).toHaveText(reason);
            expect((await toastsShown(page)).filter((text) => text.includes("Cartridge load failed"))).toEqual([]);
        });
    }

    for (const [name, reason] of [
        ["Broken Game.nes", "No NES game header was found; the file may be damaged or not an NES game."],
        ["Broken Game.sfc", "The file is 100 bytes; a Super Nintendo game is at least 32 KB."],
    ] as const) {
        test(`Given a running game, when ${name} is dropped and refused, then a two-line message says so and the game runs on (nr-tszf, nr-55w3)`, async ({ page }) => {
            await recordToasts(page);
            await startFromBundledRom(page);

            const dataTransfer = await page.evaluateHandle((fileName) => {
                const transfer = new DataTransfer();
                transfer.items.add(new File([new Uint8Array(100)], fileName));
                return transfer;
            }, name);
            await page.dispatchEvent("body", "drop", { dataTransfer });

            const toast = page.locator(".neser-toast").filter({ hasText: "can't start." });
            await expect(toast.locator("b")).toHaveText("Broken Game can't start.");
            await expect(toast.locator("b")).toHaveCSS("display", "block");
            await expect(toast).toHaveText(`Broken Game can't start.${reason}`);
            await waitForRunningState(page);
            await expect(page.locator("#game-name")).toHaveText("cpu");
            expect((await toastsShown(page)).filter((text) => text.includes("Cartridge load failed"))).toEqual([]);
        });
    }

    test("Given a game the player paused, when the library opens and Back is pressed, then it is still paused", async ({ page }) => {
        await startFromBundledRom(page);
        await page.locator("#pause").click();
        await waitForPausedState(page);
        await page.locator("#library-open").click();
        await page.locator("#library-back").click();
        await waitForPausedState(page);
    });

    test("Given a game running under the library, when another is picked, then it replaces the first", async ({ page }) => {
        await servedList(page, ["test/cpu.nes", "test/other.nes"]);
        const bytes = readFileSync(path.join(process.cwd(), "roms", "nes", "automated_tests", "blargg_nes_cpu_test5", "cpu.nes"));
        await page.route("**/roms/test/*.nes", (route) => route.fulfill({ body: bytes }));
        await page.goto("/");
        await page.locator('.library-item[data-path="test/cpu.nes"]').click();
        await waitForRunningState(page);
        await page.locator("#library-open").click();
        await page.locator('.library-item[data-path="test/other.nes"]').click();
        await waitForRunningState(page);
        await expect(page.locator("#library")).toBeHidden();
        await expect(page.locator("#library-back")).toBeHidden();
        await expect(page.locator("#game-name")).toHaveText("other");
    });
});

test.describe("the library's keys and its news", () => {
    test("Given the library after Eject, then the game's shortcuts wait, O chooses a file and / goes to the search", async ({ page }) => {
        await startFromBundledRom(page);
        await page.locator("#stop").click();
        await waitForIdleState(page);
        await expect(page.locator("#library")).toBeVisible();

        const filterBefore = await page.locator("#filter-toggle").textContent();
        await page.keyboard.press("F4");
        await page.keyboard.press("Control+KeyF");
        await expect(page.locator("#filter-toggle")).toHaveText(filterBefore!);
        expect(await page.evaluate(() => document.fullscreenElement)).toBeNull();

        await page.keyboard.press("Slash");
        await expect(page.locator("#library-search")).toBeFocused();
        await page.locator("#library-search").blur();
        const chooser = page.waitForEvent("filechooser");
        await page.keyboard.press("KeyO");
        await chooser;
    });

    test("Given reduced motion, then the news is still words, in its own row above the heading", async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await page.setViewportSize({ width: 390, height: 844 });
        await page.goto("/");
        const news = (await page.locator("#library-news").boundingBox())!;
        const heading = (await page.locator("#library-title").boundingBox())!;
        expect(news.y + news.height).toBeLessThanOrEqual(heading.y);
        await expect(page.locator("#library-news span").first()).toHaveCSS("display", "inline");
        // Every word shows: nothing runs past the hero's edge.
        const clipped = await page.locator("#library-drop").evaluate((hero) => {
            const edge = hero.getBoundingClientRect().right;
            return [...hero.querySelectorAll("#library-news span")].some((span) => span.getBoundingClientRect().right > edge + 1);
        });
        expect(clipped).toBe(false);
        await expect(page.locator("#library-news")).toHaveAttribute("role", "marquee");
    });
});

test.describe("errors where you are", () => {
    test("Given a game whose picture can no longer be drawn, then it stops on its picture with Reset and Back to library", async ({ page }) => {
        await startFromBundledRom(page);
        // Drawing a frame now fails, as a broken graphics driver would make it.
        await page.evaluate(() => {
            WebGLRenderingContext.prototype.drawArrays = () => {
                throw new Error("the picture cannot be drawn");
            };
        });
        const overlay = page.locator("#game-error");
        await expect(overlay).toBeVisible({ timeout: 15_000 });
        await expect(overlay.locator(".game-error-title")).toHaveText("The game stopped");
        await expect(overlay.locator("#game-error-text")).toContainText("the picture cannot be drawn");
        await expect(page.locator("#library")).toBeHidden();

        // The way on is under the player's finger.
        await expect(overlay.locator("#game-error-reset")).toBeFocused();

        await overlay.locator("#game-error-library").click();
        await expect(page.locator("#library")).toBeVisible();
        await expect(overlay).toBeHidden();
    });

    test("Given a stopped game, when Reset is pressed, then it starts again with focus on the picture", async ({ page }) => {
        await startFromBundledRom(page);
        await page.evaluate(() => {
            const draw = WebGLRenderingContext.prototype.drawArrays;
            (window as unknown as { restoreDraw: () => void }).restoreDraw = () => {
                WebGLRenderingContext.prototype.drawArrays = draw;
            };
            WebGLRenderingContext.prototype.drawArrays = () => {
                throw new Error("the picture cannot be drawn");
            };
        });
        const overlay = page.locator("#game-error");
        await expect(overlay).toBeVisible({ timeout: 15_000 });
        // A broken draw leaves the core whole; the panicked core Reset also replaces is
        // game-error-reset.integration.spec.ts's.
        await page.evaluate(() => (window as unknown as { restoreDraw: () => void }).restoreDraw());
        await overlay.locator("#game-error-reset").click();
        await expect(overlay).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#screen")).toBeFocused();
    });

    test("Given a stopped game, when the top bar's Library is pressed, then the library shows, as Back to library would", async ({ page }) => {
        await startFromBundledRom(page);
        await page.evaluate(() => {
            WebGLRenderingContext.prototype.drawArrays = () => {
                throw new Error("the picture cannot be drawn");
            };
        });
        await expect(page.locator("#game-error")).toBeVisible({ timeout: 15_000 });
        await page.locator("#library-open").click();
        await expect(page.locator("#library")).toBeVisible();
        await expect(page.locator("#game-error")).toBeHidden();
    });

    test("Given a pick that fails over a paused game, when the player goes back to it and opens the library again, then the old error is gone", async ({ page }) => {
        await startFromBundledRom(page);
        await page.locator("#pause").click();
        await page.locator("#library-open").click();
        // The game file can no longer be fetched, so the pick fails before the paused game is left.
        await page.unroute("**/roms/**");
        await page.route("**/roms/*/**", (route) => route.fulfill({ status: 404, body: "" }));
        await page.locator(".library-item").first().click();
        await expect(page.locator("#library-error")).toBeVisible();
        await page.locator("#library-back").click();
        await page.locator("#library-open").click();
        await expect(page.locator("#library")).toBeVisible();
        await expect(page.locator("#library-error")).toBeHidden();
    });

    test("Given a DSP game whose firmware dialog is cancelled, then the library says so in a brief note, not as a file it couldn't open", async ({ page }) => {
        // The note lives 3 s; a slow runner can look only after that, so what was shown is recorded.
        await recordToasts(page);
        await page.goto("/");
        await page.locator("#rom").setInputFiles({ name: "Pilotwings.sfc", mimeType: "application/octet-stream", buffer: makeDspSnesRomBytes() });
        // Esc cancels it as Cancel does, without aiming at a button while the dialog still animates in.
        // The dialog opens only once the core has loaded, which a busy runner can take past 5 s for.
        await expect(page.locator("#snes-firmware-modal")).toBeVisible({ timeout: 15_000 });
        await page.keyboard.press("Escape");
        await expect.poll(() => toastsShown(page), { timeout: 15_000 }).toContainEqual(expect.stringMatching(/^Not started: .* needs the DSP-1 firmware$/));
        await expect(page.locator("#library")).toBeVisible();
        await expect(page.locator("#library-error")).toBeHidden();
        await expect(page.locator("#library-again")).toBeHidden();
    });

    // nr-if7p: Cancel costs nothing, wherever the game was when the other one was picked.
    for (const { how, before, after } of [
        { how: "a running game", before: async () => {}, after: waitForRunningState },
        {
            how: "the library over a running game",
            before: async (page: Page) => page.locator("#library-open").click(),
            after: waitForRunningState
        },
        {
            how: "a paused game",
            before: async (page: Page) => {
                await page.locator("#pause").click();
                await waitForPausedState(page);
            },
            after: waitForPausedState
        },
        {
            how: "the library over a paused game",
            before: async (page: Page) => {
                await page.locator("#pause").click();
                await waitForPausedState(page);
                await page.locator("#library-open").click();
            },
            after: waitForPausedState
        }
    ]) {
        test(`Given a DSP game picked over ${how}, when its firmware dialog is cancelled, then that game is back as it was`, async ({ page }) => {
            await recordToasts(page);
            await page.goto("/");
            await loadRomFromFileInput(page);
            await waitForRunningState(page);
            const title = await page.locator("#game-title").textContent();
            await before(page);
            const pick = () => page.locator("#rom").setInputFiles({ name: "Pilotwings.sfc", mimeType: "application/octet-stream", buffer: makeDspSnesRomBytes() });
            const modal = page.locator("#snes-firmware-modal");

            await pick();
            await expect(modal).toBeVisible({ timeout: 15_000 });
            await page.keyboard.press("Escape");

            await expect.poll(() => toastsShown(page), { timeout: 15_000 }).toContainEqual(expect.stringMatching(/^Not started: .* needs the DSP-1 firmware$/));
            await after(page);
            await expect(page.locator("#library")).toBeHidden();
            await expect(page.locator("#game-title")).toHaveText(title!);
            // The same file can be picked again: a browser says nothing of a value left in place.
            await expect(page.locator("#rom")).toHaveValue("");
            await pick();
            await expect(modal).toBeVisible();
        });
    }

    // nr-30ru: a recent or bundled game is opened as safely as a chosen file is.
    const junk = Buffer.alloc(100);

    test("Given a running game, when a bundled game that fails to load is picked, then the game is still running and the error is shown", async ({ page }) => {
        await serveBundledList(page, { "test/junk.sfc": junk });
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#library-open").click();

        await page.locator('.library-item[data-path="test/junk.sfc"]').click();

        await expect(page.locator("#library-error-title")).toContainText("can't start.");
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given a running game, when a recent game that fails to load is picked, then the game is still running and the error is shown", async ({ page }) => {
        await page.goto("/");
        await page.locator("#rom").setInputFiles({ name: "tiny.sfc", mimeType: "application/octet-stream", buffer: makeMinimalSnesRomBytes() });
        await waitForRunningState(page);
        const card = page.getByRole("button", { name: "Play tiny again" });
        await page.locator("#stop").click();
        await waitForIdleState(page);
        await expect(card).toBeVisible();
        // The kept bytes no longer load, as when a later build refuses what an earlier one kept.
        await page.evaluate(
            () =>
                new Promise<void>((resolve, reject) => {
                    const request = indexedDB.open("neser-recent");
                    request.onerror = () => reject(request.error);
                    request.onsuccess = () => {
                        const write = request.result.transaction("bytes", "readwrite");
                        write.objectStore("bytes").put(new Uint8Array(100), "tiny.sfc");
                        write.oncomplete = () => resolve();
                        write.onerror = () => reject(write.error);
                    };
                })
        );
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#library-open").click();

        await card.click();

        await expect(page.locator("#library-error-title")).toHaveText("tiny can't start.");
        await page.locator("#library-back").click();
        await expect(page.locator("#library")).toBeHidden();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given a running game, when a bundled game that needs firmware is picked and the dialog cancelled, then that game is back as it was", async ({ page }) => {
        await recordToasts(page);
        await serveBundledList(page, { "test/Pilotwings.sfc": makeDspSnesRomBytes() });
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#library-open").click();

        await page.locator('.library-item[data-path="test/Pilotwings.sfc"]').click();
        await expect(page.locator("#snes-firmware-modal")).toBeVisible({ timeout: 15_000 });
        await page.keyboard.press("Escape");

        await expect.poll(() => toastsShown(page), { timeout: 15_000 }).toContainEqual(expect.stringMatching(/^Not started: .* needs the DSP-1 firmware$/));
        await waitForRunningState(page);
        await expect(page.locator("#library")).toBeHidden();
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given an ejected game, when a game's firmware dialog is cancelled, then Last game still names it and the same file can be chosen again", async ({ page }) => {
        await page.goto("/");
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#stop").click();
        await waitForIdleState(page);
        const modal = page.locator("#snes-firmware-modal");

        await page.locator("#rom").setInputFiles({ name: "Pilotwings.sfc", mimeType: "application/octet-stream", buffer: makeDspSnesRomBytes() });
        await expect(modal).toBeVisible({ timeout: 15_000 });
        await page.keyboard.press("Escape");

        await expect(modal).toBeHidden();
        await expect(page.locator("#library-again-name")).toHaveText("cpu");
        await expect(page.locator("#rom")).toHaveValue("");
        await page.locator("#start").click();
        await waitForRunningState(page);
        await expect(page.locator("#game-name")).toHaveText("cpu");
    });

    test("Given a browser that cannot draw games, then the library says so of the browser and offers no other file", async ({ page }) => {
        await page.addInitScript(() => {
            const getContext = HTMLCanvasElement.prototype.getContext;
            HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
                if (kind.startsWith("webgl")) return null;
                return (getContext as (...a: unknown[]) => unknown).call(this, kind, ...rest);
            } as typeof getContext;
        });
        await page.goto("/");
        const alert = page.locator("#library-error");
        await expect(alert).toBeVisible();
        await expect(alert.locator("#library-error-title")).toHaveText("This browser can’t show games");
        await expect(page.locator("#status")).toHaveText("WebGL is turned off or not supported here. Try another browser, or turn on hardware acceleration.");
        await expect(alert.locator("#library-error-choose")).toBeHidden();
    });

    test("Given the library's error, when a good game is then chosen, then the error goes", async ({ page }) => {
        await page.goto("/");
        await page.locator("#rom").setInputFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("x") });
        await expect(page.locator("#library-error")).toBeVisible();
        await loadRomFromFileInput(page);
        await waitForRunningState(page);
        await page.locator("#stop").click();
        await expect(page.locator("#library-error")).toBeHidden();
    });
});
