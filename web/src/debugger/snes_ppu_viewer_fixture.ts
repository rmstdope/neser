// What `WasmSnes.debugger_ppu_json` returns for a mode 1 game, in the desktop's words, for the
// viewer's tests.

import type { SnesPpuInfo } from "./snes_ppu_viewer";

export function snesPpuInfo(over: Partial<SnesPpuInfo> = {}): SnesPpuInfo {
    const ticks = (on: boolean[]) =>
        ["BG1", "BG2", "BG3", "BG4", "Sprites"].map((name, i) => ({ name, on: on[i] }));
    return {
        palette_name: "Backgrounds palette 0",
        palette_greyed: false,
        tiles_size: [512, 256],
        tiles_caption: "Video memory 0000–7FFF",
        tiles_none: "Point at a tile to read its address.",
        mode_label: "· Mode 1",
        layers: [
            { name: "BG1", present: true, missing: null },
            { name: "BG2", present: true, missing: null },
            { name: "BG3", present: true, missing: null },
            { name: "BG4", present: false, missing: "Mode 1 has no BG4" },
        ],
        layer: 0,
        layer_off: null,
        layer_info: "BG1: 512×256 · 16 colours · 8×8 tiles · scroll X=96 Y=0 · main screen",
        layer_size: [512, 256],
        outline: [[96, 1, 352, 1], [352, 1, 352, 225], [352, 225, 96, 225], [96, 225, 96, 1]],
        caption: "Yellow outline: the part on screen now.",
        sprite_header: "128 sprites · 23 on screen · small 8×8, large 16×16",
        too_many: null,
        sprite_cell: 64,
        sprite_columns: 16,
        sprite_details: ["Sprite 21 · X=88 Y=96", "16×16 (large) · tile 042 · palette 3", "priority 2 · flipped H"],
        palette_halves: [
            { name: "Backgrounds", palettes: "palettes 0–7" },
            { name: "Sprites", palettes: "palettes 0–7" },
        ],
        colours: Array.from({ length: 256 }, (_, i) => (i < 128 ? "#000000" : "#0000ff")),
        colour_none: "Point at a colour to read its value.",
        blanked: null,
        screens: [
            { name: "Main screen", ticks: ticks([true, true, false, false, true]) },
            { name: "Sub screen", ticks: ticks([false, false, true, false, false]) },
        ],
        screen_size: [256, 224],
        colour_math: "Colour math: add sub screen, halved · on BG1, BG2, backdrop",
        windows: null,
        brightness: "Brightness: 15 of 15",
        ...over,
    };
}
