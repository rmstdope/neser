/**
 * @vitest-environment jsdom
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SnesDebuggerView } from "./snes_debugger_view";
import { BREAKPOINTS_OPEN_STORAGE_KEY, snesDebugStorageKey, type SnesDebuggerSnapshot } from "./snes_debugger_panel";
import { BREAKPOINTS_OPEN_STORAGE_KEY as GBA_FOLD_KEY } from "./gba_debugger_panel";
import { RUN_TO_CARD_DELAY_MS, RunToWait } from "./run_to_wait";
import { agreedWaitWords } from "./run_to_wait_fixture";
import { settle, throughHost } from "./through_host_fixture";
import { newSnesPpuViewerUi, type SnesPpuInfo, type SnesPpuViewerUi } from "./snes_ppu_viewer";
import { snesPpuInfo } from "./snes_ppu_viewer_fixture";

/** A core that keeps breakpoints and watches as plain lists and records what it was asked. */
class FakeCore {
    calls: string[] = [];
    breakpoints: { label: string; enabled: boolean }[] = [];
    watches: { address: string; size: number; value: string }[] = [];
    noGame = false;
    restored = "";
    /** Whether the debugger holds the game; false stands for a game running under the panel. */
    held = true;
    /** Which processor the core shows. */
    spc700 = false;
    /** Set to have the next open settle onto an SPC700 breakpoint, which shows it. */
    openHitsSpc700 = false;

    is_debugger_open(): boolean { return this.held; }
    debugger_open() {
        this.held = true;
        this.calls.push("open");
        if (this.openHitsSpc700) this.spc700 = true;
    }
    debugger_show_spc700(shown: boolean) { this.spc700 = shown; }
    debugger_snapshot_json(): string {
        if (this.noGame) return "null";
        const snap: SnesDebuggerSnapshot = {
            spc700: this.spc700,
            heading: this.spc700 ? "Disassembly" : "Disassembly — emulation · A 8-bit · X/Y 8-bit",
            disasm: [{ text: "008000: EA        nop", current: true }],
            trace: [],
            register_lines: ["A: 0000    X: 0000    Y: 0000", "", "P: 34  Flags: nvMXdIzc  E: emulation"],
            memory: { region: 0, base: "7E0000", lines: [] },
            watches: this.watches,
            breakpoints: this.breakpoints,
            hit: null,
        };
        return JSON.stringify(snap);
    }
    timerOff = false;
    debugger_irq_timer_off(): boolean { return this.timerOff; }
    debugger_step_into() { this.calls.push("step_into"); }
    debugger_step_over() { this.calls.push("step_over"); }
    debugger_run_to(button: number) { this.calls.push(`run_to ${button}`); }
    debugger_add_breakpoint(kind: number, value: string): boolean {
        if (!/^[0-9a-f]{1,6}$/i.test(value)) return false;
        this.breakpoints.push({ label: `${["PC", "CYC", "WR", "FRM"][kind]}=${value}`, enabled: true });
        return true;
    }
    debugger_remove_breakpoint(index: number) { this.breakpoints.splice(index, 1); }
    debugger_set_breakpoint_enabled(index: number, enabled: boolean) { this.breakpoints[index].enabled = enabled; }
    debugger_memory_go(address: string): boolean { return /^[0-9a-f]{1,6}$/i.test(address); }
    debugger_memory_nudge(delta: number) { this.calls.push(`nudge ${delta}`); }
    debugger_memory_pick_region(index: number) { this.calls.push(`region ${index}`); }
    debugger_watch_add(address: string, bits: number): boolean {
        if (!/^[0-9a-f]{1,6}$/i.test(address)) return false;
        this.watches.push({ address, size: bits, value: "= 00" });
        return true;
    }
    debugger_watch_update(): boolean { return true; }
    debugger_watch_set_size() {}
    debugger_watch_remove(index: number) { this.watches.splice(index, 1); }
    debugger_saved_text(): string {
        return this.breakpoints.map((bp) => bp.label).join("\n");
    }
    debugger_restore_text(text: string) { this.restored = text; }

