// The browser's debugger panel for a Super Nintendo game (nr-hhfy.3): the browser GBA panel's
// layout (`cpu_debugger_panel.ts`) filled with the desktop SNES debugger's words, for the main
// 65816 (nr-hhfy.1) or, behind the SPC700 button, the audio processor (nr-hhfy.5, nr-hhfy.6).
// Every word of machine state comes from the core's snapshot (`WasmSnes.debugger_snapshot_json`);
// this file lays it out. Its PPU Viewer (nr-hhfy.4) is `snes_ppu_viewer.ts`.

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
    /** Whether this is the SPC700's view rather than the 65816's. */
    spc700: boolean;
    /** The desktop's Registers lines in order; "" are its blank lines. */
    register_lines: string[];
};

export const MEMORY_REGIONS = ["WRAM", "Cartridge", "Save RAM", "I/O"];
export const RUN_TO_BUTTONS = ["Run to next frame", "Run to next scanline", "Run to VBlank", "Run to HBlank", "Run to IRQ"];
export const SPC700_MEMORY_REGIONS = ["Audio RAM", "Sound registers (DSP)"];
/** The audio processor has no timer interrupt: every run-to but the last. */
const SPC700_RUN_TO_BUTTONS = RUN_TO_BUTTONS.slice(0, -1);

/**
 * The address and the first eight bytes ("7E0000: 00 … 07"): the address's digits and ": ", then
 * eight bytes of three characters. Follows the rows `format_memory_line` (six digits) and
 * `format_spc_memory_line` (four in audio RAM, two in the sound registers) write in
 * `src/snes/debugging/`; change them together.
 */
function memFirstHalf(snap: SnesDebuggerSnapshot): number {
    const digits = snap.spc700 ? (snap.memory.region === 0 ? 4 : 2) : 6;
    return digits + 2 + 8 * 3 - 1;
}

/** A Registers line wraps in a narrow column between fields, never right after a label's colon. */
function keepLabelsWithValues(line: string): string {
    return line.replace(/: +/g, (gap) => ":" + "&nbsp;".repeat(gap.length - 1));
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
    const spc700 = `<button class="dbg-btn" id="gdbg-spc700" aria-pressed="${snap.spc700}">SPC700</button>`;
    return panelHtml(snap, ui, {
        buttons: buttonsHtml(
            snap.spc700 ? SPC700_RUN_TO_BUTTONS : RUN_TO_BUTTONS,
            ppuButtonHtml(ppuViewer !== null, spc700),
        ),
        registers: registersHtml(snap),
        memory: memoryHtml(snap, ui, snap.spc700 ? SPC700_MEMORY_REGIONS : MEMORY_REGIONS, memFirstHalf(snap)),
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
