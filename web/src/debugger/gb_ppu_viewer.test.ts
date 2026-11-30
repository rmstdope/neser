/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";

import {
    type GbPpuInfo,
    type GbPpuSprite,
    buildGbPpuViewerHtml,
    gbBackgroundRects,
    gbMapButtonLabel,
    gbMapInfoLine,
    gbMapNotes,
    gbMapOutlines,
    gbPaletteReadout,
    gbSpriteDetailLines,
    gbSpriteHeader,
    gbTileAt,
    gbTileReadout,
    gbViewerPaletteNames,
    gbWindowRect,
    newGbPpuViewerUi,
    resolveGbViewerPalette,
    stepGbViewerPalette,
} from "./gb_ppu_viewer";

const hiddenSprite: GbPpuSprite = {
    y: 0, x: 0, tile: 0, palette: 0, bank: 0, behind: false, flip_h: false, flip_v: false, on_screen: false,
};

function info(overrides: Partial<GbPpuInfo> = {}): GbPpuInfo {
    return {
        color: true,
        lcd_on: true,
        bg_on: true,
        window_on: true,
        bg_map: 0,
        window_map: 1,
        tiles_8000: false,
        scx: 48,
        scy: 0,
        wx: 7,
        wy: 104,
        tall_sprites: false,
        sprites: Array.from({ length: 40 }, () => ({ ...hiddenSprite })),
        bg_palettes: Array.from({ length: 8 }, () => [0, 0, 0, 0]),
        obj_palettes: Array.from({ length: 8 }, () => [0, 0, 0, 0]),
        bgp: 0xe4,
        obp0: 0xe4,
        obp1: 0xe4,
        ...overrides,
    };
}

function dom(html: string) {
    const root = document.createElement("div");
    root.innerHTML = html;
    return root;
}

const text = (root: HTMLElement, selector: string) =>
    Array.from(root.querySelectorAll(selector)).map((el) => el.textContent);

describe("the Tiles palettes", () => {
    it("are BG 0 … BG 7 then Sprites 0 … Sprites 7 on a Color game, BGP, OBP0, OBP1 on a plain one", () => {
        expect(gbViewerPaletteNames(true)).toEqual([
            "BG 0", "BG 1", "BG 2", "BG 3", "BG 4", "BG 5", "BG 6", "BG 7",
            "Sprites 0", "Sprites 1", "Sprites 2", "Sprites 3", "Sprites 4", "Sprites 5", "Sprites 6", "Sprites 7",
        ]);
        expect(gbViewerPaletteNames(false)).toEqual(["BGP", "OBP0", "OBP1"]);
    });

    it("fall back to the first when the remembered one does not fit the game", () => {
        expect(resolveGbViewerPalette("BG 5", false)).toEqual({ name: "BGP", index: 0 });
        expect(resolveGbViewerPalette("OBP1", true)).toEqual({ name: "BG 0", index: 0 });
        expect(resolveGbViewerPalette("Sprites 2", true)).toEqual({ name: "Sprites 2", index: 10 });
    });

    it("step with the arrows, round from the last to the first", () => {
        expect(stepGbViewerPalette("BG 7", true, 1)).toBe("Sprites 0");
        expect(stepGbViewerPalette("Sprites 7", true, 1)).toBe("BG 0");
        expect(stepGbViewerPalette("BGP", false, -1)).toBe("OBP1");
    });
});

describe("the Tiles read-out", () => {
    it("names the tile under the mouse, its bank on a Color game, and its address", () => {
        // Tile 01A is column 10 of row 1, 16 tiles to a row, in a 128×192 picture.
        expect(gbTileAt(10 * 8 + 3, 8 + 5)).toBe(0x1a);
        expect(gbTileReadout(0x1a, 0, true)).toBe("Tile 01A · bank 0 · 81A0");
        expect(gbTileReadout(0x1a, 1, true)).toBe("Tile 01A · bank 1 · 81A0");
        expect(gbTileReadout(0x1a, 0, false)).toBe("Tile 01A · 81A0");
        expect(gbTileReadout(0x17f, 0, false)).toBe("Tile 17F · 97F0");
    });

    it("asks to point when nothing is under the mouse", () => {
        expect(gbTileReadout(null, 0, true)).toBe("Point at a tile to read its address.");
    });
});

describe("the Backgrounds map buttons", () => {
    it("name what uses each map", () => {
        expect(gbMapButtonLabel(info(), 0)).toBe("9800 · background");
        expect(gbMapButtonLabel(info(), 1)).toBe("9C00 · window");
        expect(gbMapButtonLabel(info({ window_map: 0 }), 0)).toBe("9800 · background · window");
        expect(gbMapButtonLabel(info({ window_map: 0 }), 1)).toBe("9C00 · not used");
    });
});

