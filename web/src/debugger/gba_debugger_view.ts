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
import { buildGbaPpuViewerHtml, newGbaPpuViewerUi, type GbaPpuInfo, type GbaPpuViewerUi } from "./gba_ppu_viewer";
import { drawGbaPpuViewer, readGbaPpuInfo, type GbaPpuViewerCore } from "./gba_ppu_viewer_view";
import type { RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmGba`. */
export type GbaDebuggerCore = GbaPpuViewerCore & CpuDebuggerCore;

export class GbaDebuggerView extends CpuDebuggerView<GbaPanelUi, GbaDebuggerSnapshot> {
    /** The PPU viewer as drawn last, and its scroll from before the panel was drawn again. */
    private info: GbaPpuInfo | null = null;
    private viewerScroll = 0;

    constructor(
        panel: HTMLElement,
        private readonly gba: GbaDebuggerCore,
        romName: string,
        storage: PanelStorage,
        continueRun: () => void,
        /** The PPU viewer's choices; the page keeps one for every GBA game until it reloads. */
        readonly viewer: GbaPpuViewerUi = newGbaPpuViewerUi(),
        runToWait: RunToWait | null = null,
    ) {
        super(panel, gba, storage, continueRun, runToWait, {
            ui: newGbaPanelUi(readBreakpointsOpen(storage)),
            foldKey: BREAKPOINTS_OPEN_STORAGE_KEY,
            debugKey: gbaDebugStorageKey(romName),
            // Run to next scanline gets no card.
            runToEvents: ["frame", null, "vblank", "hblank", "timer"],
        });
    }

    /** The panel opens: Banked registers start folded. */
    override opened(): void {
        this.ui.bankedOpen = false;
    }

    protected override html(snap: GbaDebuggerSnapshot): string {
        this.info = this.viewer.open ? readGbaPpuInfo(this.gba, this.viewer) : null;
        this.viewerScroll = this.panel.querySelector(".gppu-body")?.scrollTop ?? 0;
        return buildGbaDebuggerHtml(snap, this.ui, this.info ? buildGbaPpuViewerHtml(this.info, this.viewer) : null);
    }

    protected override afterDraw(): void {
        if (!this.info) return;
        const body = this.panel.querySelector(".gppu-body");
        if (body) body.scrollTop = this.viewerScroll;
        drawGbaPpuViewer(this.panel, this.gba, this.viewer, this.info, () => this.render());
    }

    protected override wireExtra({ click }: Wiring): void {
        click("#gdbg-ppu", () => (this.viewer.open = !this.viewer.open));
        click("#gdbg-banked-toggle", () => (this.ui.bankedOpen = !this.ui.bankedOpen));
    }
}