    /** What the PPU viewer's JSON says; a test changes it to stand for a step. */
    ppu: SnesPpuInfo = snesPpuInfo();
    ppuAsked: string[] = [];
    debugger_ppu_json(format: number, palette: number, layer: number, sprite: number, screens: boolean): string {
        this.ppuAsked.push(`json ${format} ${palette} ${layer} ${sprite} ${screens}`);
        return this.noGame ? "null" : JSON.stringify(this.ppu);
    }
    private picture(asked: string, size: [number, number] | null): Uint8Array {
        this.ppuAsked.push(asked);
        return new Uint8Array(size ? size[0] * size[1] * 4 : 0);
    }
    debugger_ppu_tiles_rgba(format: number, palette: number) {
        return this.picture(`tiles ${format} ${palette}`, this.ppu.tiles_size);
    }
    debugger_ppu_layer_rgba(layer: number) { return this.picture(`layer ${layer}`, this.ppu.layer_size); }
    debugger_ppu_sprites_rgba() { return this.picture("sprites", [1024, 512]); }
    debugger_ppu_screen_rgba(side: number) { return this.picture(`screen ${side}`, this.ppu.screen_size); }
    debugger_ppu_tile_readout(format: number, x: number, y: number): string { return `tile ${format} ${x} ${y}`; }
    debugger_ppu_colour_readout(index: number): string { return `colour ${index}`; }
}

function memoryStorage(): Storage {
    const items = new Map<string, string>();
    return {
        get length() { return items.size; },
        clear: () => items.clear(),
        getItem: (key) => items.get(key) ?? null,
        key: (i) => [...items.keys()][i] ?? null,
        removeItem: (key) => void items.delete(key),
        setItem: (key, value) => void items.set(key, value),
    };
}

