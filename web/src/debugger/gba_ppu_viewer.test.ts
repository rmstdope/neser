/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import {
    buildGbaPpuViewerHtml,
    newGbaPpuViewerUi,
    stepGbaPalette,
    type GbaPpuInfo,
    type GbaPpuViewerUi,
} from "./gba_ppu_viewer";

/** What `WasmGba.debugger_ppu_json` returns for a mode 1 game, in the desktop's words. */
function gbaPpuInfo(over: Partial<GbaPpuInfo> = {}): GbaPpuInfo {
    return {
        mode_label: "· Mode 1",
        layers: [
            { name: "BG0", present: true, missing: null },
            { name: "BG1", present: true, missing: null },
            { name: "BG2", present: true, missing: null },
            { name: "BG3", present: false, missing: "Mode 1 has no BG3" },
        ],
        layer: 0,
        frames: null,
        layer_off: null,
        layer_info: "BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0",
        layer_size: [256, 256],
        outline: [[0, 0, 240, 0], [240, 0, 240, 160], [240, 160, 0, 160], [0, 160, 0, 0]],
        caption: "Yellow outline: the part on screen now.",
        palette_name: "BG 0",
        tiles_sizes: [[256, 512], [256, 256]],
        sprite_cell: 64,
        sprite_columns: 16,
        sprite_header: "128 sprites · 1 on screen",
        sprites_on_screen: Array.from({ length: 128 }, (_, i) => i === 3),
        sprite_details: ["Sprite 0 · hidden"],
        palettes: [
            { name: "Backgrounds", colours: Array.from({ length: 256 }, () => "#000000") },
            { name: "Sprites", colours: Array.from({ length: 256 }, () => "#ffffff") },
        ],
        ...over,
    };
}

function render(info: GbaPpuInfo, ui: Partial<GbaPpuViewerUi> = {}): HTMLElement {
    const root = document.createElement("div");
    root.innerHTML = buildGbaPpuViewerHtml(info, { ...newGbaPpuViewerUi(), open: true, ...ui });
    return root;
}

const texts = (root: HTMLElement, selector: string) =>
    Array.from(root.querySelectorAll(selector)).map((el) => (el.textContent ?? "").trim());
const one = (root: HTMLElement, selector: string) => root.querySelector(selector) as HTMLElement;

describe("the GBA PPU viewer's choices", () => {
    it("start closed on Tiles, BG0, frame 0, sprite 0, 16 colours and palette BG 0", () => {
        expect(newGbaPpuViewerUi()).toEqual({
            open: false, tab: "tiles", layer: 0, frame: 0, sprite: 0, colours256: false, palette: 0,
        });
    });

    it("step the palette through BG 0–15 and Sprites 0–15, round at either end", () => {
        expect(stepGbaPalette(0, -1)).toBe(31);
        expect(stepGbaPalette(31, 1)).toBe(0);
        expect(stepGbaPalette(15, 1)).toBe(16);
    });
});

describe("the GBA PPU viewer's frame", () => {
    it("has its heading and the four tabs in order, the chosen one selected", () => {
        const root = render(gbaPpuInfo(), { tab: "sprites" });
        expect(texts(root, ".debugger-ppu-title")).toEqual(["GBA PPU Viewer"]);
        expect(texts(root, ".gppu-tab")).toEqual(["Tiles", "Backgrounds", "Sprites", "Palettes"]);
        expect(Array.from(root.querySelectorAll(".gppu-tab")).map((t) => t.getAttribute("aria-selected")))
            .toEqual(["false", "false", "true", "false"]);
    });
});

describe("the Tiles tab", () => {
    it("has the colours and palette pickers, both halves side by side and the read-out", () => {
        const root = render(gbaPpuInfo());
        expect(texts(root, ".gppu-tiles-controls > *").filter((t) => t !== "")).toEqual(
            ["Colours:", "16", "256", "Palette:◀BG 0▶"],
        );
        expect(one(root, "#gppu-colours-16").getAttribute("aria-pressed")).toBe("true");
        expect(one(root, "#gppu-colours-256").getAttribute("aria-pressed")).toBe("false");
        expect(texts(root, ".gppu-half-title")).toEqual(["Backgrounds (blocks 0–3)", "Sprites (blocks 4–5)"]);
        expect(root.querySelectorAll(".gppu-halves canvas")).toHaveLength(2);
        expect(one(root, "#gppu-tiles-1").dataset.half).toBe("1");
        expect(texts(root, "#gppu-readout")).toEqual(["Point at a tile to read its address."]);
        expect((one(root, "#gppu-pal-prev") as HTMLButtonElement).disabled).toBe(false);
    });

    it("greys out the palette picker at 256 colours", () => {
        const root = render(gbaPpuInfo(), { colours256: true });
        expect(one(root, "#gppu-colours-256").getAttribute("aria-pressed")).toBe("true");
        expect(one(root, ".gppu-palette").classList.contains("gppu-greyed")).toBe(true);
        expect((one(root, "#gppu-pal-prev") as HTMLButtonElement).disabled).toBe(true);
        expect((one(root, "#gppu-pal-next") as HTMLButtonElement).disabled).toBe(true);
    });
});

