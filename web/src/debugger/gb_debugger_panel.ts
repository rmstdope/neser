/**
 * The Game Boy debugger panel's markup, drawn from the core's snapshot and the panel's own state
 * (what is typed, what was refused, what is folded). Pure: `app.ts` puts the HTML in the panel and
 * wires its buttons; everything a person reads is decided here.
 */

import { debuggerHeaderHtml } from "./debugger_header";

/** The CPU and timing values the Registers section shows. */
export interface GbRegs {
    af: number; bc: number; de: number; hl: number; sp: number; pc: number;
    z: boolean; n: boolean; h: boolean; c: boolean;
    cycles: number; frame: number; scanline: number; dot: number; ppu_mode: number;
    ime: boolean; halted: boolean; ie: number; if: number;
}

export interface GbCodeLine { addr: number; bytes: number[]; text: string }

/** What the core's `debugger_snapshot_json` returns. */
export interface GbDebuggerSnapshot {
    regs: GbRegs;
    disasm: (GbCodeLine & { is_current: boolean })[];
    /** Newest first. */
    trace: GbCodeLine[];
    watches: { address: number; value: number }[];
    breakpoints: { text: string; enabled: boolean }[];
}

export type GbBreakpointKind = "pc" | "cycle" | "write" | "frame";

export interface GbPanelFolds { breakpoints: boolean; memory: boolean }

/** What the panel holds between draws: the boxes' text, the refusals, the folds and the view. */
export interface GbPanelUi {
    breakpointKind: GbBreakpointKind;
    breakpointDraft: string;
    breakpointError: boolean;
    watchAddDraft: string;
    watchAddError: boolean;
    watchRowDrafts: Map<number, string>;
    watchRowErrors: Set<number>;
    memoryBase: number;
    /** What is typed in the address box while it holds a refused value. */
    memoryDraft: string | null;
    memoryError: boolean;
    folds: GbPanelFolds;
}

/** Rows of 16 bytes the Memory view shows. */
export const GB_MEMORY_ROWS = 16;

const BREAKPOINT_KINDS: [GbBreakpointKind, string][] = [
    ["pc", "PC"], ["cycle", "Cycle"], ["write", "Write"], ["frame", "Frame"],
];

const MEMORY_REGIONS: [string, number][] = [
    ["ROM", 0x0000], ["VRAM", 0x8000], ["Cart RAM", 0xa000], ["WRAM", 0xc000],
    ["OAM", 0xfe00], ["I/O", 0xff00], ["HRAM", 0xff80],
];

/** The panel as it is when a game is loaded: nothing typed, the Memory view at WRAM. */
export function newGbPanelUi(folds: GbPanelFolds): GbPanelUi {
    return {
        breakpointKind: "pc",
        breakpointDraft: "",
        breakpointError: false,
        watchAddDraft: "",
        watchAddError: false,
        watchRowDrafts: new Map(),
        watchRowErrors: new Set(),
        memoryBase: gbRegionStart("WRAM"),
        memoryDraft: null,
        memoryError: false,
        folds: { ...folds },
    };
}

const h2 = (n: number) => (n & 0xff).toString(16).toUpperCase().padStart(2, "0");
const h4 = (n: number) => (n & 0xffff).toString(16).toUpperCase().padStart(4, "0");

function esc(text: unknown): string {
    return String(text)
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
}

/** The Registers section's lines, as the desktop debugger prints them. */
export function gbRegisterLines(r: GbRegs): string[] {
    const flag = (on: boolean, letter: string) => (on ? letter : "-");
    return [
        `AF: ${h4(r.af)}  BC: ${h4(r.bc)}`,
        `DE: ${h4(r.de)}  HL: ${h4(r.hl)}`,
        `SP: ${h4(r.sp)}  PC: ${h4(r.pc)}`,
        "",
        `Flags: ${flag(r.z, "Z")}${flag(r.n, "N")}${flag(r.h, "H")}${flag(r.c, "C")}`,
        `Cycles: ${r.cycles}`,
        `Frame: ${r.frame}`,
        `Scanline: ${r.scanline}  Dot: ${r.dot}`,
        `PPU Mode: ${r.ppu_mode}`,
        `IME: ${r.ime ? "ON" : "OFF"}  State: ${r.halted ? "HALT" : "RUN"}`,
        `IE: ${h2(r.ie)}  IF: ${h2(r.if)}`,
    ];
}

