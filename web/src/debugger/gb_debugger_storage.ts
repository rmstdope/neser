/**
 * What the Game Boy debugger remembers in this browser: each game's breakpoints and watches, kept
 * by the game's file name as Recent games keeps its cards, and whether Breakpoints and Memory are
 * folded, and the PPU viewer's tab, map, sprite and palette. A browser that refuses storage forgets
 * them, and the panel works as before.
 */

import type { GbPanelFolds } from "./gb_debugger_panel";
import { GB_PPU_TABS, type GbPpuViewerUi, newGbPpuViewerUi } from "./gb_ppu_viewer";

/** A game's breakpoints and watches, as the core's `debugger_saved_*` text. */
export interface GbDebuggerGame { breakpoints: string; watches: string }

const GAME_KEY_PREFIX = "neser.gbDebugger.game.";
export const GB_DEBUGGER_FOLDS_KEY = "neser.gbDebugger.folds";
export const GB_PPU_VIEWER_KEY = "neser.gbDebugger.ppuViewer";

/** The breakpoints and watches kept for `game`, or null when there are none to bring back. */
export function readGbDebuggerGame(storage: Pick<Storage, "getItem"> | null, game: string): GbDebuggerGame | null {
    try {
        const parsed: unknown = JSON.parse(storage?.getItem(GAME_KEY_PREFIX + game) ?? "null");
        if (parsed && typeof parsed === "object") {
            const { breakpoints, watches } = parsed as Record<string, unknown>;
            if (typeof breakpoints === "string" && typeof watches === "string") return { breakpoints, watches };
        }
    } catch {
        // Unreadable or refused: nothing to bring back.
    }
    return null;
}

/** Keeps `game`'s breakpoints and watches. */
export function writeGbDebuggerGame(storage: Pick<Storage, "setItem"> | null, game: string, saved: GbDebuggerGame): void {
    try {
        storage?.setItem(GAME_KEY_PREFIX + game, JSON.stringify(saved));
    } catch {
        // Private windows may refuse storage.
    }
}

/** Whether Breakpoints and Memory are open; both open the first time. */
export function readGbDebuggerFolds(storage: Pick<Storage, "getItem"> | null): GbPanelFolds {
    try {
        const parsed: unknown = JSON.parse(storage?.getItem(GB_DEBUGGER_FOLDS_KEY) ?? "null");
        if (parsed && typeof parsed === "object") {
            const { breakpoints, memory } = parsed as Record<string, unknown>;
            return { breakpoints: breakpoints !== false, memory: memory !== false };
        }
    } catch {
        // Unreadable or refused: the first-time folds.
    }
    return { breakpoints: true, memory: true };
}

/** Keeps the folds. */
export function writeGbDebuggerFolds(storage: Pick<Storage, "setItem"> | null, folds: GbPanelFolds): void {
    try {
        storage?.setItem(GB_DEBUGGER_FOLDS_KEY, JSON.stringify(folds));
    } catch {
        // Private windows may refuse storage.
    }
}

/** The PPU viewer's choices, one record for every game; each unreadable one is the first-time choice. */
export function readGbPpuViewerUi(storage: Pick<Storage, "getItem"> | null): GbPpuViewerUi {
    const ui = newGbPpuViewerUi();
    try {
        const parsed: unknown = JSON.parse(storage?.getItem(GB_PPU_VIEWER_KEY) ?? "null");
        if (parsed && typeof parsed === "object") {
            const { tab, map, sprite, palette } = parsed as Record<string, unknown>;
            const found = GB_PPU_TABS.find(([name]) => name === tab);
            if (found) ui.tab = found[0];
            if (map === 0 || map === 1) ui.map = map;
            if (Number.isInteger(sprite) && (sprite as number) >= 0 && (sprite as number) < 40) ui.sprite = sprite as number;
            if (typeof palette === "string") ui.palette = palette;
        }
    } catch {
        // Unreadable or refused: the first-time choices.
    }
    return ui;
}

/** Keeps the PPU viewer's choices. */
export function writeGbPpuViewerUi(storage: Pick<Storage, "setItem"> | null, ui: GbPpuViewerUi): void {
    try {
        storage?.setItem(GB_PPU_VIEWER_KEY, JSON.stringify(ui));
    } catch {
        // Private windows may refuse storage.
    }
}
