import { describe, expect, it } from "vitest";
import { hexdumpScrollLeftToKeep, restoreHexdumpScrollLeft, HEXDUMP_ROWS_SELECTOR } from "./debugger_hexdump_scroll";

/** A panel whose only queryable element is the hexdump rows, or nothing. */
function panelWith(rows: { scrollLeft: number } | null): ParentNode {
    return {
        querySelector: (selector: string) => (selector === HEXDUMP_ROWS_SELECTOR ? rows : null),
    } as unknown as ParentNode;
}

describe("the NES PRG-ROM hexdump rows' sideways place (nr-93jv)", () => {
    it("is kept across a redraw while the debugger is open", () => {
        expect(hexdumpScrollLeftToKeep(panelWith({ scrollLeft: 132 }), false)).toBe(132);
    });

    it("starts at the left when the debugger opens", () => {
        expect(hexdumpScrollLeftToKeep(panelWith({ scrollLeft: 132 }), true)).toBe(0);
    });

    it("starts at the left when no rows are drawn yet", () => {
        expect(hexdumpScrollLeftToKeep(panelWith(null), false)).toBe(0);
    });

    it("is put back on the redrawn rows", () => {
        const rows = { scrollLeft: 0 };
        restoreHexdumpScrollLeft(panelWith(rows), 132);
        expect(rows.scrollLeft).toBe(132);
    });

    it("is not put anywhere when no rows are drawn", () => {
        expect(() => restoreHexdumpScrollLeft(panelWith(null), 132)).not.toThrow();
    });
});
