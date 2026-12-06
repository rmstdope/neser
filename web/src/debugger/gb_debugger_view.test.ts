// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { GbDebuggerView, type GbDebuggerCore, type GbDebuggerHooks } from "./gb_debugger_view";
import { writeGbDebuggerGame } from "./gb_debugger_storage";
import { newGbPpuViewerUi } from "./gb_ppu_viewer";
import { RunToWait } from "./run_to_wait";
import { agreedWaitWords } from "./run_to_wait_fixture";

const SNAPSHOT = {
    regs: {
        af: 0, bc: 0, de: 0, hl: 0, sp: 0, pc: 0x100, z: false, n: false, h: false, c: false,
        cycles: 0, frame: 7, scanline: 0, dot: 0, ime: false, halted: false,
    },
    disasm: [], trace: [], breakpoints: [], watches: [], stack: [], hit: null,
};

function fakeCore() {
    let held = true;
    return {
        is_debugger_open: vi.fn(() => held),
        debugger_open: vi.fn(() => { held = true; }),
        debugger_continue: vi.fn(() => { held = false; }),
        debugger_run_to_next_frame: vi.fn(() => { held = false; }),
        debugger_snapshot_json: vi.fn(() => JSON.stringify(SNAPSHOT)),
        debugger_memory: vi.fn(() => new Uint8Array(0x80)),
        debugger_ppu_info_json: vi.fn(() => "not json"),
        debugger_restore: vi.fn(),
        debugger_saved_breakpoints: vi.fn(() => "frame 61"),
        debugger_saved_watches: vi.fn(() => "watch 0xFF40"),
        debugger_breakpoint_remove: vi.fn(),
        release: () => { held = false; },
    };
}

function storage(): Storage {
    const items = new Map<string, string>();
    return {
        getItem: (key: string) => items.get(key) ?? null,
        setItem: (key: string, value: string) => void items.set(key, value),
    } as Storage;
}

function setUp(kept = storage()) {
    const panel = document.createElement("div");
    const core = fakeCore();
    const hooks: GbDebuggerHooks = {
        continueRun: vi.fn(), stepOver: vi.fn(), stepInto: vi.fn(), running: () => true, resume: vi.fn(),
    };
    const wait = new RunToWait(panel, agreedWaitWords);
    const view = new GbDebuggerView(panel, core as unknown as GbDebuggerCore, "game.gb", kept, hooks, newGbPpuViewerUi(), wait);
    return { panel, core, hooks, wait, view };
}

describe("the Game Boy debugger view", () => {
    it("hands the game's kept breakpoints and watches back to the core", () => {
        const kept = storage();
        writeGbDebuggerGame(kept, "game.gb", { breakpoints: "frame 61", watches: "watch 0xFF40" });
        const { view, core } = setUp(kept);
        view.restore();
        expect(core.debugger_restore).toHaveBeenCalledWith("frame 61", "watch 0xFF40");
    });

    it("leaves the core alone when nothing is kept", () => {
        const { view, core } = setUp();
        view.restore();
        expect(core.debugger_restore).not.toHaveBeenCalled();
    });

    it("draws the panel from the core's snapshot and hands Continue and the steps to the page", () => {
        const { view, panel, hooks } = setUp();
        view.render();
        expect(panel.textContent).toContain("Frame: 7");
        panel.querySelector<HTMLElement>("#dbg-continue")!.click();
        panel.querySelector<HTMLElement>("#dbg-step-over")!.click();
        panel.querySelector<HTMLElement>("#dbg-step-into")!.click();
        expect(hooks.continueRun).toHaveBeenCalledOnce();
        expect(hooks.stepOver).toHaveBeenCalledOnce();
        expect(hooks.stepInto).toHaveBeenCalledOnce();
    });

    it("keeps the game's breakpoints and watches in the browser when one is removed", () => {
        const kept = storage();
        const { view, panel, core } = setUp(kept);
        core.debugger_snapshot_json.mockReturnValue(JSON.stringify({ ...SNAPSHOT, breakpoints: [{ text: "FRM=61", enabled: true }] }));
        view.render();
        panel.querySelector<HTMLElement>("#dbg-gb-bp-rm-0")!.click();
        expect(core.debugger_breakpoint_remove).toHaveBeenCalledWith(0);
        expect(JSON.parse(kept.getItem("neser.gbDebugger.game.game.gb")!)).toEqual({ breakpoints: "frame 61", watches: "watch 0xFF40" });
    });

    it("closes the PPU viewer with the panel", () => {
        const { view, panel, core } = setUp();
        view.render();
        panel.querySelector<HTMLElement>("#dbg-toggle-ppu-viewer")!.click();
        expect(core.debugger_ppu_info_json).toHaveBeenCalledOnce();
        view.closed();
        view.render();
        expect(core.debugger_ppu_info_json).toHaveBeenCalledOnce();
    });

    it("holds a running game for a Run to, waits for it and lets the page run on", () => {
        const { view, panel, core, hooks, wait } = setUp();
        view.render();
        core.release();
        panel.querySelector<HTMLElement>("#dbg-run-next-frame")!.click();
        expect(core.debugger_open).toHaveBeenCalledOnce();
        expect(core.debugger_run_to_next_frame).toHaveBeenCalledOnce();
        expect(wait.waiting).toBe(true);
        expect(hooks.resume).toHaveBeenCalledOnce();
        wait.end();
    });
});
