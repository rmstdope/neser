/**
 * @vitest-environment jsdom
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { GbaDebuggerView } from "./gba_debugger_view";
import { gbaDebugStorageKey, type GbaDebuggerSnapshot } from "./gba_debugger_panel";
import { newGbaPpuViewerUi, type GbaPpuInfo, type GbaPpuViewerUi } from "./gba_ppu_viewer";
import { RUN_TO_CARD_DELAY_MS, RunToWait } from "./run_to_wait";
import { agreedWaitWords } from "./run_to_wait_fixture";
import { settle, throughHost } from "./through_host_fixture";

/** A core that keeps breakpoints and watches as plain lists and records what it was asked. */
class FakeCore {
    calls: string[] = [];
    breakpoints: { label: string; enabled: boolean }[] = [];
    watches: { address: string; size: number; value: string }[] = [];
    base = "03000000";
    region = 2;
    hit: string | null = null;
    restored = "";

    debugger_snapshot_json(): string {
        const snap: GbaDebuggerSnapshot = {
            heading: "Disassembly — ARM",
            disasm: [{ text: "A 08000000: 00000000  andeq r0, r0, r0", current: true }],
            trace: [],
            register_cells: [],
            register_lines: [],
            banked: ["FIQ", "SVC", "ABT", "IRQ", "UND"],
            memory: { region: this.region, base: this.base, lines: [] },
            watches: this.watches,
            breakpoints: this.breakpoints,
            hit: this.hit,
        };
        return JSON.stringify(snap);
    }
    /** Whether the debugger holds the game; false stands for a game running under the panel. */
    held = true;
    is_debugger_open(): boolean { return this.held; }
    debugger_open() { this.held = true; this.calls.push("open"); }
    debugger_step_into() { this.calls.push("step_into"); }
    debugger_step_over() { this.calls.push("step_over"); }
    debugger_run_to(button: number) { this.calls.push(`run_to ${button}`); }
    debugger_add_breakpoint(kind: number, value: string): boolean {
        if (!/^[0-9a-f]+$/i.test(value)) return false;
        this.breakpoints.push({ label: `${["PC", "Cycle", "Write", "Frame"][kind]} ${value}`, enabled: true });
        return true;
    }
    debugger_remove_breakpoint(index: number) { this.breakpoints.splice(index, 1); }
    debugger_set_breakpoint_enabled(index: number, enabled: boolean) { this.breakpoints[index].enabled = enabled; }
    debugger_memory_go(address: string): boolean {
        if (!/^[0-9a-f]+$/i.test(address)) return false;
        this.base = address.toUpperCase().padStart(8, "0");
        return true;
    }
    debugger_memory_nudge(delta: number) { this.calls.push(`nudge ${delta}`); }
    debugger_memory_pick_region(index: number) { this.region = index; }
    debugger_watch_add(address: string, bits: number): boolean {
        if (!/^[0-9a-f]+$/i.test(address)) return false;
        this.watches.push({ address, size: bits, value: "= 00" });
        return true;
    }
    debugger_watch_update(index: number, address: string): boolean {
        if (!/^[0-9a-f]+$/i.test(address)) return false;
        this.watches[index].address = address;
        return true;
    }
    debugger_watch_set_size(index: number, bits: number) { this.watches[index].size = bits; }
    debugger_watch_remove(index: number) { this.watches.splice(index, 1); }
    debugger_saved_text(): string {
        return [...this.breakpoints.map((b) => b.label), ...this.watches.map((w) => w.address)].join("\n");
    }
    debugger_restore_text(text: string) { this.restored = text; }

