/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import {
    BREAKPOINTS_OPEN_STORAGE_KEY,
    buildGbaDebuggerHtml,
    gbaDebugStorageKey,
    newGbaPanelUi,
    readBreakpointsOpen,
    readGbaDebugText,
    writeBreakpointsOpen,
    writeGbaDebugText,
    type GbaDebuggerSnapshot,
    type GbaPanelUi,
} from "./gba_debugger_panel";

function snapshot(over: Partial<GbaDebuggerSnapshot> = {}): GbaDebuggerSnapshot {
    return {
        heading: "Disassembly — Thumb",
        disasm: [
            { text: "T 080000BE: 0000      lsl r0, r0, #0", current: false },
            { text: "T 080000C0: 2000      mov r0, #0", current: true },
        ],
        trace: [],
        register_cells: Array.from({ length: 16 }, (_, i) => `r${i}: 00000000`),
        register_lines: ["CPSR: 0000003F  Flags: nzcv  i f T", "Mode: System  State: Thumb", "SPSR: — (System has none)", "Cycles: 0  Frame: 0", "Scanline: 0  Dot: 0", "IME: 0  IE: 0000  IF: 0000  State: Running"],
        banked: ["FIQ  …", "SVC  …", "ABT  …", "IRQ  …", "UND  …"],
        memory: { region: 2, base: "03000000", lines: ["03000000: 00 -- <b>"] },
        watches: [],
        breakpoints: [],
        hit: null,
        ...over,
    };
}

function render(snap: GbaDebuggerSnapshot, ui: Partial<GbaPanelUi> = {}): HTMLElement {
    const root = document.createElement("div");
    root.innerHTML = buildGbaDebuggerHtml(snap, { ...newGbaPanelUi(), ...ui });
    return root;
}

function texts(root: HTMLElement, selector: string): string[] {
    return Array.from(root.querySelectorAll(selector)).map((el) => (el.textContent ?? "").trim());
}

describe("the GBA debugger panel's buttons", () => {
    it("sit under the header row and its ×", () => {
        const root = render(snapshot());
        expect(root.firstElementChild!.className).toBe("dbg-header");
        expect(root.querySelector(".dbg-header + .debugger-controls")).not.toBeNull();
        expect(root.querySelectorAll("#dbg-close")).toHaveLength(1);
    });

    it("has the two rows of the NES panel with the GBA run-to buttons", () => {
        const root = render(snapshot());
        expect(texts(root, ".debugger-controls-upper button")).toEqual([
            "Continue (F5)",
            "Step over (F10)",
            "Step into (F11)",
            "PPU Viewer",
        ]);
        expect(texts(root, ".debugger-controls-lower button")).toEqual([
            "Run to next frame",
            "Run to next scanline",
            "Run to VBlank",
            "Run to HBlank",
            "Run to Timer",
        ]);
    });

    it("has PPU Viewer pressable, looking like the others while the viewer is closed", () => {
        const ppu = render(snapshot()).querySelector("#gdbg-ppu") as HTMLButtonElement;
        expect(ppu.disabled).toBe(false);
        expect(ppu.getAttribute("aria-pressed")).toBe("false");
        expect(ppu.textContent).toBe("PPU Viewer");
    });

    it("lights PPU Viewer while the viewer is open, with the same words", () => {
        const root = document.createElement("div");
        root.innerHTML = buildGbaDebuggerHtml(snapshot(), newGbaPanelUi(), `<div class="gppu-overlay"></div>`);
        const ppu = root.querySelector("#gdbg-ppu") as HTMLButtonElement;
        expect(ppu.getAttribute("aria-pressed")).toBe("true");
        expect(ppu.textContent).toBe("PPU Viewer");
    });

    it("numbers the run-to buttons in their order", () => {
        const runs = Array.from(render(snapshot()).querySelectorAll("[data-gdbg-run]"));
        expect(runs.map((b) => b.getAttribute("data-gdbg-run"))).toEqual(["0", "1", "2", "3", "4"]);
    });
});

