import { describe, expect, it, vi } from "vitest";
import "fake-indexeddb/auto";
import { cartridgeSaveKey, keepCartridgeSave, type CartridgeSaveCore } from "./cartridge_save";
import { loadState, openSaveStateDb } from "./save_state_storage";

function dbName() {
    return `neser-cart-test-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

/** Answers `value` a task later, as the game host does from a worker. */
function later<T>(value: () => T): Promise<T> {
    return new Promise((resolve, reject) =>
        setTimeout(() => {
            try {
                resolve(value());
            } catch (error) {
                reject(error);
            }
        }, 0),
    );
}

/**
 * A core whose EEPROM the test writes, handing out its bytes only when they changed. It answers
 * through the game host, a task later (nr-99pa.9.2), with the bytes as they were when asked.
 */
function fakeCore(size = 512) {
    let contents = new Uint8Array(size).fill(0xff);
    let seen = contents.slice();
    const core: CartridgeSaveCore & { write(at: number, value: number): void; contents(): Uint8Array } = {
        restore_cartridge_save(bytes) {
            return later(() => {
                if (bytes.length !== size) throw new Error("wrong size");
                contents = bytes.slice();
                seen = contents.slice();
            });
        },
        take_changed_cartridge_save() {
            let taken: Uint8Array | null = null;
            if (!contents.every((b, i) => b === seen[i])) {
                seen = contents.slice();
                taken = contents.slice();
            }
            return later(() => taken);
        },
        write(at, value) {
            contents[at] = value;
        },
        contents: () => contents,
    };
    return core;
}

describe("cartridge save in the browser", () => {
    it("is kept under its own key, beside the game's save state", () => {
        expect(cartridgeSaveKey("rom:a.z64:8:abc")).toBe("rom:a.z64:8:abc:cartridge");
    });

    it("a save the game writes in one visit is there in the next", async () => {
        const name = dbName();
        const key = cartridgeSaveKey("rom:game.z64:8192:hash");
        const first = fakeCore();
        const keeper = await keepCartridgeSave({ core: first, openDb: () => openSaveStateDb(name), key });
        first.write(24, 0x42);
        await keeper.poll();

        const next = fakeCore();
        await keepCartridgeSave({ core: next, openDb: () => openSaveStateDb(name), key });
        expect(next.contents()[24]).toBe(0x42);
    });

    it("writes nothing while the game has not changed its save", async () => {
        const name = dbName();
        const key = cartridgeSaveKey("rom:quiet.z64:1:h");
        const keeper = await keepCartridgeSave({ core: fakeCore(), openDb: () => openSaveStateDb(name), key });
        await keeper.poll();
        expect(await loadState(await openSaveStateDb(name), key)).toBeNull();
    });

    it("the last of several writes is the one kept", async () => {
        const name = dbName();
        const key = cartridgeSaveKey("rom:many.z64:1:h");
        const core = fakeCore();
        const keeper = await keepCartridgeSave({ core, openDb: () => openSaveStateDb(name), key });
        const polls = [1, 2, 3].map((value) => {
            core.write(0, value);
            return keeper.poll();
        });
        await Promise.all(polls);
        expect((await loadState(await openSaveStateDb(name), key))?.[0]).toBe(3);
    });

    it("asks for the change as it is polled, before anything asked of the host after it", async () => {
        const name = dbName();
        const core = fakeCore();
        const asked = vi.spyOn(core, "take_changed_cartridge_save");
        const keeper = await keepCartridgeSave({ core, openDb: () => openSaveStateDb(name), key: "k:cartridge" });
        // The host answers in the order asked: a take sent after the next frame would see that frame's writes too.
        const polled = keeper.poll();
        expect(asked).toHaveBeenCalledTimes(1);
        await polled;
    });

    it("a kept save that does not fit the game is left out and the game starts blank", async () => {
        const name = dbName();
        const key = cartridgeSaveKey("rom:odd.z64:1:h");
        const small = fakeCore(512);
        const keeper = await keepCartridgeSave({ core: small, openDb: () => openSaveStateDb(name), key });
        small.write(0, 1);
        await keeper.poll();
        const big = fakeCore(2048);
        await keepCartridgeSave({ core: big, openDb: () => openSaveStateDb(name), key });
        expect(big.contents()[0]).toBe(0xff);
    });

    it("when the browser refuses storage the game still plays, its save for this visit only", async () => {
        const error = vi.spyOn(console, "warn").mockImplementation(() => {});
        const core = fakeCore();
        const keeper = await keepCartridgeSave({
            core,
            openDb: () => Promise.reject(new Error("IndexedDB not available")),
            key: "k:cartridge",
        });
        core.write(0, 7);
        await expect(keeper.poll()).resolves.toBeUndefined();
        expect(core.contents()[0]).toBe(7);
        error.mockRestore();
    });
});
