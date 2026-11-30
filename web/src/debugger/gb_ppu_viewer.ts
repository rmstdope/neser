/**
 * The Game Boy PPU viewer's markup and words, drawn from the core's `debugger_ppu_info_json` and
 * the viewer's own choices (tab, map, sprite, palette). Pure: `app.ts` puts the HTML over the
 * debugger's code, draws the pictures into its canvases and wires its buttons; everything a
 * person reads is decided here.
 */

export interface GbPpuSprite {
    y: number; x: number; tile: number;
    /** A Color game's palette 0–7, or 0/1 for OBP0/OBP1. */
    palette: number;
    bank: number;
    behind: boolean; flip_h: boolean; flip_v: boolean;
    on_screen: boolean;
}

/** What the core's `debugger_ppu_info_json` returns. */
export interface GbPpuInfo {
    /** A Game Boy Color game (a plain game the Color colourises is plain). */
    color: boolean;
    lcd_on: boolean;
    bg_on: boolean;
    window_on: boolean;
    /** 0 = 9800, 1 = 9C00. */
    bg_map: number;
    window_map: number;
    tiles_8000: boolean;
    scx: number; scy: number; wx: number; wy: number;
    tall_sprites: boolean;
    sprites: GbPpuSprite[];
    /** Eight palettes of four RGB555 words. */
    bg_palettes: number[][];
    obj_palettes: number[][];
    bgp: number; obp0: number; obp1: number;
}

export type GbPpuTab = "tiles" | "backgrounds" | "sprites" | "palettes";
export type GbPpuMap = 0 | 1;

/** What the viewer keeps between draws, and the browser remembers. */
export interface GbPpuViewerUi {
    tab: GbPpuTab;
    map: GbPpuMap;
    /** The picked sprite, 0–39. */
    sprite: number;
    /** The Tiles palette by name ("BG 5", "OBP1"). */
    palette: string;
}

export interface GbRect { x: number; y: number; width: number; height: number }

/** A colour square on the Palettes tab. */
export interface GbSwatch { kind: "bg" | "obj" | "bgp" | "obp0" | "obp1"; palette: number; colour: number }

export const GB_PPU_TABS: [GbPpuTab, string][] = [
    ["tiles", "Tiles"], ["backgrounds", "Backgrounds"], ["sprites", "Sprites"], ["palettes", "Palettes"],
];

/** The first time: Tiles, map 9800, sprite 0, the first palette. */
export function newGbPpuViewerUi(): GbPpuViewerUi {
    return { tab: "tiles", map: 0, sprite: 0, palette: "BG 0" };
}

/** A bank's picture: 16 × 24 tiles. */
export const GB_TILE_BANK_WIDTH = 128;
export const GB_TILE_BANK_HEIGHT = 192;
export const GB_MAP_SIZE = 256;
const SCREEN_WIDTH = 160;
const SCREEN_HEIGHT = 144;
/** The desktop's four greys, lightest first. */
const GREYS = [255, 170, 85, 0];

const h2 = (n: number) => (n & 0xff).toString(16).toUpperCase().padStart(2, "0");
const h3 = (n: number) => (n & 0xfff).toString(16).toUpperCase().padStart(3, "0");
const h4 = (n: number) => (n & 0xffff).toString(16).toUpperCase().padStart(4, "0");
const mapName = (map: number) => (map === 1 ? "9C00" : "9800");

function esc(text: unknown): string {
    return String(text)
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
}

// ── Tiles ──

/** The palettes the Tiles arrows step through. */
export function gbViewerPaletteNames(color: boolean): string[] {
    if (!color) return ["BGP", "OBP0", "OBP1"];
    const eight = (prefix: string) => Array.from({ length: 8 }, (_, i) => `${prefix} ${i}`);
    return [...eight("BG"), ...eight("Sprites")];
}

/** The palette `name` stands for on this game, or the first when it has none by that name. */
export function resolveGbViewerPalette(name: string, color: boolean): { name: string; index: number } {
    const names = gbViewerPaletteNames(color);
    const index = Math.max(0, names.indexOf(name));
    return { name: names[index], index };
}

/** The palette ◀ (-1) or ▶ (+1) moves to, round from the last to the first. */
export function stepGbViewerPalette(name: string, color: boolean, delta: number): string {
    const names = gbViewerPaletteNames(color);
    const { index } = resolveGbViewerPalette(name, color);
    return names[(index + delta + names.length) % names.length];
}