describe("the SNES debugger panel at work", () => {
    let panel: HTMLElement;
    let core: FakeCore;
    let storage: Storage;
    let continued: number;

    beforeEach(async () => {
        panel = document.createElement("div");
        document.body.append(panel);
        core = new FakeCore();
        storage = memoryStorage();
        continued = 0;
    });
    afterEach(() => {
        panel.remove();
        vi.useRealTimers();
    });

    const view = (wait: RunToWait | null = null) =>
        new SnesDebuggerView(panel, throughHost(core), "game.sfc", storage, () => continued++, wait, undefined, () => core.timerOff);
    const click = async (selector: string) => {
        (panel.querySelector(selector) as HTMLElement).click();
        await settle();
    };

    it("draws the SNES panel and hands Continue to the page", async () => {
        const v = view();
        await v.render();
        expect(panel.querySelector(".snes-dbg-reg-line")?.textContent).toBe("A:\u00a00000    X:\u00a00000    Y:\u00a00000");
        expect(panel.querySelector("#gdbg-ppu")?.getAttribute("aria-pressed")).toBe("false");
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
        await click("#gdbg-continue");
        expect(continued).toBe(1);
    });

    it("draws nothing while there is no game", async () => {
        core.noGame = true;
        panel.innerHTML = "<p>before</p>";
        await view().render();
        expect(panel.innerHTML).toBe("<p>before</p>");
    });

    it("steps and runs to through the core", async () => {
        await view().render();
        await click("#gdbg-step-into");
        await click("#gdbg-step-over");
        await click("[data-gdbg-run='4']");
        expect(core.calls).toEqual(["step_into", "step_over", "run_to 4"]);
    });

    it("holds a running game before a run-to, and keeps showing the last stop (nr-fqll)", async () => {
        await view().render();
        const shown = panel.querySelector("#gdbg-continue");
        core.held = false;
        await click("[data-gdbg-run='4']");
        expect(core.calls).toEqual(["open", "run_to 4"]);
        // The same elements: the panel was not drawn again with values from the middle of the run.
        expect(panel.querySelector("#gdbg-continue")).toBe(shown);
    });

    it("draws the panel again after a run-to pressed at a stop", async () => {
        await view().render();
        const shown = panel.querySelector("#gdbg-continue");
        await click("[data-gdbg-run='0']");
        expect(core.calls).toEqual(["run_to 0"]);
        expect(panel.querySelector("#gdbg-continue")).not.toBe(shown);
    });

    it("keeps the game's breakpoints under the SNES key, and brings them back", async () => {
        const v = view();
        await v.render();
        await click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "008124";
        box.dispatchEvent(new Event("input"));
        await click("#gdbg-bp-add");
        expect(storage.getItem(snesDebugStorageKey("game.sfc"))).toBe("PC=008124");

        await view().restore();
        expect(core.restored).toBe("PC=008124");
    });

    it("remembers the Breakpoints fold for SNES games on its own, apart from the GBA panel's", async () => {
        storage.setItem(GBA_FOLD_KEY, "open");
        const v = view();
        expect(v.ui.breakpointsOpen).toBe(false);
        await v.render();
        await click("#gdbg-bp-toggle");
        expect(storage.getItem(BREAKPOINTS_OPEN_STORAGE_KEY)).toBe("open");
        expect(storage.getItem(GBA_FOLD_KEY)).toBe("open");
        expect(view().ui.breakpointsOpen).toBe(true);
    });

    it("shows Invalid value for a bad breakpoint, keeping what was typed", async () => {
        await view().render();
        await click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "1234567";
        box.dispatchEvent(new Event("input"));
        await click("#gdbg-bp-add");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("1234567");
        expect(panel.querySelector(".gba-dbg-error")?.textContent).toBe("Invalid value");
    });

    it("keeps the Breakpoints list where it was across a redraw, and scrolls a new breakpoint into view (nr-l2t7)", async () => {
        const heights = vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(500);
        for (const pc of ["008000", "008001", "008002"]) core.debugger_add_breakpoint(0, pc);
        await view().render();
        await click("#gdbg-bp-toggle");
        const list = () => panel.querySelector(".gba-dbg-bp-list") as HTMLElement;
        list().scrollTop = 40;
        await click("[data-gdbg-bp-remove='2']");
        expect(list().scrollTop).toBe(40);
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "008100";
        box.dispatchEvent(new Event("input"));
        await click("#gdbg-bp-add");
        expect(list().scrollTop).toBe(500);
        heights.mockRestore();
    });

    it("keeps the Breakpoints row before the open PPU viewer in document and tab order, and it still adds (nr-l2t7)", async () => {
        const v = view();
        await v.render();
        await click("#gdbg-ppu");
        await click("#gdbg-bp-toggle");
        const toggle = panel.querySelector("#gdbg-bp-toggle")!;
        const overlay = panel.querySelector(".gppu-overlay")!;
        expect(toggle.compareDocumentPosition(overlay) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "008124";
        box.dispatchEvent(new Event("input"));
        await click("#gdbg-bp-add");
        expect(panel.querySelector("#gdbg-bp-toggle")?.textContent).toBe("▾ Breakpoints (1)");
        expect(panel.querySelector(".gppu-overlay")).not.toBeNull();
    });

    it("puts the Running to IRQ card up after half a second, and a step takes it down", async () => {
        vi.useFakeTimers();
        const wait = new RunToWait(panel, agreedWaitWords);
        const v = view(wait);
        await v.render();
        await click("[data-gdbg-run='4']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-title")?.textContent).toBe("Running to IRQ…");
        expect(panel.querySelector(".dbg-wait-card p")?.textContent).toBe(
            "The game runs on until the next IRQ event or a breakpoint.",
        );
        await click("#gdbg-step-into");
        expect(panel.querySelector(".dbg-wait-card")).toBeNull();
    });

    it("says on the Run to IRQ card that the game has the timer off, and only there", async () => {
        vi.useFakeTimers();
        core.timerOff = true;
        const wait = new RunToWait(panel, agreedWaitWords);
        await view(wait).render();
        await click("[data-gdbg-run='4']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-why")?.textContent).toBe(
            "The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.",
        );
        await click("[data-gdbg-run='2']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-why")).toBeNull();
    });

    it("gives Run to next scanline its own card words", async () => {
        vi.useFakeTimers();
        const wait = new RunToWait(panel, agreedWaitWords);
        await view(wait).render();
        await click("[data-gdbg-run='1']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-title")?.textContent).toBe("Running to next scanline…");
    });
});

