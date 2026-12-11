import { expect, it } from "vitest";
import { createSaveStateController } from "./save_state_controller";

it("save handler stores bytes and sets status", async () => {
    const calls: any[] = [];
    const controller = createSaveStateController({
        runtime: {
            save_state_bytes() {
                return new Uint8Array([1, 2, 3]);
            }
        },
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        saveStateFn: async (db: any, key: any, bytes: any) => {
            calls.push({ db, key, bytes: Array.from(bytes) });
        },
        loadStateFn: async () => null,
        setStatus: (error: string) => {
            calls.push({ error });
        },
        announce: (message: string) => {
            calls.push({ announced: message });
        }
    } as any);

    const result = await controller.save();

    expect(result).toBe(true);
    expect(calls[0]).toEqual({
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        bytes: [1, 2, 3]
    });
    expect(calls[1]).toEqual({ announced: "State saved" });
});

it("load handler loads bytes into nes and sets status", async () => {
    const calls: any[] = [];
    const controller = createSaveStateController({
        runtime: {
            load_state_bytes(bytes: any) {
                calls.push({ loaded: Array.from(bytes) });
                return undefined;
            }
        },
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        saveStateFn: async () => undefined,
        loadStateFn: async () => new Uint8Array([9, 8, 7]),
        setStatus: (error: string) => {
            calls.push({ error });
        },
        announce: (message: string) => {
            calls.push({ announced: message });
        }
    } as any);

    const result = await controller.load();

    expect(result).toBe(true);
    expect(calls[0]).toEqual({ loaded: [9, 8, 7] });
    expect(calls[1]).toEqual({ announced: "State loaded" });
});

it("load handler reports missing state", async () => {
    const calls: any[] = [];
    const controller = createSaveStateController({
        runtime: {
            load_state_bytes() {
                throw new Error("should not be called");
            }
        },
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        saveStateFn: async () => undefined,
        loadStateFn: async () => null,
        setStatus: (error: string) => {
            calls.push({ error });
        },
        announce: (message: string) => {
            calls.push({ announced: message });
        }
    } as any);

    const result = await controller.load();

    expect(result).toBe(false);
    expect(calls[0]).toEqual({ error: "No save state found" });
});

it("save handler logs errors", async () => {
    const calls: any[] = [];
    const originalError = console.error;
    console.error = (...args: any[]) => calls.push(args);

    const controller = createSaveStateController({
        runtime: {
            save_state_bytes() {
                throw new Error("boom");
            }
        },
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        saveStateFn: async () => undefined,
        loadStateFn: async () => null,
        setStatus: () => undefined,
        announce: () => undefined
    } as any);

    const result = await controller.save();

    console.error = originalError;
    expect(result).toBe(false);
    expect(calls.length).toBe(1);
});

it("load handler logs errors", async () => {
    const calls: any[] = [];
    const originalError = console.error;
    console.error = (...args: any[]) => calls.push(args);

    const controller = createSaveStateController({
        runtime: {
            load_state_bytes() {
                throw new Error("boom");
            }
        },
        db: { name: "db" },
        key: "rom:Test.nes:3:abc",
        saveStateFn: async () => undefined,
        loadStateFn: async () => new Uint8Array([1]),
        setStatus: () => undefined,
        announce: () => undefined
    } as any);

    const result = await controller.load();

    console.error = originalError;
    expect(result).toBe(false);
    expect(calls.length).toBe(1);
});

/** A controller over `runtime`, recording what it stored, said and announced. */
function controllerOver(runtime: object, stored: Uint8Array | null = new Uint8Array([9])) {
    const calls: unknown[] = [];
    const controller = createSaveStateController({
        runtime,
        db: { name: "db" },
        key: "rom:Late.nes:1:abc",
        saveStateFn: async (_db: unknown, _key: unknown, bytes: Uint8Array) => {
            calls.push({ stored: Array.from(bytes) });
        },
        loadStateFn: async () => stored,
        setStatus: (error: string) => calls.push({ error }),
        announce: (message: string) => calls.push({ announced: message }),
    } as any);
    return { controller, calls };
}

it("a save waits for a runtime that answers later (nr-99pa.9.2)", async () => {
    const { controller, calls } = controllerOver({ save_state_bytes: async () => new Uint8Array([4, 5]) });
    expect(await controller.save()).toBe(true);
    expect(calls).toEqual([{ stored: [4, 5] }, { announced: "State saved" }]);
});

it("a state the runtime refuses later is a failed load, not a loaded one (nr-99pa.9.2)", async () => {
    const { controller, calls } = controllerOver({ load_state_bytes: async () => Promise.reject("Not a save state") });
    expect(await controller.load()).toBe(false);
    expect(calls).toEqual([{ error: "Failed to load state" }]);
});
