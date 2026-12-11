// The SNES debugger panel at work (nr-hhfy.3): the CPU panel every console shares
// (`cpu_debugger_view.ts`) drawn with the SNES panel's markup and its PPU viewer (nr-hhfy.4),
// keeping its fold and each game's breakpoints and watches under its own keys. The panel shows
// the 65816 or, behind the SPC700 button, the audio processor (nr-hhfy.6): the core says which,
// since a breakpoint switches it, and acts on that one.

import { readFoldOpen, newCpuPanelUi, type CpuPanelUi } from "./cpu_debugger_panel";
import { CpuDebuggerView, type CpuDebuggerCore, type PanelStorage, type Wiring } from "./cpu_debugger_view";
import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildSnesDebuggerHtml,
    snesDebugStorageKey,
    type SnesDebuggerSnapshot,
} from "./snes_debugger_panel";
import { buildSnesPpuViewerHtml, newSnesPpuViewerUi, type SnesPpuViewerUi } from "./snes_ppu_viewer";
import { drawSnesPpuViewer, readSnesPpuInfo, readSnesPpuPictures, type SnesPpuViewerCore } from "./snes_ppu_viewer_view";
import type { HostDebugger } from "../host/game_host";
import type { RunToEvent, RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmSnes`, through the game host. */
export type SnesDebuggerCore = SnesPpuViewerCore &
    HostDebugger<
        CpuDebuggerCore & {
            /** Every other debugger call then acts on the SPC700 (`true`) or the 65816. */
            debugger_show_spc700(shown: boolean): void;
        }
    >;

export class SnesDebuggerView extends CpuDebuggerView<CpuPanelUi, SnesDebuggerSnapshot> {
    private readonly viewer: SnesPpuViewerUi;
    /** What is typed on the 65816's view and on the SPC700's, kept apart. */
    private readonly uis: [cpu: CpuPanelUi, spc700: CpuPanelUi];
    /** Whether the panel as drawn shows the SPC700. */
    private spc700 = false;

    constructor(
        panel: HTMLElement,
        private readonly snes: SnesDebuggerCore,
        romName: string,
        storage: PanelStorage,
        continueRun: () => void,
        runToWait: RunToWait | null = null,
        /** The PPU viewer's choices; the page keeps one for every SNES game until it reloads. */
        viewer: SnesPpuViewerUi = newSnesPpuViewerUi(),
        /**
         * Whether the game has the H/V timer interrupt turned off ($4200 bits 4–5), as the game
         * host's facts last said; asked again each time the Run to IRQ card is drawn.
         */
        private readonly irqTimerOff: () => boolean = () => false,
    ) {
        super(panel, snes, storage, continueRun, runToWait, {
            ui: newCpuPanelUi(readFoldOpen(storage, BREAKPOINTS_OPEN_STORAGE_KEY)),
            foldKey: BREAKPOINTS_OPEN_STORAGE_KEY,
            debugKey: snesDebugStorageKey(romName),
            runToEvents: ["frame", "scanline", "vblank", "hblank", "irq"],
            ppuViewer: {
                ui: viewer,
                read: async () => {
                    const info = await readSnesPpuInfo(snes, viewer);
                    if (!info) return null;
                    const pictures = await readSnesPpuPictures(snes, viewer, info);
                    return {
                        html: buildSnesPpuViewerHtml(info, viewer),
                        draw: (drawn, redraw) => drawSnesPpuViewer(drawn, snes, viewer, info, pictures, redraw),
                    };
                },
            },
        });
        this.viewer = viewer;
        this.uis = [this.ui, newCpuPanelUi()];
    }

    /** The next opening starts on the 65816. */
    override closed(): Promise<void> {
        return this.snes.debugger_show_spc700(false);
    }

    protected override uiFor(snap: SnesDebuggerSnapshot): CpuPanelUi {
        this.spc700 = snap.spc700;
        return this.uis[snap.spc700 ? 1 : 0];
    }

    /** The viewer lies over the 65816's view only; on the SPC700's it waits, still open. */
    protected override ppuViewerShown(snap: SnesDebuggerSnapshot): boolean {
        return !snap.spc700 && super.ppuViewerShown(snap);
    }

    /** On the SPC700's view, PPU Viewer goes to the 65816 with the viewer open. */
    protected override async togglePpuViewer(): Promise<void> {
        if (!this.spc700) {
            await super.togglePpuViewer();
            return;
        }
        await this.snes.debugger_show_spc700(false);
        this.viewer.open = true;
    }

    /**
     * Holding a running game can settle it onto a breakpoint the run-to then leaves at once; the
     * panel is not drawn again, so the core must go on acting on the view it shows.
     */
    protected override async holdForRunTo(): Promise<void> {
        await super.holdForRunTo();
        await this.snes.debugger_show_spc700(this.spc700);
    }

    protected override wireExtra({ click }: Wiring): void {
        click("#gdbg-spc700", () => this.snes.debugger_show_spc700(!this.spc700));
    }

    protected override runToRuledOut(event: RunToEvent): (() => boolean) | null {
        return event === "irq" ? this.irqTimerOff : null;
    }

    protected override html(snap: SnesDebuggerSnapshot, ppuViewer: string | null): string {
        return buildSnesDebuggerHtml(snap, this.ui, ppuViewer);
    }
}
