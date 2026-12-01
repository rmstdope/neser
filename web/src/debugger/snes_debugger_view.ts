// The SNES debugger panel at work (nr-hhfy.3): the CPU panel every console shares
// (`cpu_debugger_view.ts`) drawn with the SNES panel's markup, keeping its fold and each game's
// breakpoints and watches under its own keys.

import { readFoldOpen, newCpuPanelUi, type CpuPanelUi } from "./cpu_debugger_panel";
import { CpuDebuggerView, type CpuDebuggerCore, type PanelStorage } from "./cpu_debugger_view";
import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildSnesDebuggerHtml,
    snesDebugStorageKey,
    type SnesDebuggerSnapshot,
} from "./snes_debugger_panel";
import type { RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmSnes`. */
export type SnesDebuggerCore = CpuDebuggerCore;

export class SnesDebuggerView extends CpuDebuggerView<CpuPanelUi, SnesDebuggerSnapshot> {
    constructor(
        panel: HTMLElement,
        core: SnesDebuggerCore,
        romName: string,
        storage: PanelStorage,
        continueRun: () => void,
        runToWait: RunToWait | null = null,
    ) {
        super(panel, core, storage, continueRun, runToWait, {
            ui: newCpuPanelUi(readFoldOpen(storage, BREAKPOINTS_OPEN_STORAGE_KEY)),
            foldKey: BREAKPOINTS_OPEN_STORAGE_KEY,
            debugKey: snesDebugStorageKey(romName),
            runToEvents: ["frame", "scanline", "vblank", "hblank", "irq"],
        });
    }

    protected override html(snap: SnesDebuggerSnapshot): string {
        return buildSnesDebuggerHtml(snap, this.ui);
    }
}