/** The tile under (x, y) of a bank's 128×192 picture. */
export function gbTileAt(x: number, y: number): number {
    const col = Math.min(15, Math.max(0, Math.floor(x / 8)));
    const row = Math.min(23, Math.max(0, Math.floor(y / 8)));
    return row * 16 + col;
}

export function gbTileReadout(tile: number | null, bank: number, color: boolean): string {
    if (tile === null) return "Point at a tile to read its address.";
    const address = h4(0x8000 + tile * 16);
    return color ? `Tile ${h3(tile)} · bank ${bank} · ${address}` : `Tile ${h3(tile)} · ${address}`;
}

// ── Backgrounds ──

function mapUsers(info: GbPpuInfo, map: number) {
    return { bg: info.bg_map === map, window: info.window_map === map };
}

export function gbMapButtonLabel(info: GbPpuInfo, map: number): string {
    const users = mapUsers(info, map);
    const names = [users.bg ? "background" : "", users.window ? "window" : ""].filter((n) => n !== "");
    return `${mapName(map)} · ${names.length === 0 ? "not used" : names.join(" · ")}`;
}

export function gbMapInfoLine(info: GbPpuInfo, map: number): string {
    const users = mapUsers(info, map);
    const tiles = `tiles at ${info.tiles_8000 ? "8000" : "8800"}`;
    const scroll = `scroll X=${info.scx} Y=${info.scy}`;
    const at = `X=${info.wx} Y=${info.wy}`;
    const name = mapName(map);
    if (users.bg && users.window) return `${name}: background and window · ${tiles} · ${scroll} · window at ${at}`;
    if (users.bg) return `${name}: background · ${tiles} · ${scroll}`;
    if (users.window) return `${name}: window · at ${at} · ${tiles}`;
    return `${name}: not used by the background or the window`;
}

/** The orange lines for the chosen map's layers that are turned off. */
export function gbMapNotes(info: GbPpuInfo, map: number): string[] {
    const users = mapUsers(info, map);
    const notes = [];
    if (users.bg && !info.bg_on) notes.push("The background is turned off: not on screen.");
    if (users.window && !info.window_on) notes.push("The window is turned off: not on screen.");
    return notes;
}

/** The scrolled 160×144 view on the 256×256 map, in up to four parts where it wraps. */
export function gbBackgroundRects(scx: number, scy: number): GbRect[] {
    const spans = (start: number, length: number) =>
        start + length > GB_MAP_SIZE
            ? [[start, GB_MAP_SIZE - start], [0, start + length - GB_MAP_SIZE]]
            : [[start, length]];
    const rects = [];
    for (const [x, width] of spans(scx & 0xff, SCREEN_WIDTH)) {
        for (const [y, height] of spans(scy & 0xff, SCREEN_HEIGHT)) {
            rects.push({ x, y, width, height });
        }
    }
    return rects;
}

/** The part of the window's map on screen: from its top left corner to the screen's edges. */
export function gbWindowRect(wx: number, wy: number): GbRect | null {
    if (wx > 166 || wy > 143) return null;
    const left = Math.max(0, wx - 7);
    return { x: Math.max(0, 7 - wx), y: 0, width: SCREEN_WIDTH - left, height: SCREEN_HEIGHT - wy };
}

/** The yellow outlines on `map`: each layer that uses it and is on. */
export function gbMapOutlines(info: GbPpuInfo, map: number): GbRect[] {
    const users = mapUsers(info, map);
    const rects = [];
    if (users.bg && info.bg_on) rects.push(...gbBackgroundRects(info.scx, info.scy));
    const window = gbWindowRect(info.wx, info.wy);
    if (users.window && info.window_on && window) rects.push(window);
    return rects;
}

// ── Sprites ──

export function gbSpriteHeader(info: GbPpuInfo): string {
    const onScreen = info.sprites.filter((s) => s.on_screen).length;
    return `${info.sprites.length} sprites · ${onScreen} on screen`;
}

export function gbSpriteDetailLines(info: GbPpuInfo, index: number): string[] {
    const s = info.sprites[index];
    if (!s || !s.on_screen) return [`Sprite ${index} · hidden`];
    const size = info.tall_sprites ? "8×16" : "8×8";
    const palette = info.color ? `palette ${s.palette} · bank ${s.bank}` : (s.palette === 1 ? "OBP1" : "OBP0");
    const flip = s.flip_h && s.flip_v ? "flipped H+V" : s.flip_h ? "flipped H" : s.flip_v ? "flipped V" : "not flipped";
    return [
        `Sprite ${index} · X=${s.x} Y=${s.y}`,
        `${size} · tile ${h2(s.tile)} · ${palette}`,
        `${s.behind ? "behind background" : "in front of background"} · ${flip}`,
    ];
}

