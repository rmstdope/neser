// The Game Boy debugger panel at work: draws it from the core's snapshot, wires its buttons and
// boxes to the core, and keeps the game's breakpoints and watches in this browser. The page attaches
// it as it does the GBA's and SNES's (`CpuPanelView`) and decides when the panel shows; whether the
// game runs or stops is the page's (`GbDebuggerHooks`).

import type { WasmGb } from "../../pkg/neser";
import type { CpuPanelView, PanelStorage } from "./cpu_debugger_view";
import {
    GB_MEMORY_ROWS,
    type GbBreakpointKind,
    type GbDebuggerSnapshot,
    type GbPanelUi,
    buildGbDebuggerPanelHtml,
    gbRegionStart,
    newGbPanelUi,
    stepGbMemoryBase,
} from "./gb_debugger_panel";
import {
    readGbDebuggerFolds,
    readGbDebuggerGame,
    writeGbDebuggerFolds,
    writeGbDebuggerGame,
    writeGbPpuViewerUi,
} from "./gb_debugger_storage";
import {
    GB_MAP_SIZE,
    GB_TILE_BANK_HEIGHT,
    GB_TILE_BANK_WIDTH,
    type GbPpuInfo,
    type GbPpuTab,
    type GbPpuViewerUi,
    type GbSwatch,
    buildGbPpuViewerHtml,
    gbPaletteReadout,
    gbTileAt,
    gbTileReadout,
    resolveGbViewerPalette,
    stepGbViewerPalette,
} from "./gb_ppu_viewer";
import { parseWatchAddressInput } from "./debugger_watch";
import { drawRgba } from "./ppu_viewer_canvas";
import type { RunToEvent, RunToWait } from "./run_to_wait";

/** What the panel asks of `WasmGb`. */
export type GbDebuggerCore = Pick<
    WasmGb,
    | "is_debugger_open"
    | "debugger_open"
    | "debugger_snapshot_json"
    | "debugger_memory"
    | "debugger_ppu_info_json"
    | "debugger_ppu_tiles_rgba"
    | "debugger_ppu_map_rgba"
    | "debugger_ppu_sprite_rgba"
    | "debugger_run_to_next_frame"
    | "debugger_run_to_interrupt"
    | "debugger_breakpoint_add"
    | "debugger_breakpoint_remove"
    | "debugger_breakpoint_set_enabled"
    | "debugger_watch_add"
    | "debugger_watch_update"
    | "debugger_watch_remove"
    | "debugger_saved_breakpoints"
    | "debugger_saved_watches"
    | "debugger_restore"
>;

/** What the panel hands back to the page. */
export type GbDebuggerHooks = {
    continueRun(): void;
    stepOver(): void;
    stepInto(): void;
    /** Whether a game is running, so a Run to can be asked of it. */
    running(): boolean;
    /** A Run to is on its way: the game's frame loop goes on unless the page holds it paused. */
    resume(): void;
};

export class GbDebuggerView implements CpuPanelView {
    /** The panel's typing, refusals, folds and Memory view; a new game starts it afresh. */
    private readonly ui: GbPanelUi;
    /** Whether the PPU viewer covers the panel; it opens only when asked, never after a reload. */
    private ppuViewerOpen = false;

    constructor(
        private readonly panel: HTMLElement,
        private readonly core: GbDebuggerCore,
        private readonly romName: string,
        private readonly storage: PanelStorage,
        private readonly hooks: GbDebuggerHooks,
        /** The PPU viewer's tab, map, sprite and palette, remembered in this browser. */
        private readonly ppuViewerUi: GbPpuViewerUi,
        private readonly runToWait: RunToWait | null,
    ) {
        this.ui = newGbPanelUi(readGbDebuggerFolds(storage));
    }

    opened(): void {}

    /** Closing the debugger closes the PPU viewer with it. */
    closed(): void {
        this.ppuViewerOpen = false;
    }

    /** Brings back the breakpoints and watches kept for this game. */
    restore(): void {
        const saved = readGbDebuggerGame(this.storage, this.romName);
        if (saved) this.core.debugger_restore(saved.breakpoints, saved.watches);
    }

    /** Keeps this game's breakpoints and watches in this browser. */
    private save(): void {
        writeGbDebuggerGame(this.storage, this.romName, {
            breakpoints: this.core.debugger_saved_breakpoints(),
            watches: this.core.debugger_saved_watches(),
        });
    }