describe("the Backgrounds info line", () => {
    it("reads the background's tiles and scroll", () => {
        expect(gbMapInfoLine(info(), 0)).toBe("9800: background · tiles at 8800 · scroll X=48 Y=0");
        expect(gbMapInfoLine(info({ tiles_8000: true }), 0)).toBe("9800: background · tiles at 8000 · scroll X=48 Y=0");
    });

    it("reads the window's position and tiles", () => {
        expect(gbMapInfoLine(info(), 1)).toBe("9C00: window · at X=7 Y=104 · tiles at 8800");
    });

    it("says a map neither layer uses is not used", () => {
        expect(gbMapInfoLine(info({ window_map: 0 }), 1)).toBe("9C00: not used by the background or the window");
    });

    it("names both layers on one map", () => {
        expect(gbMapInfoLine(info({ window_map: 0 }), 0)).toBe(
            "9800: background and window · tiles at 8800 · scroll X=48 Y=0 · window at X=7 Y=104",
        );
    });
});

describe("the Backgrounds orange notes", () => {
    it("say a layer of the chosen map is turned off", () => {
        expect(gbMapNotes(info({ window_on: false }), 1)).toEqual(["The window is turned off: not on screen."]);
        expect(gbMapNotes(info({ bg_on: false, window_on: false, window_map: 0 }), 0)).toEqual([
            "The background is turned off: not on screen.",
            "The window is turned off: not on screen.",
        ]);
        expect(gbMapNotes(info({ window_on: false }), 0)).toEqual([]);
        expect(gbMapNotes(info(), 1)).toEqual([]);
    });
});

describe("the on-screen outlines", () => {
    it("are the scrolled 160×144 view, wrapping at the edges of the 256×256 map", () => {
        expect(gbBackgroundRects(48, 0)).toEqual([{ x: 48, y: 0, width: 160, height: 144 }]);
        expect(gbBackgroundRects(200, 0)).toEqual([
            { x: 200, y: 0, width: 56, height: 144 },
            { x: 0, y: 0, width: 104, height: 144 },
        ]);
        expect(gbBackgroundRects(0, 200)).toEqual([
            { x: 0, y: 200, width: 160, height: 56 },
            { x: 0, y: 0, width: 160, height: 88 },
        ]);
        expect(gbBackgroundRects(200, 200)).toHaveLength(4);
    });

    it("are the part of the window on screen", () => {
        expect(gbWindowRect(7, 104)).toEqual({ x: 0, y: 0, width: 160, height: 40 });
        expect(gbWindowRect(87, 0)).toEqual({ x: 0, y: 0, width: 80, height: 144 });
        // WX below 7 starts the window off the left edge.
        expect(gbWindowRect(3, 0)).toEqual({ x: 4, y: 0, width: 160, height: 144 });
        expect(gbWindowRect(167, 0)).toBeNull();
        expect(gbWindowRect(7, 144)).toBeNull();
    });

    it("mark each layer that uses the map and is on", () => {
        expect(gbMapOutlines(info(), 0)).toEqual([{ x: 48, y: 0, width: 160, height: 144 }]);
        expect(gbMapOutlines(info(), 1)).toEqual([{ x: 0, y: 0, width: 160, height: 40 }]);
        expect(gbMapOutlines(info({ window_map: 0 }), 0)).toHaveLength(2);
        expect(gbMapOutlines(info({ window_on: false }), 1)).toEqual([]);
        expect(gbMapOutlines(info({ window_map: 0 }), 1)).toEqual([]);
    });
});