    /** What the PPU viewer's JSON says; a test changes it to stand for a step. */
    ppu: GbaPpuInfo = {
        mode_label: "· Mode 1",
        layers: ["BG0", "BG1", "BG2", "BG3"].map((name, i) => ({ name, present: i < 3, missing: i < 3 ? null : "Mode 1 has no BG3" })),
        layer: 0,
        frames: null,
        layer_off: null,
        layer_info: "BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0",
        layer_size: [256, 256],
        outline: [],
        caption: "Yellow outline: the part on screen now.",
        palette_name: "BG 0",
        tiles_sizes: [[256, 512], [256, 256]],
        sprite_cell: 64,
        sprite_columns: 16,
        sprite_header: "128 sprites · 0 on screen",
        sprites_on_screen: Array.from({ length: 128 }, () => false),
        sprite_details: ["Sprite 0 · hidden"],
        palettes: [
            { name: "Backgrounds", colours: Array.from({ length: 256 }, () => "#000000") },
            { name: "Sprites", colours: Array.from({ length: 256 }, () => "#000000") },
        ],
    };
    ppuAsked: string[] = [];
    debugger_ppu_json(layer: number, frame: number, sprite: number, colours256: boolean, palette: number): string {
        this.ppuAsked.push(`json ${layer} ${frame} ${sprite} ${colours256} ${palette}`);
        return JSON.stringify(this.ppu);
    }
    debugger_ppu_tiles_rgba(half: number, colours256: boolean, palette: number): Uint8Array {
        this.ppuAsked.push(`tiles ${half} ${colours256} ${palette}`);
        const [w, h] = this.ppu.tiles_sizes[half];
        return new Uint8Array(w * h * 4);
    }
    debugger_ppu_layer_rgba(layer: number, frame: number): Uint8Array {
        this.ppuAsked.push(`layer ${layer} ${frame}`);
        const [w, h] = this.ppu.layer_size ?? [0, 0];
        return new Uint8Array(w * h * 4);
    }
    debugger_ppu_sprites_rgba(): Uint8Array {
        this.ppuAsked.push("sprites");
        const { sprite_cell: cell, sprite_columns: columns } = this.ppu;
        return new Uint8Array(cell * columns * cell * (128 / columns) * 4);
    }
    debugger_ppu_tile_readout(colours256: boolean, half: number, x: number, y: number): string {
        return `tile ${colours256} ${half} ${x} ${y}`;
    }
    debugger_ppu_colour_readout(bank: number, palette: number, colour: number): string {
        return `colour ${bank} ${palette} ${colour}`;
    }
}

function memoryStorage(): Storage {
    const items = new Map<string, string>();
    return {
        getItem: (k) => items.get(k) ?? null,
        setItem: (k, v) => void items.set(k, v),
        removeItem: (k) => void items.delete(k),
        clear: () => items.clear(),
        key: () => null,
        get length() {
            return items.size;
        },
    };
}

let panel: HTMLElement;
let core: FakeCore;
let storage: Storage;
let continued: number;
let view: GbaDebuggerView;

async function click(selector: string) {
    (panel.querySelector(selector) as HTMLElement).click();
    await settle();
}

async function type(selector: string, text: string) {
    const input = panel.querySelector(selector) as HTMLInputElement;
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
}

async function enter(selector: string) {
    panel.querySelector(selector)!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await settle();
}

async function choose(selector: string, value: string) {
    const select = panel.querySelector(selector) as HTMLSelectElement | HTMLInputElement;
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
}

beforeEach(async () => {
    document.body.innerHTML = `<div id="panel"></div>`;
    panel = document.getElementById("panel")!;
    core = new FakeCore();
    storage = memoryStorage();
    continued = 0;
    view = new GbaDebuggerView(panel, throughHost(core), "games/a.gba", storage, () => continued++);
    await view.render();
});

