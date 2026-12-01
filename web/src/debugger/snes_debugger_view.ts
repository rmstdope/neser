// The SNES debugger panel at work (nr-hhfy.3): the CPU panel every console shares
// (`cpu_debugger_view.ts`) drawn with the SNES panel's markup and its PPU viewer (nr-hhfy.4),
// keeping its fold and each game's breakpoints and watches under its own keys.

import { readFoldOpen, newCpuPanelUi, type CpuPanelUi } from "./cpu_debugger_panel";
import { CpuDebuggerView, type CpuDebuggerCore, type PanelStorage } from "./cpu_debugger_view";
import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildSnesDebuggerHtml,
    snesDebugStorageKey,
    type SnesDebuggerSnapshot,
} from "./snes_debugger_panel";
import { buildSnesPpuViewerHtml, newSnesPpuViewerUi, type SnesPpuViewerUi } from "./snes_ppu_viewer";
import { drawSnesPpuViewer, readSnesPpuInfo, type SnesPpuViewerCore } from "./snes_ppu_viewer_view";
import type { RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmSnes`. */
export type SnesDebuggerCore = SnesPpuViewerCore & CpuDebuggerCore;

export class SnesDebuggerView extends CpuDebuggerView<CpuPanelUi, SnesDebuggerSnapshot> {
    constructor(
        panel: HTMLElement,
        core: SnesDebuggerCore,
        romName: string,
        storage: PanelStorage,
        continueRun: () => void,
        runToWait: RunToWait | null = null,
        /** The PPU viewer's choices; the page keeps one for every SNES game until it reloads. */
        viewer: SnesPpuViewerUi = newSnesPpuViewerUi(),
    ) {
        super(panel, core, storage, continueRun, runToWait, {
            ui: newCpuPanelUi(readFoldOpen(storage, BREAKPOINTS_OPEN_STORAGE_KEY)),
            foldKey: BREAKPOINTS_OPEN_STORAGE_KEY,
            debugKey: snesDebugStorageKey(romName),
            runToEvents: ["frame", "scanline", "vblank", "hblank", "irq"],
            ppuViewer: {
                ui: viewer,
                read: () => {
                    const info = readSnesPpuInfo(core, viewer);
                    if (!info) return null;
                    return {
                        html: buildSnesPpuViewerHtml(info, viewer),
                        draw: (drawn, redraw) => drawSnesPpuViewer(drawn, core, viewer, info, redraw),
                    };
                },
            },
        });
    }

    protected override html(snap: SnesDebuggerSnapshot, ppuViewer: string | null): string {
        return buildSnesDebuggerHtml(snap, this.ui, ppuViewer);
    }
}
