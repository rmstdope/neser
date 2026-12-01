/**
 * The GBA PPU Viewer's markup (nr-f5at.4), drawn from the core's `debugger_ppu_json` and the
 * viewer's choices. Every word of machine state is the desktop viewer's, from the core; this file
 * lays it out with the fixed labels the desktop uses. `gba_ppu_viewer_view.ts` draws the pictures
 * into its canvases and wires it.
 */

export type GbaPpuTab = "tiles" | "backgrounds" | "sprites" | "palettes";

/** What `WasmGba.debugger_ppu_json` returns. */
export interface GbaPpuInfo {
    /** "· Mode 1". */
    mode_label: string;
    /** BG0–BG3; a layer the mode lacks has its hover words in `missing`. */
    layers: { name: string; present: boolean; missing: string | null }[];
    /** The layer shown: the chosen one, or the mode's first; null in modes 6 and 7. */
    layer: number | null;
    /** The two Frame labels in modes 4 and 5, else null. */
    frames: string[] | null;
    layer_off: string | null;
    layer_info: string | null;
    layer_size: [number, number] | null;
    /** The yellow outline's segments, x0 y0 x1 y1 in map pixels; empty on the bitmap frame not on screen. */
    outline: [number, number, number, number][];
    /** The line under the picture: the outline's caption, or the frame-not-on-screen line. */
    caption: string;
    palette_name: string;
    /** Width and height of the two Tiles halves. */
    tiles_sizes: [number, number][];
    /** The sprite grid picture: `sprite_columns` squares to a row, each `sprite_cell` pixels. */
    sprite_cell: number;
    sprite_columns: number;
    sprite_header: string;
    sprites_on_screen: boolean[];
    sprite_details: string[];
    palettes: { name: string; colours: string[] }[];
}

/** What the viewer keeps while the page lives: whether it is open, and every choice in it. */
export interface GbaPpuViewerUi {
    open: boolean;
    tab: GbaPpuTab;
    /** The chosen layer, 0–3. */
    layer: number;
    /** The chosen bitmap frame, 0 or 1. */
    frame: number;
    /** The picked sprite, 0–127. */
    sprite: number;
    colours256: boolean;
    /** 0–15 are BG 0–15, 16–31 Sprites 0–15. */
    palette: number;
}

export const GBA_PPU_TABS: [GbaPpuTab, string][] = [
    ["tiles", "Tiles"], ["backgrounds", "Backgrounds"], ["sprites", "Sprites"], ["palettes", "Palettes"],
];

export const GBA_SPRITE_COUNT = 128;

export const TILE_READOUT_NONE = "Point at a tile to read its address.";
export const COLOUR_READOUT_NONE = "Point at a colour to read its value.";

/** After a reload: closed, and when opened Tiles, BG0, frame 0, sprite 0, 16 colours, palette BG 0. */
export function newGbaPpuViewerUi(): GbaPpuViewerUi {
    return { open: false, tab: "tiles", layer: 0, frame: 0, sprite: 0, colours256: false, palette: 0 };
}

/** ◀ (-1) or ▶ (+1), round from Sprites 15 to BG 0. */
export function stepGbaPalette(palette: number, delta: number): number {
    return (((palette + delta) % 32) + 32) % 32;
}

export function esc(text: string): string {
    return text
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
}

export const pressed = (on: boolean) => ` aria-pressed="${on}"`;
export const button = (id: string, label: string, attrs = "") =>
    `<button class="dbg-btn gppu-btn" id="${id}"${attrs}>${esc(label)}</button>`;
export const readout = (text: string) => `<div class="gppu-readout" id="gppu-readout">${esc(text)}</div>`;

function tilesHtml(info: GbaPpuInfo, ui: GbaPpuViewerUi): string {
    const greyed = ui.colours256 ? " disabled" : "";
    const half = (index: number, title: string) =>
        `<div class="gppu-half">` +
        `<div class="gppu-half-title">${esc(title)}</div>` +
        `<canvas class="gppu-pic gppu-tiles" id="gppu-tiles-${index}" data-half="${index}"></canvas>` +
        `</div>`;
    return (
        `<div class="gppu-row gppu-tiles-controls">` +
        `<span>Colours:</span>` +
        button("gppu-colours-16", "16", pressed(!ui.colours256)) +
        button("gppu-colours-256", "256", pressed(ui.colours256)) +
        `<span class="gppu-palette${ui.colours256 ? " gppu-greyed" : ""}">` +
        `<span>Palette:</span>` +
        button("gppu-pal-prev", "◀", greyed) +
        `<span class="gppu-palette-name" id="gppu-pal-name">${esc(info.palette_name)}</span>` +
        button("gppu-pal-next", "▶", greyed) +
        `</span>` +
        `</div>` +
        `<div class="gppu-halves">${half(0, "Backgrounds (blocks 0–3)")}${half(1, "Sprites (blocks 4–5)")}</div>` +
        readout(TILE_READOUT_NONE)
    );
}

