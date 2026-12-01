/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import {
    buildSnesPpuViewerHtml,
    newSnesPpuViewerUi,
    snesPalette,
    stepSnesPalette,
    type SnesPpuInfo,
    type SnesPpuViewerUi,
} from "./snes_ppu_viewer";
import { snesPpuInfo } from "./snes_ppu_viewer_fixture";

function render(info: SnesPpuInfo, ui: Partial<SnesPpuViewerUi> = {}): HTMLElement {
    const root = document.createElement("div");
    root.innerHTML = buildSnesPpuViewerHtml(info, { ...newSnesPpuViewerUi(), open: true, ...ui });
    return root;
}

const texts = (root: HTMLElement, selector: string) =>
    Array.from(root.querySelectorAll(selector)).map((el) => (el.textContent ?? "").trim());
const one = (root: HTMLElement, selector: string) => root.querySelector(selector) as HTMLElement;
const disabled = (root: HTMLElement, selector: string) => (one(root, selector) as HTMLButtonElement).disabled;

describe("the SNES PPU viewer's choices", () => {
    it("start closed on Tiles, 16 colours, Backgrounds palette 0, BG1 and sprite 0", () => {
        expect(newSnesPpuViewerUi()).toEqual({
            open: false, tab: "tiles", format: 1, palette4: 0, palette16: 0, layer: 0, sprite: 0,
        });
    });

    it("steps 32 four-colour and 16 sixteen-colour palettes round, each keeping its own place", () => {
        const ui = newSnesPpuViewerUi();
        stepSnesPalette(ui, -1);
        expect(snesPalette(ui)).toBe(15);
        stepSnesPalette(ui, 1);
        expect(snesPalette(ui)).toBe(0);
        stepSnesPalette(ui, 1);
        ui.format = 0;
        expect(snesPalette(ui)).toBe(0);
        stepSnesPalette(ui, -1);
        expect(snesPalette(ui)).toBe(31);
        ui.format = 1;
        expect(snesPalette(ui)).toBe(1);
    });

    it("has no palette to step at 256 colours or Mode 7", () => {
        for (const format of [2, 3]) {
            const ui = { ...newSnesPpuViewerUi(), format, palette4: 3, palette16: 4 };
            stepSnesPalette(ui, 1);
            expect([snesPalette(ui), ui.palette4, ui.palette16]).toEqual([0, 3, 4]);
        }
    });
});

describe("the viewer's frame", () => {
    it("is headed SNES PPU Viewer with five tabs, one of them chosen", () => {
        const root = render(snesPpuInfo(), { tab: "sprites" });
        expect(texts(root, ".debugger-ppu-title")).toEqual(["SNES PPU Viewer"]);
        expect(texts(root, ".gppu-tab")).toEqual(["Tiles", "Backgrounds", "Sprites", "Palettes", "Screen"]);
        expect(Array.from(root.querySelectorAll(".gppu-tab")).map((t) => t.getAttribute("aria-selected")))
            .toEqual(["false", "false", "true", "false", "false"]);
        expect(one(root, ".gppu-overlay .gppu-body")).not.toBeNull();
    });
});

describe("the Tiles tab", () => {
    it("has the colour formats, the palette stepper, one picture and the read-out", () => {
        const root = render(snesPpuInfo());
        expect(texts(root, ".gppu-tiles-controls > span:first-child")).toEqual(["Colours:"]);
        const formats = Array.from(root.querySelectorAll("[id^='sppu-format-']"));
        expect(formats.map((b) => b.textContent)).toEqual(["4", "16", "256", "Mode 7"]);
        expect(formats.map((b) => b.getAttribute("aria-pressed"))).toEqual(["false", "true", "false", "false"]);
        expect(texts(root, ".gppu-palette > *")).toEqual(["Palette:", "◀", "Backgrounds palette 0", "▶"]);
        expect(disabled(root, "#gppu-pal-prev")).toBe(false);
        expect(texts(root, ".gppu-caption")).toEqual(["Video memory 0000–7FFF"]);
        expect(root.querySelectorAll("canvas")).toHaveLength(1);
        expect(texts(root, "#gppu-readout")).toEqual(["Point at a tile to read its address."]);
    });

    it("greys the palette controls where the core says there is no palette", () => {
        const root = render(snesPpuInfo({ palette_greyed: true }), { format: 2 });
        expect(one(root, ".gppu-palette").classList.contains("gppu-greyed")).toBe(true);
        expect(disabled(root, "#gppu-pal-prev")).toBe(true);
        expect(disabled(root, "#gppu-pal-next")).toBe(true);
    });
});

