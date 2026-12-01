import { expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const __dirname = dirname(fileURLToPath(import.meta.url));
const css = readFileSync(join(__dirname, "..", "..", "debugger.css"), "utf8");

function extractRule(css: string, selector: string) {
    const escapedSelector = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const match = css.match(new RegExp(escapedSelector + "\\s*\\{([^}]*)\\}"));
    return match ? match[1] : null;
}

const mainCss = readFileSync(join(__dirname, "..", "..", "main.css"), "utf8");

it("the code column grows only to its longest line and gives way first (nr-k631, Disassembly first)", () => {
    const rule = extractRule(css, ".debugger-disasm");
    expect(rule).toMatch(/\bflex\s*:\s*0 1 auto\s*;/);
});

it("Registers and Memory take every width the code column leaves, but never less than the Registers lines and a classic scroll bar beside them need (nr-k631)", () => {
    const rule = extractRule(css, ".debugger-regs");
    expect(rule).toMatch(/\bflex\s*:\s*1 1 0\s*;/);
    expect(rule).toContain("min-width: min(100%, calc(var(--dbg-regs-min) + 17px))");
});

it("docked beside the picture, the panel fills the row and is never narrower than before (nr-k631)", () => {
    const rule = extractRule(css, ".debugger-panel");
    expect(rule).toMatch(/\bflex\s*:\s*1 1 0\s*;/);
    expect(rule).toContain("min-width: min(600px, 48vw)");
    expect(rule).not.toMatch(/(^|[^-])width\s*:/);
});

it("docked beside the picture, the picture's stage is as wide as the picture and sits at the left (nr-k631)", () => {
    const wide = mainCss.slice(0, mainCss.indexOf("@media (max-width: 900px)"));
    const rule = extractRule(wide, ".game-view:has(#debugger-panel:not(.hidden)) .game-stage");
    expect(rule).toMatch(/\bflex\s*:\s*0 1 auto\s*;/);
});

it("docked beside the picture, the control bar takes the picture's width instead of widening its column (nr-k631)", () => {
    const wide = mainCss.slice(mainCss.indexOf("@media (min-width: 901px)"));
    const rule = extractRule(wide, ".game-view:has(#debugger-panel:not(.hidden)) .control-bar");
    expect(rule).toContain("width: 0;");
    expect(rule).toContain("min-width: 100%;");
});

it("docked beside the picture, Pause, Reset, Save, Load and Eject show only their icons, as in a narrow window (nr-k631)", () => {
    const wide = mainCss.slice(mainCss.indexOf("@media (min-width: 901px)"));
    const docked = ".game-view:has(#debugger-panel:not(.hidden)) .control-bar";
    const selector = ["#pause", "#reset", "#save-state", "#load-state", "#stop"].map((id) => `${docked} ${id}`).join(",\n  ");
    const rule = extractRule(wide, selector);
    expect(rule).not.toBeNull();
    expect(rule).toContain("font-size: 0;");
    expect(rule).toContain("width: 2.25rem;");
    expect(rule).toContain("min-width: 0;");
    expect(extractRule(wide, `${docked}-sep`)).toMatch(/display:\s*none;/);
});

it("docked under the picture on a narrow window, neither the panel nor the stage flexes (nr-k631)", () => {
    const narrow = mainCss.slice(mainCss.indexOf("@media (max-width: 900px)"));
    expect(extractRule(narrow, ".game-view:has(#debugger-panel:not(.hidden)) .debugger-panel")).toMatch(/\bflex\s*:\s*none\s*;/);
    expect(extractRule(narrow, ".game-view:has(#debugger-panel:not(.hidden)) .game-stage")).toMatch(/\bflex\s*:\s*none\s*;/);
});

it("docked under the picture on a narrow window, the picture is capped by the width app.ts measures (nr-i5pl)", () => {
    const narrow = mainCss.slice(mainCss.indexOf("@media (max-width: 900px)"));
    const rule = extractRule(narrow, ".game-view:has(#debugger-panel:not(.hidden)) .screen-wrap:not(:fullscreen) canvas");
    expect(rule).toContain("max-width: min(100%, var(--docked-picture-max-width, 100%))");
});

it("while a Run to waits, the open GBA PPU viewer stays a solid sheet and only what it shows dims (nr-ivme)", () => {
    const waiting = css.slice(css.indexOf(".dbg-waiting > :not(.dbg-wait-card)"));
    expect(extractRule(waiting, ".dbg-waiting > .gppu-overlay")).toMatch(/\bopacity\s*:\s*1\s*;/);
    expect(extractRule(waiting, ".dbg-waiting > .gppu-overlay > *")).toMatch(/\bopacity\s*:\s*0\.35\s*;/);
    expect(extractRule(css, ".gppu-overlay")).toMatch(/\bbackground\s*:\s*#090f19\s*;/);
});

it("the NES PRG-ROM hexdump rows scroll sideways on their own, under the rows and nowhere else (nr-93jv)", () => {
    const rule = extractRule(css, ".debugger-hexdump-block");
    expect(rule).toMatch(/\boverflow-x\s*:\s*auto\s*;/);
    expect(rule).toMatch(/\boverflow-y\s*:\s*hidden\s*;/);
});

it("the NES PRG-ROM hexdump rows keep their height in a right column too short for everything (nr-93jv)", () => {
    // A scroll box in a flex column has no minimum height, so without this the column's overflow
    // shrinks the rows to nothing.
    expect(extractRule(css, ".debugger-hexdump-block")).toMatch(/\bflex-shrink\s*:\s*0\s*;/);
});

it("the GBA Memory rows, which share the hexdump's class, never scroll sideways on their own (nr-93jv)", () => {
    expect(extractRule(css, ".gba-dbg-body .debugger-hexdump-block")).toMatch(/\boverflow\s*:\s*visible\s*;/);
});

it("an open PPU viewer takes the room under the Breakpoints row instead of lying over it (nr-l2t7)", () => {
    const overlay = extractRule(css, ".gba-dbg-below > .gppu-overlay");
    expect(overlay).toMatch(/\bposition\s*:\s*static\s*;/);
    expect(overlay).toMatch(/\bflex\s*:\s*1 1 0\s*;/);
    expect(overlay).toMatch(/\bmin-height\s*:\s*0\s*;/);
    expect(extractRule(css, ".gba-dbg-below:has(> .gppu-overlay) > .gba-dbg-body")).toMatch(/\bdisplay\s*:\s*none\s*;/);
});

it("the open Breakpoints list shows about six rows, then scrolls inside itself (nr-l2t7)", () => {
    const rule = extractRule(css, ".gba-dbg-bp-list");
    expect(rule).toMatch(/\bmax-height\s*:/);
    expect(rule).toMatch(/\boverflow-y\s*:\s*auto\s*;/);
});
