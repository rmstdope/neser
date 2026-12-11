// The GBA debugger panel at work (nr-f5at.3): the CPU panel every console shares
// (`cpu_debugger_view.ts`) with the GBA's own PPU viewer and Banked registers fold.

import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildGbaDebuggerHtml,
    gbaDebugStorageKey,
    newGbaPanelUi,
    readBreakpointsOpen,
    type GbaDebuggerSnapshot,
    type GbaPanelUi,
} from "./gba_debugger_panel";
import { CpuDebuggerView, type CpuDebuggerCore, type PanelStorage, type Wiring } from "./cpu_debugger_view";
import { buildGbaPpuViewerHtml, newGbaPpuViewerUi, type GbaPpuViewerUi } from "./gba_ppu_viewer";
import { drawGbaPpuViewer, readGbaPpuInfo, readGbaPpuPictures, type GbaPpuViewerCore } from "./gba_ppu_viewer_view";
import type { HostDebugger } from "../host/game_host";
import type { RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmGba`, through the game host. */
export type GbaDebuggerCore = GbaPpuViewerCore & HostDebugger<CpuDebuggerCore>;

export class GbaDebuggerView extends CpuDebuggerView<GbaPanelUi, GbaDebuggerSnapshot> {
    constructor(
        panel: HTMLElement,
        core: GbaDebuggerCore,
        romName: string,
        storage: PanelStorage,
        continueRun: () => void,
        /** The PPU viewer's choices; the page keeps one for every GBA game until it reloads. */
        viewer: GbaPpuViewerUi = newGbaPpuViewerUi(),
        runToWait: RunToWait | null = null,
    ) {
        super(panel, core, storage, continueRun, runToWait, {
            ui: newGbaPanelUi(readBreakpointsOpen(storage)),
            foldKey: BREAKPOINTS_OPEN_STORAGE_KEY,
            debugKey: gbaDebugStorageKey(romName),
            // Run to next scanline gets no card.
            runToEvents: ["frame", null, "vblank", "hblank", "timer"],
            ppuViewer: {
                ui: viewer,
                read: async () => {
                    const info = await readGbaPpuInfo(core, viewer);
                    if (!info) return null;
                    const pictures = await readGbaPpuPictures(core, viewer, info);
                    return {
                        html: buildGbaPpuViewerHtml(info, viewer),
                        draw: (drawn, redraw) => drawGbaPpuViewer(drawn, core, viewer, info, pictures, redraw),
                    };
                },
            },
        });
    }

    /** The panel opens: Banked registers start folded. */
    override opened(): void {
        this.ui.bankedOpen = false;
    }

    protected override html(snap: GbaDebuggerSnapshot, ppuViewer: string | null): string {
        return buildGbaDebuggerHtml(snap, this.ui, ppuViewer);
    }

    protected override wireExtra({ click }: Wiring): void {
        click("#gdbg-banked-toggle", () => (this.ui.bankedOpen = !this.ui.bankedOpen));
    }
}