describe("the Backgrounds tab", () => {
    it("has the layer buttons with the mode, the info line, the map, its outline and caption", () => {
        const root = render(gbaPpuInfo(), { tab: "backgrounds" });
        expect(texts(root, ".gppu-layers > *")).toEqual(["BG0", "BG1", "BG2", "BG3", "· Mode 1"]);
        expect(one(root, "#gppu-layer-0").getAttribute("aria-pressed")).toBe("true");
        expect(one(root, "#gppu-layer-1").getAttribute("aria-pressed")).toBe("false");
        expect(texts(root, ".gppu-info")).toEqual(["BG0: 256×256 · 16 colours · priority 0 · scroll X=0 Y=0"]);
        expect(root.querySelector("#gppu-layer")).not.toBeNull();
        const svg = one(root, ".gppu-outline");
        expect(svg.getAttribute("viewBox")).toBe("0 0 256 256");
        expect(svg.querySelectorAll("line")).toHaveLength(4);
        expect(svg.querySelector("line")!.getAttribute("x2")).toBe("240");
        expect(texts(root, ".gppu-caption")).toEqual(["Yellow outline: the part on screen now."]);
        expect(root.querySelector(".gppu-note")).toBeNull();
        expect(root.querySelector(".gppu-frames")).toBeNull();
    });

    it("greys a layer the mode lacks, with the reason as its hover words", () => {
        const bg3 = one(render(gbaPpuInfo(), { tab: "backgrounds" }), "#gppu-layer-3");
        expect(bg3.getAttribute("aria-disabled")).toBe("true");
        expect(bg3.getAttribute("title")).toBe("Mode 1 has no BG3");
        expect(bg3.hasAttribute("aria-pressed")).toBe(false);
    });

    it("lights the shown layer, not the remembered one the mode lacks", () => {
        const root = render(gbaPpuInfo({ layer: 0 }), { tab: "backgrounds", layer: 3 });
        expect(one(root, "#gppu-layer-0").getAttribute("aria-pressed")).toBe("true");
    });

    it("shows the orange note over a turned-off layer", () => {
        const root = render(gbaPpuInfo({ layer: 1, layer_off: "BG1 is turned off: not on screen." }), { tab: "backgrounds" });
        expect(texts(root, ".gppu-note")).toEqual(["BG1 is turned off: not on screen."]);
    });

    it("has the Frame buttons in modes 4 and 5", () => {
        const root = render(
            gbaPpuInfo({ mode_label: "· Mode 4", layer: 2, frames: ["0 (on screen)", "1"] }),
            { tab: "backgrounds", frame: 1 },
        );
        expect(texts(root, ".gppu-frames > *")).toEqual(["Frame:", "0 (on screen)", "1"]);
        expect(one(root, "#gppu-frame-1").getAttribute("aria-pressed")).toBe("true");
    });

    it("shows the core's line in the caption's place, with no outline, on the frame not on screen", () => {
        const root = render(
            gbaPpuInfo({
                mode_label: "· Mode 4", layer: 2, frames: ["0 (on screen)", "1"],
                layer_size: [240, 160], outline: [], caption: "This frame is not on screen now.",
            }),
            { tab: "backgrounds", frame: 1 },
        );
        expect(one(root, ".gppu-outline").querySelectorAll("line")).toHaveLength(0);
        expect(texts(root, ".gppu-caption")).toEqual(["This frame is not on screen now."]);
    });

    it("has only the greyed buttons and the mode where the mode has no layer", () => {
        const none = { name: "", present: false, missing: "Mode 6 has no BG0" };
        const root = render(
            gbaPpuInfo({
                mode_label: "· Mode 6", layers: [none, none, none, none], layer: null,
                layer_info: null, layer_size: null, outline: [],
            }),
            { tab: "backgrounds" },
        );
        expect(root.querySelector("#gppu-layer")).toBeNull();
        expect(root.querySelector(".gppu-caption")).toBeNull();
    });
});

describe("the Sprites tab", () => {
    it("has the header, 128 squares over the grid picture with the picked one outlined, and its details", () => {
        const root = render(
            gbaPpuInfo({ sprite_details: ["Sprite 3 · X=88 Y=96", "16×16 · tile 02C · palette 2", "priority 1 · flipped H", "normal"] }),
            { tab: "sprites", sprite: 3 },
        );
        expect(texts(root, ".gppu-sprite-header")).toEqual(["128 sprites · 1 on screen"]);
        expect(root.querySelector("canvas#gppu-sprites")).not.toBeNull();
        const squares = root.querySelectorAll(".gppu-sprite");
        expect(squares).toHaveLength(128);
        expect(squares[3].classList.contains("gppu-picked")).toBe(true);
        expect(root.querySelectorAll(".gppu-picked")).toHaveLength(1);
        expect(squares[127].getAttribute("aria-label")).toBe("Sprite 127");
        expect(root.querySelector("canvas#gppu-sprite-detail")).not.toBeNull();
        expect(texts(root, ".gppu-detail-line")).toEqual(
            ["Sprite 3 · X=88 Y=96", "16×16 · tile 02C · palette 2", "priority 1 · flipped H", "normal"],
        );
    });
});

describe("the Palettes tab", () => {
    it("has the two 16 × 16 grids with their headings and the read-out", () => {
        const root = render(gbaPpuInfo(), { tab: "palettes" });
        expect(texts(root, ".gppu-grid-title")).toEqual(["Backgrounds", "Sprites"]);
        const swatches = root.querySelectorAll<HTMLElement>(".gppu-swatch");
        expect(swatches).toHaveLength(512);
        expect(swatches[256 + 37].dataset).toMatchObject({ bank: "1", palette: "2", colour: "5" });
        expect(swatches[300].style.background).toBe("rgb(255, 255, 255)");
        expect(texts(root, "#gppu-readout")).toEqual(["Point at a colour to read its value."]);
    });
});

describe("the viewer's words", () => {
    it("are escaped", () => {
        const root = render(gbaPpuInfo({ layer_info: "<b>x</b>" }), { tab: "backgrounds" });
        expect(texts(root, ".gppu-info")).toEqual(["<b>x</b>"]);
    });
});