describe("the GBA debugger view", () => {
    it("brings back the game's kept breakpoints and watches", async () => {
        storage.setItem(gbaDebugStorageKey("games/a.gba"), "pc 0x08000124 enabled");
        const again = new GbaDebuggerView(panel, throughHost(core), "games/a.gba", storage, () => {});
        await again.restore();
        expect(core.restored).toBe("pc 0x08000124 enabled");
    });

    it("passes Continue to the page and the steps and run-to buttons to the core", async () => {
        await click("#gdbg-continue");
        expect(continued).toBe(1);
        await click("#gdbg-step-over");
        await click("#gdbg-step-into");
        await click("[data-gdbg-run='3']");
        expect(core.calls).toEqual(["step_over", "step_into", "run_to 3"]);
    });

    it("holds a running game before a run-to, so it runs on from wherever it is (nr-fqll)", async () => {
        core.held = false;
        await click("[data-gdbg-run='0']");
        expect(core.calls).toEqual(["open", "run_to 0"]);
    });

    it("opens and folds the Breakpoints row and remembers it for every game", async () => {
        await click("#gdbg-bp-toggle");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▾ Breakpoints (0)");
        expect(new GbaDebuggerView(panel, throughHost(core), "games/b.gba", storage, () => {}).ui.breakpointsOpen).toBe(true);
        await click("#gdbg-bp-toggle");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▸ Breakpoints (0)");
        expect(new GbaDebuggerView(panel, throughHost(core), "games/b.gba", storage, () => {}).ui.breakpointsOpen).toBe(false);
    });

    it("adds a breakpoint with Add or Enter, keeps a bad value with Invalid value, and keeps the list", async () => {
        await click("#gdbg-bp-toggle");
        await choose("#gdbg-bp-kind", "2");
        await type("#gdbg-bp-value", "3007FF0");
        await click("#gdbg-bp-add");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▾ Breakpoints (1)");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("");
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBe("Write 3007FF0");

        await type("#gdbg-bp-value", "nope!");
        await enter("#gdbg-bp-value");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("nope!");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid value");
        expect(core.breakpoints).toHaveLength(1);

        await type("#gdbg-bp-value", "8000124");
        await enter("#gdbg-bp-value");
        expect(panel.querySelector(".gba-dbg-error")).toBeNull();
        expect(core.breakpoints).toHaveLength(2);
    });

    it("turns a breakpoint off and removes it, keeping the list each time", async () => {
        core.breakpoints = [{ label: "PC 08000124", enabled: true }];
        await click("#gdbg-bp-toggle");
        (panel.querySelector("[data-gdbg-bp-enable='0']") as HTMLInputElement).click();
        await settle();
        expect(core.breakpoints[0].enabled).toBe(false);
        await click("[data-gdbg-bp-remove='0']");
        expect(core.breakpoints).toEqual([]);
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBeNull();
    });

    it("folds Banked registers closed each time the panel opens", async () => {
        await click("#gdbg-banked-toggle");
        expect(panel.querySelectorAll(".gba-dbg-banked")).toHaveLength(5);
        view.opened();
        await view.render();
        expect(panel.querySelectorAll(".gba-dbg-banked")).toHaveLength(0);
    });

    it("goes to a memory address, keeps a bad one with Invalid, and nudges and picks regions", async () => {
        await type("#gdbg-mem-addr", "zz");
        await click("#gdbg-mem-go");
        expect((panel.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("zz");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid");
        await type("#gdbg-mem-addr", "4000");
        await enter("#gdbg-mem-addr");
        expect((panel.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("00004000");
        expect(panel.querySelector(".gba-dbg-error")).toBeNull();
        await click("#gdbg-mem-prev");
        await click("#gdbg-mem-next");
        expect(core.calls).toEqual(["nudge -16", "nudge 16"]);
        await choose("#gdbg-mem-region", "7");
        expect((panel.querySelector("#gdbg-mem-region") as HTMLSelectElement).value).toBe("7");
    });

    it("adds, edits, resizes and removes watches, keeping them for the game", async () => {
        await choose("#gdbg-watch-size", "32");
        await type("#gdbg-watch-addr", "3000000");
        await enter("#gdbg-watch-addr");
        expect(core.watches).toEqual([{ address: "3000000", size: 32, value: "= 00" }]);
        expect((panel.querySelector("#gdbg-watch-size") as HTMLSelectElement).value).toBe("8");
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBe("3000000");

        await type("#gdbg-watch-addr", "x");
        await click("#gdbg-watch-add");
        expect((panel.querySelector("#gdbg-watch-addr") as HTMLInputElement).value).toBe("x");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid");

        await type("[data-gdbg-watch-addr='0']", "q");
        await enter("[data-gdbg-watch-addr='0']");
        expect((panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("q");
        expect(panel.querySelectorAll(".gba-dbg-error")).toHaveLength(2);
        await type("[data-gdbg-watch-addr='0']", "3000004");
        await enter("[data-gdbg-watch-addr='0']");
        expect(core.watches[0].address).toBe("3000004");
        await choose("[data-gdbg-watch-size='0']", "16");
        expect(core.watches[0].size).toBe(16);
        await click("[data-gdbg-watch-remove='0']");
        expect(core.watches).toEqual([]);
    });

    it("leaves a watch row's typed address alone until Enter, so a click elsewhere still lands", async () => {
        core.watches = [{ address: "03000000", size: 8, value: "= 00" }];
        await view.render();
        const row = panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement;
        await type("[data-gdbg-watch-addr='0']", "3000004");
        row.dispatchEvent(new Event("change", { bubbles: true }));
        expect(panel.querySelector("[data-gdbg-watch-addr='0']")).toBe(row);
        expect(core.watches[0].address).toBe("03000000");
        await click("#gdbg-step-into");
        expect(core.calls).toEqual(["step_into"]);
        expect((panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("3000004");
    });

    it("keeps typing in the box it was in when the panel redraws", async () => {
        await click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.focus();
        await type("#gdbg-bp-value", "zz");
        await enter("#gdbg-bp-value");
        expect(document.activeElement?.id).toBe("gdbg-bp-value");
    });
});

describe("the GBA PPU viewer in the panel", () => {
    let viewer: GbaPpuViewerUi;

    /** A pointer event of `pointerType` at (x, y) in the element's own pixels. */
    async function point(selector: string, type: string, pointerType: string, x = 0, y = 0) {
        const el = panel.querySelector(selector) as HTMLElement;
        const event = new MouseEvent(type, { clientX: x, clientY: y, bubbles: true });
        Object.defineProperty(event, "pointerType", { value: pointerType });
        el.dispatchEvent(event);
        await settle();
    }

    /** Pictures laid out one screen pixel to a picture pixel, as jsdom lays out nothing. */
    function laidOut(selector: string, width: number, height: number) {
        (panel.querySelector(selector) as HTMLElement).getBoundingClientRect = () =>
            ({ left: 0, top: 0, width, height, right: width, bottom: height, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    }

    const readout = () => panel.querySelector("#gppu-readout")!.textContent;

    afterEach(() => vi.restoreAllMocks());

    beforeEach(async () => {
        vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
        viewer = newGbaPpuViewerUi();
        view = new GbaDebuggerView(panel, throughHost(core), "games/a.gba", storage, () => continued++, viewer);
        await view.render();
    });

    it("opens over the code with PPU Viewer lit, and closes again with it", async () => {
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
        await click("#gdbg-ppu");
        expect(viewer.open).toBe(true);
        expect(panel.querySelector(".gba-dbg-below .gppu-overlay")).not.toBeNull();
        expect(panel.querySelector("#gdbg-ppu")!.getAttribute("aria-pressed")).toBe("true");
        expect(panel.querySelector("#gppu-tab-tiles")!.getAttribute("aria-selected")).toBe("true");
        await click("#gdbg-ppu");
        expect(viewer.open).toBe(false);
        expect(panel.querySelector(".gppu-overlay")).toBeNull();
    });

    it("asks the core for the chosen pictures, and a step shows the new state with the choices kept", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-colours-256");
        expect(core.ppuAsked).toContain("tiles 1 true 0");
        await click("#gppu-tab-backgrounds");
        await click("#gppu-layer-2");
        expect(viewer).toMatchObject({ tab: "backgrounds", layer: 2, colours256: true });
        expect(core.ppuAsked).toContain("layer 2 0");
        core.ppu = { ...core.ppu, layer: 2, layer_info: "BG2: 128×128 · rotated/scaled · priority 0 · wraps" };
        await click("#gdbg-step-into");
        expect(core.calls).toEqual(["step_into"]);
        expect(panel.querySelector(".gppu-info")!.textContent).toBe("BG2: 128×128 · rotated/scaled · priority 0 · wraps");
        expect(panel.querySelector("#gppu-layer-2")!.getAttribute("aria-pressed")).toBe("true");
        expect(core.ppuAsked[core.ppuAsked.length - 2]).toBe("json 2 0 0 true 0");
    });

    it("steps the palette and picks frames, layers and sprites", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-pal-prev");
        expect(viewer.palette).toBe(31);
        await click("#gppu-pal-next");
        await click("#gppu-pal-next");
        expect(viewer.palette).toBe(1);
        await click("#gppu-tab-backgrounds");
        await click("#gppu-layer-3");
        expect(viewer.layer).toBe(0);
        core.ppu = { ...core.ppu, mode_label: "· Mode 4", layer: 2, frames: ["0 (on screen)", "1"] };
        await view.render();
        await click("#gppu-frame-1");
        expect(viewer.frame).toBe(1);
        await click("#gppu-tab-sprites");
        await click("[data-sprite='5']");
        expect(viewer.sprite).toBe(5);
        expect(panel.querySelector(".gppu-picked")!.getAttribute("data-sprite")).toBe("5");
        await click("#gppu-tab-palettes");
        expect(viewer.tab).toBe("palettes");
    });

    it("comes back as it was in a new panel sharing the page's choices, and keeps nothing in the browser", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-sprites");
        await click("[data-sprite='7']");
        const again = new GbaDebuggerView(panel, throughHost(core), "games/b.gba", storage, () => {}, viewer);
        await again.render();
        expect(panel.querySelector("#gppu-tab-sprites")!.getAttribute("aria-selected")).toBe("true");
        expect(panel.querySelector(".gppu-picked")!.getAttribute("data-sprite")).toBe("7");
        for (let i = 0; i < storage.length; i++) expect(storage.key(i) ?? "").not.toMatch(/ppu/i);
        expect(storage.getItem("neser.gbaPpuViewer")).toBeNull();
    });

    it("sizes the sprite grid by the squares the core draws", async () => {
        core.ppu = { ...core.ppu, sprite_cell: 32 };
        await click("#gdbg-ppu");
        await click("#gppu-tab-sprites");
        const grid = panel.querySelector("#gppu-sprites") as HTMLCanvasElement;
        expect([grid.width, grid.height]).toEqual([512, 256]);
        const detail = panel.querySelector("#gppu-sprite-detail") as HTMLCanvasElement;
        expect([detail.width, detail.height]).toEqual([32, 32]);
    });

    it("reads out the tile under the mouse, and forgets it when the mouse leaves", async () => {
        await click("#gdbg-ppu");
        expect(readout()).toBe("Point at a tile to read its address.");
        laidOut("#gppu-tiles-0", 256, 512);
        await point("#gppu-tiles-0", "pointermove", "mouse", 26 * 8 + 3, 2);
        expect(readout()).toBe("tile false 0 211 2");
        await point("#gppu-tiles-0", "pointerleave", "mouse");
        expect(readout()).toBe("Point at a tile to read its address.");
    });

    it("keeps a tapped tile's reading until the next tap", async () => {
        await click("#gdbg-ppu");
        laidOut("#gppu-tiles-1", 128, 128);
        await point("#gppu-tiles-1", "pointerdown", "touch", 64, 32);
        expect(readout()).toBe("tile false 1 128 64");
        await point("#gppu-tiles-1", "pointerleave", "touch");
        expect(readout()).toBe("tile false 1 128 64");
    });

    it("reads out a colour on hover or tap, keeping a tapped one", async () => {
        await click("#gdbg-ppu");
        await click("#gppu-tab-palettes");
        expect(readout()).toBe("Point at a colour to read its value.");
        await point(".gppu-swatch[data-bank='1'][data-palette='2'][data-colour='5']", "pointermove", "mouse");
        expect(readout()).toBe("colour 1 2 5");
        await point(".gppu-swatch[data-bank='1'][data-palette='2'][data-colour='5']", "pointerleave", "mouse");
        expect(readout()).toBe("Point at a colour to read its value.");
        await point(".gppu-swatch[data-bank='0'][data-palette='0'][data-colour='3']", "pointerdown", "touch");
        await point(".gppu-swatch[data-bank='0'][data-palette='0'][data-colour='3']", "pointerleave", "touch");
        expect(readout()).toBe("colour 0 0 3");
    });
});

describe("the GBA debugger view while a Run to is on its way", () => {
    let wait: RunToWait;
    const card = () => panel.querySelector(".gba-dbg-below > .dbg-wait-card");
    const title = () => card()?.querySelector(".dbg-wait-title")?.textContent;

    beforeEach(async () => {
        vi.useFakeTimers();
        wait = new RunToWait(panel, agreedWaitWords);
        view = new GbaDebuggerView(panel, throughHost(core), "games/a.gba", storage, () => continued++, newGbaPpuViewerUi(), wait);
        await view.render();
    });
    afterEach(() => vi.useRealTimers());

    it("shows the card half a second after Run to Timer, and keeps it through a redraw", async () => {
        await click("[data-gdbg-run='4']");
        expect(card()).toBeNull();
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(title()).toBe("Running to Timer…");
        await click("#gdbg-bp-toggle");
        expect(title()).toBe("Running to Timer…");
    });

    it("names each run-to's event", async () => {
        const names = ["Running to next frame…", null, "Running to VBlank…", "Running to HBlank…", "Running to Timer…"];
        for (const [i, name] of names.entries()) {
            await click(`[data-gdbg-run='${i}']`);
            vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
            expect(title() ?? null).toBe(name);
        }
    });

    it("gives Run to next scanline no card, and ends one that shows", async () => {
        await click("[data-gdbg-run='4']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        await click("[data-gdbg-run='1']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS * 2);
        expect(card()).toBeNull();
        expect(wait.waiting).toBe(false);
    });

    it("lets Step into and Step over take over", async () => {
        for (const step of ["#gdbg-step-into", "#gdbg-step-over"]) {
            await click("[data-gdbg-run='4']");
            vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
            await click(step);
            expect(card()).toBeNull();
            expect(wait.waiting).toBe(false);
        }
        expect(core.calls).toEqual(["run_to 4", "step_into", "run_to 4", "step_over"]);
    });
});

describe("an opening panel shows with its drawing (nr-99pa.9.6)", () => {
    it("is revealed once every answer is in, just before the drawing replaces what it held", async () => {
        panel.innerHTML = "the last game's panel";
        let heldWhenRevealed: string | null = null;
        await view.render(true, () => (heldWhenRevealed = panel.innerHTML));
        expect(heldWhenRevealed).toBe("the last game's panel");
        expect(panel.textContent).toContain("Disassembly — ARM");
    });

    it("is not revealed by a drawing that has nothing to draw", async () => {
        core.debugger_snapshot_json = () => "not json";
        let revealed = false;
        await view.render(true, () => (revealed = true));
        expect(revealed).toBe(false);
    });
});

describe("typing while the core answers (nr-99pa.9.6)", () => {
    /** Types into the box as it is now, without waiting for anything on its way. */
    function typeAtOnce(selector: string, text: string) {
        const input = panel.querySelector(selector) as HTMLInputElement;
        input.value = text;
        input.dispatchEvent(new Event("input", { bubbles: true }));
    }
    const pressEnterAtOnce = (selector: string) =>
        panel.querySelector(selector)!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));

    it("keeps a breakpoint typed while the last one was being added, and adds both", async () => {
        await click("#gdbg-bp-toggle");
        typeAtOnce("#gdbg-bp-value", "3000000");
        pressEnterAtOnce("#gdbg-bp-value");
        typeAtOnce("#gdbg-bp-value", "3000004");
        await settle();
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("3000004");
        await enter("#gdbg-bp-value");
        expect(core.breakpoints.map((b) => b.label)).toEqual(["PC 3000000", "PC 3000004"]);
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("");
    });

    it("keeps a watch typed while the last one was being added", async () => {
        typeAtOnce("#gdbg-watch-addr", "3000000");
        pressEnterAtOnce("#gdbg-watch-addr");
        typeAtOnce("#gdbg-watch-addr", "3000010");
        await settle();
        expect((panel.querySelector("#gdbg-watch-addr") as HTMLInputElement).value).toBe("3000010");
    });
});
