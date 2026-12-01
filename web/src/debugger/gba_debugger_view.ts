// The GBA debugger panel at work (nr-f5at.3): draws it from the core's snapshot, wires its
// buttons and boxes to the core, and keeps the game's breakpoints and watches in this browser.
// The page decides when the panel shows; Continue/Pause is handed back to it, since whether the
// game runs or stops is the page's (nr-fqll).

import {
    buildGbaDebuggerHtml,
    newGbaPanelUi,
    readBreakpointsOpen,
    readGbaDebugText,
    writeBreakpointsOpen,
    writeGbaDebugText,
    type GbaDebuggerSnapshot,
    type GbaPanelUi,
} from "./gba_debugger_panel";
import { buildGbaPpuViewerHtml, newGbaPpuViewerUi, type GbaPpuViewerUi } from "./gba_ppu_viewer";
import { drawGbaPpuViewer, readGbaPpuInfo, type GbaPpuViewerCore } from "./gba_ppu_viewer_view";
import type { RunToEvent, RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmGba`. */
export type GbaDebuggerCore = GbaPpuViewerCore & {
    is_debugger_open(): boolean;
    debugger_open(): void;
    debugger_snapshot_json(): string;
    debugger_step_into(): void;
    debugger_step_over(): void;
    debugger_run_to(button: number): void;
    debugger_add_breakpoint(kind: number, value: string): boolean;
    debugger_remove_breakpoint(index: number): void;
    debugger_set_breakpoint_enabled(index: number, enabled: boolean): void;
    debugger_memory_go(address: string): boolean;
    debugger_memory_nudge(delta: number): void;
    debugger_memory_pick_region(index: number): void;
    debugger_watch_add(address: string, bits: number): boolean;
    debugger_watch_update(index: number, address: string): boolean;
    debugger_watch_set_size(index: number, bits: number): void;
    debugger_watch_remove(index: number): void;
    debugger_saved_text(): string;
    debugger_restore_text(text: string): void;
};

type PanelStorage = Pick<Storage, "getItem" | "setItem" | "removeItem"> | null;

/** The data attributes a control is found by again after a redraw. */
const KEYED = ["data-gdbg-watch-addr", "data-gdbg-watch-size", "data-gdbg-bp-enable"];

/** What each run-to button (by its index) waits for; Run to next scanline gets no card. */
const RUN_TO_EVENTS: (RunToEvent | null)[] = ["frame", null, "vblank", "hblank", "timer"];

export class GbaDebuggerView {
    readonly ui: GbaPanelUi;

    constructor(
        private readonly panel: HTMLElement,
        private readonly core: GbaDebuggerCore,
        private readonly romName: string,
        private readonly storage: PanelStorage,
        private readonly continueRun: () => void,
        /** The PPU viewer's choices; the page keeps one for every GBA game until it reloads. */
        readonly viewer: GbaPpuViewerUi = newGbaPpuViewerUi(),
        /** The page's waiting card: a run-to starts it, a step ends it (nr-8q1n). */
        private readonly runToWait: RunToWait | null = null,
    ) {
        this.ui = newGbaPanelUi(readBreakpointsOpen(storage));
    }

    /** Brings back the breakpoints and watches kept for this game. */
    restore(): void {
        const text = readGbaDebugText(this.storage, this.romName);
        if (text !== "") this.core.debugger_restore_text(text);
    }

    /** The panel opens: Banked registers start folded. */
    opened(): void {
        this.ui.bankedOpen = false;
    }

    render(): void {
        let snap: GbaDebuggerSnapshot;
        try {
            snap = JSON.parse(this.core.debugger_snapshot_json());
        } catch {
            return;
        }
        const info = this.viewer.open ? readGbaPpuInfo(this.core, this.viewer) : null;
        const focused = this.focusedSelector();
        const viewerScroll = this.panel.querySelector(".gppu-body")?.scrollTop ?? 0;
        this.panel.innerHTML = buildGbaDebuggerHtml(snap, this.ui, info ? buildGbaPpuViewerHtml(info, this.viewer) : null);
        this.wire();
        if (info) {
            const body = this.panel.querySelector(".gppu-body");
            if (body) body.scrollTop = viewerScroll;
            drawGbaPpuViewer(this.panel, this.core, this.viewer, info, () => this.render());
        }
        if (focused) (this.panel.querySelector(focused) as HTMLElement | null)?.focus();
        this.scrollToCurrent();
        this.runToWait?.decorate();
    }

    /**
     * A run-to button pressed: its card, if it gets one, shows after its own half second. Pressed
     * while the game runs, the game is held first, since the core runs to an event only from a stop
     * (nr-fqll); it then runs on from wherever it was.
     */
    private runTo(index: number): void {
        if (!this.core.is_debugger_open()) this.core.debugger_open();
        this.core.debugger_run_to(index);
        const event = RUN_TO_EVENTS[index] ?? null;
        if (event === null) this.runToWait?.end();
        else this.runToWait?.start(event);
    }

    private focusedSelector(): string | null {
        const active = this.panel.ownerDocument.activeElement;
        if (!(active instanceof HTMLElement) || !this.panel.contains(active)) return null;
        if (active.id) return `#${active.id}`;
        const key = KEYED.find((name) => active.hasAttribute(name));
        return key ? `[${key}="${active.getAttribute(key)}"]` : null;
    }

    /** The current instruction in the middle of the code, and the newest traced at the bottom. */
    private scrollToCurrent(): void {
        const code = this.panel.querySelector("#gdbg-disasm") as HTMLElement | null;
        const current = code?.querySelector(".disasm-current") as HTMLElement | null;
        if (code && current) {
            code.scrollTop = current.offsetTop - code.offsetTop - (code.clientHeight - current.offsetHeight) / 2;
        }
        const trace = this.panel.querySelector("#gdbg-trace") as HTMLElement | null;
        if (trace) trace.scrollTop = trace.scrollHeight;
    }

    private save(): void {
        writeGbaDebugText(this.storage, this.romName, this.core.debugger_saved_text());
    }

    /** Runs `action` and draws the panel again. */
    private then(action: () => void): () => void {
        return () => {
            action();
            this.render();
        };
    }

    private wire(): void {
        const on = (selector: string, event: string, handler: (el: HTMLElement, e: Event) => void) => {
            this.panel.querySelectorAll(selector).forEach((el) =>
                el.addEventListener(event, (e) => handler(el as HTMLElement, e)),
            );
        };
        const click = (selector: string, action: (el: HTMLElement) => void) =>
            on(selector, "click", (el) => {
                action(el);
                this.render();
            });
        const onEnter = (selector: string, action: () => void) =>
            on(selector, "keydown", (_, e) => {
                if ((e as KeyboardEvent).key === "Enter") this.then(action)();
            });
        const index = (el: HTMLElement, name: string) => Number(el.getAttribute(name));
        const value = (el: HTMLElement) => (el as HTMLInputElement).value;

        on("#gdbg-continue", "click", () => this.continueRun());
        // A step or run-to pressed while a run-to is on its way takes over from it.
        click("#gdbg-step-over", () => {
            this.runToWait?.end();
            this.core.debugger_step_over();
        });
        click("#gdbg-step-into", () => {
            this.runToWait?.end();
            this.core.debugger_step_into();
        });
        click("[data-gdbg-run]", (el) => this.runTo(index(el, "data-gdbg-run")));
        click("#gdbg-ppu", () => (this.viewer.open = !this.viewer.open));

        // Breakpoints
        click("#gdbg-bp-toggle", () => {
            this.ui.breakpointsOpen = !this.ui.breakpointsOpen;
            writeBreakpointsOpen(this.storage, this.ui.breakpointsOpen);
        });
        on("#gdbg-bp-kind", "change", (el) => (this.ui.bpKind = Number(value(el))));
        on("#gdbg-bp-value", "input", (el) => (this.ui.bpValue = value(el)));
        const addBreakpoint = () => {
            const ok = this.core.debugger_add_breakpoint(this.ui.bpKind, this.ui.bpValue);
            this.ui.bpError = !ok;
            if (ok) {
                this.ui.bpValue = "";
                this.save();
            }
        };
        click("#gdbg-bp-add", addBreakpoint);
        onEnter("#gdbg-bp-value", addBreakpoint);
        on("[data-gdbg-bp-enable]", "change", (el) => {
            this.core.debugger_set_breakpoint_enabled(index(el, "data-gdbg-bp-enable"), (el as HTMLInputElement).checked);
            this.save();
            this.render();
        });
        click("[data-gdbg-bp-remove]", (el) => {
            this.core.debugger_remove_breakpoint(index(el, "data-gdbg-bp-remove"));
            this.save();
        });

        // Registers
        click("#gdbg-banked-toggle", () => (this.ui.bankedOpen = !this.ui.bankedOpen));

        // Memory: the address box shows the view's address again after any move.
        const moved = () => {
            this.ui.memInput = null;
            this.ui.memError = false;
        };
        on("#gdbg-mem-addr", "input", (el) => (this.ui.memInput = value(el)));
        const go = () => {
            const typed = this.ui.memInput ?? "";
            if (this.core.debugger_memory_go(typed)) {
                moved();
            } else {
                this.ui.memInput = typed;
                this.ui.memError = true;
            }
        };
        click("#gdbg-mem-go", go);
        onEnter("#gdbg-mem-addr", go);
        click("#gdbg-mem-prev", () => {
            this.core.debugger_memory_nudge(-16);
            moved();
        });
        click("#gdbg-mem-next", () => {
            this.core.debugger_memory_nudge(16);
            moved();
        });
        on("#gdbg-mem-region", "change", this.then(() => {
            const select = this.panel.querySelector("#gdbg-mem-region") as HTMLSelectElement;
            this.core.debugger_memory_pick_region(Number(select.value));
            moved();
        }));

        // Memory Watch. A row's address is kept as typed and acts on Enter, as the NES panel's
        // does: acting when the box loses focus would redraw the panel under a button mid-click.
        on("[data-gdbg-watch-addr]", "input", (el) => {
            this.ui.watchRowInputs.set(index(el, "data-gdbg-watch-addr"), value(el));
        });
        on("[data-gdbg-watch-addr]", "keydown", (el, e) => {
            if ((e as KeyboardEvent).key !== "Enter") return;
            const i = index(el, "data-gdbg-watch-addr");
            if (this.core.debugger_watch_update(i, value(el))) {
                this.ui.watchRowInputs.delete(i);
                this.ui.watchRowErrors.delete(i);
                this.save();
            } else {
                this.ui.watchRowErrors.add(i);
            }
            this.render();
        });
        on("[data-gdbg-watch-size]", "change", (el) => {
            this.core.debugger_watch_set_size(index(el, "data-gdbg-watch-size"), Number(value(el)));
            this.save();
            this.render();
        });
        click("[data-gdbg-watch-remove]", (el) => {
            this.core.debugger_watch_remove(index(el, "data-gdbg-watch-remove"));
            // The rows below move up, so what was typed in them no longer lines up.
            this.ui.watchRowInputs.clear();
            this.ui.watchRowErrors.clear();
            this.save();
        });
        on("#gdbg-watch-addr", "input", (el) => (this.ui.watchAddInput = value(el)));
        on("#gdbg-watch-size", "change", (el) => (this.ui.watchAddSize = Number(value(el))));
        const addWatch = () => {
            const ok = this.core.debugger_watch_add(this.ui.watchAddInput, this.ui.watchAddSize);
            this.ui.watchAddError = !ok;
            if (ok) {
                this.ui.watchAddInput = "";
                this.ui.watchAddSize = 8;
                this.save();
            }
        };
        click("#gdbg-watch-add", addWatch);
        onEnter("#gdbg-watch-addr", addWatch);
    }
}