/** One Disassembly or CPU Trace line: `0150: 3E 42     LD A,$42`. */
export function gbCodeLine(addr: number, bytes: number[], text: string): string {
    return `${h4(addr)}: ${bytes.map(h2).join(" ").padEnd(8)}  ${text}`;
}

/** The Memory view's rows of 16 bytes from `base`, wrapping past FFFF to 0000. */
export function gbHexRows(base: number, bytes: number[]): string[] {
    const rows = [];
    for (let start = 0; start < bytes.length; start += 16) {
        const row = bytes.slice(start, start + 16).map(h2);
        const halves = [row.slice(0, 8).join(" "), row.slice(8).join(" ")].filter((half) => half !== "");
        rows.push(`${h4(base + start)}: ${halves.join("  ")}`);
    }
    return rows;
}

/** Where picking `region` takes the Memory view. */
export function gbRegionStart(region: string): number {
    return MEMORY_REGIONS.find(([name]) => name === region)?.[1] ?? 0xc000;
}

/** The region `addr` is in; between regions, the one before it. */
export function gbRegionFor(addr: number): string {
    let found = MEMORY_REGIONS[0][0];
    for (const [name, start] of MEMORY_REGIONS) {
        if (addr >= start) found = name;
    }
    return found;
}

/** The Memory view's first row after -16 or +16, kept between 0000 and FFF0. */
export function stepGbMemoryBase(base: number, delta: number): number {
    return Math.min(0xfff0, Math.max(0, base + delta));
}

const error = (text: string) => `<span class="debugger-error">${esc(text)}</span>`;
const button = (id: string, label: string) => `<button class="dbg-btn" id="${id}">${esc(label)}</button>`;
const title = (text: string) => `<span class="gb-dbg-section-title">${esc(text)}</span>`;

function buttonsHtml(viewerOpen: boolean): string {
    return (
        `<div class="debugger-controls">` +
        `<div class="debugger-controls-upper">` +
        button("dbg-continue", "Continue (F5)") +
        button("dbg-step-over", "Step over (F10)") +
        button("dbg-step-into", "Step into (F11)") +
        `<span class="dbg-spacer"></span>` +
        button("dbg-toggle-ppu-viewer", viewerOpen ? "Hide PPU Viewer" : "Show PPU Viewer") +
        `</div>` +
        `<div class="debugger-controls-lower">` +
        button("dbg-run-next-frame", "Run to next frame") +
        button("dbg-gb-run-to-vblank", "Run to VBlank") +
        button("dbg-gb-run-to-stat", "Run to STAT") +
        button("dbg-gb-run-to-timer", "Run to Timer") +
        `</div>` +
        `</div>`
    );
}

function breakpointsHtml(snap: GbDebuggerSnapshot, ui: GbPanelUi): string {
    const rows = snap.breakpoints.map((bp, index) =>
        `<div class="gb-dbg-row gb-dbg-bp-row">` +
        `<input type="checkbox" id="dbg-gb-bp-on-${index}"${bp.enabled ? " checked" : ""} />` +
        `<span class="gb-dbg-bp-text">${esc(bp.text)}</span>` +
        button(`dbg-gb-bp-rm-${index}`, "X") +
        `</div>`,
    ).join("");
    const options = BREAKPOINT_KINDS.map(([value, label]) =>
        `<option value="${value}"${value === ui.breakpointKind ? " selected" : ""}>${label}</option>`,
    ).join("");
    return (
        `<details class="gb-dbg-fold gb-dbg-breakpoints" id="dbg-gb-breakpoints"${ui.folds.breakpoints ? " open" : ""}>` +
        `<summary>${title("Breakpoints")}</summary>` +
        rows +
        `<div class="gb-dbg-row">` +
        `<select class="dbg-watch-input" id="dbg-gb-bp-kind">${options}</select>` +
        `<input class="dbg-watch-input" id="dbg-gb-bp-value" value="${esc(ui.breakpointDraft)}" />` +
        button("dbg-gb-bp-add", "Add") +
        `</div>` +
        (ui.breakpointError ? error("Invalid value") : "") +
        `</details>`
    );
}

