/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";

import {
    GB_MEMORY_ROWS,
    type GbDebuggerSnapshot,
    buildGbDebuggerPanelHtml,
    gbCodeLine,
    gbHexRows,
    gbRegionFor,
    gbRegionStart,
    gbRegisterLines,
    newGbPanelUi,
    stepGbMemoryBase,
} from "./gb_debugger_panel";

const regs = {
    af: 0x4280, bc: 0x0013, de: 0x00d8, hl: 0xc000, sp: 0xfffe, pc: 0x0150,
    z: true, n: false, h: false, c: false,
    cycles: 1823344, frame: 61, scanline: 112, dot: 204, ppu_mode: 3,
    ime: true, halted: false, ie: 0x01, if: 0x00,
};

function snapshot(overrides: Partial<GbDebuggerSnapshot> = {}): GbDebuggerSnapshot {
    return {
        regs,
        disasm: [
            { addr: 0x014b, bytes: [0xc3, 0x50, 0x01], text: "JP $0150", is_current: false },
            { addr: 0x0150, bytes: [0x3e, 0x42], text: "LD A,$42", is_current: true },
        ],
        trace: [],
        watches: [],
        breakpoints: [],
        ...overrides,
    };
}

function render(snap = snapshot(), ui = newGbPanelUi({ breakpoints: true, memory: true })) {
    const root = document.createElement("div");
    root.innerHTML = buildGbDebuggerPanelHtml(snap, new Array(GB_MEMORY_ROWS * 16).fill(0), ui);
    return root;
}

const texts = (root: Element, selector: string) =>
    [...root.querySelectorAll(selector)].map((el) => el.textContent?.trim());

describe("registers", () => {
    it("read as the desktop's lines", () => {
        expect(gbRegisterLines(regs)).toEqual([
            "AF: 4280  BC: 0013",
            "DE: 00D8  HL: C000",
            "SP: FFFE  PC: 0150",
            "",
            "Flags: Z---",
            "Cycles: 1823344",
            "Frame: 61",
            "Scanline: 112  Dot: 204",
            "PPU Mode: 3",
            "IME: ON  State: RUN",
            "IE: 01  IF: 00",
        ]);
    });

    it("show every flag that is set, and IME off and HALT", () => {
        const lines = gbRegisterLines({ ...regs, n: true, h: true, c: true, ime: false, halted: true });
        expect(lines).toContain("Flags: ZNHC");
        expect(lines).toContain("IME: OFF  State: HALT");
    });
});

describe("lines", () => {
    it("code and trace lines pad the bytes to the instruction", () => {
        expect(gbCodeLine(0x0150, [0x3e, 0x42], "LD A,$42")).toBe("0150: 3E 42     LD A,$42");
        expect(gbCodeLine(0x014b, [0xc3, 0x50, 0x01], "JP $0150")).toBe("014B: C3 50 01  JP $0150");
    });

    it("hex rows hold 16 bytes, a wider gap after the eighth", () => {
        const bytes = [0x42, 0, 0x1f, 3, 0xff, 0, 0, 0, 0x10, 0x20, 0, 0, 1, 0, 0, 0, 7];
        expect(gbHexRows(0xc000, bytes)).toEqual([
            "C000: 42 00 1F 03 FF 00 00 00  10 20 00 00 01 00 00 00",
            "C010: 07",
        ]);
        expect(gbHexRows(0xfff0, new Array(32).fill(0))[1]).toMatch(/^0000: /);
    });
});

describe("memory regions", () => {
    it("start where the acceptance says", () => {
        expect(["ROM", "VRAM", "Cart RAM", "WRAM", "OAM", "I/O", "HRAM"].map(gbRegionStart)).toEqual([
            0x0000, 0x8000, 0xa000, 0xc000, 0xfe00, 0xff00, 0xff80,
        ]);
    });

    it("name the region an address is in, or the one before it", () => {
        expect(gbRegionFor(0x4000)).toBe("ROM");
        expect(gbRegionFor(0xc123)).toBe("WRAM");
        expect(gbRegionFor(0xe000)).toBe("WRAM");
        expect(gbRegionFor(0xfea0)).toBe("OAM");
        expect(gbRegionFor(0xff7f)).toBe("I/O");
        expect(gbRegionFor(0xffff)).toBe("HRAM");
    });

    it("steps by 16 without passing 0000 or FFF0", () => {
        expect(stepGbMemoryBase(0xc000, 16)).toBe(0xc010);
        expect(stepGbMemoryBase(0x0000, -16)).toBe(0x0000);
        expect(stepGbMemoryBase(0xfff0, 16)).toBe(0xfff0);
    });

    it("the view starts at C000", () => {
        expect(newGbPanelUi({ breakpoints: true, memory: true }).memoryBase).toBe(0xc000);
    });
});