    render(): void {
        const gb = this.core;
        const panel = this.panel;
        let snap: GbDebuggerSnapshot;
        try {
            snap = JSON.parse(gb.debugger_snapshot_json());
        } catch {
            return;
        }
        const memory = Array.from(gb.debugger_memory(this.ui.memoryBase, GB_MEMORY_ROWS * 16));
        let ppuInfo: GbPpuInfo | null = null;
        if (this.ppuViewerOpen) {
            try {
                ppuInfo = JSON.parse(gb.debugger_ppu_info_json());
            } catch {
                ppuInfo = null;
            }
        }
        const kept = (selector: string) => panel.querySelector(selector)?.scrollTop ?? 0;
        const rightScroll = kept(".debugger-regs-scroll");
        const viewerScroll = kept(".gb-ppu-body");
        const viewerHtml = ppuInfo ? buildGbPpuViewerHtml(ppuInfo, this.ppuViewerUi) : null;
        panel.innerHTML = buildGbDebuggerPanelHtml(snap, memory, this.ui, viewerHtml);
        const restore = (selector: string, top: number) => {
            const el = panel.querySelector(selector);
            if (el) el.scrollTop = top;
        };
        restore(".debugger-regs-scroll", rightScroll);
        restore(".gb-ppu-body", viewerScroll);
        // The current instruction is scrolled into view inside the Disassembly, never the page.
        const code = panel.querySelector<HTMLElement>("#dbg-gb-disasm");
        const current = panel.querySelector<HTMLElement>("#dbg-gb-disasm .disasm-current");
        if (code && current) {
            code.scrollTop = Math.max(0, current.offsetTop - code.offsetTop - (code.clientHeight - current.offsetHeight) / 2);
        }
        this.wire();
        if (ppuInfo) this.drawPpuViewer(ppuInfo);
        this.runToWait?.decorate();
    }

    /** Draws the open PPU viewer's pictures and wires its tabs, buttons and read-outs. */
    private drawPpuViewer(info: GbPpuInfo): void {
        const gb = this.core;
        const panel = this.panel;
        const ui = this.ppuViewerUi;
        const choose = (change: () => void) => () => {
            change();
            writeGbPpuViewerUi(this.storage, ui);
            this.render();
        };
        const onClick = (id: string, handler: () => void) => panel.querySelector(`#${id}`)?.addEventListener("click", handler);
        const readout = (text: string) => {
            const line = panel.querySelector("#dbg-gb-ppu-readout");
            if (line) line.textContent = text;
        };
        for (const tab of ["tiles", "backgrounds", "sprites", "palettes"] as GbPpuTab[]) {
            onClick(`dbg-gb-ppu-tab-${tab}`, choose(() => { ui.tab = tab; }));
        }

        const draw = (id: string, rgba: Uint8Array, width: number, height: number) =>
            drawRgba(panel.querySelector<HTMLCanvasElement>(`#${id}`), rgba, width, height);

        if (ui.tab === "tiles") {
            const palette = resolveGbViewerPalette(ui.palette, info.color).index;
            panel.querySelectorAll<HTMLCanvasElement>("canvas.gb-ppu-tiles").forEach((canvas) => {
                const bank = Number(canvas.dataset.bank);
                drawRgba(canvas, gb.debugger_ppu_tiles_rgba(bank, palette), GB_TILE_BANK_WIDTH, GB_TILE_BANK_HEIGHT);
                canvas.addEventListener("mousemove", (event) => {
                    const x = (event.offsetX / canvas.clientWidth) * GB_TILE_BANK_WIDTH;
                    const y = (event.offsetY / canvas.clientHeight) * GB_TILE_BANK_HEIGHT;
                    readout(gbTileReadout(gbTileAt(x, y), bank, info.color));
                });
                canvas.addEventListener("mouseleave", () => readout(gbTileReadout(null, bank, info.color)));
            });
            onClick("dbg-gb-ppu-pal-prev", choose(() => { ui.palette = stepGbViewerPalette(ui.palette, info.color, -1); }));
            onClick("dbg-gb-ppu-pal-next", choose(() => { ui.palette = stepGbViewerPalette(ui.palette, info.color, 1); }));
        } else if (ui.tab === "backgrounds") {
            draw("dbg-gb-ppu-map", gb.debugger_ppu_map_rgba(ui.map), GB_MAP_SIZE, GB_MAP_SIZE);
            onClick("dbg-gb-ppu-map-0", choose(() => { ui.map = 0; }));
            onClick("dbg-gb-ppu-map-1", choose(() => { ui.map = 1; }));
        } else if (ui.tab === "sprites") {
            const height = info.tall_sprites ? 16 : 8;
            info.sprites.forEach((sprite, index) => {
                if (sprite.on_screen) {
                    const pixels = gb.debugger_ppu_sprite_rgba(index);
                    draw(`dbg-gb-ppu-sprite-pic-${index}`, pixels, 8, height);
                    if (index === ui.sprite) draw("dbg-gb-ppu-sprite-detail", pixels, 8, height);
                }
                onClick(`dbg-gb-ppu-sprite-${index}`, choose(() => { ui.sprite = index; }));
            });
        } else {
            panel.querySelectorAll<HTMLElement>(".gb-ppu-swatch").forEach((square) => {
                const swatch: GbSwatch = {
                    kind: square.dataset.kind as GbSwatch["kind"],
                    palette: Number(square.dataset.palette),
                    colour: Number(square.dataset.colour),
                };
                square.addEventListener("mouseenter", () => readout(gbPaletteReadout(info, swatch)));
                square.addEventListener("mouseleave", () => readout(gbPaletteReadout(info, null)));
            });
        }
    }