function codeHtml(snap: GbDebuggerSnapshot): string {
    const disasm = snap.disasm.map((line) => {
        const cls = line.is_current ? "disasm-current" : "disasm-line";
        return `<span class="${cls}">${esc(gbCodeLine(line.addr, line.bytes, line.text))}</span>`;
    }).join("");
    const trace = snap.trace.length === 0
        ? `<span class="gb-dbg-empty">No instructions traced yet</span>`
        : snap.trace.map((line) =>
            `<span class="debugger-trace-row">${esc(gbCodeLine(line.addr, line.bytes, line.text))}</span>`,
        ).join("");
    return (
        `<div class="debugger-disasm">` +
        title("Disassembly") +
        `<span class="disasm-block" id="dbg-gb-disasm">${disasm}</span>` +
        title("CPU Trace") +
        `<div class="debugger-trace-block">${trace}</div>` +
        `</div>`
    );
}

function watchesHtml(snap: GbDebuggerSnapshot, ui: GbPanelUi): string {
    const rows = snap.watches.map((watch, index) => {
        const typed = ui.watchRowDrafts.get(index) ?? h4(watch.address);
        return (
            `<div class="debugger-watch-row gb-dbg-watch-row">` +
            `<input class="dbg-watch-input" id="dbg-gb-watch-addr-${index}" value="${esc(typed)}" />` +
            `<span class="debugger-watch-value">= ${h2(watch.value)}</span>` +
            button(`dbg-gb-watch-rm-${index}`, "X") +
            `</div>` +
            (ui.watchRowErrors.has(index) ? error("Invalid") : "")
        );
    }).join("");
    return (
        title("Memory Watch") +
        rows +
        `<div class="debugger-watch-row">` +
        `<input class="dbg-watch-input" id="dbg-gb-watch-add-input" value="${esc(ui.watchAddDraft)}" />` +
        button("dbg-gb-watch-add", "Add") +
        `</div>` +
        (ui.watchAddError ? error("Invalid") : "")
    );
}

function memoryHtml(bytes: number[], ui: GbPanelUi): string {
    const region = gbRegionFor(ui.memoryBase);
    const options = MEMORY_REGIONS.map(([name]) =>
        `<option value="${esc(name)}"${name === region ? " selected" : ""}>${esc(name)}</option>`,
    ).join("");
    const typed = ui.memoryDraft ?? h4(ui.memoryBase);
    const rows = gbHexRows(ui.memoryBase, bytes)
        .map((row) => `<span class="gb-dbg-hex-row">${esc(row)}</span>`)
        .join("");
    return (
        `<details class="gb-dbg-fold" id="dbg-gb-memory"${ui.folds.memory ? " open" : ""}>` +
        `<summary>${title("Memory")}</summary>` +
        `<div class="gb-dbg-row gb-dbg-memory-controls">` +
        `<select class="dbg-watch-input" id="dbg-gb-mem-region">${options}</select>` +
        `<input class="dbg-watch-input" id="dbg-gb-mem-addr" value="${esc(typed)}" />` +
        button("dbg-gb-mem-go", "Go") +
        button("dbg-gb-mem-prev", "-16") +
        button("dbg-gb-mem-next", "+16") +
        `</div>` +
        (ui.memoryError ? error("Invalid") : "") +
        `<div class="gb-dbg-hex">${rows}</div>` +
        `</details>`
    );
}

/**
 * The whole panel. `memory` is the Memory view's bytes, `GB_MEMORY_ROWS` rows from its base;
 * `ppuViewer` is the open PPU viewer's markup, laid over everything under the button rows, or null
 * while it is closed.
 */
export function buildGbDebuggerPanelHtml(
    snap: GbDebuggerSnapshot, memory: number[], ui: GbPanelUi, ppuViewer: string | null = null,
): string {
    const registers = gbRegisterLines(snap.regs).map((line) => `<span>${esc(line)}</span>`).join("\n");
    return (
        debuggerHeaderHtml() +
        buttonsHtml(ppuViewer !== null) +
        `<div class="gb-dbg-below">` +
        breakpointsHtml(snap, ui) +
        `<div class="debugger-body gb-dbg-body">` +
        codeHtml(snap) +
        `<div class="debugger-regs">` +
        `<div class="debugger-regs-scroll">` +
        title("Registers") +
        `<span class="debugger-regs-block">${registers}</span>` +
        watchesHtml(snap, ui) +
        memoryHtml(memory, ui) +
        `</div>` +
        `</div>` +
        `</div>` +
        (ppuViewer ?? "") +
        `</div>`
    );
}