describe("the panel", () => {
    it("starts with the header row and its ×, above the buttons", () => {
        const root = render();
        expect(root.firstElementChild!.className).toBe("dbg-header");
        expect(root.querySelector(".dbg-header + .debugger-controls")).not.toBeNull();
        expect(root.querySelectorAll("#dbg-close")).toHaveLength(1);
    });

    it("shows only the buttons that work, in two rows", () => {
        const root = render();
        expect(texts(root, ".debugger-controls-upper button")).toEqual([
            "Continue (F5)", "Step over (F10)", "Step into (F11)", "Show PPU Viewer",
        ]);
        expect(texts(root, ".debugger-controls-lower button")).toEqual([
            "Run to next frame", "Run to VBlank", "Run to STAT", "Run to Timer",
        ]);
    });

    it("puts the sections in the desktop's order", () => {
        const root = render();
        expect(texts(root, ".gb-dbg-section-title")).toEqual([
            "Breakpoints", "Disassembly", "CPU Trace", "Registers", "Memory Watch", "Memory",
        ]);
        expect(root.querySelector(".gb-dbg-breakpoints")!.compareDocumentPosition(root.querySelector(".debugger-body")!))
            .toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    });

    it("just opened, only the add rows show and the trace says so", () => {
        const root = render();
        expect(root.querySelectorAll(".gb-dbg-bp-row")).toHaveLength(0);
        expect(root.querySelectorAll(".gb-dbg-watch-row")).toHaveLength(0);
        expect(texts(root, "#dbg-gb-bp-kind option")).toEqual(["PC", "Cycle", "Write", "Frame"]);
        expect(texts(root, "#dbg-gb-bp-add")).toEqual(["Add"]);
        expect(texts(root, "#dbg-gb-watch-add")).toEqual(["Add"]);
        expect(texts(root, ".debugger-trace-block")).toEqual(["No instructions traced yet"]);
    });

    it("lists breakpoints with a tick box and X, and watches as = and the byte", () => {
        const root = render(snapshot({
            breakpoints: [{ text: "PC=0150", enabled: true }, { text: "WR=C000", enabled: false }],
            watches: [{ address: 0xc000, value: 0x3f }],
            trace: [{ addr: 0x0152, bytes: [0xea, 0x00, 0xc0], text: "LD ($C000),A" }],
        }));
        expect(texts(root, ".gb-dbg-bp-text")).toEqual(["PC=0150", "WR=C000"]);
        expect([...root.querySelectorAll<HTMLInputElement>(".gb-dbg-bp-row input[type=checkbox]")].map((b) => b.checked))
            .toEqual([true, false]);
        expect(texts(root, ".gb-dbg-bp-row button")).toEqual(["X", "X"]);
        expect((root.querySelector("#dbg-gb-watch-addr-0") as HTMLInputElement).value).toBe("C000");
        expect(texts(root, ".debugger-watch-value")).toEqual(["= 3F"]);
        expect(texts(root, ".debugger-trace-row")).toEqual(["0152: EA 00 C0  LD ($C000),A"]);
    });

    it("highlights the current instruction", () => {
        expect(texts(render(), ".disasm-current")).toEqual(["0150: 3E 42     LD A,$42"]);
    });

    it("draws the registers", () => {
        expect(render().querySelector(".debugger-regs-block")!.textContent).toContain("IME: ON  State: RUN");
    });

    it("the memory view has its controls, the region of its first row picked, and 16 rows", () => {
        const root = render();
        expect(texts(root, "#dbg-gb-mem-region option")).toEqual(["ROM", "VRAM", "Cart RAM", "WRAM", "OAM", "I/O", "HRAM"]);
        expect((root.querySelector("#dbg-gb-mem-region") as HTMLSelectElement).value).toBe("WRAM");
        expect((root.querySelector("#dbg-gb-mem-addr") as HTMLInputElement).value).toBe("C000");
        expect(texts(root, ".gb-dbg-memory-controls button")).toEqual(["Go", "-16", "+16"]);
        expect(root.querySelectorAll(".gb-dbg-hex-row")).toHaveLength(16);
    });

    it("bad values show red text under their box and stay there to be fixed", () => {
        const ui = newGbPanelUi({ breakpoints: true, memory: true });
        ui.breakpointDraft = "zz";
        ui.breakpointError = true;
        ui.watchAddDraft = "qq";
        ui.watchAddError = true;
        ui.watchRowDrafts.set(0, "C00G");
        ui.watchRowErrors.add(0);
        ui.memoryDraft = "nope";
        ui.memoryError = true;
        const root = render(snapshot({ watches: [{ address: 0xc000, value: 1 }] }), ui);
        expect(texts(root, ".debugger-error")).toEqual(["Invalid value", "Invalid", "Invalid", "Invalid"]);
        expect((root.querySelector("#dbg-gb-bp-value") as HTMLInputElement).value).toBe("zz");
        expect((root.querySelector("#dbg-gb-watch-add-input") as HTMLInputElement).value).toBe("qq");
        expect((root.querySelector("#dbg-gb-watch-addr-0") as HTMLInputElement).value).toBe("C00G");
        expect((root.querySelector("#dbg-gb-mem-addr") as HTMLInputElement).value).toBe("nope");
    });

    it("keeps the kind last picked", () => {
        const ui = newGbPanelUi({ breakpoints: true, memory: true });
        ui.breakpointKind = "write";
        expect((render(snapshot(), ui).querySelector("#dbg-gb-bp-kind") as HTMLSelectElement).value).toBe("write");
    });

    it("folds Breakpoints and Memory as remembered", () => {
        const closed = render(snapshot(), newGbPanelUi({ breakpoints: false, memory: false }));
        expect((closed.querySelector("#dbg-gb-breakpoints") as HTMLDetailsElement).open).toBe(false);
        expect((closed.querySelector("#dbg-gb-memory") as HTMLDetailsElement).open).toBe(false);
        const open = render();
        expect((open.querySelector("#dbg-gb-breakpoints") as HTMLDetailsElement).open).toBe(true);
        expect((open.querySelector("#dbg-gb-memory") as HTMLDetailsElement).open).toBe(true);
    });

    it("escapes what it shows", () => {
        const ui = newGbPanelUi({ breakpoints: true, memory: true });
        ui.breakpointDraft = "\"><b>x";
        const root = render(snapshot(), ui);
        expect(root.querySelector("b")).toBeNull();
        expect((root.querySelector("#dbg-gb-bp-value") as HTMLInputElement).value).toBe("\"><b>x");
    });
});

