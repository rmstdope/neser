/**
 * The SNES PPU Viewer's markup (nr-hhfy.4), drawn from the core's `debugger_ppu_json` and the
 * viewer's choices, in the browser GBA viewer's layout. Every word of machine state is the desktop
 * viewer's, from the core; this file lays it out with the fixed labels the desktop uses.
 * `snes_ppu_viewer_view.ts` draws the pictures into its canvases and wires it.
 */

import { esc } from "./cpu_debugger_panel";
import { button, pressed, readout } from "./gba_ppu_viewer";

export type SnesPpuTab = "tiles" | "backgrounds" | "sprites" | "palettes" | "screen";

/** What `WasmSnes.debugger_ppu_json` returns; null with no game. */
export interface SnesPpuInfo {
    palette_name: string;
    /** 256 colours and Mode 7 have no palette to step. */
    palette_greyed: boolean;
    /** Width and height of the Tiles picture. */
    tiles_size: [number, number];
    tiles_caption: string;
    /** The Tiles read-out with nothing pointed at. */
    tiles_none: string;
    /** "· Mode 1". */
    mode_label: string;
    /** BG1–BG4; a layer the mode lacks has its hover words in `missing`. */
    layers: { name: string; present: boolean; missing: string | null }[];
    /** The layer shown: the chosen one, or the first when the mode lacks it. */
    layer: number;
    layer_off: string | null;
    layer_info: string;
    layer_size: [number, number];
    /** The yellow outline's segments, x0 y0 x1 y1 in map pixels. */
    outline: [number, number, number, number][];
    caption: string;
    sprite_header: string;
    /** The orange words after the header, or null. */
    too_many: string | null;
    /** The sprite grid picture: `sprite_columns` squares to a row, each `sprite_cell` pixels. */
    sprite_cell: number;
    sprite_columns: number;
    sprite_details: string[];
    /** The labels of the palette grid's top and bottom halves. */
    palette_halves: { name: string; palettes: string }[];
    /** All of colour memory, "#rrggbb". */
    colours: string[];
    /** The Palettes read-out with nothing pointed at. */
    colour_none: string;
    blanked: string | null;
    /** Main and sub screen, each with which layers the game puts on it. */
    screens: { name: string; ticks: { name: string; on: boolean }[] }[];
    /** Width and height of the screen pictures; null unless asked for. */
    screen_size: [number, number] | null;
    colour_math: string;
    windows: string | null;
    brightness: string;
}

/** What the viewer keeps while the page lives: whether it is open, and every choice in it. */
export interface SnesPpuViewerUi {
    open: boolean;
    tab: SnesPpuTab;
    /** The Tiles colour format: its button's place in `SNES_TILE_FORMATS`. */
    format: number;
    /** The four-colour palette, 0–31. */
    palette4: number;
    /** The sixteen-colour palette: 0–7 backgrounds, 8–15 sprites. */
    palette16: number;
    /** The chosen layer, 0–3 (BG1–BG4). */
    layer: number;
    /** The picked sprite, 0–127. */
    sprite: number;
}

export const SNES_PPU_TABS: [SnesPpuTab, string][] = [
    ["tiles", "Tiles"], ["backgrounds", "Backgrounds"], ["sprites", "Sprites"], ["palettes", "Palettes"],
    ["screen", "Screen"],
];

export const SNES_TILE_FORMATS = ["4", "16", "256", "Mode 7"];

export const SNES_SPRITE_COUNT = 128;

/** After a reload: closed, and when opened Tiles, 16 colours, Backgrounds palette 0, BG1, sprite 0. */
export function newSnesPpuViewerUi(): SnesPpuViewerUi {
    return { open: false, tab: "tiles", format: 1, palette4: 0, palette16: 0, layer: 0, sprite: 0 };
}

/** The palette the chosen format uses; 0 where it has none. */
export function snesPalette(ui: SnesPpuViewerUi): number {
    return ui.format === 0 ? ui.palette4 : ui.format === 1 ? ui.palette16 : 0;
}

/** ◀ (-1) or ▶ (+1) through the chosen format's palettes, round; each format keeps its own. */
export function stepSnesPalette(ui: SnesPpuViewerUi, delta: number): void {
    const step = (palette: number, count: number) => (((palette + delta) % count) + count) % count;
    if (ui.format === 0) ui.palette4 = step(ui.palette4, 32);
    else if (ui.format === 1) ui.palette16 = step(ui.palette16, 16);
}

const note = (text: string) => `<div class="gppu-note">${esc(text)}</div>`;

function tilesHtml(info: SnesPpuInfo, ui: SnesPpuViewerUi): string {
    const greyed = info.palette_greyed ? " disabled" : "";
    const formats = SNES_TILE_FORMATS.map((label, i) =>
        button(`sppu-format-${i}`, label, pressed(ui.format === i)),
    ).join("");
    return (
        `<div class="gppu-row gppu-tiles-controls">` +
        `<span>Colours:</span>` +
        formats +
        `<span class="gppu-palette${info.palette_greyed ? " gppu-greyed" : ""}">` +
        `<span>Palette:</span>` +
        button("gppu-pal-prev", "◀", greyed) +
        `<span class="gppu-palette-name">${esc(info.palette_name)}</span>` +
        button("gppu-pal-next", "▶", greyed) +
        `</span>` +
        `</div>` +
        `<div class="gppu-caption">${esc(info.tiles_caption)}</div>` +
        `<canvas class="gppu-pic" id="sppu-tiles"></canvas>` +
        readout(info.tiles_none)
    );
}

