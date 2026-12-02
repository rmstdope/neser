/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildSnesDebuggerHtml,
    snesDebugStorageKey,
    type SnesDebuggerSnapshot,
} from "./snes_debugger_panel";
import { BREAKPOINTS_OPEN_STORAGE_KEY as GBA_BREAKPOINTS_OPEN_STORAGE_KEY, gbaDebugStorageKey } from "./gba_debugger_panel";
import { newCpuPanelUi, type CpuPanelUi } from "./cpu_debugger_panel";

const REGISTER_LINES = [
    "A: 1234    X: 0010    Y: 0200",
    "S: 1FF0    D: 0000    DB: 7E",
    "PC: 008122 (PB 00)",
    "",
    "P: 25  Flags: nvMxdIzC  E: native",
    "Widths: A 8-bit · X/Y 16-bit",
    "",
    "Cycles: 1834562  Frame: 61",
    "Scanline: 12  Dot: 140",
    "NMI: on  IRQ: off  TIMEUP: clear  State: Running",
];

const ROW = "7E0000: 00 01 3F 00 00 00 00 00 10 11 12 13 14 15 16 17";

function snapshot(over: Partial<SnesDebuggerSnapshot> = {}): SnesDebuggerSnapshot {
    return {
        spc700: false,
        heading: "Disassembly — native · A 8-bit · X/Y 16-bit",
        disasm: [
            { text: "008120: EA        nop", current: false },
            { text: "008122: A9 00     lda #$00", current: true },
        ],
        trace: [],
        register_lines: REGISTER_LINES,
        memory: { region: 0, base: "7E0000", lines: [ROW] },
        watches: [],
        breakpoints: [],
        hit: null,
        ...over,
    };
}

function render(snap: SnesDebuggerSnapshot, ui: Partial<CpuPanelUi> = {}): HTMLElement {
    const root = document.createElement("div");
    root.innerHTML = buildSnesDebuggerHtml(snap, { ...newCpuPanelUi(), ...ui });
    return root;
}

function texts(root: HTMLElement, selector: string): string[] {
    return Array.from(root.querySelectorAll(selector)).map((el) => el.textContent ?? "");
}

describe("the SNES debugger panel's header row (nr-fqll)", () => {
    it("is the panel's first row, above the hit line and the buttons", () => {
        const root = render(snapshot({ hit: "PC=008001" }));
        expect(root.firstElementChild!.className).toBe("dbg-header");
        expect(root.querySelector(".dbg-header-title")?.textContent).toBe("Debugger");
        expect(root.querySelector("#dbg-close")?.getAttribute("aria-label")).toBe("Close debugger");
        expect(root.querySelector(".dbg-header + .gba-dbg-hit + .debugger-controls")).not.toBeNull();
    });
});

describe("the SNES debugger panel's buttons", () => {
    it("ends the top row with SPC700 and PPU Viewer, after a gap, PPU Viewer lit only while the viewer is open", () => {
        for (const viewer of [null, '<div class="gppu-overlay"></div>']) {
            const root = document.createElement("div");
            root.innerHTML = buildSnesDebuggerHtml(snapshot(), newCpuPanelUi(), viewer);
            expect(texts(root, ".debugger-controls-upper button")).toEqual([
                "Continue (F5)",
                "Step over (F10)",
                "Step into (F11)",
                "SPC700",
                "PPU Viewer",
            ]);
            const button = root.querySelector("#gdbg-ppu")!;
            const spc = root.querySelector("#gdbg-spc700")!;
            expect(button.previousElementSibling).toBe(spc);
            expect(spc.previousElementSibling!.classList.contains("dbg-spacer")).toBe(true);
            expect(spc.getAttribute("aria-pressed")).toBe("false");
            expect(button.getAttribute("aria-pressed")).toBe(String(viewer !== null));
        }
    });

    it("lays the open viewer over everything under the button rows", () => {
        const root = document.createElement("div");
        root.innerHTML = buildSnesDebuggerHtml(
            snapshot({ hit: "PC=008124" }),
            newCpuPanelUi(),
            '<div class="gppu-overlay"></div>',
        );
        expect(root.querySelector(".gba-dbg-below > .gppu-overlay")).not.toBeNull();
        expect(root.querySelector(".gba-dbg-below .debugger-controls")).toBeNull();
        expect(root.querySelector(".gba-dbg-below .gba-dbg-hit")).toBeNull();
    });

    it("has the SNES run-to buttons, Run to IRQ in the Timer's place, numbered in order", () => {
        const root = render(snapshot());
        expect(texts(root, ".debugger-controls-lower button")).toEqual([
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "Run to IRQ",
        ]);
        const runs = Array.from(root.querySelectorAll("[data-gdbg-run]"));
        expect(runs.map((b) => b.getAttribute("data-gdbg-run"))).toEqual(["0", "1", "2", "3", "4"]);
    });
});