describe("the Sprites words", () => {
    const sprites = info().sprites.map((s, i) => ({ ...s, on_screen: i < 11 }));

    it("count the sprites on screen", () => {
        expect(gbSpriteHeader(info({ sprites }))).toBe("40 sprites · 11 on screen");
        expect(gbSpriteHeader(info())).toBe("40 sprites · 0 on screen");
    });

    it("describe a Color game's sprite", () => {
        const s = { ...hiddenSprite, on_screen: true, x: 88, y: 96, tile: 0x2c, palette: 3, bank: 1, flip_h: true };
        const all = info({ tall_sprites: true, sprites: [...info().sprites.slice(0, 3), s, ...info().sprites.slice(4)] });
        expect(gbSpriteDetailLines(all, 3)).toEqual([
            "Sprite 3 · X=88 Y=96",
            "8×16 · tile 2C · palette 3 · bank 1",
            "in front of background · flipped H",
        ]);
    });

    it("describe a plain game's sprite by its OBP", () => {
        const s = { ...hiddenSprite, on_screen: true, x: 88, y: 96, tile: 0x2c, palette: 1, behind: true, flip_h: true, flip_v: true };
        const all = info({ color: false, sprites: [s, ...info().sprites.slice(1)] });
        expect(gbSpriteDetailLines(all, 0)).toEqual([
            "Sprite 0 · X=88 Y=96",
            "8×8 · tile 2C · OBP1",
            "behind background · flipped H+V",
        ]);
        const plain = { ...s, flip_h: false, flip_v: false, behind: false };
        expect(gbSpriteDetailLines(info({ color: false, sprites: [plain] }), 0)[2]).toBe("in front of background · not flipped");
        const v = { ...plain, flip_v: true };
        expect(gbSpriteDetailLines(info({ color: false, sprites: [v] }), 0)[2]).toBe("in front of background · flipped V");
    });

    it("say a hidden sprite is hidden and nothing more", () => {
        expect(gbSpriteDetailLines(info(), 14)).toEqual(["Sprite 14 · hidden"]);
    });
});

describe("the Palettes read-out", () => {
    it("reads a Color game's colour as its word and its five-bit parts", () => {
        const bg = info().bg_palettes.map((p) => [...p]);
        bg[2][2] = 0x1a05;
        expect(gbPaletteReadout(info({ bg_palettes: bg }), { kind: "bg", palette: 2, colour: 2 })).toBe(
            "Backgrounds palette 2, colour 2 · 1A05 · R=5 G=16 B=6",
        );
        expect(gbPaletteReadout(info(), { kind: "obj", palette: 7, colour: 0 })).toBe(
            "Sprites palette 7, colour 0 · 0000 · R=0 G=0 B=0",
        );
    });

    it("reads a plain game's colour as its shade and register", () => {
        expect(gbPaletteReadout(info({ color: false }), { kind: "bgp", palette: 0, colour: 2 })).toBe("BGP colour 2 · shade 2 · BGP=E4");
        expect(gbPaletteReadout(info({ color: false, obp1: 0x1b }), { kind: "obp1", palette: 0, colour: 0 })).toBe(
            "OBP1 colour 0 · shade 3 · OBP1=1B",
        );
    });

    it("asks to point when nothing is under the mouse", () => {
        expect(gbPaletteReadout(info(), null)).toBe("Point at a colour to read its value.");
    });
});

