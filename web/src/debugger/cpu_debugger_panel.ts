// The pieces of the browser's CPU debugger panel that every console with that panel shares: the
// GBA's (nr-f5at.3) and the SNES's (nr-hhfy.3). Each console's panel builds its markup from these,
// adding its own registers, memory regions and run-to buttons; the ids and classes are the GBA
// panel's, so its styling, docking and waiting card serve both.

import { debuggerHeaderHtml } from "./debugger_header";

/** One Disassembly or CPU Trace line, already in the desktop's words. */
export type CodeLine = { text: string; current: boolean };

export type BreakpointRow = { label: string; enabled: boolean };
export type WatchRow = { address: string; size: number; value: string };
export type MemoryView = { region: number; base: string; lines: string[] };

/** The parts of a snapshot every console's panel draws the same way. */
export type CpuSnapshot = {
    heading: string;
    disasm: CodeLine[];
    trace: string[];
    memory: MemoryView;
    watches: WatchRow[];
    breakpoints: BreakpointRow[];
    hit: string | null;
};

/** What the person opened or typed, kept across redraws of one panel. */
export type CpuPanelUi = {
    breakpointsOpen: boolean;
    bpKind: number;
    bpValue: string;
    bpError: boolean;
    /** The address box's text; null shows the view's address. */
    memInput: string | null;
    memError: boolean;
    watchAddInput: string;
    watchAddSize: number;
    watchAddError: boolean;
    /** A watch row's typed address, kept while it is bad. */
    watchRowInputs: Map<number, string>;
    watchRowErrors: Set<number>;
};

export const BREAKPOINT_KINDS = ["PC", "Cycle", "Write", "Frame"];
export const WATCH_SIZES = [8, 16, 32];
const EMPTY_TRACE = "No instructions traced yet";

export function newCpuPanelUi(breakpointsOpen = false): CpuPanelUi {
    return {
        breakpointsOpen,
        bpKind: 0,
        bpValue: "",
        bpError: false,
        memInput: null,
        memError: false,
        watchAddInput: "",
        watchAddSize: 8,
        watchAddError: false,
        watchRowInputs: new Map(),
        watchRowErrors: new Set(),
    };
}

export function esc(text: string): string {
    return text
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
}

function error(show: boolean, words: string): string {
    return show ? `<span class="gba-dbg-error debugger-watch-error">${words}</span>` : "";
}

function options(labels: (string | number)[], selected: number, valueOf: (i: number) => number = (i) => i): string {
    return labels
        .map((label, i) => {
            const value = valueOf(i);
            return `<option value="${value}"${value === selected ? " selected" : ""}>${esc(String(label))}</option>`;
        })
        .join("");
}

/** The line above the buttons naming the breakpoint that stopped the game, if one did. */
export function hitHtml(hit: string | null): string {
    return hit === null ? "" : `<div class="gba-dbg-hit">Paused at breakpoint: ${esc(hit)}</div>`;
}

/**
 * The PPU Viewer button at the right end of the top row, lit while the viewer is open, after any
 * button `before` it in the same group (the SNES's SPC700).
 */
export function ppuButtonHtml(open: boolean, before = ""): string {
    return `<span class="dbg-spacer"></span>` +
        before +
        `<button class="dbg-btn" id="gdbg-ppu" aria-pressed="${open}">PPU Viewer</button>`;
}

/** The two button rows: Continue and the steps, then `trailing` (the PPU Viewer button); the run-to buttons below. */
export function buttonsHtml(runTo: string[], trailing = ""): string {
    const runs = runTo.map((label, i) => `<button class="dbg-btn" data-gdbg-run="${i}">${label}</button>`).join("");
    return (
        `<div class="debugger-controls">` +
        `<div class="debugger-controls-upper">` +
        `<button class="dbg-btn" id="gdbg-continue">Continue (F5)</button>` +
        `<button class="dbg-btn" id="gdbg-step-over">Step over (F10)</button>` +
        `<button class="dbg-btn" id="gdbg-step-into">Step into (F11)</button>` +
        trailing +
        `</div>` +
        `<div class="debugger-controls-lower">${runs}</div>` +
        `</div>`
    );
}