describe("the breakpoint line", () => {
    it("names the breakpoint that stopped the game, above the buttons", () => {
        const root = render(snapshot({ hit: "PC=008124" }));
        expect(texts(root, ".gba-dbg-hit")).toEqual(["Paused at breakpoint: PC=008124"]);
        expect(root.querySelector(".dbg-header")?.nextElementSibling?.classList.contains("gba-dbg-hit")).toBe(true);
    });

    it("is not there when nothing hit", () => {
        expect(render(snapshot()).querySelector(".gba-dbg-hit")).toBeNull();
    });
});

describe("below the buttons", () => {
    it("has the Breakpoints fold, then the code column and the Registers, Memory and Memory Watch column", () => {
        const root = render(snapshot());
        const below = root.querySelector(".gba-dbg-below")!;
        expect(below.firstElementChild?.classList.contains("gba-dbg-breakpoints")).toBe(true);
        expect(texts(root, "#gdbg-bp-toggle")).toEqual(["▸ Breakpoints (0)"]);
        expect(texts(root, ".debugger-disasm-title")).toEqual(["Disassembly — native · A 8-bit · X/Y 16-bit", "CPU Trace"]);
        expect(texts(root, ".debugger-regs-title")).toEqual(["Registers", "Memory", "Memory Watch"]);
    });

    it("shows No instructions traced yet with an empty trace, and highlights the next instruction", () => {
        const root = render(snapshot());
        expect(texts(root, "#gdbg-trace")).toEqual(["No instructions traced yet"]);
        expect(texts(root, ".disasm-current")).toEqual(["008122: A9 00     lda #$00"]);
    });

    it("lists breakpoints with the SNES labels, and No breakpoints when open and empty", () => {
        const open = { breakpointsOpen: true };
        expect(texts(render(snapshot(), open), ".gba-dbg-bp-empty")).toEqual(["No breakpoints"]);
        const root = render(snapshot({ breakpoints: [{ label: "WR=7E0010", enabled: false }] }), open);
        expect(texts(root, "#gdbg-bp-toggle")).toEqual(["▾ Breakpoints (1)"]);
        expect(texts(root, ".gba-dbg-bp-label")).toEqual(["WR=7E0010"]);
        expect(texts(root, "#gdbg-bp-kind option")).toEqual(["PC", "Cycle", "Write", "Frame"]);
    });
});

describe("the Registers", () => {
    it("are the desktop's lines, word for word and in order, blank lines included", () => {
        const root = render(snapshot());
        const shown = texts(root, ".snes-dbg-reg-line").map((line) => line.replace(/\u00a0/g, " "));
        expect(shown).toEqual(REGISTER_LINES);
    });

    it("wrap only between fields: a label stays with its value", () => {
        const [first] = texts(render(snapshot()), ".snes-dbg-reg-line");
        expect(first).toBe("A:\u00a01234    X:\u00a00010    Y:\u00a00200");
    });

    it("have no grid of register boxes and no Banked registers fold", () => {
        const root = render(snapshot());
        expect(root.querySelector(".gba-dbg-reg-grid")).toBeNull();
        expect(root.querySelector(".gba-dbg-reg-cell")).toBeNull();
        expect(root.querySelector("#gdbg-banked-toggle")).toBeNull();
        expect(root.textContent).not.toContain("Banked");
    });
});

