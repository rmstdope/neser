/**
 * The NES debugger's PRG-ROM hexdump rows scroll sideways on their own when the right column is too
 * narrow for a whole row (nr-93jv). Every redraw replaces the panel's HTML, so the rows' sideways
 * place is read before and put back after; an opening debugger starts the rows at the left.
 */

/** The element holding the 16 hexdump rows, which scrolls sideways. */
export const HEXDUMP_ROWS_SELECTOR = ".debugger-hexdump-block";

/** The rows' sideways place to give the redrawn rows: 0 when the debugger is opening, else the live rows' place. */
export function hexdumpScrollLeftToKeep(panel: ParentNode, opening: boolean): number {
    if (opening) return 0;
    return panel.querySelector(HEXDUMP_ROWS_SELECTOR)?.scrollLeft ?? 0;
}

/** Puts the redrawn rows back at `left`; the browser keeps it within the rows' width. */
export function restoreHexdumpScrollLeft(panel: ParentNode, left: number): void {
    const rows = panel.querySelector(HEXDUMP_ROWS_SELECTOR);
    if (rows) rows.scrollLeft = left;
}