describe("the SNES panel's PPU viewer at work", () => {
    let panel: HTMLElement;
    let core: FakeCore;
    let storage: Storage;
    let viewer: SnesPpuViewerUi;

    const newView = (wait: RunToWait | null = null) =>
        new SnesDebuggerView(panel, throughHost(core), "game.sfc", storage, () => {}, wait, viewer);
    const find = (selector: string) => panel.querySelector(selector) as HTMLElement;
    const click = async (selector: string) => {
        find(selector).click();
        await settle();
    };
    const readout = () => find("#gppu-readout").textContent;
    /** Gives an element the size a browser would, so a pointer lands where the test says. */
    const laidOut = (selector: string, width: number, height: number) => {
        find(selector).getBoundingClientRect = () => ({ left: 0, top: 0, width, height }) as DOMRect;
    };
    const point = async (selector: string, type: string, pointerType: string, x = 0, y = 0) => {
        const event = new MouseEvent(type, { clientX: x, clientY: y });
        Object.defineProperty(event, "pointerType", { value: pointerType });
        find(selector).dispatchEvent(event);
        await settle();
    };

    beforeEach(async () => {
        panel = document.createElement("div");
        document.body.append(panel);
        core = new FakeCore();
        storage = memoryStorage();
        viewer = newSnesPpuViewerUi();
        await newView().render();
    });
    afterEach(() => {
        panel.remove();
        vi.useRealTimers();
    });

    it("asks the core for nothing while closed; PPU Viewer opens and lights it, and closes it", async () => {
        expect(core.ppuAsked).toEqual([]);
        await click("#gdbg-ppu");
        expect(find("#gdbg-ppu").getAttribute("aria-pressed")).toBe("true");
        expect(find(".gba-dbg-below > .gppu-overlay .debugger-ppu-title").textContent).toBe("SNES PPU Viewer");
        expect(core.ppuAsked).toEqual(["json 1 0 0 0 false", "tiles 1 0"]);
        await click("#gdbg-ppu");
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
        expect(find("#gdbg-ppu").getAttribute("aria-pressed")).toBe("false");
    });

    it("steps the chosen format's palette and asks for its picture", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-pal-prev");
        expect(viewer.palette16).toBe(15);
        expect(core.ppuAsked).toContain("tiles 1 15");
        await click("#sppu-format-0");
        await click("#gppu-pal-next");
        expect(viewer).toMatchObject({ format: 0, palette4: 1, palette16: 15 });
        expect(core.ppuAsked).toContain("tiles 0 1");
        await click("#sppu-format-3");
        expect(core.ppuAsked).toContain("tiles 3 0");
    });

    it("picks a layer the mode has and leaves the choice alone for one it lacks", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-backgrounds");
        await click("#gppu-layer-2");
        expect(viewer.layer).toBe(2);
        expect(core.ppuAsked).toContain("layer 2");
        await click("#gppu-layer-3");
        expect(viewer.layer).toBe(2);
    });

    it("picks a sprite, and a step shows the new state with the choices kept", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-sprites");
        await click("[data-sprite='21']");
        expect(find(".gppu-picked").getAttribute("data-sprite")).toBe("21");
        core.ppu = snesPpuInfo({ sprite_header: "128 sprites · 1 on screen · small 8×8, large 16×16" });
        core.ppuAsked = [];
        await click("#gdbg-step-into");
        expect(core.ppuAsked).toEqual(["json 1 0 0 21 false", "sprites"]);
        expect(find(".gppu-sprite-header").textContent).toBe("128 sprites · 1 on screen · small 8×8, large 16×16");
        expect(find(".gppu-picked").getAttribute("data-sprite")).toBe("21");
    });

    it("composes the screens only on the Screen tab, and draws both", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-screen");
        expect(core.ppuAsked.slice(-3)).toEqual(["json 1 0 0 0 true", "screen 0", "screen 1"]);
        expect((find("#sppu-screen-1") as HTMLCanvasElement).width).toBe(256);
    });

    it("keeps the viewer's scroll through a step", async () => {
        await click("#gdbg-ppu");
        find(".gppu-body").scrollTop = 40;
        await click("#gdbg-step-into");
        expect(find(".gppu-body").scrollTop).toBe(40);
    });

    it("comes back as it was in another game's panel sharing the page's choices, and keeps nothing in the browser", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-sprites");
        await click("[data-sprite='7']");
        await new SnesDebuggerView(panel, throughHost(core), "other.sfc", storage, () => {}, null, viewer).render();
        expect(find("#gppu-tab-sprites").getAttribute("aria-selected")).toBe("true");
        expect(find(".gppu-picked").getAttribute("data-sprite")).toBe("7");
        expect(storage.length).toBe(0);
    });

    it("reads out the tile under the mouse and forgets it on leaving; a tap keeps its reading", async () => {
        await click("#gdbg-ppu");
        expect(readout()).toBe("Point at a tile to read its address.");
        laidOut("#sppu-tiles", 256, 128);
        await point("#sppu-tiles", "pointermove", "mouse", 8, 4);
        expect(readout()).toBe("tile 1 16 8");
        await point("#sppu-tiles", "pointerleave", "mouse");
        expect(readout()).toBe("Point at a tile to read its address.");
        await point("#sppu-tiles", "pointerdown", "touch", 16, 8);
        await point("#sppu-tiles", "pointerleave", "touch");
        expect(readout()).toBe("tile 1 32 16");
    });

    it("reads out a colour on hover or tap, keeping a tapped one", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-palettes");
        await point("[data-index='129']", "pointermove", "mouse");
        expect(readout()).toBe("colour 129");
        await point("[data-index='129']", "pointerleave", "mouse");
        expect(readout()).toBe("Point at a colour to read its value.");
        await point("[data-index='3']", "pointerdown", "touch");
        await point("[data-index='3']", "pointerleave", "touch");
        expect(readout()).toBe("colour 3");
    });

    it("lays the waiting card over the viewer during a Run to", async () => {
        vi.useFakeTimers();
        await newView(new RunToWait(panel, agreedWaitWords)).render();
        await click("#gdbg-ppu");
        await click("[data-gdbg-run='4']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(find(".gba-dbg-below.dbg-waiting > .dbg-wait-card")).not.toBeNull();
        expect(find(".gba-dbg-below > .gppu-overlay")).not.toBeNull();
    });
});