describe("the Memory panel", () => {
    it("picks among WRAM, Cartridge, Save RAM and I/O", () => {
        const root = render(snapshot({ memory: { region: 2, base: "700000", lines: [] } }));
        expect(texts(root, "#gdbg-mem-region option")).toEqual(["WRAM", "Cartridge", "Save RAM", "I/O"]);
        expect((root.querySelector("#gdbg-mem-region") as HTMLSelectElement).value).toBe("2");
        expect((root.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("700000");
        expect(texts(root, "#gdbg-mem-go, #gdbg-mem-prev, #gdbg-mem-next")).toEqual(["Go", "-16", "+16"]);
    });

    it("splits a row into its two halves of eight bytes after the six-digit address", () => {
        const halves = texts(render(snapshot()), ".gba-dbg-mem-half");
        expect(halves).toEqual(["7E0000: 00 01 3F 00 00 00 00 00", "10 11 12 13 14 15 16 17"]);
        const block = render(snapshot()).querySelector(".debugger-hexdump-block") as HTMLElement;
        expect(block.style.getPropertyValue("--dbg-mem-indent")).toBe("8ch");
    });

    it("keeps a bad address with Invalid under it", () => {
        const root = render(snapshot(), { memInput: "1234567", memError: true });
        expect((root.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("1234567");
        expect(texts(root, ".gba-dbg-error")).toEqual(["Invalid"]);
    });
});

describe("the Memory Watch", () => {
    it("has a row per watch and the add row beneath", () => {
        const root = render(snapshot({ watches: [{ address: "7E0010", size: 16, value: "= ----" }] }));
        expect((root.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("7E0010");
        expect((root.querySelector("[data-gdbg-watch-size='0']") as HTMLSelectElement).value).toBe("16");
        expect(texts(root, ".debugger-watch-value")).toEqual(["= ----"]);
        expect(texts(root, "#gdbg-watch-size option")).toEqual(["8", "16", "32"]);
        expect(texts(root, "#gdbg-watch-add")).toEqual(["Add"]);
    });
});

const SPC_REGISTER_LINES = [
    "A: 01    X: 00    Y: 02    SP: EF",
    "YA: 0201         PC: 0813",
    "",
    "PSW: 02  Flags: nvpbhiZc",
    "",
    "Cycles: 1048576  Frame: 60",
    "Ports in:  01 00 00 00   (from 65816)",
    "Ports out: AA BB 00 00   (to 65816)",
    "Timers: T0 on 1F/20 · T1 off · T2 off",
    "State: Running",
];

const AUDIO_ROW = "0200: 20 CD EF 00 00 00 00 00 10 11 12 13 14 15 16 17";
const DSP_ROW = "00: 7F 7F 00 00 00 00 00 00 10 11 12 13 14 15 16 17";

function spcSnapshot(over: Partial<SnesDebuggerSnapshot> = {}): SnesDebuggerSnapshot {
    return snapshot({
        spc700: true,
        heading: "Disassembly",
        disasm: [{ text: "0813: 68 01     cmp a,#$01", current: true }],
        register_lines: SPC_REGISTER_LINES,
        memory: { region: 0, base: "0200", lines: [AUDIO_ROW] },
        ...over,
    });
}

describe("the SPC700 view (nr-hhfy.6)", () => {
    it("lights SPC700, leaves PPU Viewer unlit and has no Run to IRQ", () => {
        const root = render(spcSnapshot({ hit: "PC=0813" }));
        expect(texts(root, ".debugger-controls-upper button")).toEqual([
            "Continue (F5)",
            "Step over (F10)",
            "Step into (F11)",
            "SPC700",
            "PPU Viewer",
        ]);
        expect(root.querySelector("#gdbg-spc700")!.getAttribute("aria-pressed")).toBe("true");
        expect(root.querySelector("#gdbg-ppu")!.getAttribute("aria-pressed")).toBe("false");
        expect(texts(root, ".debugger-controls-lower button")).toEqual([
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
        ]);
        expect(texts(root, ".gba-dbg-hit")).toEqual(["Paused at breakpoint: PC=0813"]);
    });

    it("has the same panels, with the SPC700's heading and code", () => {
        const root = render(spcSnapshot());
        expect(texts(root, ".debugger-disasm-title")).toEqual(["Disassembly", "CPU Trace"]);
        expect(texts(root, ".debugger-regs-title")).toEqual(["Registers", "Memory", "Memory Watch"]);
        expect(texts(root, ".disasm-current")).toEqual(["0813: 68 01     cmp a,#$01"]);
        expect(texts(root, "#gdbg-trace")).toEqual(["No instructions traced yet"]);
    });

    it("shows the desktop's register lines, every space after a label kept with it", () => {
        const lines = texts(render(spcSnapshot()), ".snes-dbg-reg-line");
        expect(lines.map((line) => line.replace(/\u00a0/g, " "))).toEqual(SPC_REGISTER_LINES);
        expect(lines[6]).toBe("Ports in:\u00a0\u00a001 00 00 00   (from 65816)");
    });

    it("picks among Audio RAM and the sound registers", () => {
        const root = render(spcSnapshot());
        expect(texts(root, "#gdbg-mem-region option")).toEqual(["Audio RAM", "Sound registers (DSP)"]);
    });

    it("splits a memory row after eight bytes, behind a four-digit or a two-digit address", () => {
        const audio = render(spcSnapshot());
        expect(texts(audio, ".gba-dbg-mem-half")).toEqual(["0200: 20 CD EF 00 00 00 00 00", "10 11 12 13 14 15 16 17"]);
        const indent = (root: HTMLElement) =>
            (root.querySelector(".debugger-hexdump-block") as HTMLElement).style.getPropertyValue("--dbg-mem-indent");
        expect(indent(audio)).toBe("6ch");
        const dsp = render(spcSnapshot({ memory: { region: 1, base: "0000", lines: [DSP_ROW] } }));
        expect(texts(dsp, ".gba-dbg-mem-half")).toEqual(["00: 7F 7F 00 00 00 00 00 00", "10 11 12 13 14 15 16 17"]);
        expect(indent(dsp)).toBe("4ch");
    });
});

describe("what the SNES panel keeps in this browser", () => {
    it("keeps its fold and its games under its own keys, apart from the GBA panel's", () => {
        expect(BREAKPOINTS_OPEN_STORAGE_KEY).toBe("neser.snesBreakpointsOpen");
        expect(BREAKPOINTS_OPEN_STORAGE_KEY).not.toBe(GBA_BREAKPOINTS_OPEN_STORAGE_KEY);
        expect(snesDebugStorageKey("game.sfc")).toBe("neser.snesDebug.game.sfc");
        expect(snesDebugStorageKey("game.sfc")).not.toBe(gbaDebugStorageKey("game.sfc"));
    });
});
