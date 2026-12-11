// The open SNES PPU Viewer at work (nr-hhfy.4): draws the core's pictures into the viewer's
// canvases and wires its tabs, buttons, sprite squares and read-outs to the page's choices.

import {
    SNES_PPU_TABS,
    SNES_SPRITE_COUNT,
    SNES_TILE_FORMATS,
    snesPalette,
    stepSnesPalette,
    type SnesPpuInfo,
    type SnesPpuViewerUi,
} from "./snes_ppu_viewer";
import type { HostDebugger } from "../host/game_host";
import { drawRgba, picturePoint, readOut } from "./ppu_viewer_canvas";

/**
 * What the viewer asks of `WasmSnes`, through the game host. The pictures and colours read the
 * state the JSON copied.
 */
export type SnesPpuViewerCore = HostDebugger<{
    debugger_ppu_json(format: number, palette: number, layer: number, sprite: number, withScreens: boolean): string;
    debugger_ppu_tiles_rgba(format: number, palette: number): Uint8Array;
    debugger_ppu_layer_rgba(layer: number): Uint8Array;
    debugger_ppu_sprites_rgba(): Uint8Array;
    debugger_ppu_screen_rgba(side: number): Uint8Array;
    debugger_ppu_tile_readout(format: number, x: number, y: number): string;
    debugger_ppu_colour_readout(index: number): string;
}>;

/** The pictures the open tab shows, asked of the core before the viewer is drawn. */
export type SnesPpuPictures = {
    tiles: Uint8Array | null;
    layer: Uint8Array | null;
    sprites: Uint8Array | null;
    /** The Screen tab's main and sub screens. */
    screens: Uint8Array[];
};

/**
 * The viewer's info for the page's choices, or null with no game or when the core's answer cannot
 * be read. The screens are composed (a whole frame of work) only for the Screen tab.
 */
export async function readSnesPpuInfo(core: SnesPpuViewerCore, ui: SnesPpuViewerUi): Promise<SnesPpuInfo | null> {
    try {
        return JSON.parse(
            await core.debugger_ppu_json(ui.format, snesPalette(ui), ui.layer, ui.sprite, ui.tab === "screen"),
        );
    } catch {
        return null;
    }
}

/** The pictures the open tab shows, in the order the viewer draws them. */
export async function readSnesPpuPictures(core: SnesPpuViewerCore, ui: SnesPpuViewerUi, info: SnesPpuInfo): Promise<SnesPpuPictures> {
    const pictures: SnesPpuPictures = { tiles: null, layer: null, sprites: null, screens: [] };
    if (ui.tab === "tiles") {
        pictures.tiles = await core.debugger_ppu_tiles_rgba(ui.format, snesPalette(ui));
    } else if (ui.tab === "backgrounds") {
        pictures.layer = await core.debugger_ppu_layer_rgba(ui.layer);
    } else if (ui.tab === "sprites") {
        pictures.sprites = await core.debugger_ppu_sprites_rgba();
    } else if (ui.tab !== "palettes" && info.screen_size) {
        for (let side = 0; side < info.screens.length; side++) pictures.screens.push(await core.debugger_ppu_screen_rgba(side));
    }
    return pictures;
}

/**
 * Draws the open viewer's `pictures` and wires it; `redraw` draws the whole panel again. The core
 * is asked only for read-outs.
 */
export function drawSnesPpuViewer(
    panel: HTMLElement,
    core: SnesPpuViewerCore,
    ui: SnesPpuViewerUi,
    info: SnesPpuInfo,
    pictures: SnesPpuPictures,
    redraw: () => void,
): void {
    const canvas = (selector: string) => panel.querySelector<HTMLCanvasElement>(selector);
    const choose = (selector: string, change: () => void) =>
        panel.querySelectorAll(selector).forEach((button) =>
            button.addEventListener("click", () => {
                change();
                redraw();
            }),
        );
    for (const [tab] of SNES_PPU_TABS) choose(`#gppu-tab-${tab}`, () => (ui.tab = tab));

    if (ui.tab === "tiles") {
        SNES_TILE_FORMATS.forEach((_, format) => choose(`#sppu-format-${format}`, () => (ui.format = format)));
        choose("#gppu-pal-prev", () => stepSnesPalette(ui, -1));
        choose("#gppu-pal-next", () => stepSnesPalette(ui, 1));
        const tiles = canvas("#sppu-tiles");
        if (!tiles || !pictures.tiles) return;
        const [width, height] = info.tiles_size;
        drawRgba(tiles, pictures.tiles, width, height);
        readOut(panel, tiles, info.tiles_none, (event) => {
            const [x, y] = picturePoint(tiles, event, width, height);
            return core.debugger_ppu_tile_readout(ui.format, x, y);
        });
    } else if (ui.tab === "backgrounds") {
        info.layers.forEach((layer, bg) => {
            if (layer.present) choose(`#gppu-layer-${bg}`, () => (ui.layer = bg));
        });
        const [width, height] = info.layer_size;
        if (pictures.layer) drawRgba(canvas("#gppu-layer"), pictures.layer, width, height);
    } else if (ui.tab === "sprites") {
        const { sprite_cell: cell, sprite_columns: columns } = info;
        const grid = canvas("#gppu-sprites");
        if (pictures.sprites) drawRgba(grid, pictures.sprites, columns * cell, Math.ceil(SNES_SPRITE_COUNT / columns) * cell);
        const detail = canvas("#gppu-sprite-detail");
        if (grid && detail) {
            detail.width = cell;
            detail.height = cell;
            const [sx, sy] = [(ui.sprite % columns) * cell, Math.floor(ui.sprite / columns) * cell];
            detail.getContext("2d")?.drawImage(grid, sx, sy, cell, cell, 0, 0, cell, cell);
        }
        panel.querySelectorAll<HTMLElement>("[data-sprite]").forEach((square) => {
            square.addEventListener("click", () => {
                ui.sprite = Number(square.dataset.sprite);
                redraw();
            });
        });
    } else if (ui.tab === "palettes") {
        panel.querySelectorAll<HTMLElement>(".gppu-swatch").forEach((square) => {
            const index = Number(square.dataset.index);
            readOut(panel, square, info.colour_none, () => core.debugger_ppu_colour_readout(index));
        });
    } else if (info.screen_size) {
        const [width, height] = info.screen_size;
        pictures.screens.forEach((screen, side) => {
            drawRgba(canvas(`#sppu-screen-${side}`), screen, width, height);
        });
    }
}