describe("the Backgrounds tab", () => {
    it("has the layers, a greyed one saying why, the mode, info line, map outline and caption", () => {
        const root = render(snesPpuInfo(), { tab: "backgrounds" });
        expect(texts(root, ".gppu-layers button")).toEqual(["BG1", "BG2", "BG3", "BG4"]);
        expect(one(root, "#gppu-layer-0").getAttribute("aria-pressed")).toBe("true");
        const missing = one(root, "#gppu-layer-3");
        expect(missing.getAttribute("aria-disabled")).toBe("true");
        expect(missing.getAttribute("title")).toBe("Mode 1 has no BG4");
        expect(texts(root, ".gppu-mode")).toEqual(["· Mode 1"]);
        expect(root.querySelector(".gppu-note")).toBeNull();
        expect(texts(root, ".gppu-info")).toEqual([
            "BG1: 512×256 · 16 colours · 8×8 tiles · scroll X=96 Y=0 · main screen",
        ]);
        expect(one(root, ".gppu-outline").getAttribute("viewBox")).toBe("0 0 512 256");
        expect(root.querySelectorAll(".gppu-outline line")).toHaveLength(4);
        expect(texts(root, ".gppu-caption")).toEqual(["Yellow outline: the part on screen now."]);
    });

    it("puts the orange note of a turned-off layer above the info line", () => {
        const root = render(
            snesPpuInfo({ layer: 2, layer_off: "BG3 is turned off: not on the main or sub screen." }),
            { tab: "backgrounds", layer: 2 },
        );
        expect(texts(root, ".gppu-note")).toEqual(["BG3 is turned off: not on the main or sub screen."]);
        expect(one(root, ".gppu-note").nextElementSibling!.classList.contains("gppu-info")).toBe(true);
    });
});

describe("the Sprites tab", () => {
    it("has the header, 128 squares with the picked one marked, its picture and detail lines", () => {
        const root = render(snesPpuInfo(), { tab: "sprites", sprite: 21 });
        expect(texts(root, ".gppu-sprite-header")).toEqual(["128 sprites · 23 on screen · small 8×8, large 16×16"]);
        expect(root.querySelectorAll("[data-sprite]")).toHaveLength(128);
        expect(one(root, ".gppu-picked").getAttribute("data-sprite")).toBe("21");
        expect(texts(root, ".gppu-detail-line")).toEqual([
            "Sprite 21 · X=88 Y=96", "16×16 (large) · tile 042 · palette 3", "priority 2 · flipped H",
        ]);
        expect(one(root, "#gppu-sprite-detail")).not.toBeNull();
    });

    it("follows the header with the orange words when too many are on a line", () => {
        const root = render(snesPpuInfo({ too_many: "· too many on a line" }), { tab: "sprites" });
        expect(texts(root, ".gppu-sprite-header .gppu-note")).toEqual(["· too many on a line"]);
        expect(one(root, ".gppu-sprite-header").textContent).toBe(
            "128 sprites · 23 on screen · small 8×8, large 16×16 · too many on a line",
        );
    });
});

describe("the Palettes tab", () => {
    it("is one grid of 256 colours, its two halves labelled, with the read-out", () => {
        const root = render(snesPpuInfo(), { tab: "palettes" });
        expect(root.querySelectorAll(".gppu-grid")).toHaveLength(1);
        const swatches = Array.from(root.querySelectorAll<HTMLElement>(".gppu-swatch"));
        expect(swatches).toHaveLength(256);
        expect(swatches[129].dataset.index).toBe("129");
        expect(swatches[129].getAttribute("style")).toContain("#0000ff");
        expect(texts(root, ".sppu-half-label > div:first-child")).toEqual(["Backgrounds", "Sprites"]);
        expect(texts(root, ".sppu-half-label > div:last-child")).toEqual(["palettes 0–7", "palettes 0–7"]);
        expect(texts(root, "#gppu-readout")).toEqual(["Point at a colour to read its value."]);
    });
});

describe("the Screen tab", () => {
    it("has both screens with read-only layer ticks, then colour math and brightness", () => {
        const root = render(snesPpuInfo(), { tab: "screen" });
        expect(texts(root, ".gppu-half-title")).toEqual(["Main screen", "Sub screen"]);
        expect(root.querySelectorAll(".sppu-screens canvas")).toHaveLength(2);
        expect(texts(root, "#sppu-ticks-0 label")).toEqual(["BG1", "BG2", "BG3", "BG4", "Sprites"]);
        const ticks = Array.from(root.querySelectorAll<HTMLInputElement>("#sppu-ticks-0 input"));
        expect(ticks.map((t) => t.checked)).toEqual([true, true, false, false, true]);
        expect(ticks.every((t) => t.disabled)).toBe(true);
        expect(texts(root, ".sppu-line")).toEqual([
            "Colour math: add sub screen, halved · on BG1, BG2, backdrop", "Brightness: 15 of 15",
        ]);
        expect(root.querySelector(".gppu-note")).toBeNull();
    });

    it("shows the Windows line only when given, and the blanked note above the pictures", () => {
        const root = render(
            snesPpuInfo({
                windows: "Windows: on BG1, Sprites, colour math",
                blanked: "The game has blanked the screen: the TV shows black.",
            }),
            { tab: "screen" },
        );
        expect(texts(root, ".sppu-line")[1]).toBe("Windows: on BG1, Sprites, colour math");
        expect(one(root, ".gppu-body").firstElementChild!.textContent).toBe(
            "The game has blanked the screen: the TV shows black.",
        );
    });
});

describe("the core's words", () => {
    it("are shown as text, never as markup", () => {
        const root = render(snesPpuInfo({ mode_label: "<img>" }), { tab: "backgrounds" });
        expect(root.querySelector("img")).toBeNull();
        expect(texts(root, ".gppu-mode")).toEqual(["<img>"]);
    });
});