describe("the Breakpoints row", () => {
    const two = [
        { label: "PC 08000124", enabled: true },
        { label: "Write 03007FF0", enabled: false },
    ];

    it("folded, is one line with the count, (0) when none", () => {
        expect(texts(render(snapshot()), "#gdbg-bp-toggle")).toEqual(["▸ Breakpoints (0)"]);
        const root = render(snapshot({ breakpoints: two }));
        expect(texts(root, "#gdbg-bp-toggle")).toEqual(["▸ Breakpoints (2)"]);
        expect(root.querySelector("#gdbg-bp-value")).toBeNull();
    });

    it("open, lists each breakpoint with a tick box, its words and an X", () => {
        const root = render(snapshot({ breakpoints: two }), { breakpointsOpen: true });
        expect(texts(root, "#gdbg-bp-toggle")).toEqual(["▾ Breakpoints (2)"]);
        expect(texts(root, ".gba-dbg-bp-label")).toEqual(["PC 08000124", "Write 03007FF0"]);
        const ticks = Array.from(root.querySelectorAll("[data-gdbg-bp-enable]")) as HTMLInputElement[];
        expect(ticks.map((t) => t.checked)).toEqual([true, false]);
        expect(texts(root, "[data-gdbg-bp-remove]")).toEqual(["X", "X"]);
    });

    it("open with none, says No breakpoints above the kind picker, value box and Add", () => {
        const root = render(snapshot(), { breakpointsOpen: true });
        expect(texts(root, ".gba-dbg-bp-empty")).toEqual(["No breakpoints"]);
        expect(texts(root, "#gdbg-bp-kind option")).toEqual(["PC", "Cycle", "Write", "Frame"]);
        expect(root.querySelector("#gdbg-bp-value")).not.toBeNull();
        expect(texts(root, "#gdbg-bp-add")).toEqual(["Add"]);
    });

    it("keeps a bad value in the box with Invalid value under it", () => {
        const root = render(snapshot(), { breakpointsOpen: true, bpKind: 1, bpValue: "1F<", bpError: true });
        expect((root.querySelector("#gdbg-bp-value") as HTMLInputElement).value).toBe("1F<");
        expect((root.querySelector("#gdbg-bp-kind") as HTMLSelectElement).value).toBe("1");
        expect(texts(root, ".gba-dbg-error")).toEqual(["Invalid value"]);
    });
});

describe("stopped at a breakpoint", () => {
    it("reads Paused at breakpoint under the header, above the buttons", () => {
        const root = render(snapshot({ hit: "PC 08000124" }));
        const line = root.querySelector(".dbg-header + .gba-dbg-hit") as HTMLElement;
        expect(line.textContent).toBe("Paused at breakpoint: PC 08000124");
        expect(line.nextElementSibling!.className).toBe("debugger-controls");
    });

    it("shows no such line otherwise", () => {
        expect(render(snapshot()).querySelector(".gba-dbg-hit")).toBeNull();
    });
});

describe("the left column", () => {
    it("heads the code with its state and highlights the current line", () => {
        const root = render(snapshot());
        expect(texts(root, ".debugger-disasm-title")).toEqual(["Disassembly — Thumb", "CPU Trace"]);
        expect(texts(root, ".disasm-current")).toEqual(["T 080000C0: 2000      mov r0, #0"]);
    });

    it("says No instructions traced yet until a step", () => {
        expect(texts(render(snapshot()), ".debugger-trace-row")).toEqual(["No instructions traced yet"]);
        const root = render(snapshot({ trace: ["T 080000C0: 2000      mov r0, #0"] }));
        expect(texts(root, ".debugger-trace-row")).toEqual(["T 080000C0: 2000      mov r0, #0"]);
    });
});

