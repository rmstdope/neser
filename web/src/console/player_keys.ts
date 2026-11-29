import { CONSOLE_KINDS, type ConsoleKind } from "./consoles";

/**
 * The keys each console's players are shown, one text per keyboard player ("W/A/S/D: D-Pad\nR: B…").
 * They are rendered in Rust from the one key table (`platform::key_bindings::KEY_BINDINGS`) and
 * reach the page through the wasm binding's `player_key_table()`; start-up installs them here.
 * Until then no console has any.
 */
let playerKeyTable: ReadonlyMap<ConsoleKind, readonly string[]> = new Map();

function isConsoleKind(value: unknown): value is ConsoleKind {
    return typeof value === "string" && (CONSOLE_KINDS as readonly string[]).includes(value);
}

/**
 * Replace the key texts with `entries`, the `[consoleKind, texts]` pairs the wasm binding returns.
 * An entry that is not a known console paired with a list is dropped, and so is a text that is not
 * a string.
 */
export function installPlayerKeyTable(entries: unknown): void {
    const table = new Map<ConsoleKind, readonly string[]>();
    for (const entry of Array.isArray(entries) ? entries : []) {
        if (!Array.isArray(entry)) continue;
        const [kind, texts] = entry as unknown[];
        if (isConsoleKind(kind) && Array.isArray(texts)) {
            table.set(
                kind,
                texts.filter((text): text is string => typeof text === "string")
            );
        }
    }
    playerKeyTable = table;
}

/** The key text of each keyboard player of `kind`, player 1 first; empty before start-up installs them. */
export function playerKeyBindings(kind: ConsoleKind): readonly string[] {
    return playerKeyTable.get(kind) ?? [];
}
