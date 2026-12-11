// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { GbDebuggerView, type GbDebuggerHooks } from "./gb_debugger_view";
import { writeGbDebuggerGame } from "./gb_debugger_storage";
import { newGbPpuViewerUi } from "./gb_ppu_viewer";
import { RunToWait } from "./run_to_wait";
import { agreedWaitWords } from "./run_to_wait_fixture";
import { settle, throughHost } from "./through_host_fixture";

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
    const view = new GbDebuggerView(panel, throughHost(core) as never, "game.gb", kept, hooks, newGbPpuViewerUi(), wait);
    return { panel, core, hooks, wait, view };
}

describe("the Game Boy debugger view", () => {
    it("hands the game's kept breakpoints and watches back to the core", async () => {
        const kept = storage();
        writeGbDebuggerGame(kept, "game.gb", { breakpoints: "frame 61", watches: "watch 0xFF40" });
        const { view, core } = setUp(kept);
        await view.restore();
        expect(core.debugger_restore).toHaveBeenCalledWith("frame 61", "watch 0xFF40");
    });

    it("leaves the core alone when nothing is kept", async () => {
        const { view, core } = setUp();
        await view.restore();
        expect(core.debugger_restore).not.toHaveBeenCalled();
    });

    it("draws the panel from the core's snapshot and hands Continue and the steps to the page", async () => {
        const { view, panel, hooks } = setUp();
        await view.render();
        expect(panel.textContent).toContain("Frame: 7");
        panel.querySelector<HTMLElement>("#dbg-continue")!.click();
        await settle();
        panel.querySelector<HTMLElement>("#dbg-step-over")!.click();
        await settle();
        panel.querySelector<HTMLElement>("#dbg-step-into")!.click();
        await settle();
        expect(hooks.continueRun).toHaveBeenCalledOnce();
        expect(hooks.stepOver).toHaveBeenCalledOnce();
        expect(hooks.stepInto).toHaveBeenCalledOnce();
    });

    it("keeps the game's breakpoints and watches in the browser when one is removed", async () => {
        const kept = storage();
        const { view, panel, core } = setUp(kept);
        core.debugger_snapshot_json.mockReturnValue(JSON.stringify({ ...SNAPSHOT, breakpoints: [{ text: "FRM=61", enabled: true }] }));
        await view.render();
        panel.querySelector<HTMLElement>("#dbg-gb-bp-rm-0")!.click();
        await settle();
        expect(core.debugger_breakpoint_remove).toHaveBeenCalledWith(0);
        expect(JSON.parse(kept.getItem("neser.gbDebugger.game.game.gb")!)).toEqual({ breakpoints: "frame 61", watches: "watch 0xFF40" });
    });

    it("leaves the breakpoints alone while the game runs, as the core says through the host", async () => {
        const { view, panel, core } = setUp();
        core.debugger_snapshot_json.mockReturnValue(JSON.stringify({ ...SNAPSHOT, breakpoints: [{ text: "FRM=61", enabled: true }] }));
        await view.render();
        core.release();
        panel.querySelector<HTMLElement>("#dbg-gb-bp-rm-0")!.click();
        await settle();
        expect(core.debugger_breakpoint_remove).not.toHaveBeenCalled();
    });

    it("closes the PPU viewer with the panel", async () => {
        const { view, panel, core } = setUp();
        await view.render();
        panel.querySelector<HTMLElement>("#dbg-toggle-ppu-viewer")!.click();
        await settle();
        expect(core.debugger_ppu_info_json).toHaveBeenCalledOnce();
        await view.closed();
        await view.render();
        expect(core.debugger_ppu_info_json).toHaveBeenCalledOnce();
    });

    it("holds a running game for a Run to, waits for it and lets the page run on", async () => {
        const { view, panel, core, hooks, wait } = setUp();
        await view.render();
        core.release();
        panel.querySelector<HTMLElement>("#dbg-run-next-frame")!.click();
        await settle();
        expect(core.debugger_open).toHaveBeenCalledOnce();
        expect(core.debugger_run_to_next_frame).toHaveBeenCalledOnce();
        expect(wait.waiting).toBe(true);
        expect(hooks.resume).toHaveBeenCalledOnce();
        wait.end();
    });
});

describe("an opening Game Boy panel shows with its drawing (nr-99pa.9.6)", () => {
    it("is revealed once every answer is in, just before the drawing replaces what it held", async () => {
        const { view, panel, core } = setUp();
        panel.innerHTML = "the last game's panel";
        let heldWhenRevealed: string | null = null;
        await view.render(true, () => {
            heldWhenRevealed = panel.innerHTML;
            expect(core.debugger_memory).toHaveBeenCalled();
        });
        expect(heldWhenRevealed).toBe("the last game's panel");
        expect(panel.textContent).toContain("Frame: 7");
    });

    it("is not revealed by a drawing that has nothing to draw", async () => {
        const { view, core } = setUp();
        core.debugger_snapshot_json.mockReturnValue("not json");
        let revealed = false;
        await view.render(true, () => (revealed = true));
        expect(revealed).toBe(false);
    });
});

describe("typing in the Game Boy panel while the core answers (nr-99pa.9.6)", () => {
    it("keeps a breakpoint typed while the last one was being added", async () => {
        const { view, panel, core } = setUp();
        const added: string[] = [];
        Object.assign(core, { debugger_breakpoint_add: vi.fn((_kind: string, value: string) => (added.push(value), true)) });
        await view.render();
        const box = () => panel.querySelector<HTMLInputElement>("#dbg-gb-bp-value")!;
        const typeAtOnce = (text: string) => {
            box().value = text;
            box().dispatchEvent(new Event("input", { bubbles: true }));
        };
        typeAtOnce("61");
        box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
        typeAtOnce("62");
        await settle();
        expect(added).toEqual(["61"]);
        expect(box().value).toBe("62");
    });
});
