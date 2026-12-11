// The browser's CPU debugger panel at work, for every console that has it (the GBA's, nr-f5at.3,
// and the SNES's, nr-hhfy.3): draws it from the core's snapshot, wires its buttons and boxes to
// the core, and keeps the game's breakpoints and watches in this browser. The core is reached
// through the game host (nr-99pa.9.4), so every call is answered later: a drawing asks for
// everything it shows first and only then replaces the panel, so it is never drawn half-way. A console's view adds
// its own markup and controls through the hooks. The page decides when the panel shows;
// Continue/Pause is handed back to it, since whether the game runs or stops is the page's (nr-fqll).

import { writeDebugText, writeFoldOpen, readDebugText, type CpuPanelUi } from "./cpu_debugger_panel";
import type { HostDebugger } from "../host/game_host";
import type { RunToEvent, RunToWait } from "./run_to_wait";

/** What every console's panel asks of its core (`WasmGba`, `WasmSnes`), each call through the game host. */
export type CpuDebuggerCore = {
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

/** What the page asks of a core whose console has this panel, through the game host. */
export type CpuPanelCore = HostDebugger<{
    is_debugger_open(): boolean;
    debugger_open(): void;
    debugger_continue(): void;
    debugger_step_over(): void;
    debugger_step_into(): void;
    /** Does nothing on a console whose panel keeps nothing in the browser (the NES). */
    debugger_restore_text(text: string): void;
}>;

/**
 * The one rule before any Run to, on every console: a running game is held first, since the core
 * runs to an event only from a stop and only opening the debugger turns its CPU Trace on
 * (nr-fqll). Returns whether the game was held already.
 */
export async function holdBeforeRunTo(
    core: Pick<CpuPanelCore, "is_debugger_open" | "debugger_open">,
    hold: () => Promise<void> = () => core.debugger_open(),
): Promise<boolean> {
    const held = await core.is_debugger_open();
    if (!held) await hold();
    return held;
}

/**
 * Leaving the game, or sharing it: the core lets the game run. A run-to or step over still on its
 * way leaves the panel closed but its stop armed, so this continues whether or not the panel is open.
 */
export function letGameRun(core: CpuPanelCore): Promise<void> {
    return core.debugger_continue();
}

/**
 * Playing together begins: nothing of this side's debugger may stop the shared game here only. Kept
 * breakpoints stay kept in the browser; the page brings them back when playing together ends.
 */
export async function setAsideForSharedGame(core: CpuPanelCore): Promise<void> {
    await letGameRun(core);
    await core.debugger_restore_text("");
}

/** What the page does with a console's panel. */
export interface CpuPanelView {
    /**
     * Draws the panel once the core has answered; `opening` when it was hidden until now. `reveal`,
     * when given, is called once every answer is in, just before the drawing replaces the panel's
     * content, so an opening panel shows with its drawing (nr-99pa.9.6); a drawing with nothing to
     * draw calls none.
     */
    render(opening?: boolean, reveal?: () => void): Promise<void>;
    opened(): void;
    /** The panel closes; the next opening starts afresh where the console says so. */
    closed(): Promise<void>;
    restore(): Promise<void>;
}

export type PanelStorage = Pick<Storage, "getItem" | "setItem" | "removeItem"> | null;

/** What tells one console's panel from another's. */
export type CpuPanelSpec<Ui extends CpuPanelUi> = {
    ui: Ui;
    /** Where whether the Breakpoints row was left open is kept, for every game of the console. */
    foldKey: string;
    /** Where this game's breakpoints and watches are kept. */
    debugKey: string;
    /** What each run-to button (by its index) waits for; null gets no card. */
    runToEvents: (RunToEvent | null)[];
    ppuViewer?: PpuViewerPanel;
};

/**
 * A console's PPU viewer over the panel's code and registers, toggled by `#gdbg-ppu`.
 */
export type PpuViewerPanel = {
    /** Whether it is open; the page keeps it, so it is as left when the panel comes back. */
    ui: { open: boolean };
    /** The viewer as the game stands now, pictures included, or null when the core has nothing to show. */
    read(): Promise<{
        html: string;
        /** Draws its pictures and wires it once its markup is on the panel. */
        draw(panel: HTMLElement, redraw: () => void): void;
    } | null>;
};

/** A control's handler wiring, handed to a console's own controls. */
export type Wiring = {
    on(selector: string, event: string, handler: (el: HTMLElement, e: Event) => void): void;
    /** `action` is done, then the panel is drawn again. */
    click(selector: string, action: (el: HTMLElement) => unknown): void;
};

/** The part of an open PPU viewer that scrolls. */
const PPU_BODY = ".gppu-body";
/** The open Breakpoints list, which scrolls after about six rows. */
const BP_LIST = ".gba-dbg-bp-list";

/** The data attributes a control is found by again after a redraw. */
const KEYED = ["data-gdbg-watch-addr", "data-gdbg-watch-size", "data-gdbg-bp-enable"];

export abstract class CpuDebuggerView<Ui extends CpuPanelUi, Snap> implements CpuPanelView {
    /** What the person opened or typed on the view drawn now (`uiFor`). */
    ui: Ui;
    private readonly foldKey: string;
    private readonly debugKey: string;
    private readonly runToEvents: (RunToEvent | null)[];
    private readonly ppuViewer: PpuViewerPanel | null;
    /** A breakpoint was just added: the next drawing scrolls the list to its end. */
    private bpAdded = false;

    constructor(
        protected readonly panel: HTMLElement,
        protected readonly core: HostDebugger<CpuDebuggerCore>,
        protected readonly storage: PanelStorage,
        private readonly continueRun: () => void,
        /** The page's waiting card: a run-to starts it, a step ends it (nr-8q1n). */
        private readonly runToWait: RunToWait | null,
        spec: CpuPanelSpec<Ui>,
    ) {
        this.ui = spec.ui;
        this.foldKey = spec.foldKey;
        this.debugKey = spec.debugKey;
        this.runToEvents = spec.runToEvents;
        this.ppuViewer = spec.ppuViewer ?? null;
    }

    /**
     * The panel's markup for this snapshot, with the open PPU viewer's markup (null while closed);
     * called before the panel is drawn again.
     */
    protected abstract html(snap: Snap, ppuViewer: string | null): string;

    /** For an event the game itself can rule out (the SNES's `irq`): whether it has, asked again as the card is drawn, from the host's facts. */
    protected runToRuledOut(_event: RunToEvent): (() => boolean) | null {
        return null;
    }

    /** A console's own controls. */
    protected wireExtra(_wiring: Wiring): void {}

    /** The panel opens. */
    opened(): void {}

    async closed(): Promise<void> {}

    /** What was opened or typed on the view this snapshot draws, for a console with more than one. */
    protected uiFor(_snap: Snap): Ui {
        return this.ui;
    }

    /** Whether the PPU viewer lies over the view this snapshot draws. */
    protected ppuViewerShown(_snap: Snap): boolean {
        return this.ppuViewer?.ui.open ?? false;
    }

    /** `PPU Viewer` pressed. */
    protected async togglePpuViewer(): Promise<void> {
        if (this.ppuViewer) this.ppuViewer.ui.open = !this.ppuViewer.ui.open;
    }

    /** Stops a running game so that a run-to can be asked of it. */
    protected holdForRunTo(): Promise<void> {
        return this.core.debugger_open();
    }

    /** Brings back the breakpoints and watches kept for this game. */
    async restore(): Promise<void> {
        const text = readDebugText(this.storage, this.debugKey);
        if (text !== "") await this.core.debugger_restore_text(text);
    }

    async render(_opening?: boolean, reveal?: () => void): Promise<void> {
        let snap: Snap | null;
        try {
            snap = JSON.parse(await this.core.debugger_snapshot_json());
        } catch {
            return;
        }
        if (snap === null) return;
        const ui = this.uiFor(snap);
        // Whether the Breakpoints row is open is one setting, whichever view is drawn.
        ui.breakpointsOpen = this.ui.breakpointsOpen;
        this.ui = ui;
        const viewer = this.ppuViewerShown(snap) ? ((await this.ppuViewer?.read()) ?? null) : null;
        // Everything is in hand: from here the panel is drawn in one go.
        const focused = this.focusedSelector();
        // The viewer keeps its scroll across the redraw.
        const scroll = this.panel.querySelector(PPU_BODY)?.scrollTop ?? 0;
        // The Breakpoints list keeps its scroll too; a breakpoint just added is scrolled into view.
        const bpScroll = this.panel.querySelector(BP_LIST)?.scrollTop ?? 0;
        reveal?.();
        this.panel.innerHTML = this.html(snap, viewer?.html ?? null);
        this.wire();
        const bpList = this.panel.querySelector(BP_LIST);
        if (bpList) bpList.scrollTop = this.bpAdded ? bpList.scrollHeight : bpScroll;
        this.bpAdded = false;
        if (viewer) {
            const body = this.panel.querySelector(PPU_BODY);
            if (body) body.scrollTop = scroll;
            viewer.draw(this.panel, () => void this.render());
        }
        if (focused) (this.panel.querySelector(focused) as HTMLElement | null)?.focus();
        this.scrollToCurrent();
        this.runToWait?.decorate();
    }

    /**
     * A run-to button pressed: its card, if it gets one, shows after its own half second. Pressed
     * while the game runs, the game is held first (`holdBeforeRunTo`); it then runs on from
     * wherever it was, and the panel is not drawn again: it keeps showing the last stop until the
     * next one.
     */
    private async runTo(index: number): Promise<void> {
        const held = await holdBeforeRunTo(this.core, () => this.holdForRunTo());
        await this.core.debugger_run_to(index);
        const event = this.runToEvents[index] ?? null;
        if (event === null) this.runToWait?.end();
        else this.runToWait?.start(event, this.runToRuledOut(event));
        if (held) await this.render();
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

    private async save(): Promise<void> {
        writeDebugText(this.storage, this.debugKey, await this.core.debugger_saved_text());
    }

    /** Runs `action` and draws the panel again. */
    private then(action: () => unknown): () => Promise<void> {
        return async () => {
            await action();
            await this.render();
        };
    }

    private wire(): void {
        const on = (selector: string, event: string, handler: (el: HTMLElement, e: Event) => void) => {
            this.panel.querySelectorAll(selector).forEach((el) =>
                el.addEventListener(event, (e) => handler(el as HTMLElement, e)),
            );
        };
        const click = (selector: string, action: (el: HTMLElement) => unknown) =>
            on(selector, "click", (el) => void this.then(() => action(el))());
        const onEnter = (selector: string, action: () => unknown) =>
            on(selector, "keydown", (_, e) => {
                if ((e as KeyboardEvent).key === "Enter") void this.then(action)();
            });
        const index = (el: HTMLElement, name: string) => Number(el.getAttribute(name));
        const value = (el: HTMLElement) => (el as HTMLInputElement).value;

        on("#gdbg-continue", "click", () => this.continueRun());
        // A step or run-to pressed while a run-to is on its way takes over from it.
        click("#gdbg-step-over", () => {
            this.runToWait?.end();
            return this.core.debugger_step_over();
        });
        click("#gdbg-step-into", () => {
            this.runToWait?.end();
            return this.core.debugger_step_into();
        });
        on("[data-gdbg-run]", "click", (el) => void this.runTo(index(el, "data-gdbg-run")));

        // Breakpoints
        click("#gdbg-bp-toggle", () => {
            this.ui.breakpointsOpen = !this.ui.breakpointsOpen;
            writeFoldOpen(this.storage, this.foldKey, this.ui.breakpointsOpen);
        });
        on("#gdbg-bp-kind", "change", (el) => (this.ui.bpKind = Number(value(el))));
        on("#gdbg-bp-value", "input", (el) => (this.ui.bpValue = value(el)));
        // What was typed while the core answered stays in the box (nr-99pa.9.6): only the text that
        // was added is cleared.
        const addBreakpoint = async () => {
            const typed = this.ui.bpValue;
            const ok = await this.core.debugger_add_breakpoint(this.ui.bpKind, typed);
            this.ui.bpError = !ok;
            if (ok) {
                this.bpAdded = true;
                if (this.ui.bpValue === typed) this.ui.bpValue = "";
                await this.save();
            }
        };
        click("#gdbg-bp-add", addBreakpoint);
        onEnter("#gdbg-bp-value", addBreakpoint);
        on("[data-gdbg-bp-enable]", "change", (el) => void this.then(async () => {
            await this.core.debugger_set_breakpoint_enabled(index(el, "data-gdbg-bp-enable"), (el as HTMLInputElement).checked);
            await this.save();
        })());
        click("[data-gdbg-bp-remove]", async (el) => {
            await this.core.debugger_remove_breakpoint(index(el, "data-gdbg-bp-remove"));
            await this.save();
        });

        // Memory: the address box shows the view's address again after any move.
        const moved = () => {
            this.ui.memInput = null;
            this.ui.memError = false;
        };
        on("#gdbg-mem-addr", "input", (el) => (this.ui.memInput = value(el)));
        const go = async () => {
            const typed = this.ui.memInput ?? "";
            if (await this.core.debugger_memory_go(typed)) {
                moved();
            } else {
                this.ui.memInput = typed;
                this.ui.memError = true;
            }
        };
        click("#gdbg-mem-go", go);
        onEnter("#gdbg-mem-addr", go);
        click("#gdbg-mem-prev", async () => {
            await this.core.debugger_memory_nudge(-16);
            moved();
        });
        click("#gdbg-mem-next", async () => {
            await this.core.debugger_memory_nudge(16);
            moved();
        });
        on("#gdbg-mem-region", "change", () => void this.then(async () => {
            const select = this.panel.querySelector("#gdbg-mem-region") as HTMLSelectElement;
            await this.core.debugger_memory_pick_region(Number(select.value));
            moved();
        })());

        // Memory Watch. A row's address is kept as typed and acts on Enter, as the NES panel's
        // does: acting when the box loses focus would redraw the panel under a button mid-click.
        on("[data-gdbg-watch-addr]", "input", (el) => {
            this.ui.watchRowInputs.set(index(el, "data-gdbg-watch-addr"), value(el));
        });
        on("[data-gdbg-watch-addr]", "keydown", (el, e) => {
            if ((e as KeyboardEvent).key !== "Enter") return;
            const i = index(el, "data-gdbg-watch-addr");
            void this.then(async () => {
                if (await this.core.debugger_watch_update(i, value(el))) {
                    this.ui.watchRowInputs.delete(i);
                    this.ui.watchRowErrors.delete(i);
                    await this.save();
                } else {
                    this.ui.watchRowErrors.add(i);
                }
            })();
        });
        on("[data-gdbg-watch-size]", "change", (el) => void this.then(async () => {
            await this.core.debugger_watch_set_size(index(el, "data-gdbg-watch-size"), Number(value(el)));
            await this.save();
        })());
        click("[data-gdbg-watch-remove]", async (el) => {
            await this.core.debugger_watch_remove(index(el, "data-gdbg-watch-remove"));
            // The rows below move up, so what was typed in them no longer lines up.
            this.ui.watchRowInputs.clear();
            this.ui.watchRowErrors.clear();
            await this.save();
        });
        on("#gdbg-watch-addr", "input", (el) => (this.ui.watchAddInput = value(el)));
        on("#gdbg-watch-size", "change", (el) => (this.ui.watchAddSize = Number(value(el))));
        const addWatch = async () => {
            const typed = this.ui.watchAddInput;
            const ok = await this.core.debugger_watch_add(typed, this.ui.watchAddSize);
            this.ui.watchAddError = !ok;
            if (ok) {
                if (this.ui.watchAddInput === typed) {
                    this.ui.watchAddInput = "";
                    this.ui.watchAddSize = 8;
                }
                await this.save();
            }
        };
        click("#gdbg-watch-add", addWatch);
        onEnter("#gdbg-watch-addr", addWatch);

        if (this.ppuViewer) click("#gdbg-ppu", () => this.togglePpuViewer());

        this.wireExtra({ on, click });
    }
}