describe("the PPU Viewer button", () => {
    const withViewer = (viewer: string | null) => {
        const root = document.createElement("div");
        const ui = newGbPanelUi({ breakpoints: true, memory: true });
        root.innerHTML = buildGbDebuggerPanelHtml(snapshot(), new Array(GB_MEMORY_ROWS * 16).fill(0), ui, viewer);
        return root;
    };

    it("sits at the right of the upper row and reads Show while the viewer is closed", () => {
        const root = withViewer(null);
        expect(texts(root, ".debugger-controls-upper button")).toEqual(
            ["Continue (F5)", "Step over (F10)", "Step into (F11)", "Show PPU Viewer"]);
        expect(root.querySelector(".debugger-controls-upper .dbg-spacer + #dbg-toggle-ppu-viewer")).not.toBeNull();
        expect(root.querySelector(".gb-ppu-overlay")).toBeNull();
    });

    it("reads Hide while the viewer covers everything under the button rows", () => {
        const root = withViewer(`<div class="gb-ppu-overlay"></div>`);
        expect(texts(root, "#dbg-toggle-ppu-viewer")).toEqual(["Hide PPU Viewer"]);
        const below = root.querySelector(".gb-dbg-below");
        expect(below?.querySelector(":scope > .gb-ppu-overlay")).not.toBeNull();
        expect(below?.querySelector("#dbg-gb-breakpoints")).not.toBeNull();
        expect(below?.querySelector(".gb-dbg-body")).not.toBeNull();
        expect(root.querySelector(".debugger-controls .gb-ppu-overlay")).toBeNull();
    });
});
