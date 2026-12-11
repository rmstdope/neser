import type { SaveStateRuntime } from "./save_state_runtime";

export function createSaveStateController({
    runtime,
    db,
    key,
    saveStateFn,
    loadStateFn,
    setStatus,
    announce
}: {
    runtime: SaveStateRuntime;
    db: IDBDatabase;
    key: string;
    saveStateFn: (db: IDBDatabase, key: string, bytes: Uint8Array) => Promise<void>;
    loadStateFn: (db: IDBDatabase, key: string) => Promise<Uint8Array | null>;
    setStatus: (error: string) => void;
    announce: (message: string) => void;
}) {
    async function save() {
        try {
            const bytes = await runtime.save_state_bytes();
            if (!bytes || bytes.length === 0) {
                setStatus("Failed to save state");
                return false;
            }
            await saveStateFn(db, key, bytes);
            announce("State saved");
            return true;
        } catch (error) {
            console.error("Failed to save state", error);
            setStatus("Failed to save state");
            return false;
        }
    }

    async function load() {
        try {
            const bytes = await loadStateFn(db, key);
            if (!bytes?.length) {
                setStatus("No save state found");
                return false;
            }
            await runtime.load_state_bytes(bytes);
            announce("State loaded");
            return true;
        } catch (error) {
            console.error("Failed to load state", error);
            setStatus("Failed to load state");
            return false;
        }
    }

    return { save, load };
}