    private wire(): void {
        const gb = this.core;
        const panel = this.panel;
        const el = <T extends HTMLElement>(id: string) => panel.querySelector<T>(`#${id}`);
        const onClick = (id: string, handler: () => void) => el(id)?.addEventListener("click", handler);
        const onEnter = (id: string, handler: () => void) =>
            el(id)?.addEventListener("keydown", (event) => {
                if ((event as KeyboardEvent).key === "Enter") {
                    event.preventDefault();
                    handler();
                }
            });
        const onTyping = (id: string, keep: (text: string) => void) =>
            el<HTMLInputElement>(id)?.addEventListener("input", (event) => keep((event.target as HTMLInputElement).value));
        // Breakpoints and watches change only while the game is held, so their rows match the core's.
        const held = (handler: () => void) => () => {
            if (gb.is_debugger_open()) handler();
        };
        const redraw = () => this.render();
        // Pressed while a step over or run-to is on its way, a run-to takes over from it. Pressed while
        // the game runs freely, the game is held first, since the core runs to an event only from a
        // stop (nr-fqll); it then runs on from wherever it was.
        const runTo = (event: RunToEvent, start: () => void) => () => {
            if (!this.hooks.running()) return;
            if (!gb.is_debugger_open()) gb.debugger_open();
            start();
            if (gb.is_debugger_open()) return;
            this.runToWait?.start(event);
            this.hooks.resume();
        };

        onClick("dbg-continue", this.hooks.continueRun);
        onClick("dbg-step-over", this.hooks.stepOver);
        onClick("dbg-step-into", this.hooks.stepInto);
        onClick("dbg-toggle-ppu-viewer", () => {
            this.ppuViewerOpen = !this.ppuViewerOpen;
            redraw();
        });
        onClick("dbg-run-next-frame", runTo("frame", () => gb.debugger_run_to_next_frame()));
        onClick("dbg-gb-run-to-vblank", runTo("vblank", () => gb.debugger_run_to_interrupt("vblank")));
        onClick("dbg-gb-run-to-stat", runTo("stat", () => gb.debugger_run_to_interrupt("stat")));
        onClick("dbg-gb-run-to-timer", runTo("timer", () => gb.debugger_run_to_interrupt("timer")));

        // ── Breakpoints ──
        panel.querySelectorAll<HTMLInputElement>("input[id^='dbg-gb-bp-on-']").forEach((box) => {
            const index = Number(box.id.slice("dbg-gb-bp-on-".length));
            box.addEventListener("change", held(() => {
                gb.debugger_breakpoint_set_enabled(index, box.checked);
                this.save();
                redraw();
            }));
        });
        panel.querySelectorAll<HTMLButtonElement>("button[id^='dbg-gb-bp-rm-']").forEach((x) => {
            const index = Number(x.id.slice("dbg-gb-bp-rm-".length));
            x.addEventListener("click", held(() => {
                gb.debugger_breakpoint_remove(index);
                this.save();
                redraw();
            }));
        });
        el<HTMLSelectElement>("dbg-gb-bp-kind")?.addEventListener("change", (event) => {
            this.ui.breakpointKind = (event.target as HTMLSelectElement).value as GbBreakpointKind;
        });
        onTyping("dbg-gb-bp-value", (text) => { this.ui.breakpointDraft = text; });
        const addBreakpoint = held(() => {
            if (gb.debugger_breakpoint_add(this.ui.breakpointKind, this.ui.breakpointDraft)) {
                this.ui.breakpointDraft = "";
                this.ui.breakpointError = false;
                this.save();
            } else {
                this.ui.breakpointError = true;
            }
            redraw();
        });
        onClick("dbg-gb-bp-add", addBreakpoint);
        onEnter("dbg-gb-bp-value", addBreakpoint);

        // ── Memory Watch ──
        panel.querySelectorAll<HTMLInputElement>("input[id^='dbg-gb-watch-addr-']").forEach((box) => {
            const index = Number(box.id.slice("dbg-gb-watch-addr-".length));
            box.addEventListener("input", () => this.ui.watchRowDrafts.set(index, box.value));
            onEnter(box.id, held(() => {
                const address = parseWatchAddressInput(box.value);
                if (address === null) {
                    this.ui.watchRowErrors.add(index);
                } else {
                    this.ui.watchRowErrors.delete(index);
                    this.ui.watchRowDrafts.delete(index);
                    gb.debugger_watch_update(index, address);
                    this.save();
                }
                redraw();
            }));
        });
        panel.querySelectorAll<HTMLButtonElement>("button[id^='dbg-gb-watch-rm-']").forEach((x) => {
            const index = Number(x.id.slice("dbg-gb-watch-rm-".length));
            x.addEventListener("click", held(() => {
                // The rows below move up, so what was typed in them no longer belongs to their place.
                this.ui.watchRowDrafts.clear();
                this.ui.watchRowErrors.clear();
                gb.debugger_watch_remove(index);
                this.save();
                redraw();
            }));
        });
        onTyping("dbg-gb-watch-add-input", (text) => { this.ui.watchAddDraft = text; });
        const addWatch = held(() => {
            const address = parseWatchAddressInput(this.ui.watchAddDraft);
            if (address === null) {
                this.ui.watchAddError = true;
            } else {
                gb.debugger_watch_add(address);
                this.ui.watchAddDraft = "";
                this.ui.watchAddError = false;
                this.save();
            }
            redraw();
        });
        onClick("dbg-gb-watch-add", addWatch);
        onEnter("dbg-gb-watch-add-input", addWatch);

        // ── Memory ──
        const showMemoryAt = (base: number) => {
            this.ui.memoryBase = base;
            this.ui.memoryDraft = null;
            this.ui.memoryError = false;
            redraw();
        };
        el<HTMLSelectElement>("dbg-gb-mem-region")?.addEventListener("change", (event) =>
            showMemoryAt(gbRegionStart((event.target as HTMLSelectElement).value)));
        onTyping("dbg-gb-mem-addr", (text) => { this.ui.memoryDraft = text; });
        const goToAddress = () => {
            const address = parseWatchAddressInput(this.ui.memoryDraft ?? "");
            if (this.ui.memoryDraft === null) return;
            if (address === null) {
                this.ui.memoryError = true;
                redraw();
            } else {
                showMemoryAt(address & 0xfff0);
            }
        };
        onClick("dbg-gb-mem-go", goToAddress);
        onEnter("dbg-gb-mem-addr", goToAddress);
        onClick("dbg-gb-mem-prev", () => showMemoryAt(stepGbMemoryBase(this.ui.memoryBase, -16)));
        onClick("dbg-gb-mem-next", () => showMemoryAt(stepGbMemoryBase(this.ui.memoryBase, 16)));

        // ── Folds, remembered in this browser ──
        const onFold = (id: string, keep: (open: boolean) => void) =>
            el<HTMLDetailsElement>(id)?.addEventListener("toggle", (event) => {
                keep((event.target as HTMLDetailsElement).open);
                writeGbDebuggerFolds(this.storage, this.ui.folds);
            });
        onFold("dbg-gb-breakpoints", (open) => { this.ui.folds.breakpoints = open; });
        onFold("dbg-gb-memory", (open) => { this.ui.folds.memory = open; });
    }
}