describe("the SNES panel's SPC700 view at work (nr-hhfy.6)", () => {
    let panel: HTMLElement;
    let core: FakeCore;
    let storage: Storage;
    let viewer: SnesPpuViewerUi;
    let view: SnesDebuggerView;

    const find = (selector: string) => panel.querySelector(selector) as HTMLElement;
    const click = async (selector: string) => {
        find(selector).click();
        await settle();
    };
    const pressed = (selector: string) => find(selector).getAttribute("aria-pressed");
    const type = (selector: string, text: string) => {
        const box = find(selector) as HTMLInputElement;
        box.value = text;
        box.dispatchEvent(new Event("input"));
    };
    const value = (selector: string) => (find(selector) as HTMLInputElement).value;

    beforeEach(async () => {
        panel = document.createElement("div");
        document.body.append(panel);
        core = new FakeCore();
        storage = memoryStorage();
        viewer = newSnesPpuViewerUi();
        view = new SnesDebuggerView(panel, throughHost(core), "game.sfc", storage, () => {}, null, viewer);
        await view.render();
    });
    afterEach(() => {
        panel.remove();
    });

    it("SPC700 shows the audio processor and, pressed again, the 65816, keeping focus", async () => {
        find("#gdbg-spc700").focus();
        await click("#gdbg-spc700");
        expect(core.spc700).toBe(true);
        expect(pressed("#gdbg-spc700")).toBe("true");
        expect(find(".debugger-disasm-title").textContent).toBe("Disassembly");
        expect(document.activeElement?.id).toBe("gdbg-spc700");
        await click("#gdbg-spc700");
        expect(core.spc700).toBe(false);
        expect(pressed("#gdbg-spc700")).toBe("false");
    });

    it("takes the open PPU viewer's place, and brings it back as it was on leaving", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-sprites");
        await click("[data-sprite='7']");
        core.ppuAsked = [];
        await click("#gdbg-spc700");
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
        expect(pressed("#gdbg-ppu")).toBe("false");
        expect(core.ppuAsked).toEqual([]);
        await click("#gdbg-spc700");
        expect(pressed("#gdbg-ppu")).toBe("true");
        expect(find(".gppu-picked").getAttribute("data-sprite")).toBe("7");
    });

    it("brings the viewer back when a stop returns to the 65816", async () => {
        await click("#gdbg-ppu");
        await click("#gdbg-spc700");
        core.spc700 = false;
        await view.render();
        expect(panel.querySelector(".gppu-overlay")).not.toBeNull();
    });

    it("gives way to the viewer when a stop switches to the SPC700", async () => {
        await click("#gdbg-ppu");
        core.spc700 = true;
        await view.render();
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
        expect(pressed("#gdbg-spc700")).toBe("true");
        expect(pressed("#gdbg-ppu")).toBe("false");
    });

    it("PPU Viewer on the SPC700 view goes to the 65816 with the viewer open", async () => {
        for (const open of [false, true]) {
            viewer.open = open;
            core.spc700 = true;
            await view.render();
            await click("#gdbg-ppu");
            expect(core.spc700).toBe(false);
            expect(pressed("#gdbg-ppu")).toBe("true");
            expect(pressed("#gdbg-spc700")).toBe("false");
            expect(panel.querySelector(".gppu-overlay")).not.toBeNull();
            expect(panel.querySelector("[data-gdbg-run='4']")?.textContent).toBe("Run to IRQ");
        }
    });

    it("keeps what was typed apart for each processor, with the Breakpoints fold shared", async () => {
        await click("#gdbg-bp-toggle");
        await type("#gdbg-mem-addr", "1234567");
        await click("#gdbg-spc700");
        expect(find("#gdbg-bp-toggle").getAttribute("aria-expanded")).toBe("true");
        expect(value("#gdbg-mem-addr")).toBe("7E0000");
        await type("#gdbg-bp-value", "08");
        await click("#gdbg-bp-toggle");
        await click("#gdbg-spc700");
        expect(find("#gdbg-bp-toggle").getAttribute("aria-expanded")).toBe("false");
        expect(value("#gdbg-mem-addr")).toBe("1234567");
        await click("#gdbg-bp-toggle");
        expect(value("#gdbg-bp-value")).toBe("");
        await click("#gdbg-spc700");
        expect(value("#gdbg-bp-value")).toBe("08");
        expect(storage.getItem(BREAKPOINTS_OPEN_STORAGE_KEY)).toBe("open");
    });

    it("a run-to pressed while the game runs keeps the view drawn, whatever holding it hit", async () => {
        core.held = false;
        core.openHitsSpc700 = true;
        await click("[data-gdbg-run='0']");
        expect(core.spc700).toBe(false);
    });

    it("shows the 65816 again for the next opening once closed", async () => {
        await click("#gdbg-spc700");
        await view.closed();
        expect(core.spc700).toBe(false);
    });
});