// ── Palettes ──

const five = (word: number, shift: number) => (word >> shift) & 0x1f;

function register(info: GbPpuInfo, kind: GbSwatch["kind"]): number {
    return kind === "obp0" ? info.obp0 : kind === "obp1" ? info.obp1 : info.bgp;
}

/** The colour a square shows, as CSS: a Color game's raw colour, or a plain game's grey. */
export function gbSwatchColour(info: GbPpuInfo, swatch: GbSwatch): string {
    if (swatch.kind === "bg" || swatch.kind === "obj") {
        const word = (swatch.kind === "bg" ? info.bg_palettes : info.obj_palettes)[swatch.palette][swatch.colour];
        const scale = (v: number) => v * 8 + Math.floor(v / 4);
        return `rgb(${scale(five(word, 0))}, ${scale(five(word, 5))}, ${scale(five(word, 10))})`;
    }
    const grey = GREYS[(register(info, swatch.kind) >> (swatch.colour * 2)) & 3];
    return `rgb(${grey}, ${grey}, ${grey})`;
}

export function gbPaletteReadout(info: GbPpuInfo, swatch: GbSwatch | null): string {
    if (swatch === null) return "Point at a colour to read its value.";
    if (swatch.kind === "bg" || swatch.kind === "obj") {
        const word = (swatch.kind === "bg" ? info.bg_palettes : info.obj_palettes)[swatch.palette][swatch.colour];
        const title = swatch.kind === "bg" ? "Backgrounds" : "Sprites";
        return `${title} palette ${swatch.palette}, colour ${swatch.colour} · ${h4(word)} · ` +
            `R=${five(word, 0)} G=${five(word, 5)} B=${five(word, 10)}`;
    }
    const name = swatch.kind.toUpperCase();
    const value = register(info, swatch.kind);
    return `${name} colour ${swatch.colour} · shade ${(value >> (swatch.colour * 2)) & 3} · ${name}=${h2(value)}`;
}

// ── Markup ──

const button = (id: string, label: string, cls = "", attrs = "") =>
    `<button class="dbg-btn${cls ? ` ${cls}` : ""}" id="${id}"${attrs}>${esc(label)}</button>`;

const readout = (text: string) => `<div class="gb-ppu-readout" id="dbg-gb-ppu-readout">${esc(text)}</div>`;

function tilesHtml(info: GbPpuInfo, ui: GbPpuViewerUi): string {
    const palette = resolveGbViewerPalette(ui.palette, info.color);
    const bank = (n: number) =>
        `<div class="gb-ppu-bank">` +
        (info.color ? `<div class="gb-ppu-bank-title">Bank ${n}</div>` : "") +
        `<canvas class="gb-ppu-tiles gb-ppu-pic" id="dbg-gb-ppu-tiles-${n}" data-bank="${n}"></canvas>` +
        `</div>`;
    return (
        `<div class="gb-ppu-row gb-ppu-palette-row">` +
        `<span>Palette:</span>` +
        button("dbg-gb-ppu-pal-prev", "◀") +
        `<span class="gb-ppu-palette-name" id="dbg-gb-ppu-pal-name">${esc(palette.name)}</span>` +
        button("dbg-gb-ppu-pal-next", "▶") +
        `</div>` +
        `<div class="gb-ppu-banks">${bank(0)}${info.color ? bank(1) : ""}</div>` +
        readout(gbTileReadout(null, 0, info.color))
    );
}

function backgroundsHtml(info: GbPpuInfo, ui: GbPpuViewerUi): string {
    const buttons = ([0, 1] as const).map((map) =>
        button(`dbg-gb-ppu-map-${map}`, gbMapButtonLabel(info, map), "gb-ppu-map-btn", ` aria-pressed="${map === ui.map}"`),
    ).join("");
    const notes = gbMapNotes(info, ui.map).map((note) => `<div class="gb-ppu-note">${esc(note)}</div>`).join("");
    const pct = (v: number) => `${(v / GB_MAP_SIZE) * 100}%`;
    const outlines = gbMapOutlines(info, ui.map);
    const boxes = outlines.map((r) =>
        `<div class="gb-ppu-outline" style="left:${pct(r.x)};top:${pct(r.y)};width:${pct(r.width)};height:${pct(r.height)}"></div>`,
    ).join("");
    return (
        `<div class="gb-ppu-row">${buttons}</div>` +
        notes +
        `<div class="gb-ppu-info">${esc(gbMapInfoLine(info, ui.map))}</div>` +
        `<div class="gb-ppu-map-wrap"><canvas class="gb-ppu-pic" id="dbg-gb-ppu-map"></canvas>${boxes}</div>` +
        (outlines.length > 0 ? `<div class="gb-ppu-caption">Yellow outline: the part on screen now.</div>` : "")
    );
}