describe("the right column", () => {
    it("shows Registers, a closed Banked registers fold, then Memory and Memory Watch", () => {
        const root = render(snapshot());
        expect(texts(root, ".debugger-regs-title")).toEqual(["Registers", "Memory", "Memory Watch"]);
        expect(texts(root, "#gdbg-banked-toggle")).toEqual(["▸ Banked registers"]);
        expect(root.querySelector(".gba-dbg-banked")).toBeNull();
        expect(texts(root, ".gba-dbg-reg-cell")).toHaveLength(16);
        expect(texts(root, ".gba-dbg-reg-line")[1]).toBe("Mode: System  State: Thumb");
    });

    it("opens the Banked registers fold", () => {
        const root = render(snapshot(), { bankedOpen: true });
        expect(texts(root, "#gdbg-banked-toggle")).toEqual(["▾ Banked registers"]);
        expect(texts(root, ".gba-dbg-banked")).toHaveLength(5);
    });

    it("keeps each Banked label with its value when a line wraps in a narrow column (nr-ljut)", () => {
        const root = render(
            snapshot({ banked: ["SVC  sp: 03007FE0  lr: 000001C4  SPSR: 600000DF", "ABT  …", "IRQ  …", "UND  …", "FIQ  …"] }),
            { bankedOpen: true }
        );
        // The space after each colon cannot break; the gaps between fields can.
        expect(texts(root, ".gba-dbg-banked")[0]).toBe("SVC  sp:\u00a003007FE0  lr:\u00a0000001C4  SPSR:\u00a0600000DF");
    });

    it("has the region picker, the address box, Go, -16 and +16, escaping the bytes", () => {
        const root = render(snapshot());
        expect(texts(root, "#gdbg-mem-region option")).toEqual([
            "BIOS", "EWRAM", "IWRAM", "I/O", "Palette", "VRAM", "OAM", "Cartridge",
        ]);
        expect((root.querySelector("#gdbg-mem-region") as HTMLSelectElement).value).toBe("2");
        expect((root.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("03000000");
        expect(texts(root, "#gdbg-mem-go, #gdbg-mem-prev, #gdbg-mem-next")).toEqual(["Go", "-16", "+16"]);
        expect(texts(root, ".gba-dbg-mem-line")).toEqual(["03000000: 00 -- <b>"]);
    });

    it("splits a Memory row after its eighth byte, so a narrow column wraps it there and nowhere else (nr-yyph)", () => {
        const bytes = Array.from({ length: 16 }, (_, i) => i.toString(16).toUpperCase().padStart(2, "0"));
        const root = render(snapshot({ memory: { region: 2, base: "03000000", lines: [`03000000: ${bytes.join(" ")}`] } }));
        expect(texts(root, ".gba-dbg-mem-line .gba-dbg-mem-half")).toEqual([
            "03000000: 00 01 02 03 04 05 06 07",
            "08 09 0A 0B 0C 0D 0E 0F",
        ]);
        expect(texts(root, ".gba-dbg-mem-line")).toEqual([`03000000: ${bytes.join(" ")}`]);
    });

    it("keeps a bad memory address with Invalid under it", () => {
        const root = render(snapshot(), { memInput: "zz", memError: true });
        expect((root.querySelector("#gdbg-mem-addr") as HTMLInputElement).value).toBe("zz");
        expect(texts(root, ".gba-dbg-error")).toEqual(["Invalid"]);
    });

    it("lists watches with their address, size, value and X, and an add row starting at 8", () => {
        const root = render(snapshot({
            watches: [{ address: "03000000", size: 16, value: "= 5678" }],
        }));
        const row = root.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement;
        expect(row.value).toBe("03000000");
        expect((root.querySelector("[data-gdbg-watch-size='0']") as HTMLSelectElement).value).toBe("16");
        expect(texts(root, ".debugger-watch-value")).toEqual(["= 5678"]);
        expect(texts(root, "[data-gdbg-watch-remove]")).toEqual(["X"]);
        expect(texts(root, "#gdbg-watch-size option")).toEqual(["8", "16", "32"]);
        expect((root.querySelector("#gdbg-watch-size") as HTMLSelectElement).value).toBe("8");
        expect(texts(root, "#gdbg-watch-add")).toEqual(["Add"]);
    });

    it("keeps bad watch addresses with Invalid under each", () => {
        const root = render(
            snapshot({ watches: [{ address: "03000000", size: 8, value: "= 00" }] }),
            { watchRowInputs: new Map([[0, "q"]]), watchRowErrors: new Set([0]), watchAddInput: "x", watchAddError: true },
        );
        expect((root.querySelector("[data-gdbg-watch-addr='0']") as HTMLInputElement).value).toBe("q");
        expect((root.querySelector("#gdbg-watch-addr") as HTMLInputElement).value).toBe("x");
        expect(texts(root, ".gba-dbg-error")).toEqual(["Invalid", "Invalid"]);
    });
});

describe("what the browser remembers", () => {
    function memoryStorage(): Storage {
        const items = new Map<string, string>();
        return {
            getItem: (k) => items.get(k) ?? null,
            setItem: (k, v) => void items.set(k, v),
            removeItem: (k) => void items.delete(k),
            clear: () => items.clear(),
            key: () => null,
            get length() {
                return items.size;
            },
        };
    }

    it("keeps the Breakpoints row folded until it is opened, then remembers it", () => {
        const storage = memoryStorage();
        expect(readBreakpointsOpen(storage)).toBe(false);
        writeBreakpointsOpen(storage, true);
        expect(storage.getItem(BREAKPOINTS_OPEN_STORAGE_KEY)).toBe("open");
        expect(readBreakpointsOpen(storage)).toBe(true);
        writeBreakpointsOpen(storage, false);
        expect(readBreakpointsOpen(storage)).toBe(false);
    });

    it("keeps each game's breakpoints and watches under its own name, and forgets an emptied list", () => {
        const storage = memoryStorage();
        expect(gbaDebugStorageKey("roms/gba/a.gba")).toBe("neser.gbaDebug.roms/gba/a.gba");
        writeGbaDebugText(storage, "a.gba", "pc 0x08000124 enabled");
        writeGbaDebugText(storage, "b.gba", "watch 0x03000000 8");
        expect(readGbaDebugText(storage, "a.gba")).toBe("pc 0x08000124 enabled");
        expect(readGbaDebugText(storage, "b.gba")).toBe("watch 0x03000000 8");
        writeGbaDebugText(storage, "a.gba", "");
        expect(storage.getItem(gbaDebugStorageKey("a.gba"))).toBeNull();
    });

    it("works without storage, and with a browser that refuses it", () => {
        const refusing = {
            getItem: () => { throw new Error("denied"); },
            setItem: () => { throw new Error("denied"); },
            removeItem: () => { throw new Error("denied"); },
        };
        expect(readBreakpointsOpen(null)).toBe(false);
        expect(readBreakpointsOpen(refusing)).toBe(false);
        expect(() => writeBreakpointsOpen(refusing, true)).not.toThrow();
        expect(readGbaDebugText(refusing, "a.gba")).toBe("");
        expect(() => writeGbaDebugText(refusing, "a.gba", "x")).not.toThrow();
        expect(readGbaDebugText(null, "a.gba")).toBe("");
    });
});

describe("the PPU viewer in the panel", () => {
    const open = (hit: string | null) => {
        const root = document.createElement("div");
        root.innerHTML = buildGbaDebuggerHtml(snapshot({ hit }), newGbaPanelUi(), `<div class="gppu-overlay"></div>`);
        return root;
    };

    it("lies over the Breakpoints row and the code and registers, below both button rows", () => {
        const root = open(null);
        const below = root.querySelector(".gba-dbg-below")!;
        expect(below.querySelector(".gppu-overlay")).not.toBeNull();
        expect(below.querySelector(".gba-dbg-breakpoints")).not.toBeNull();
        expect(below.querySelector(".gba-dbg-body")).not.toBeNull();
        expect(below.querySelector(".debugger-controls")).toBeNull();
    });

    it("leaves the breakpoint line above the buttons, outside the viewer", () => {
        const root = open("PC 08000124");
        expect(root.querySelector(".dbg-header + .gba-dbg-hit")).not.toBeNull();
        expect(root.querySelector(".gba-dbg-below .gba-dbg-hit")).toBeNull();
    });

    it("is not there while closed", () => {
        expect(render(snapshot()).querySelector(".gppu-overlay")).toBeNull();
        expect(render(snapshot()).querySelector(".gba-dbg-below")).not.toBeNull();
    });
});
