// The browser's debugger panel for a Super Nintendo game's main processor, the 65816 (nr-hhfy.3):
// the browser GBA panel's layout (`cpu_debugger_panel.ts`) filled with the desktop SNES debugger's
// words (nr-hhfy.1). Every word of machine state comes from the core's snapshot
// (`WasmSnes.debugger_snapshot_json`); this file lays it out. Its PPU Viewer (nr-hhfy.4) is
// `snes_ppu_viewer.ts`.

import {
    buttonsHtml,
    esc,
    memoryHtml,
    panelHtml,
    ppuButtonHtml,
    type CpuPanelUi,
    type CpuSnapshot,
} from "./cpu_debugger_panel";

/** What `WasmSnes.debugger_snapshot_json` returns; null with no game. */
export type SnesDebuggerSnapshot = CpuSnapshot & {
    /** The desktop's Registers lines in order; "" are its blank lines. */
    register_lines: string[];
};

export const MEMORY_REGIONS = ["WRAM", "Cartridge", "Save RAM", "I/O"];
export const RUN_TO_BUTTONS = ["Run to next frame", "Run to next scanline", "Run to VBlank", "Run to HBlank", "Run to IRQ"];

/**
 * The address and the first eight bytes ("7E0000: 00 … 07"): eight characters, then eight of three.
 * Follows the row `format_memory_line` (src/snes/debugging/snapshot.rs) writes; change both together.
 */
const MEM_FIRST_HALF = 8 + 8 * 3 - 1;

/** A Registers line wraps in a narrow column between fields, never right after a label's colon. */
function keepLabelsWithValues(line: string): string {
    return line.replace(/: /g, ":&nbsp;");
}

function registersHtml(snap: SnesDebuggerSnapshot): string {
    const lines = snap.register_lines
        .map((line) => `<span class="snes-dbg-reg-line">${keepLabelsWithValues(esc(line))}</span>`)
        .join("");
    return `<span class="debugger-regs-title">Registers</span><div class="snes-dbg-reg-lines">${lines}</div>`;
}

/**
 * The whole panel: the breakpoint line, the buttons, the Breakpoints row and the two columns.
 * `ppuViewer` is the open PPU viewer's markup, laid over everything under the button rows, or null
 * while closed.
 */
export function buildSnesDebuggerHtml(snap: SnesDebuggerSnapshot, ui: CpuPanelUi, ppuViewer: string | null = null): string {
    return panelHtml(snap, ui, {
        buttons: buttonsHtml(RUN_TO_BUTTONS, ppuButtonHtml(ppuViewer !== null)),
        registers: registersHtml(snap),
        memory: memoryHtml(snap, ui, MEMORY_REGIONS, MEM_FIRST_HALF),
        overlay: ppuViewer ?? "",
    });
}

// ── Kept in this browser ───────────────────────────────────────────────────

/** Whether the Breakpoints row was last left open, for every SNES game, apart from the GBA panel's. */
export const BREAKPOINTS_OPEN_STORAGE_KEY = "neser.snesBreakpointsOpen";

/** Where a game's breakpoints and watches are kept: the desktop's `.debug` text, by its name. */
export function snesDebugStorageKey(romName: string): string {
    return `neser.snesDebug.${romName}`;
}
