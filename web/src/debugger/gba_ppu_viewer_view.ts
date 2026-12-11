// The open GBA PPU Viewer at work (nr-f5at.4): draws the core's pictures into the viewer's
// canvases and wires its tabs, buttons, sprite squares and read-outs to the page's choices. A
// mouse reads out what it points at and forgets it on leaving; a tap reads it out and keeps it
// until the next tap.

import {
    COLOUR_READOUT_NONE,
    GBA_PPU_TABS,
    GBA_SPRITE_COUNT,
    TILE_READOUT_NONE,
    stepGbaPalette,
    type GbaPpuInfo,
    type GbaPpuViewerUi,
} from "./gba_ppu_viewer";
import type { HostDebugger } from "../host/game_host";
import { drawRgba, picturePoint, readOut } from "./ppu_viewer_canvas";

/** What the viewer asks of `WasmGba`, through the game host. */
export type GbaPpuViewerCore = HostDebugger<{
    debugger_ppu_json(layer: number, frame: number, sprite: number, colours256: boolean, palette: number): string;
    debugger_ppu_tiles_rgba(half: number, colours256: boolean, palette: number): Uint8Array;
    debugger_ppu_layer_rgba(layer: number, frame: number): Uint8Array;
    debugger_ppu_sprites_rgba(): Uint8Array;
    debugger_ppu_tile_readout(colours256: boolean, half: number, x: number, y: number): string;
    debugger_ppu_colour_readout(bank: number, palette: number, colour: number): string;
}>;

/** The pictures the open tab shows, asked of the core before the viewer is drawn. */
export type GbaPpuPictures = {
    /** The Tiles tab's two halves. */
    tiles: Uint8Array[];
    /** The Backgrounds tab's layer, when it has one. */
    layer: Uint8Array | null;
    /** The Sprites tab's grid. */
    sprites: Uint8Array | null;
};

/** The viewer's info for the page's choices, or null when the core's answer cannot be read. */
export async function readGbaPpuInfo(core: GbaPpuViewerCore, ui: GbaPpuViewerUi): Promise<GbaPpuInfo | null> {
    try {
        return JSON.parse(await core.debugger_ppu_json(ui.layer, ui.frame, ui.sprite, ui.colours256, ui.palette));
    } catch {
        return null;
    }
}

/** The pictures the open tab shows, in the order the viewer draws them. */
export async function readGbaPpuPictures(core: GbaPpuViewerCore, ui: GbaPpuViewerUi, info: GbaPpuInfo): Promise<GbaPpuPictures> {
    const pictures: GbaPpuPictures = { tiles: [], layer: null, sprites: null };
    if (ui.tab === "tiles") {
        for (let half = 0; half < info.tiles_sizes.length; half++) {
            pictures.tiles.push(await core.debugger_ppu_tiles_rgba(half, ui.colours256, ui.palette));
        }
    } else if (ui.tab === "backgrounds") {
        if (info.layer_size) pictures.layer = await core.debugger_ppu_layer_rgba(ui.layer, ui.frame);
    } else if (ui.tab === "sprites") {
        pictures.sprites = await core.debugger_ppu_sprites_rgba();
    }
    return pictures;
}

/**
 * Draws the open viewer's `pictures` and wires it; `redraw` draws the whole panel again. The core
 * is asked only for read-outs.
 */
export function drawGbaPpuViewer(
    panel: HTMLElement,
    core: GbaPpuViewerCore,
    ui: GbaPpuViewerUi,
    info: GbaPpuInfo,
    pictures: GbaPpuPictures,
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
            drawRgba(canvas, pictures.tiles[half], width, height);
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
        if (info.layer_size && pictures.layer) {
            const [width, height] = info.layer_size;
            drawRgba(el("#gppu-layer"), pictures.layer, width, height);
        }
    } else if (ui.tab === "sprites") {
        const { sprite_cell: cell, sprite_columns: columns } = info;
        const grid = el<HTMLCanvasElement>("#gppu-sprites");
        if (pictures.sprites) drawRgba(grid, pictures.sprites, columns * cell, Math.ceil(GBA_SPRITE_COUNT / columns) * cell);
        const detail = el<HTMLCanvasElement>("#gppu-sprite-detail");
        if (grid && detail) {
            detail.width = cell;
            detail.height = cell;
            const [sx, sy] = [(ui.sprite % columns) * cell, Math.floor(ui.sprite / columns) * cell];
            detail.getContext("2d")?.drawImage(grid, sx, sy, cell, cell, 0, 0, cell, cell);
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
