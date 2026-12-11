/**
 * The game's own save, kept by the browser as the game writes it (nr-yjxh.4): a Nintendo 64
 * cartridge's EEPROM, SRAM (nr-7mwy) or Flash (nr-2ibk). Nothing is shown about it. When the browser refuses storage the game plays
 * on and its save lasts this visit only.
 */
import { loadState, saveState } from "./save_state_storage";

/** What a core offers for its cartridge save, through the game host, so answered later (nr-99pa.9.2). */
export interface CartridgeSaveCore {
    /** Puts a kept save back on the cartridge; rejects when it does not fit. */
    restore_cartridge_save(bytes: Uint8Array): Promise<unknown>;
    /** The cartridge save's bytes when they changed since last handed out or restored; else null. */
    take_changed_cartridge_save(): Promise<Uint8Array | null>;
}

export interface CartridgeSaveKeeper {
    /** Writes the save if the game changed it; resolves once that write (and every earlier one) is done. */
    poll(): Promise<void>;
}

/** Kept beside the game's save state, under the same game key. */
export function cartridgeSaveKey(romKey: string) {
    return `${romKey}:cartridge`;
}

/** Restores the game's kept save into `core`, then keeps what the game writes. */
export async function keepCartridgeSave({
    core,
    openDb,
    key,
}: {
    core: CartridgeSaveCore;
    openDb: () => Promise<IDBDatabase>;
    key: string;
}): Promise<CartridgeSaveKeeper> {
    const db = await openDb().catch((error) => {
        console.warn("The browser keeps no cartridge save this visit", error);
        return null;
    });
    if (db) {
        const kept = await loadState(db, key).catch(() => null);
        if (kept) {
            try {
                await core.restore_cartridge_save(kept);
            } catch (error) {
                // A save that does not fit this game: it starts blank, and the kept one stays until
                // the game writes its own.
                console.warn("A kept cartridge save does not fit this game", error);
            }
        }
    }
    // Writes land in the order the game made them, so the last one is what is kept.
    let writes: Promise<void> = Promise.resolve();
    return {
        poll() {
            // Asked at once, so the changes come back in the order the game made them.
            const taken = core.take_changed_cartridge_save().catch((error) => {
                console.warn("Failed to read the cartridge save", error);
                return null;
            });
            writes = writes.then(async () => {
                const changed = await taken;
                if (changed && db) {
                    await saveState(db, key, changed).catch((error) => console.warn("Failed to keep the cartridge save", error));
                }
            });
            return writes;
        },
    };
}
