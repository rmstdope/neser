/**
 * @vitest-environment jsdom
 */
import { beforeEach, describe, expect, it } from "vitest";
import { GbaDebuggerView, type GbaDebuggerCore } from "./gba_debugger_view";
import { gbaDebugStorageKey, type GbaDebuggerSnapshot } from "./gba_debugger_panel";

/** A core that keeps breakpoints and watches as plain lists and records what it was asked. */
class FakeCore implements GbaDebuggerCore {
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

function click(selector: string) {
    (panel.querySelector(selector) as HTMLElement).click();
}

function type(selector: string, text: string) {
    const input = panel.querySelector(selector) as HTMLInputElement;
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
}

function enter(selector: string) {
    panel.querySelector(selector)!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
}

function choose(selector: string, value: string) {
    const select = panel.querySelector(selector) as HTMLSelectElement | HTMLInputElement;
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
}

beforeEach(() => {
    document.body.innerHTML = `<div id="panel"></div>`;
    panel = document.getElementById("panel")!;
    core = new FakeCore();
    storage = memoryStorage();
    continued = 0;
    view = new GbaDebuggerView(panel, core, "games/a.gba", storage, () => continued++);
    view.render();
});

describe("the GBA debugger view", () => {
    it("brings back the game's kept breakpoints and watches", () => {
        storage.setItem(gbaDebugStorageKey("games/a.gba"), "pc 0x08000124 enabled");
        const again = new GbaDebuggerView(panel, core, "games/a.gba", storage, () => {});
        again.restore();
        expect(core.restored).toBe("pc 0x08000124 enabled");
    });

    it("passes Continue to the page and the steps and run-to buttons to the core", () => {
        click("#gdbg-continue");
        expect(continued).toBe(1);
        click("#gdbg-step-over");
        click("#gdbg-step-into");
        click("[data-gdbg-run='3']");
        expect(core.calls).toEqual(["step_over", "step_into", "run_to 3"]);
    });

    it("opens and folds the Breakpoints row and remembers it for every game", () => {
        click("#gdbg-bp-toggle");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▾ Breakpoints (0)");
        expect(new GbaDebuggerView(panel, core, "games/b.gba", storage, () => {}).ui.breakpointsOpen).toBe(true);
        click("#gdbg-bp-toggle");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▸ Breakpoints (0)");
        expect(new GbaDebuggerView(panel, core, "games/b.gba", storage, () => {}).ui.breakpointsOpen).toBe(false);
    });

    it("adds a breakpoint with Add or Enter, keeps a bad value with Invalid value, and keeps the list", () => {
        click("#gdbg-bp-toggle");
        choose("#gdbg-bp-kind", "2");
        type("#gdbg-bp-value", "3007FF0");
        click("#gdbg-bp-add");
        expect(panel.querySelector("#gdbg-bp-toggle")!.textContent).toBe("▾ Breakpoints (1)");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("");
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBe("Write 3007FF0");

        type("#gdbg-bp-value", "nope!");
        enter("#gdbg-bp-value");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("nope!");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid value");
        expect(core.breakpoints).toHaveLength(1);

        type("#gdbg-bp-value", "8000124");
        enter("#gdbg-bp-value");
        expect(panel.querySelector(".gba-dbg-error")).toBeNull();
        expect(core.breakpoints).toHaveLength(2);
    });

    it("turns a breakpoint off and removes it, keeping the list each time", () => {
        core.breakpoints = [{ label: "PC 08000124", enabled: true }];
        click("#gdbg-bp-toggle");
        (panel.querySelector("[data-gdbg-bp-enable='0']") as HTMLInputElement).click();
        expect(core.breakpoints[0].enabled).toBe(false);
        click("[data-gdbg-bp-remove='0']");
        expect(core.breakpoints).toEqual([]);
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBeNull();
    });

    it("folds Banked registers closed each time the panel opens", () => {
        click("#gdbg-banked-toggle");
        expect(panel.querySelectorAll(".gba-dbg-banked")).toHaveLength(5);
        view.opened();
        view.render();
        expect(panel.querySelectorAll(".gba-dbg-banked")).toHaveLength(0);
    });

    it("goes to a memory address, keeps a bad one with Invalid, and nudges and picks regions", () => {
        type("#gdbg-mem-addr", "zz");
        click("#gdbg-mem-go");
        expect((panel.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("zz");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid");
        type("#gdbg-mem-addr", "4000");
        enter("#gdbg-mem-addr");
        expect((panel.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("00004000");
        expect(panel.querySelector(".gba-dbg-error")).toBeNull();
        click("#gdbg-mem-prev");
        click("#gdbg-mem-next");
        expect(core.calls).toEqual(["nudge -16", "nudge 16"]);
        choose("#gdbg-mem-region", "7");
        expect((panel.querySelector("#gdbg-mem-region") as HTMLSelectElement).value).toBe("7");
    });

    it("adds, edits, resizes and removes watches, keeping them for the game", () => {
        choose("#gdbg-watch-size", "32");
        type("#gdbg-watch-addr", "3000000");
        enter("#gdbg-watch-addr");
        expect(core.watches).toEqual([{ address: "3000000", size: 32, value: "= 00" }]);
        expect((panel.querySelector("#gdbg-watch-size") as HTMLSelectElement).value).toBe("8");
        expect(storage.getItem(gbaDebugStorageKey("games/a.gba"))).toBe("3000000");

        type("#gdbg-watch-addr", "x");
        click("#gdbg-watch-add");
        expect((panel.querySelector("#gdbg-watch-addr") as HTMLInputElement).value).toBe("x");
        expect(panel.querySelector(".gba-dbg-error")!.textContent).toBe("Invalid");

        type("[data-gdbg-watch-addr='0']", "q");
        enter("[data-gdbg-watch-addr='0']");
        expect((panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("q");
        expect(panel.querySelectorAll(".gba-dbg-error")).toHaveLength(2);
        type("[data-gdbg-watch-addr='0']", "3000004");
        enter("[data-gdbg-watch-addr='0']");
        expect(core.watches[0].address).toBe("3000004");
        choose("[data-gdbg-watch-size='0']", "16");
        expect(core.watches[0].size).toBe(16);
        click("[data-gdbg-watch-remove='0']");
        expect(core.watches).toEqual([]);
    });

    it("leaves a watch row's typed address alone until Enter, so a click elsewhere still lands", () => {
        core.watches = [{ address: "03000000", size: 8, value: "= 00" }];
        view.render();
        const row = panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement;
        type("[data-gdbg-watch-addr='0']", "3000004");
        row.dispatchEvent(new Event("change", { bubbles: true }));
        expect(panel.querySelector("[data-gdbg-watch-addr='0']")).toBe(row);
        expect(core.watches[0].address).toBe("03000000");
        click("#gdbg-step-into");
        expect(core.calls).toEqual(["step_into"]);
        expect((panel.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("3000004");
    });

    it("keeps typing in the box it was in when the panel redraws", () => {
        click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.focus();
        type("#gdbg-bp-value", "zz");
        enter("#gdbg-bp-value");
        expect(document.activeElement?.id).toBe("gdbg-bp-value");
    });
});
