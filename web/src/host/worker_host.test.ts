import { afterEach, describe, expect, it } from "vitest";

import { hostDebugger, type HostRequest } from "./game_host";
import { createInPageHost, type HostCore } from "./in_page_host";
import { serveGameHost } from "./serve_host";
import { createWorkerHost } from "./worker_host";
import { transferable } from "./worker_protocol";

/** A core that records every call made on it, with the answers a test gives it. */
function fakeCore(answers: Record<string, unknown> = {}) {
    const calls: string[] = [];
    const fallbacks: Record<string, unknown> = {
        frame_rate_hz: 60,
        screen_width: 256,
        screen_height: 240,
        render_frame_rgba: () => new Uint8Array([1, 2, 3, 4]),
        get_audio_samples: () => new Float32Array([0.5]),
        drain_toasts: () => [],
        debugger_take_stop: false,
        set_snes_button: false,
    };
    const core = new Proxy({} as Record<string, unknown>, {
        get(_target, name: string) {
            if (name === "then") return undefined;
            return (...args: unknown[]) => {
                calls.push(`${name}(${args.join(",")})`);
                const value = name in answers ? answers[name] : fallbacks[name];
                return typeof value === "function" ? (value as (...a: unknown[]) => unknown)(...args) : value;
            };
        },
    });
    return { core: core as unknown as HostCore, calls };
}

const channels: MessageChannel[] = [];
afterEach(() => {
    for (const channel of channels.splice(0)) {
        channel.port1.close();
        channel.port2.close();
    }
});

/** A page-side host whose core runs behind a message channel, as it does in the worker. */
function throughChannel(core: ReturnType<typeof fakeCore>, engine?: Promise<ReturnType<typeof createInPageHost>>) {
    const channel = new MessageChannel();
    channels.push(channel);
    serveGameHost(channel.port2, engine ?? Promise.resolve(createInPageHost(() => core.core)));
    return createWorkerHost(channel.port1);
}

/** Lets every message on its way arrive. */
async function settle() {
    for (let turn = 0; turn < 5; turn++) await new Promise((resolve) => setTimeout(resolve, 0));
}

