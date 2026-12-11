export const N64_JOIN_HALVES_STORAGE_KEY = "neser.n64JoinHalves";

/**
 * "Join picture halves" (nr-w1pc): whether the two halves of a sharp Nintendo 64 picture are
 * joined into one steady picture. On on a first visit, and wherever storage cannot be read.
 */
export function readN64JoinHalves(storage: Pick<Storage, "getItem"> | null): boolean {
    try {
        return storage?.getItem(N64_JOIN_HALVES_STORAGE_KEY) !== "off";
    } catch {
        return true;
    }
}

/** Remembers the switch in this browser; a browser that refuses storage keeps it for this visit. */
export function writeN64JoinHalves(storage: Pick<Storage, "setItem"> | null, on: boolean): void {
    try {
        storage?.setItem(N64_JOIN_HALVES_STORAGE_KEY, on ? "on" : "off");
    } catch {
        // Private windows may refuse storage.
    }
}