export function breakpointsHtml(snap: CpuSnapshot, ui: CpuPanelUi): string {
    const count = snap.breakpoints.length;
    const toggle =
        `<button class="gba-dbg-fold" id="gdbg-bp-toggle" aria-expanded="${ui.breakpointsOpen}">` +
        `${ui.breakpointsOpen ? "▾" : "▸"} Breakpoints (${count})</button>`;
    if (!ui.breakpointsOpen) {
        return `<div class="gba-dbg-breakpoints">${toggle}</div>`;
    }
    const rows = count === 0
        ? `<span class="gba-dbg-bp-empty">No breakpoints</span>`
        : snap.breakpoints
            .map(
                (bp, i) =>
                    `<div class="gba-dbg-bp-row">` +
                    `<input type="checkbox" data-gdbg-bp-enable="${i}"${bp.enabled ? " checked" : ""}>` +
                    `<span class="gba-dbg-bp-label">${esc(bp.label)}</span>` +
                    `<button class="dbg-btn" data-gdbg-bp-remove="${i}">X</button>` +
                    `</div>`,
            )
            .join("");
    return (
        `<div class="gba-dbg-breakpoints">${toggle}` +
        `<div class="gba-dbg-bp-list">${rows}</div>` +
        `<div class="debugger-watch-controls">` +
        `<select id="gdbg-bp-kind">${options(BREAKPOINT_KINDS, ui.bpKind)}</select>` +
        `<input class="dbg-watch-input" id="gdbg-bp-value" value="${esc(ui.bpValue)}" spellcheck="false">` +
        `<button class="dbg-btn" id="gdbg-bp-add">Add</button>` +
        `</div>` +
        error(ui.bpError, "Invalid value") +
        `</div>`
    );
}

export function codeColumnHtml(snap: CpuSnapshot): string {
    const disasm = snap.disasm
        .map((line) => `<span class="${line.current ? "disasm-current" : "disasm-line"}">${esc(line.text)}</span>`)
        .join("");
    const trace = (snap.trace.length === 0 ? [EMPTY_TRACE] : snap.trace)
        .map((line) => `<span class="debugger-trace-row">${esc(line)}</span>`)
        .join("");
    return (
        `<div class="debugger-disasm">` +
        `<span class="debugger-disasm-title">${esc(snap.heading)}</span>` +
        `<span class="disasm-block" id="gdbg-disasm">${disasm}</span>` +
        `<span class="debugger-hexdump-divider"></span>` +
        `<span class="debugger-disasm-title">CPU Trace</span>` +
        `<div class="debugger-trace-block" id="gdbg-trace">${trace}</div>` +
        `</div>`
    );
}

/**
 * A Memory row as two halves, eight bytes each (nr-yyph): a column too narrow for all sixteen wraps
 * the row between them, the second half indented under the first's bytes, never mid-row.
 * `firstHalf` is the address and the first eight bytes, in characters.
 */
function memoryLineHtml(line: string, firstHalf: number): string {
    const half = (text: string) => `<span class="gba-dbg-mem-half">${esc(text)}</span>`;
    const rest = line.slice(firstHalf + 1);
    const halves = rest === "" ? half(line) : `${half(line.slice(0, firstHalf))} ${half(rest)}`;
    return `<span class="gba-dbg-mem-line">${halves}</span>`;
}

export function memoryHtml(snap: CpuSnapshot, ui: CpuPanelUi, regions: string[], firstHalf: number): string {
    const address = ui.memInput ?? snap.memory.base;
    const lines = snap.memory.lines.map((line) => memoryLineHtml(line, firstHalf)).join("");
    return (
        `<span class="debugger-regs-title">Memory</span>` +
        `<div class="debugger-hexdump-controls">` +
        `<select id="gdbg-mem-region">${options(regions, snap.memory.region)}</select>` +
        `<input class="dbg-hexdump-input" id="gdbg-mem-addr" value="${esc(address)}" spellcheck="false">` +
        `<button class="dbg-btn" id="gdbg-mem-go">Go</button>` +
        `<button class="dbg-btn" id="gdbg-mem-prev">-16</button>` +
        `<button class="dbg-btn" id="gdbg-mem-next">+16</button>` +
        `</div>` +
        error(ui.memError, "Invalid") +
        // A wrapped row's second half sits under the first half's bytes: past the address and ": ".
        `<span class="debugger-hexdump-block" style="--dbg-mem-indent: ${firstHalf - 8 * 3 + 1}ch">${lines}</span>`
    );
}