describe("the viewer's markup", () => {
    it("has the title and four tabs in order, one of them chosen", () => {
        const root = dom(buildGbPpuViewerHtml(info(), newGbPpuViewerUi()));
        expect(text(root, ".debugger-ppu-title")).toEqual(["PPU Viewer"]);
        expect(text(root, ".gb-ppu-tab")).toEqual(["Tiles", "Backgrounds", "Sprites", "Palettes"]);
        expect(text(root, ".gb-ppu-tab[aria-selected='true']")).toEqual(["Tiles"]);
    });

    it("shows a Color game's two banks under headings, with the palette arrows", () => {
        const root = dom(buildGbPpuViewerHtml(info(), newGbPpuViewerUi()));
        expect(text(root, ".gb-ppu-bank-title")).toEqual(["Bank 0", "Bank 1"]);
        expect(root.querySelectorAll("canvas.gb-ppu-tiles")).toHaveLength(2);
        expect(text(root, ".gb-ppu-palette-row")[0]).toContain("Palette:");
        expect(text(root, "#dbg-gb-ppu-pal-name")).toEqual(["BG 0"]);
        expect(text(root, "#dbg-gb-ppu-pal-prev")).toEqual(["◀"]);
        expect(text(root, "#dbg-gb-ppu-pal-next")).toEqual(["▶"]);
        expect(text(root, "#dbg-gb-ppu-readout")).toEqual(["Point at a tile to read its address."]);
    });

    it("shows a plain game's one bank with no heading", () => {
        const ui = { ...newGbPpuViewerUi(), palette: "BG 5" };
        const root = dom(buildGbPpuViewerHtml(info({ color: false }), ui));
        expect(root.querySelectorAll(".gb-ppu-bank-title")).toHaveLength(0);
        expect(root.querySelectorAll("canvas.gb-ppu-tiles")).toHaveLength(1);
        expect(text(root, "#dbg-gb-ppu-pal-name")).toEqual(["BGP"]);
    });

    it("shows the chosen map with its buttons, info line, outlines and caption", () => {
        const ui = { ...newGbPpuViewerUi(), tab: "backgrounds" as const };
        const root = dom(buildGbPpuViewerHtml(info(), ui));
        expect(text(root, ".gb-ppu-map-btn")).toEqual(["9800 · background", "9C00 · window"]);
        expect(text(root, ".gb-ppu-map-btn[aria-pressed='true']")).toEqual(["9800 · background"]);
        expect(text(root, ".gb-ppu-info")).toEqual(["9800: background · tiles at 8800 · scroll X=48 Y=0"]);
        expect(root.querySelectorAll(".gb-ppu-outline")).toHaveLength(1);
        expect(text(root, ".gb-ppu-caption")).toEqual(["Yellow outline: the part on screen now."]);
    });

    it("leaves the caption out, and puts the orange line above the info, when nothing of the map is on screen", () => {
        const ui = { ...newGbPpuViewerUi(), tab: "backgrounds" as const, map: 1 as const };
        const root = dom(buildGbPpuViewerHtml(info({ window_on: false }), ui));
        expect(text(root, ".gb-ppu-note")).toEqual(["The window is turned off: not on screen."]);
        expect(root.querySelector(".gb-ppu-note + .gb-ppu-info")).not.toBeNull();
        expect(root.querySelectorAll(".gb-ppu-outline")).toHaveLength(0);
        expect(root.querySelectorAll(".gb-ppu-caption")).toHaveLength(0);
    });

    it("shows 40 sprite squares, hidden ones dark, the picked one marked, and its details", () => {
        const sprites = info().sprites.map((s, i) => (i === 3 ? { ...s, on_screen: true, x: 88, y: 96 } : s));
        const ui = { ...newGbPpuViewerUi(), tab: "sprites" as const, sprite: 3 };
        const root = dom(buildGbPpuViewerHtml(info({ sprites }), ui));
        expect(text(root, ".gb-ppu-sprite-header")).toEqual(["40 sprites · 1 on screen"]);
        expect(root.querySelectorAll(".gb-ppu-sprite")).toHaveLength(40);
        expect(root.querySelectorAll(".gb-ppu-sprite.gb-ppu-hidden")).toHaveLength(39);
        expect(root.querySelectorAll(".gb-ppu-sprite canvas")).toHaveLength(1);
        expect(root.querySelector("#dbg-gb-ppu-sprite-3")?.classList.contains("gb-ppu-picked")).toBe(true);
        expect(text(root, ".gb-ppu-detail-line")[0]).toBe("Sprite 3 · X=88 Y=96");
        expect(root.querySelector("#dbg-gb-ppu-sprite-detail")).not.toBeNull();
    });

    it("shows a hidden sprite's details with no picture", () => {
        const ui = { ...newGbPpuViewerUi(), tab: "sprites" as const, sprite: 14 };
        const root = dom(buildGbPpuViewerHtml(info(), ui));
        expect(text(root, ".gb-ppu-detail-line")).toEqual(["Sprite 14 · hidden"]);
        expect(root.querySelector("#dbg-gb-ppu-sprite-detail")).toBeNull();
    });

    it("shows a Color game's palettes as two grids of eight rows of four", () => {
        const ui = { ...newGbPpuViewerUi(), tab: "palettes" as const };
        const root = dom(buildGbPpuViewerHtml(info(), ui));
        expect(text(root, ".gb-ppu-grid-title")).toEqual(["Backgrounds", "Sprites"]);
        expect(text(root, ".gb-ppu-row-name")).toEqual([..."0123456701234567"]);
        expect(root.querySelectorAll(".gb-ppu-swatch")).toHaveLength(64);
        expect(text(root, "#dbg-gb-ppu-readout")).toEqual(["Point at a colour to read its value."]);
    });

    it("shows a plain game's palettes as three rows of four greys", () => {
        const ui = { ...newGbPpuViewerUi(), tab: "palettes" as const };
        const root = dom(buildGbPpuViewerHtml(info({ color: false, bgp: 0x1b }), ui));
        expect(text(root, ".gb-ppu-grid-title")).toEqual([]);
        expect(text(root, ".gb-ppu-row-name")).toEqual(["BGP", "OBP0", "OBP1"]);
        expect(root.querySelectorAll(".gb-ppu-swatch")).toHaveLength(12);
        // BGP 1B maps colour 0 to shade 3, black.
        expect((root.querySelector(".gb-ppu-swatch") as HTMLElement).style.background).toBe("rgb(0, 0, 0)");
    });
});
