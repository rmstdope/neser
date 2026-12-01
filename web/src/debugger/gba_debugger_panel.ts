// The browser's debugger panel for a Game Boy Advance game (nr-f5at.3): the NES panel's frame
// with the desktop GBA debugger's contents and a folding Breakpoints row. Every word of machine
// state comes from the core's snapshot (`WasmGba.debugger_snapshot_json`), so it reads as the
// desktop does; this file lays it out, from the pieces it shares with the SNES panel
// (`cpu_debugger_panel.ts`), and keeps what the person typed.

import { debuggerHeaderHtml } from "./debugger_header";
import {
    buttonsHtml,
    esc,
    memoryHtml,
    newCpuPanelUi,
    panelHtml,
    readDebugText,
    readFoldOpen,
    writeDebugText,
    writeFoldOpen,
    type CpuPanelUi,
    type CpuSnapshot,
} from "./cpu_debugger_panel";

export { BREAKPOINT_KINDS, WATCH_SIZES } from "./cpu_debugger_panel";
/** One Disassembly line, already in the desktop's words (`T 08000124: 4802      ldr r0, …`). */
export type { CodeLine as GbaCodeLine } from "./cpu_debugger_panel";

/** What `WasmGba.debugger_snapshot_json` returns. */
export type GbaDebuggerSnapshot = CpuSnapshot & {
    register_cells: string[];
    register_lines: string[];
    banked: string[];
};

/** What the person opened or typed, kept across redraws of one panel. */
export type GbaPanelUi = CpuPanelUi & { bankedOpen: boolean };

export const MEMORY_REGIONS = ["BIOS", "EWRAM", "IWRAM", "I/O", "Palette", "VRAM", "OAM", "Cartridge"];
export const RUN_TO_BUTTONS = ["Run to next frame", "Run to next scanline", "Run to VBlank", "Run to HBlank", "Run to Timer"];

export function newGbaPanelUi(breakpointsOpen = false): GbaPanelUi {
    return { ...newCpuPanelUi(breakpointsOpen), bankedOpen: false };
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
 * The whole panel: the hit line, the buttons, the Breakpoints row and the two columns. `ppuViewer`
 * is the open PPU viewer's markup, laid over everything under the button rows, or null while closed.
 */
export function buildGbaDebuggerHtml(snap: GbaDebuggerSnapshot, ui: GbaPanelUi, ppuViewer: string | null = null): string {
    const ppuButton =
        `<span class="dbg-spacer"></span>` +
        `<button class="dbg-btn" id="gdbg-ppu" aria-pressed="${ppuViewer !== null}">PPU Viewer</button>`;
    return debuggerHeaderHtml() + panelHtml(snap, ui, {
        buttons: buttonsHtml(RUN_TO_BUTTONS, ppuButton),
        registers: registersHtml(snap, ui),
        memory: memoryHtml(snap, ui, MEMORY_REGIONS, MEM_FIRST_HALF),
        overlay: ppuViewer ?? "",
    });
}

// ── Kept in this browser ───────────────────────────────────────────────────

/** Whether the Breakpoints row was last left open, for every GBA game. */
export const BREAKPOINTS_OPEN_STORAGE_KEY = "neser.gbaBreakpointsOpen";

/** Where a game's breakpoints and watches are kept: the desktop's `.debug` text, by its name. */
export function gbaDebugStorageKey(romName: string): string {
    return `neser.gbaDebug.${romName}`;
}

/** Folded on a first visit, without storage, or when the browser refuses it. */
export function readBreakpointsOpen(storage: Pick<Storage, "getItem"> | null): boolean {
    return readFoldOpen(storage, BREAKPOINTS_OPEN_STORAGE_KEY);
}

export function writeBreakpointsOpen(storage: Pick<Storage, "setItem"> | null, open: boolean): void {
    writeFoldOpen(storage, BREAKPOINTS_OPEN_STORAGE_KEY, open);
}

/** A game's kept text; "" when nothing is kept or storage is refused. */
export function readGbaDebugText(storage: Pick<Storage, "getItem"> | null, romName: string): string {
    return readDebugText(storage, gbaDebugStorageKey(romName));
}

/** Keeps a game's text; an empty one forgets the game's entry. */
export function writeGbaDebugText(
    storage: Pick<Storage, "setItem" | "removeItem"> | null,
    romName: string,
    text: string,
): void {
    writeDebugText(storage, gbaDebugStorageKey(romName), text);
}