function backgroundsHtml(info: SnesPpuInfo): string {
    const layers = info.layers.map((layer, bg) =>
        layer.present
            ? button(`gppu-layer-${bg}`, layer.name, pressed(info.layer === bg))
            : button(`gppu-layer-${bg}`, layer.name, ` aria-disabled="true" title="${esc(layer.missing ?? "")}"`),
    ).join("");
    const [width, height] = info.layer_size;
    const lines = info.outline.map(([x1, y1, x2, y2]) =>
        `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"></line>`,
    ).join("");
    return (
        `<div class="gppu-row gppu-layers">${layers}<span class="gppu-mode">${esc(info.mode_label)}</span></div>` +
        (info.layer_off ? note(info.layer_off) : "") +
        `<div class="gppu-info">${esc(info.layer_info)}</div>` +
        `<div class="gppu-map-wrap">` +
        `<canvas class="gppu-pic" id="gppu-layer"></canvas>` +
        `<svg class="gppu-outline" viewBox="0 0 ${width} ${height}" preserveAspectRatio="none">${lines}</svg>` +
        `</div>` +
        `<div class="gppu-caption">${esc(info.caption)}</div>`
    );
}

function spritesHtml(info: SnesPpuInfo, ui: SnesPpuViewerUi): string {
    const squares = Array.from({ length: SNES_SPRITE_COUNT }, (_, i) =>
        `<button class="gppu-sprite${i === ui.sprite ? " gppu-picked" : ""}" data-sprite="${i}" aria-label="Sprite ${i}"></button>`,
    ).join("");
    const lines = info.sprite_details.map((line) => `<div class="gppu-detail-line">${esc(line)}</div>`).join("");
    const tooMany = info.too_many ? ` <span class="gppu-note">${esc(info.too_many)}</span>` : "";
    return (
        `<div class="gppu-sprite-header">${esc(info.sprite_header)}${tooMany}</div>` +
        `<div class="gppu-sprite-wrap">` +
        `<canvas class="gppu-pic" id="gppu-sprites"></canvas>` +
        `<div class="gppu-sprite-grid" style="grid-template-columns:repeat(${info.sprite_columns}, 1fr);` +
        `grid-template-rows:repeat(${Math.ceil(SNES_SPRITE_COUNT / info.sprite_columns)}, 1fr)">${squares}</div>` +
        `</div>` +
        `<div class="gppu-detail">` +
        `<canvas class="gppu-detail-pic" id="gppu-sprite-detail"></canvas>` +
        `<div>${lines}</div>` +
        `</div>`
    );
}

function palettesHtml(info: SnesPpuInfo): string {
    const labels = info.palette_halves.map((half) =>
        `<div class="sppu-half-label"><div>${esc(half.name)}</div><div>${esc(half.palettes)}</div></div>`,
    ).join("");
    const swatches = info.colours.map((colour, i) =>
        `<span class="gppu-swatch" data-index="${i}" style="background:${esc(colour)}"></span>`,
    ).join("");
    return (
        `<div class="sppu-palettes"><div class="sppu-half-labels">${labels}</div>` +
        `<div class="gppu-grid">${swatches}</div></div>` +
        readout(info.colour_none)
    );
}

function screenHtml(info: SnesPpuInfo): string {
    const screens = info.screens.map((screen, side) => {
        const ticks = screen.ticks.map((tick) =>
            `<label><input type="checkbox" disabled${tick.on ? " checked" : ""}>${esc(tick.name)}</label>`,
        ).join("");
        return (
            `<div class="sppu-screen">` +
            `<div class="gppu-half-title">${esc(screen.name)}</div>` +
            `<canvas class="gppu-pic" id="sppu-screen-${side}"></canvas>` +
            `<div class="sppu-ticks" id="sppu-ticks-${side}">${ticks}</div>` +
            `</div>`
        );
    }).join("");
    const lines = [info.colour_math, info.windows, info.brightness]
        .filter((line): line is string => line !== null)
        .map((line) => `<div class="sppu-line">${esc(line)}</div>`)
        .join("");
    return (info.blanked ? note(info.blanked) : "") + `<div class="sppu-screens">${screens}</div>` + lines;
}

/** The viewer laid over the panel's code and registers: heading, tabs, and the chosen tab. */
export function buildSnesPpuViewerHtml(info: SnesPpuInfo, ui: SnesPpuViewerUi): string {
    const tabs = SNES_PPU_TABS.map(([tab, label]) =>
        `<button class="gppu-tab" id="gppu-tab-${tab}" role="tab" aria-selected="${tab === ui.tab}">${label}</button>`,
    ).join("");
    const body = {
        tiles: () => tilesHtml(info, ui),
        backgrounds: () => backgroundsHtml(info),
        sprites: () => spritesHtml(info, ui),
        palettes: () => palettesHtml(info),
        screen: () => screenHtml(info),
    }[ui.tab]();
    return (
        `<div class="debugger-ppu-overlay gppu-overlay">` +
        `<span class="debugger-ppu-title">SNES PPU Viewer</span>` +
        `<div class="gppu-tabs" role="tablist">${tabs}</div>` +
        `<div class="debugger-ppu-section gppu-body">${body}</div>` +
        `</div>`
    );
}
