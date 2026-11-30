// The open GBA PPU Viewer at work (nr-f5at.4): draws the core's pictures into the viewer's
// canvases and wires its tabs, buttons, sprite squares and read-outs to the page's choices. A
// mouse reads out what it points at and forgets it on leaving; a tap reads it out and keeps it
// until the next tap.

import {
    COLOUR_READOUT_NONE,
    GBA_PPU_TABS,
    GBA_SPRITE_CELL,
    GBA_SPRITE_COLUMNS,
    GBA_SPRITE_GRID_HEIGHT,
    GBA_SPRITE_GRID_WIDTH,
    TILE_READOUT_NONE,
    stepGbaPalette,
    type GbaPpuInfo,
    type GbaPpuViewerUi,
} from "./gba_ppu_viewer";

/** What the viewer asks of `WasmGba`. */
export type GbaPpuViewerCore = {
    debugger_ppu_json(layer: number, frame: number, sprite: number, colours256: boolean, palette: number): string;
    debugger_ppu_tiles_rgba(half: number, colours256: boolean, palette: number): Uint8Array;
    debugger_ppu_layer_rgba(layer: number, frame: number): Uint8Array;
    debugger_ppu_sprites_rgba(): Uint8Array;
    debugger_ppu_tile_readout(colours256: boolean, half: number, x: number, y: number): string;
    debugger_ppu_colour_readout(bank: number, palette: number, colour: number): string;
};

/** The viewer's info for the page's choices, or null when the core's answer cannot be read. */
export function readGbaPpuInfo(core: GbaPpuViewerCore, ui: GbaPpuViewerUi): GbaPpuInfo | null {
    try {
        return JSON.parse(core.debugger_ppu_json(ui.layer, ui.frame, ui.sprite, ui.colours256, ui.palette));
    } catch {
        return null;
    }
}

function drawRgba(canvas: HTMLCanvasElement | null, rgba: Uint8Array, width: number, height: number) {
    if (!canvas) return;
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d");
    if (!context || width === 0 || rgba.length !== width * height * 4) return;
    const image = context.createImageData(width, height);
    image.data.set(rgba);
    context.putImageData(image, 0, 0);
}

/** Where a pointer is on a picture `width`×`height` drawn at whatever size the panel gives it. */
function picturePoint(el: HTMLElement, event: MouseEvent, width: number, height: number): [number, number] {
    const rect = el.getBoundingClientRect();
    const scale = (offset: number, shown: number, size: number) =>
        Math.min(size - 1, Math.max(0, Math.floor(shown > 0 ? (offset / shown) * size : offset)));
    return [scale(event.clientX - rect.left, rect.width, width), scale(event.clientY - rect.top, rect.height, height)];
}

/**
 * Fills the read-out line from `read` while a mouse moves over `el` or a finger taps it; a mouse
 * leaving puts `none` back, a finger lifting keeps the reading.
 */
function readOut(panel: HTMLElement, el: HTMLElement, none: string, read: (event: MouseEvent) => string) {
    const show = (text: string) => {
        const line = panel.querySelector("#gppu-readout");
        if (line) line.textContent = text;
    };
    const fill = (event: Event) => show(read(event as MouseEvent));
    el.addEventListener("pointermove", fill);
    el.addEventListener("pointerdown", fill);
    el.addEventListener("pointerleave", (event) => {
        if ((event as PointerEvent).pointerType === "mouse") show(none);
    });
}

/** Draws the open viewer's pictures and wires it; `redraw` draws the whole panel again. */
export function drawGbaPpuViewer(
    panel: HTMLElement,
    core: GbaPpuViewerCore,
    ui: GbaPpuViewerUi,
    info: GbaPpuInfo,
    redraw: () => void,
): void {
    const el = <T extends HTMLElement>(selector: string) => panel.querySelector<T>(selector);
    const choose = (selector: string, change: () => void) =>
        panel.querySelectorAll(selector).forEach((button) =>
            button.addEventListener("click", () => {
                change();
                redraw();
            }),
        );
    for (const [tab] of GBA_PPU_TABS) choose(`#gppu-tab-${tab}`, () => (ui.tab = tab));

    if (ui.tab === "tiles") {
        choose("#gppu-colours-16", () => (ui.colours256 = false));
        choose("#gppu-colours-256", () => (ui.colours256 = true));
        choose("#gppu-pal-prev", () => (ui.palette = stepGbaPalette(ui.palette, -1)));
        choose("#gppu-pal-next", () => (ui.palette = stepGbaPalette(ui.palette, 1)));
        info.tiles_sizes.forEach(([width, height], half) => {
            const canvas = el<HTMLCanvasElement>(`#gppu-tiles-${half}`);
            if (!canvas) return;
            drawRgba(canvas, core.debugger_ppu_tiles_rgba(half, ui.colours256, ui.palette), width, height);
            readOut(panel, canvas, TILE_READOUT_NONE, (event) => {
                const [x, y] = picturePoint(canvas, event, width, height);
                return core.debugger_ppu_tile_readout(ui.colours256, half, x, y);
            });
        });
    } else if (ui.tab === "backgrounds") {
        info.layers.forEach((layer, bg) => {
            if (layer.present) choose(`#gppu-layer-${bg}`, () => (ui.layer = bg));
        });
        info.frames?.forEach((_, frame) => choose(`#gppu-frame-${frame}`, () => (ui.frame = frame)));
        if (info.layer_size) {
            const [width, height] = info.layer_size;
            drawRgba(el("#gppu-layer"), core.debugger_ppu_layer_rgba(ui.layer, ui.frame), width, height);
        }
    } else if (ui.tab === "sprites") {
        const grid = el<HTMLCanvasElement>("#gppu-sprites");
        drawRgba(grid, core.debugger_ppu_sprites_rgba(), GBA_SPRITE_GRID_WIDTH, GBA_SPRITE_GRID_HEIGHT);
        const detail = el<HTMLCanvasElement>("#gppu-sprite-detail");
        if (grid && detail) {
            detail.width = GBA_SPRITE_CELL;
            detail.height = GBA_SPRITE_CELL;
            const [sx, sy] = [(ui.sprite % GBA_SPRITE_COLUMNS) * GBA_SPRITE_CELL, Math.floor(ui.sprite / GBA_SPRITE_COLUMNS) * GBA_SPRITE_CELL];
            detail.getContext("2d")?.drawImage(grid, sx, sy, GBA_SPRITE_CELL, GBA_SPRITE_CELL, 0, 0, GBA_SPRITE_CELL, GBA_SPRITE_CELL);
        }
        panel.querySelectorAll<HTMLElement>("[data-sprite]").forEach((square) => {
            const index = Number(square.dataset.sprite);
            square.addEventListener("click", () => {
                ui.sprite = index;
                redraw();
            });
        });
    } else {
        panel.querySelectorAll<HTMLElement>(".gppu-swatch").forEach((square) => {
            const [bank, palette, colour] = ["bank", "palette", "colour"].map((key) => Number(square.dataset[key]));
            readOut(panel, square, COLOUR_READOUT_NONE, () => core.debugger_ppu_colour_readout(bank, palette, colour));
        });
    }
}
