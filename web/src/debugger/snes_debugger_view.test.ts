/**
 * @vitest-environment jsdom
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SnesDebuggerView, type SnesDebuggerCore } from "./snes_debugger_view";
import { BREAKPOINTS_OPEN_STORAGE_KEY, snesDebugStorageKey, type SnesDebuggerSnapshot } from "./snes_debugger_panel";
import { BREAKPOINTS_OPEN_STORAGE_KEY as GBA_FOLD_KEY } from "./gba_debugger_panel";
import { RUN_TO_CARD_DELAY_MS, RunToWait } from "./run_to_wait";

/** A core that keeps breakpoints and watches as plain lists and records what it was asked. */
class FakeCore implements SnesDebuggerCore {
    calls: string[] = [];
    breakpoints: { label: string; enabled: boolean }[] = [];
    watches: { address: string; size: number; value: string }[] = [];
    noGame = false;
    restored = "";
    /** Whether the debugger holds the game; false stands for a game running under the panel. */
    held = true;

    is_debugger_open(): boolean { return this.held; }
    debugger_open() { this.held = true; this.calls.push("open"); }
    debugger_snapshot_json(): string {
        if (this.noGame) return "null";
        const snap: SnesDebuggerSnapshot = {
            heading: "Disassembly — emulation · A 8-bit · X/Y 8-bit",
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

    beforeEach(() => {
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
        new SnesDebuggerView(panel, core, "game.sfc", storage, () => continued++, wait);
    const click = (selector: string) => (panel.querySelector(selector) as HTMLElement).click();

    it("draws the SNES panel and hands Continue to the page", () => {
        const v = view();
        v.render();
        expect(panel.querySelector(".snes-dbg-reg-line")?.textContent).toBe("A:\u00a00000    X:\u00a00000    Y:\u00a00000");
        expect(panel.querySelector("#gdbg-ppu")).toBeNull();
        click("#gdbg-continue");
        expect(continued).toBe(1);
    });

    it("draws nothing while there is no game", () => {
        core.noGame = true;
        panel.innerHTML = "<p>before</p>";
        view().render();
        expect(panel.innerHTML).toBe("<p>before</p>");
    });

    it("steps and runs to through the core", () => {
        view().render();
        click("#gdbg-step-into");
        click("#gdbg-step-over");
        click("[data-gdbg-run='4']");
        expect(core.calls).toEqual(["step_into", "step_over", "run_to 4"]);
    });

    it("holds a running game before a run-to, and keeps showing the last stop (nr-fqll)", () => {
        view().render();
        const shown = panel.querySelector("#gdbg-continue");
        core.held = false;
        click("[data-gdbg-run='4']");
        expect(core.calls).toEqual(["open", "run_to 4"]);
        // The same elements: the panel was not drawn again with values from the middle of the run.
        expect(panel.querySelector("#gdbg-continue")).toBe(shown);
    });

    it("draws the panel again after a run-to pressed at a stop", () => {
        view().render();
        const shown = panel.querySelector("#gdbg-continue");
        click("[data-gdbg-run='0']");
        expect(core.calls).toEqual(["run_to 0"]);
        expect(panel.querySelector("#gdbg-continue")).not.toBe(shown);
    });

    it("keeps the game's breakpoints under the SNES key, and brings them back", () => {
        const v = view();
        v.render();
        click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "008124";
        box.dispatchEvent(new Event("input"));
        click("#gdbg-bp-add");
        expect(storage.getItem(snesDebugStorageKey("game.sfc"))).toBe("PC=008124");

        view().restore();
        expect(core.restored).toBe("PC=008124");
    });

    it("remembers the Breakpoints fold for SNES games on its own, apart from the GBA panel's", () => {
        storage.setItem(GBA_FOLD_KEY, "open");
        const v = view();
        expect(v.ui.breakpointsOpen).toBe(false);
        v.render();
        click("#gdbg-bp-toggle");
        expect(storage.getItem(BREAKPOINTS_OPEN_STORAGE_KEY)).toBe("open");
        expect(storage.getItem(GBA_FOLD_KEY)).toBe("open");
        expect(view().ui.breakpointsOpen).toBe(true);
    });

    it("shows Invalid value for a bad breakpoint, keeping what was typed", () => {
        view().render();
        click("#gdbg-bp-toggle");
        const box = panel.querySelector("#gdbg-bp-value") as HTMLInputElement;
        box.value = "1234567";
        box.dispatchEvent(new Event("input"));
        click("#gdbg-bp-add");
        expect((panel.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("1234567");
        expect(panel.querySelector(".gba-dbg-error")?.textContent).toBe("Invalid value");
    });

    it("puts the Running to IRQ card up after half a second, and a step takes it down", () => {
        vi.useFakeTimers();
        const wait = new RunToWait(panel, () => false);
        const v = view(wait);
        v.render();
        click("[data-gdbg-run='4']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-title")?.textContent).toBe("Running to IRQ…");
        expect(panel.querySelector(".dbg-wait-card p")?.textContent).toBe(
            "The game runs on until the next IRQ event or a breakpoint.",
        );
        click("#gdbg-step-into");
        expect(panel.querySelector(".dbg-wait-card")).toBeNull();
    });

    it("gives Run to next scanline its own card words", () => {
        vi.useFakeTimers();
        const wait = new RunToWait(panel, () => true);
        view(wait).render();
        click("[data-gdbg-run='1']");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS + 1);
        expect(panel.querySelector(".dbg-wait-title")?.textContent).toBe("Running to next scanline…");
        expect(panel.querySelector(".dbg-wait-paused")?.textContent).toBe("Paused");
    });
});