export function watchHtml(snap: CpuSnapshot, ui: CpuPanelUi): string {
    const sizeOf = (i: number) => WATCH_SIZES[i];
    const rows = snap.watches
        .map((watch, i) => {
            const typed = ui.watchRowInputs.get(i) ?? watch.address;
            return (
                `<div class="debugger-watch-row">` +
                `<input class="dbg-watch-input" data-gdbg-watch-addr="${i}" value="${esc(typed)}" spellcheck="false">` +
                `<select data-gdbg-watch-size="${i}">${options(WATCH_SIZES, watch.size, sizeOf)}</select>` +
                `<span class="debugger-watch-value">${esc(watch.value)}</span>` +
                `<button class="dbg-btn" data-gdbg-watch-remove="${i}">X</button>` +
                `</div>` +
                error(ui.watchRowErrors.has(i), "Invalid")
            );
        })
        .join("");
    return (
        `<span class="debugger-regs-title">Memory Watch</span>` +
        `<div class="debugger-watch-block">${rows}</div>` +
        `<div class="debugger-watch-controls">` +
        `<input class="dbg-watch-input" id="gdbg-watch-addr" value="${esc(ui.watchAddInput)}" spellcheck="false">` +
        `<select id="gdbg-watch-size">${options(WATCH_SIZES, ui.watchAddSize, sizeOf)}</select>` +
        `<button class="dbg-btn" id="gdbg-watch-add">Add</button>` +
        `</div>` +
        error(ui.watchAddError, "Invalid")
    );
}

/**
 * The whole panel: the header row, the hit line, the buttons, the Breakpoints row and the two
 * columns, the right one holding `registers`, then Memory and Memory Watch. `overlay` takes the room under the Breakpoints row
 * (the open PPU viewer), hiding the two columns.
 */
export function panelHtml(
    snap: CpuSnapshot,
    ui: CpuPanelUi,
    parts: { buttons: string; registers: string; memory: string; overlay?: string },
): string {
    return (
        debuggerHeaderHtml() +
        hitHtml(snap.hit) +
        parts.buttons +
        `<div class="gba-dbg-below">` +
        breakpointsHtml(snap, ui) +
        `<div class="debugger-body gba-dbg-body">` +
        codeColumnHtml(snap) +
        `<div class="debugger-regs"><div class="debugger-regs-scroll">` +
        parts.registers +
        `<span class="debugger-hexdump-divider"></span>` +
        parts.memory +
        `<span class="debugger-hexdump-divider"></span>` +
        watchHtml(snap, ui) +
        `</div></div>` +
        `</div>` +
        (parts.overlay ?? "") +
        `</div>`
    );
}

// ── Kept in this browser ───────────────────────────────────────────────────

/** Whether a fold was last left open; folded on a first visit, without storage, or when refused. */
export function readFoldOpen(storage: Pick<Storage, "getItem"> | null, key: string): boolean {
    try {
        return storage?.getItem(key) === "open";
    } catch {
        return false;
    }
}

export function writeFoldOpen(storage: Pick<Storage, "setItem"> | null, key: string, open: boolean): void {
    try {
        storage?.setItem(key, open ? "open" : "folded");
    } catch {
        // Private windows may refuse storage; the fold then remembers for this visit only.
    }
}

/** A game's kept text; "" when nothing is kept or storage is refused. */
export function readDebugText(storage: Pick<Storage, "getItem"> | null, key: string): string {
    try {
        return storage?.getItem(key) ?? "";
    } catch {
        return "";
    }
}

/** Keeps a game's text; an empty one forgets the game's entry. */
export function writeDebugText(storage: Pick<Storage, "setItem" | "removeItem"> | null, key: string, text: string): void {
    try {
        if (text === "") {
            storage?.removeItem(key);
        } else {
            storage?.setItem(key, text);
        }
    } catch {
        // Refused storage keeps them for this visit only.
    }
}