function spritesHtml(info: GbPpuInfo, ui: GbPpuViewerUi): string {
    const shape = info.tall_sprites ? " gb-ppu-tall" : "";
    const squares = info.sprites.map((s, i) => {
        const cls = ["gb-ppu-sprite", s.on_screen ? "" : "gb-ppu-hidden", i === ui.sprite ? "gb-ppu-picked" : ""]
            .filter((c) => c !== "").join(" ");
        const picture = s.on_screen ? `<canvas class="gb-ppu-sprite-pic${shape}" id="dbg-gb-ppu-sprite-pic-${i}"></canvas>` : "";
        return `<button class="${cls}" id="dbg-gb-ppu-sprite-${i}" aria-label="Sprite ${i}">${picture}</button>`;
    }).join("");
    const picked = info.sprites[ui.sprite];
    const lines = gbSpriteDetailLines(info, ui.sprite).map((l) => `<div class="gb-ppu-detail-line">${esc(l)}</div>`).join("");
    return (
        `<div class="gb-ppu-sprite-header">${esc(gbSpriteHeader(info))}</div>` +
        `<div class="gb-ppu-sprite-grid">${squares}</div>` +
        `<div class="gb-ppu-detail">` +
        (picked?.on_screen ? `<canvas class="gb-ppu-detail-pic${shape}" id="dbg-gb-ppu-sprite-detail"></canvas>` : "") +
        `<div>${lines}</div>` +
        `</div>`
    );
}

function swatchHtml(info: GbPpuInfo, swatch: GbSwatch): string {
    return `<span class="gb-ppu-swatch" data-kind="${swatch.kind}" data-palette="${swatch.palette}" ` +
        `data-colour="${swatch.colour}" style="background:${gbSwatchColour(info, swatch)}"></span>`;
}

function palettesHtml(info: GbPpuInfo): string {
    const row = (name: string, swatches: GbSwatch[]) =>
        `<span class="gb-ppu-row-name">${esc(name)}</span>` + swatches.map((s) => swatchHtml(info, s)).join("");
    const four = (kind: GbSwatch["kind"], palette: number) =>
        [0, 1, 2, 3].map((colour) => ({ kind, palette, colour }));
    let grids;
    if (info.color) {
        const grid = (title: string, kind: "bg" | "obj") =>
            `<div class="gb-ppu-grid-block"><div class="gb-ppu-grid-title">${title}</div>` +
            `<div class="gb-ppu-grid">${[0, 1, 2, 3, 4, 5, 6, 7].map((p) => row(String(p), four(kind, p))).join("")}</div></div>`;
        grids = `<div class="gb-ppu-grids">${grid("Backgrounds", "bg")}${grid("Sprites", "obj")}</div>`;
    } else {
        const kinds = [["BGP", "bgp"], ["OBP0", "obp0"], ["OBP1", "obp1"]] as const;
        grids = `<div class="gb-ppu-grid">${kinds.map(([name, kind]) => row(name, four(kind, 0))).join("")}</div>`;
    }
    return grids + readout(gbPaletteReadout(info, null));
}

/** The viewer over the debugger's code: title, tabs, and the chosen tab. */
export function buildGbPpuViewerHtml(info: GbPpuInfo, ui: GbPpuViewerUi): string {
    const tabs = GB_PPU_TABS.map(([tab, label]) =>
        `<button class="gb-ppu-tab" id="dbg-gb-ppu-tab-${tab}" role="tab" aria-selected="${tab === ui.tab}">${label}</button>`,
    ).join("");
    const body = ui.tab === "backgrounds" ? backgroundsHtml(info, ui)
        : ui.tab === "sprites" ? spritesHtml(info, ui)
            : ui.tab === "palettes" ? palettesHtml(info)
                : tilesHtml(info, ui);
    return (
        `<div class="debugger-ppu-overlay gb-ppu-overlay">` +
        `<span class="debugger-ppu-title">PPU Viewer</span>` +
        `<div class="gb-ppu-tabs" role="tablist">${tabs}</div>` +
        `<div class="debugger-ppu-section gb-ppu-body">${body}</div>` +
        `</div>`
    );
}