describe("the game host in a worker (nr-99pa.9.6)", () => {
    it("answers a request with the worker's reply and keeps the facts that came with it", async () => {
        const host = throughChannel(fakeCore({ frame_rate_hz: 50 }));
        expect(host.facts()).toBeNull();
        const facts = await host.request({ type: "create", kind: "nes", options: {} });
        expect(facts).toMatchObject({ kind: "nes", frameRateHz: 50 });
        expect(host.facts()).toEqual(facts);
    });

    it("answers requests in the order they were asked", async () => {
        const nes = fakeCore();
        const host = throughChannel(nes);
        const order: string[] = [];
        const created = host.request({ type: "create", kind: "nes", options: {} }).then(() => order.push("create"));
        const reset = host.request({ type: "reset", soft: true }).then(() => order.push("reset"));
        const frame = host.request({ type: "runFrame", watchStops: false }).then(() => order.push("frame"));
        await Promise.all([created, reset, frame]);
        expect(order).toEqual(["create", "reset", "frame"]);
    });

    it("applies input posted before a request before answering it, and updates the facts after the input", async () => {
        const nes = fakeCore();
        const host = throughChannel(nes);
        await host.request({ type: "create", kind: "nes", options: {} });
        host.post({ type: "call", method: "set_button", args: [1, 3, true] });
        await host.request({ type: "runFrame", watchStops: false });
        const pressed = nes.calls.indexOf("set_button(1,3,true)");
        expect(pressed).toBeGreaterThan(-1);
        expect(pressed).toBeLessThan(nes.calls.lastIndexOf("render_frame_rgba()"));
    });

    it("carries the facts read after an input", async () => {
        let zapper = false;
        const nes = fakeCore({ is_zapper_active: () => zapper, set_button: () => (zapper = true) });
        const host = throughChannel(nes);
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(host.facts()?.devices["is_zapper_active(1)"]).toBe(false);
        host.post({ type: "call", method: "set_button", args: [1, 0, true] });
        await settle();
        expect(host.facts()?.devices["is_zapper_active(1)"]).toBe(true);
    });

    it("delivers a frame and its sound", async () => {
        const host = throughChannel(fakeCore());
        await host.request({ type: "create", kind: "nes", options: {} });
        const delivery = await host.request({ type: "runFrame", watchStops: false });
        expect([...delivery.frame]).toEqual([1, 2, 3, 4]);
        expect([...delivery.audio.samples]).toEqual([0.5]);
    });

    it("hands back a frame that is a view into the core's memory as bytes of its own", async () => {
        const memory = new Uint8Array(64).map((_, i) => i);
        const host = throughChannel(fakeCore({ render_frame_rgba: () => memory.subarray(8, 12) }));
        await host.request({ type: "create", kind: "nes", options: {} });
        const delivery = await host.request({ type: "runFrame", watchStops: false });
        expect([...delivery.frame]).toEqual([8, 9, 10, 11]);
        expect(delivery.frame.buffer.byteLength).toBe(4);
        // The core's memory stays its own.
        expect(memory.byteLength).toBe(64);
    });

    it("rejects a request with the core's own refusal", async () => {
        const host = throughChannel(
            fakeCore({
                load_state_bytes: () => {
                    throw "Not a state of this game";
                },
            }),
        );
        await host.request({ type: "create", kind: "nes", options: {} });
        await expect(host.request({ type: "loadState", bytes: new Uint8Array([1]) })).rejects.toBe("Not a state of this game");
    });

    it("rejects a request with an error that keeps its name and message, as the page shows it", async () => {
        const host = throughChannel(
            fakeCore({
                render_frame_rgba: () => {
                    const error = new Error("unreachable");
                    error.name = "RuntimeError";
                    throw error;
                },
            }),
        );
        await host.request({ type: "create", kind: "nes", options: {} });
        const failed = await host.request({ type: "runFrame", watchStops: false }).catch((error: unknown) => error);
        expect(failed).toBeInstanceOf(Error);
        expect(`${failed}`).toBe("RuntimeError: unreachable");
    });

    it("goes on answering after an input the core could not take, as after a core panicked (review finding 1)", async () => {
        const nes = fakeCore({
            set_button: () => {
                throw new Error("recursive use of an object detected");
            },
        });
        const host = throughChannel(nes);
        await host.request({ type: "create", kind: "nes", options: {} });
        host.post({ type: "call", method: "set_button", args: [1, 0, true] });
        await expect(host.request({ type: "reset", soft: false })).resolves.toMatchObject({ kind: "nes" });
    });

    it("fails what waits when the worker breaks before it ever answered", async () => {
        const channel = new MessageChannel();
        channels.push(channel);
        const host = createWorkerHost(channel.port1);
        const waiting = host.request({ type: "create", kind: "nes", options: {} });
        expect(host.answered()).toBe(false);
        host.failed(new Error("The game could not start"));
        await expect(waiting).rejects.toThrow("could not start");
    });

    it("says once the worker has answered, so an error after start-up is not taken for a worker that never started (review finding 4)", async () => {
        const host = throughChannel(fakeCore());
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(host.answered()).toBe(true);
    });

    it("rejects every request when the worker could not start its cores", async () => {
        const host = throughChannel(fakeCore(), Promise.reject(new Error("no wasm")));
        await expect(host.request({ type: "create", kind: "nes", options: {} })).rejects.toThrow("no wasm");
    });

    it("counts the cores asked for and dropped, from the moment it is asked", async () => {
        const host = throughChannel(fakeCore());
        const before = host.generation();
        const created = host.request({ type: "create", kind: "nes", options: {} });
        expect(host.generation()).not.toBe(before);
        await created;
        const made = host.generation();
        await host.request({ type: "runFrame", watchStops: false });
        expect(host.generation()).toBe(made);
        void host.request({ type: "drop" });
        expect(host.generation()).not.toBe(made);
    });

    it("never draws a debugger answer meant for a game that was replaced meanwhile", async () => {
        const host = throughChannel(fakeCore({ debugger_snapshot_json: "{}" }));
        await host.request({ type: "create", kind: "nes", options: {} });
        const debug = hostDebugger<{ debugger_snapshot_json(): string }>(host);
        let settled = false;
        void debug.debugger_snapshot_json().then(() => (settled = true));
        void host.request({ type: "create", kind: "nes", options: {} });
        await settle();
        expect(settled).toBe(false);
    });
});

describe("what crosses to the worker and back", () => {
    it("transfers the buffers a reply owns, once each", () => {
        const frame = new Uint8Array([1, 2]);
        const samples = new Float32Array([0.5]);
        const { value, transfer } = transferable({ frame, audio: { channels: 1, samples }, again: frame }, true);
        expect(value.frame).toBe(frame);
        expect(transfer).toEqual([frame.buffer, samples.buffer]);
    });

    it("copies a view into a larger buffer and transfers only the copy", () => {
        const memory = new Uint8Array([0, 1, 2, 3, 4, 5]);
        const { value, transfer } = transferable({ frame: memory.subarray(2, 4) }, true);
        expect([...value.frame]).toEqual([2, 3]);
        expect(value.frame.buffer).not.toBe(memory.buffer);
        expect(transfer).toEqual([value.frame.buffer]);
    });

    it("leaves the page's own whole buffers in place unless asked to transfer them", () => {
        const rom = new Uint8Array([1, 2, 3]);
        const request: HostRequest = { type: "load", rom, name: "x.nes", firmware: null };
        const { value, transfer } = transferable(request, false);
        expect((value as typeof request).rom).toBe(rom);
        expect(transfer).toEqual([]);
    });

    it("passes values with no buffers through unchanged", () => {
        const facts = { kind: "nes", devices: { "has_mouse()": false }, names: ["a", "b"] };
        expect(transferable(facts, true)).toEqual({ value: facts, transfer: [] });
        expect(transferable(null, true)).toEqual({ value: null, transfer: [] });
        expect(transferable("Palette: A", true)).toEqual({ value: "Palette: A", transfer: [] });
    });
});
