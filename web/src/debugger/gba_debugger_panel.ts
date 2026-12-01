// The browser's debugger panel for a Game Boy Advance game (nr-f5at.3): the NES panel's frame
// with the desktop GBA debugger's contents and a folding Breakpoints row. Every word of machine
// state comes from the core's snapshot (`WasmGba.debugger_snapshot_json`), so it reads as the
// desktop does; this file lays it out and keeps what the person typed.

import { debuggerHeaderHtml } from "./debugger_header";

/** One Disassembly line, already in the desktop's words (`T 08000124: 4802      ldr r0, …`). */
export type GbaCodeLine = { text: string; current: boolean };

/** What `WasmGba.debugger_snapshot_json` returns. */
export type GbaDebuggerSnapshot = {
    heading: string;
    disasm: GbaCodeLine[];
    trace: string[];
    register_cells: string[];
    register_lines: string[];
    banked: string[];
    memory: { region: number; base: string; lines: string[] };
    watches: { address: string; size: number; value: string }[];
    breakpoints: { label: string; enabled: boolean }[];
    hit: string | null;
};

/** What the person opened or typed, kept across redraws of one panel. */
export type GbaPanelUi = {
    breakpointsOpen: boolean;
    bankedOpen: boolean;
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
export const MEMORY_REGIONS = ["BIOS", "EWRAM", "IWRAM", "I/O", "Palette", "VRAM", "OAM", "Cartridge"];
export const WATCH_SIZES = [8, 16, 32];
const RUN_TO_BUTTONS = ["Run to next frame", "Run to next scanline", "Run to VBlank", "Run to HBlank", "Run to Timer"];
const EMPTY_TRACE = "No instructions traced yet";

export function newGbaPanelUi(breakpointsOpen = false): GbaPanelUi {
    return {
        breakpointsOpen,
        bankedOpen: false,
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

function esc(text: string): string {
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

function buttonsHtml(viewerOpen: boolean): string {
    const runs = RUN_TO_BUTTONS.map(
        (label, i) => `<button class="dbg-btn" data-gdbg-run="${i}">${label}</button>`,
    ).join("");
    return (
        `<div class="debugger-controls">` +
        `<div class="debugger-controls-upper">` +
        `<button class="dbg-btn" id="gdbg-continue">Continue (F5)</button>` +
        `<button class="dbg-btn" id="gdbg-step-over">Step over (F10)</button>` +
        `<button class="dbg-btn" id="gdbg-step-into">Step into (F11)</button>` +
        `<span class="dbg-spacer"></span>` +
        `<button class="dbg-btn" id="gdbg-ppu" aria-pressed="${viewerOpen}">PPU Viewer</button>` +
        `</div>` +
        `<div class="debugger-controls-lower">${runs}</div>` +
        `</div>`
    );
}

function breakpointsHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi): string {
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

function codeColumnHtml(snap: GbaDebuggerSnapshot): string {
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

/** A Banked line wraps in a narrow column (nr-ljut): only between fields, never after a label's colon. */
function keepLabelsWithValues(line: string): string {
    return line.replace(/: /g, ":&nbsp;");
}

function registersHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi): string {
    const cells = snap.register_cells.map((cell) => `<span class="gba-dbg-reg-cell">${esc(cell)}</span>`).join("");
    const lines = snap.register_lines.map((line) => `<span class="gba-dbg-reg-line">${esc(line)}</span>`).join("");
    const banked = ui.bankedOpen
        ? snap.banked.map((line) => `<span class="gba-dbg-banked">${keepLabelsWithValues(esc(line))}</span>`).join("")
        : "";
    return (
        `<span class="debugger-regs-title">Registers</span>` +
        `<div class="gba-dbg-reg-grid">${cells}</div>` +
        `<div class="gba-dbg-reg-lines">${lines}</div>` +
        `<button class="gba-dbg-fold" id="gdbg-banked-toggle" aria-expanded="${ui.bankedOpen}">` +
        `${ui.bankedOpen ? "▾" : "▸"} Banked registers</button>` +
        banked
    );
}

/**
 * The address and the first eight bytes ("03000000: 00 … 07"): ten characters, then eight of three.
 * Follows the row `format_memory_line` (src/gba/debugging/snapshot.rs) writes; change both together.
 */
const MEM_FIRST_HALF = 10 + 8 * 3 - 1;

/**
 * A Memory row as two halves, eight bytes each (nr-yyph): a column too narrow for all sixteen wraps
 * the row between them, the second half indented under the first's bytes, never mid-row.
 */
function memoryLineHtml(line: string): string {
    const half = (text: string) => `<span class="gba-dbg-mem-half">${esc(text)}</span>`;
    const rest = line.slice(MEM_FIRST_HALF + 1);
    const halves = rest === "" ? half(line) : `${half(line.slice(0, MEM_FIRST_HALF))} ${half(rest)}`;
    return `<span class="gba-dbg-mem-line">${halves}</span>`;
}

function memoryHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi): string {
    const address = ui.memInput ?? snap.memory.base;
    const lines = snap.memory.lines.map(memoryLineHtml).join("");
    return (
        `<span class="debugger-regs-title">Memory</span>` +
        `<div class="debugger-hexdump-controls">` +
        `<select id="gdbg-mem-region">${options(MEMORY_REGIONS, snap.memory.region)}</select>` +
        `<input class="dbg-hexdump-input" id="gdbg-mem-addr" value="${esc(address)}" spellcheck="false">` +
        `<button class="dbg-btn" id="gdbg-mem-go">Go</button>` +
        `<button class="dbg-btn" id="gdbg-mem-prev">-16</button>` +
        `<button class="dbg-btn" id="gdbg-mem-next">+16</button>` +
        `</div>` +
        error(ui.memError, "Invalid") +
        `<span class="debugger-hexdump-block">${lines}</span>`
    );
}

function watchHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi): string {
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
 * The whole panel: the hit line, the buttons, the Breakpoints row and the two columns. `ppuViewer`
 * is the open PPU viewer's markup, laid over everything under the button rows, or null while closed.
 */
export function buildGbaDebuggerHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi, ppuViewer: string | null = null): string {
    const hit = snap.hit === null ? "" : `<div class="gba-dbg-hit">Paused at breakpoint: ${esc(snap.hit)}</div>`;
    return (
        debuggerHeaderHtml() +
        hit +
        buttonsHtml(ppuViewer !== null) +
        `<div class="gba-dbg-below">` +
        breakpointsHtml(snap, ui) +
        `<div class="debugger-body gba-dbg-body">` +
        codeColumnHtml(snap) +
        `<div class="debugger-regs"><div class="debugger-regs-scroll">` +
        registersHtml(snap, ui) +
        `<span class="debugger-hexdump-divider"></span>` +
        memoryHtml(snap, ui) +
        `<span class="debugger-hexdump-divider"></span>` +
        watchHtml(snap, ui) +
        `</div></div>` +
        `</div>` +
        (ppuViewer ?? "") +
        `</div>`
    );
}

// ── Kept in this browser ───────────────────────────────────────────────────

/** Whether the Breakpoints row was last left open, for every game. */
export const BREAKPOINTS_OPEN_STORAGE_KEY = "neser.gbaBreakpointsOpen";

/** Where a game's breakpoints and watches are kept: the desktop's `.debug` text, by its name. */
export function gbaDebugStorageKey(romName: string): string {
    return `neser.gbaDebug.${romName}`;
}

/** Folded on a first visit, without storage, or when the browser refuses it. */
export function readBreakpointsOpen(storage: Pick<Storage, "getItem"> | null): boolean {
    try {
        return storage?.getItem(BREAKPOINTS_OPEN_STORAGE_KEY) === "open";
    } catch {
        return false;
    }
}

export function writeBreakpointsOpen(storage: Pick<Storage, "setItem"> | null, open: boolean): void {
    try {
        storage?.setItem(BREAKPOINTS_OPEN_STORAGE_KEY, open ? "open" : "folded");
    } catch {
        // Private windows may refuse storage; the row then remembers for this visit only.
    }
}

/** A game's kept text; "" when nothing is kept or storage is refused. */
export function readGbaDebugText(storage: Pick<Storage, "getItem"> | null, romName: string): string {
    try {
        return storage?.getItem(gbaDebugStorageKey(romName)) ?? "";
    } catch {
        return "";
    }
}

/** Keeps a game's text; an empty one forgets the game's entry. */
export function writeGbaDebugText(
    storage: Pick<Storage, "setItem" | "removeItem"> | null,
    romName: string,
    text: string,
): void {
    try {
        if (text === "") {
            storage?.removeItem(gbaDebugStorageKey(romName));
        } else {
            storage?.setItem(gbaDebugStorageKey(romName), text);
        }
    } catch {
        // Refused storage keeps them for this visit only.
    }
}