function backgroundsHtml(info: GbaPpuInfo, ui: GbaPpuViewerUi): string {
    const layers = info.layers.map((layer, bg) =>
        layer.present
            ? button(`gppu-layer-${bg}`, layer.name, pressed(info.layer === bg))
            : button(`gppu-layer-${bg}`, layer.name, ` aria-disabled="true" title="${esc(layer.missing ?? "")}"`),
    ).join("");
    let html = `<div class="gppu-row gppu-layers">${layers}<span class="gppu-mode">${esc(info.mode_label)}</span></div>`;
    if (info.layer === null) return html;
    if (info.frames) {
        html += `<div class="gppu-row gppu-frames"><span>Frame:</span>` +
            info.frames.map((label, frame) => button(`gppu-frame-${frame}`, label, pressed(ui.frame === frame))).join("") +
            `</div>`;
    }
    if (info.layer_off) html += `<div class="gppu-note">${esc(info.layer_off)}</div>`;
    if (info.layer_info) html += `<div class="gppu-info">${esc(info.layer_info)}</div>`;
    if (info.layer_size) {
        const [w, h] = info.layer_size;
        const lines = info.outline.map(([x1, y1, x2, y2]) =>
            `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"></line>`,
        ).join("");
        html += `<div class="gppu-map-wrap">` +
            `<canvas class="gppu-pic" id="gppu-layer"></canvas>` +
            `<svg class="gppu-outline" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none">${lines}</svg>` +
            `</div>`;
    }
    return html + `<div class="gppu-caption">${esc(info.caption)}</div>`;
}

function spritesHtml(info: GbaPpuInfo, ui: GbaPpuViewerUi): string {
    const squares = Array.from({ length: GBA_SPRITE_COUNT }, (_, i) =>
        `<button class="gppu-sprite${i === ui.sprite ? " gppu-picked" : ""}" data-sprite="${i}" aria-label="Sprite ${i}"></button>`,
    ).join("");
    const lines = info.sprite_details.map((line) => `<div class="gppu-detail-line">${esc(line)}</div>`).join("");
    return (
        `<div class="gppu-sprite-header">${esc(info.sprite_header)}</div>` +
        `<div class="gppu-sprite-wrap">` +
        `<canvas class="gppu-pic" id="gppu-sprites"></canvas>` +
        `<div class="gppu-sprite-grid" style="grid-template-columns:repeat(${info.sprite_columns}, 1fr);` +
        `grid-template-rows:repeat(${Math.ceil(GBA_SPRITE_COUNT / info.sprite_columns)}, 1fr)">${squares}</div>` +
        `</div>` +
        `<div class="gppu-detail">` +
        `<canvas class="gppu-detail-pic" id="gppu-sprite-detail"></canvas>` +
        `<div>${lines}</div>` +
        `</div>`
    );
}

function palettesHtml(info: GbaPpuInfo): string {
    const grid = (bank: number) => {
        const { name, colours } = info.palettes[bank];
        const swatches = colours.map((colour, i) =>
            `<span class="gppu-swatch" data-bank="${bank}" data-palette="${Math.floor(i / 16)}" ` +
            `data-colour="${i % 16}" style="background:${esc(colour)}"></span>`,
        ).join("");
        return `<div class="gppu-grid-block"><div class="gppu-grid-title">${esc(name)}</div>` +
            `<div class="gppu-grid">${swatches}</div></div>`;
    };
    return `<div class="gppu-grids">${grid(0)}${grid(1)}</div>` + readout(COLOUR_READOUT_NONE);
}

/** The viewer laid over the panel's code and registers: heading, tabs, and the chosen tab. */
export function buildGbaPpuViewerHtml(info: GbaPpuInfo, ui: GbaPpuViewerUi): string {
    const tabs = GBA_PPU_TABS.map(([tab, label]) =>
        `<button class="gppu-tab" id="gppu-tab-${tab}" role="tab" aria-selected="${tab === ui.tab}">${label}</button>`,
    ).join("");
    const body = ui.tab === "backgrounds" ? backgroundsHtml(info, ui)
        : ui.tab === "sprites" ? spritesHtml(info, ui)
            : ui.tab === "palettes" ? palettesHtml(info)
                : tilesHtml(info, ui);
    return (
        `<div class="debugger-ppu-overlay gppu-overlay">` +
        `<span class="debugger-ppu-title">GBA PPU Viewer</span>` +
        `<div class="gppu-tabs" role="tablist">${tabs}</div>` +
        `<div class="debugger-ppu-section gppu-body">${body}</div>` +
        `</div>`
    );
}
